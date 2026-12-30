use crate::model::{HttpResponseData, KVItem};
use hmac::{Hmac, Mac};
use md5::{Digest as Md5Digest, Md5};
use rhai::{AST, Dynamic, Engine, Scope};
use serde_json::Value;
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

const MAX_SCRIPT_LOGS: usize = 500;
const MAX_SCRIPT_ASSERTIONS: usize = 200;
const MAX_SCRIPT_HEADERS: usize = 100;
const MAX_FFI_INPUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_AST_CACHE_ENTRIES: usize = 128;
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(2);

static AST_CACHE: OnceLock<Mutex<HashMap<String, AST>>> = OnceLock::new();
static COMPILER_ENGINE: OnceLock<Engine> = OnceLock::new();

fn compile_cached_ast(normalized_script: &str) -> Result<AST, String> {
    let cache = AST_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some(ast) = map.get(normalized_script)
    {
        return Ok(ast.clone());
    }
    let compiler = COMPILER_ENGINE.get_or_init(|| {
        let mut e = Engine::new();
        e.set_max_expr_depths(64, 32);
        e
    });
    let ast = compiler
        .compile(normalized_script)
        .map_err(|e| format!("{e}"))?;
    if let Ok(mut map) = cache.lock() {
        if map.len() >= MAX_AST_CACHE_ENTRIES {
            map.clear();
        }
        map.insert(normalized_script.to_string(), ast.clone());
    }
    Ok(ast)
}

#[derive(Debug, Clone)]
pub struct AssertionResult {
    pub name: String,
    pub passed: bool,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct ScriptExecutionResult {
    pub env_updates: HashMap<String, Option<String>>, // Some(v) = set, None = unset
    pub added_headers: Vec<(String, String)>,
    pub added_params: Vec<(String, String)>,
    pub req_url_override: Option<String>,
    pub req_method_override: Option<String>,
    pub req_body_override: Option<String>,
    pub assertions: Vec<AssertionResult>,
    pub logs: Vec<String>,
}

fn push_log(st: &mut ScriptExecutionResult, msg: String) {
    if st.logs.len() < MAX_SCRIPT_LOGS {
        st.logs.push(msg);
    } else if st.logs.len() == MAX_SCRIPT_LOGS {
        st.logs
            .push(format!("[Truncated] Log limit ({MAX_SCRIPT_LOGS}) reached"));
    }
}

fn push_assertion(st: &mut ScriptExecutionResult, assertion: AssertionResult) {
    if st.assertions.len() < MAX_SCRIPT_ASSERTIONS {
        st.assertions.push(assertion);
    }
}

fn sanitize_header_part(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect()
}

/// Evaluate a JSONPath expression via the unified `crate::jsonpath` engine
/// (supporting quoted keys, negative indices, slices, wildcards, `$..key`, and RFC 9535 filters).
pub fn eval_json_path_owned(root: &Value, path: &str) -> Option<String> {
    let trimmed = path.trim();
    let normalized = if trimmed.starts_with('$') {
        trimmed.to_string()
    } else if trimmed.starts_with('[') || trimmed.starts_with('.') {
        format!("${trimmed}")
    } else {
        format!("$.{trimmed}")
    };
    crate::jsonpath::eval_jsonpath_scalar(root, &normalized)
}

/// Evaluate a JSONPath like `$.data.token`, `$.items[0].id`, `$["a.b"]`, `$['a.b'].c`, or `data.token`.
pub fn eval_json_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut s = path.trim();
    if let Some(rest) = s.strip_prefix('$') {
        s = rest;
    }
    if s.is_empty() {
        return Some(root);
    }

    let mut cur = root;
    let bytes = s.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'.' {
            i += 1;
            continue;
        }
        if bytes[i] == b'[' {
            i += 1;
            if i >= bytes.len() {
                return None;
            }
            if bytes[i] == b'"' || bytes[i] == b'\'' {
                let quote = bytes[i];
                i += 1;
                let mut key = String::new();
                let mut closed = false;
                while i < bytes.len() {
                    let b = bytes[i];
                    if b == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        let next_ch = s[i..].chars().next()?;
                        key.push(next_ch);
                        i += next_ch.len_utf8();
                    } else if b == quote {
                        i += 1;
                        closed = true;
                        break;
                    } else {
                        let ch = s[i..].chars().next()?;
                        key.push(ch);
                        i += ch.len_utf8();
                    }
                }
                if !closed || i >= bytes.len() || bytes[i] != b']' {
                    return None;
                }
                i += 1; // skip ']'
                cur = cur.get(&key)?;
            } else {
                let start = i;
                while i < bytes.len() && bytes[i] != b']' {
                    i += 1;
                }
                if i >= bytes.len() {
                    return None;
                }
                let idx_str = s[start..i].trim();
                i += 1; // skip ']'
                let idx: usize = idx_str.parse().ok()?;
                cur = cur.get(idx)?;
            }
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'[' {
                i += 1;
            }
            let key = &s[start..i];
            if !key.is_empty() {
                cur = cur.get(key)?;
            }
        }
    }
    Some(cur)
}

#[allow(dead_code)]
fn value_to_plain_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

pub fn compute_md5(input: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn compute_sha256(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn compute_hmac_sha256(secret: &str, message: &str) -> String {
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return String::new();
    };
    mac.update(message.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

fn replace_aliases_in_code_segment(segment: &str) -> String {
    segment
        .replace("pm.environment.set(", "setEnv(")
        .replace("pm.variables.set(", "setEnv(")
        .replace("pm.environment.get(", "getEnv(")
        .replace("pm.variables.get(", "getEnv(")
        .replace("pm.environment.unset(", "unsetEnv(")
        .replace("pm.request.headers.add(", "setHeader(")
        .replace("pm.request.headers.upsert(", "setHeader(")
        .replace("pm.jsonPath(", "jsonPath(")
        .replace("console.log(", "log(")
        .replace("Date.now()", "timestamp_ms()")
        .replace("pm.response.code", "resp_status")
        .replace("pm.response.time", "resp_time")
        .replace("pm.response.text()", "resp_body")
        .replace("pm.response.json()", "resp_body")
        .replace("pm.test(", "assertTest(")
        .replace("pm.request.url", "req_url")
        .replace("pm.request.method", "req_method")
        .replace("pm.request.body", "req_body")
}

/// Normalize JS/Postman-style aliases into Rhai-compatible syntax while preserving
/// string literals and comments untouched.
fn normalize_script_for_rhai(script: &str) -> String {
    let mut out = String::with_capacity(script.len() + 64);
    for raw_line in script.lines() {
        // Translate `const x = ...` / `var x = ...` at statement start to `let x = ...`
        let trimmed = raw_line.trim_start();
        let indent_len = raw_line.len() - trimmed.len();
        let indent = &raw_line[..indent_len];
        let line = if let Some(rest) = trimmed.strip_prefix("const ") {
            format!("{indent}let {rest}")
        } else if let Some(rest) = trimmed.strip_prefix("var ") {
            format!("{indent}let {rest}")
        } else {
            raw_line.to_string()
        };

        // Split line into code vs quoted string literals / line comments so literals are never corrupted.
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        let mut idx = 0;
        let mut code_start = 0;
        while idx < chars.len() {
            let (byte_pos, ch) = chars[idx];
            if ch == '/' && idx + 1 < chars.len() && chars[idx + 1].1 == '/' {
                // Flush preceding code segment, then keep the line comment verbatim
                out.push_str(&replace_aliases_in_code_segment(
                    &line[code_start..byte_pos],
                ));
                out.push_str(&line[byte_pos..]);
                code_start = line.len();
                break;
            }
            if ch == '"' || ch == '\'' || ch == '`' {
                // Flush preceding code segment
                out.push_str(&replace_aliases_in_code_segment(
                    &line[code_start..byte_pos],
                ));
                let quote = ch;
                let str_start = byte_pos;
                idx += 1;
                while idx < chars.len() {
                    let (_, c) = chars[idx];
                    if c == '\\' && idx + 1 < chars.len() {
                        idx += 2;
                        continue;
                    }
                    idx += 1;
                    if c == quote {
                        break;
                    }
                }
                let str_end = if idx < chars.len() {
                    chars[idx].0
                } else {
                    line.len()
                };
                out.push_str(&line[str_start..str_end]);
                code_start = str_end;
                continue;
            }
            idx += 1;
        }
        if code_start < line.len() {
            out.push_str(&replace_aliases_in_code_segment(&line[code_start..]));
        }
        out.push('\n');
    }
    out
}

/// Execute a Pre-request or Post-response script using the embedded Rhai engine
/// with full control flow (`if/else`, `for/while`, variables, functions) and built-in
/// API helpers (`setEnv`, `getEnv`, `setHeader`, `extract`, `assertStatus`, `assertJson`,
/// `md5`, `sha256`, `hmacSha256`, `base64Encode`, `base64Decode`, `timestamp`, `timestamp_ms`, `uuid`, `log`).
pub fn run_script(
    script: &str,
    env: &HashMap<String, String>,
    resp: Option<&HttpResponseData>,
) -> ScriptExecutionResult {
    let mut result = ScriptExecutionResult::default();
    if script.trim().is_empty() {
        return result;
    }

    let resp_json: Option<Arc<Value>> = resp.and_then(|r| {
        r.cached_json.clone().or_else(|| {
            serde_json::from_str::<Value>(r.body.trim())
                .ok()
                .map(Arc::new)
        })
    });
    let resp_status: i64 = resp.map(|r| r.status as i64).unwrap_or(0);
    let resp_time: i64 = resp.map(|r| r.duration_ms as i64).unwrap_or(0);
    let resp_body: String = resp.map(|r| r.body.clone()).unwrap_or_default();

    let live_env = Arc::new(Mutex::new(env.clone()));
    let state = Arc::new(Mutex::new(ScriptExecutionResult::default()));

    let mut engine = Engine::new();
    engine.set_max_operations(100_000);
    engine.set_max_string_size(2 * 1024 * 1024);
    engine.set_max_array_size(10_000);
    engine.set_max_map_size(256);
    engine.set_max_call_levels(32);
    engine.set_max_expr_depths(64, 32);

    let deadline = Instant::now() + SCRIPT_TIMEOUT;
    engine.on_progress(move |_ops| {
        if Instant::now() >= deadline {
            Some(Dynamic::from("Script execution timed out (2s limit)"))
        } else {
            None
        }
    });

    // Environment helpers
    {
        let e_ref = Arc::clone(&live_env);
        engine.register_fn("getEnv", move |k: &str| -> String {
            e_ref
                .lock()
                .ok()
                .and_then(|m| m.get(k).cloned())
                .unwrap_or_default()
        });
    }
    {
        let e_ref = Arc::clone(&live_env);
        let s_ref = Arc::clone(&state);
        engine.register_fn("setEnv", move |k: &str, v: Dynamic| {
            let val = v.to_string();
            if let Ok(mut m) = e_ref.lock() {
                m.insert(k.to_string(), val.clone());
            }
            if let Ok(mut st) = s_ref.lock() {
                st.env_updates.insert(k.to_string(), Some(val.clone()));
                let logged_val = if crate::vault::is_sensitive_env_key(k) {
                    "••••••".to_string()
                } else {
                    val
                };
                push_log(&mut st, format!("env.{k} = {logged_val}"));
            }
        });
    }
    {
        let e_ref = Arc::clone(&live_env);
        let s_ref = Arc::clone(&state);
        engine.register_fn("unsetEnv", move |k: &str| {
            if let Ok(mut m) = e_ref.lock() {
                m.remove(k);
            }
            if let Ok(mut st) = s_ref.lock() {
                st.env_updates.insert(k.to_string(), None);
                push_log(&mut st, format!("unset env.{k}"));
            }
        });
    }

    // Request header helper (strips CRLF control chars & masks sensitive headers in logs)
    {
        let s_ref = Arc::clone(&state);
        engine.register_fn("setHeader", move |k: &str, v: Dynamic| {
            let clean_k = sanitize_header_part(k);
            let clean_v = sanitize_header_part(&v.to_string());
            if clean_k.trim().is_empty() {
                return;
            }
            if let Ok(mut st) = s_ref.lock() {
                if st.added_headers.len() < MAX_SCRIPT_HEADERS {
                    st.added_headers.push((clean_k.clone(), clean_v.clone()));
                }
                let logged_v = if crate::vault::is_sensitive_header_name(&clean_k) {
                    "••••••".to_string()
                } else {
                    clean_v
                };
                push_log(&mut st, format!("header[{clean_k}] = {logged_v}"));
            }
        });
    }

    // JSONPath & extract (unified onto crate::jsonpath with full wildcard/slice/recursive/filter support)
    {
        let j_ref = resp_json.clone();
        engine.register_fn("jsonPath", move |path: &str| -> String {
            j_ref
                .as_deref()
                .and_then(|root| eval_json_path_owned(root, path))
                .unwrap_or_default()
        });
    }
    {
        let j_ref = resp_json.clone();
        let e_ref = Arc::clone(&live_env);
        let s_ref = Arc::clone(&state);
        engine.register_fn("extract", move |var_name: &str, path: &str| -> String {
            let extracted = j_ref
                .as_deref()
                .and_then(|root| eval_json_path_owned(root, path));
            match extracted {
                Some(val) => {
                    if let Ok(mut m) = e_ref.lock() {
                        m.insert(var_name.to_string(), val.clone());
                    }
                    if let Ok(mut st) = s_ref.lock() {
                        st.env_updates
                            .insert(var_name.to_string(), Some(val.clone()));
                        let logged_val = if crate::vault::is_sensitive_env_key(var_name) {
                            "••••••".to_string()
                        } else {
                            val.clone()
                        };
                        push_log(
                            &mut st,
                            format!("提取 {path} → env.{var_name} = {logged_val}"),
                        );
                    }
                    val
                }
                None => {
                    if let Ok(mut st) = s_ref.lock() {
                        push_log(&mut st, format!("⚠ 未找到路径 {path}，跳过提取 {var_name}"));
                    }
                    String::new()
                }
            }
        });
    }
    // Response header lookup helper
    {
        let hdrs: Vec<(String, String)> = resp.map(|r| r.headers.clone()).unwrap_or_default();
        engine.register_fn("getHeader", move |name: &str| -> String {
            hdrs.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name.trim()))
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        });
    }

    // Assertions
    {
        let s_ref = Arc::clone(&state);
        engine.register_fn("assertStatus", move |expected: i64| {
            let passed = resp_status == expected;
            if let Ok(mut st) = s_ref.lock() {
                push_assertion(
                    &mut st,
                    AssertionResult {
                        name: format!("状态码 == {expected}"),
                        passed,
                        message: if passed {
                            format!("实际 {resp_status}")
                        } else {
                            format!("期望 {expected}，实际 {resp_status}")
                        },
                    },
                );
            }
        });
    }
    {
        let j_ref = resp_json.clone();
        let s_ref = Arc::clone(&state);
        engine.register_fn("assertJson", move |path: &str, expected: Dynamic| {
            let exp_str = expected.to_string();
            let actual = j_ref
                .as_deref()
                .and_then(|root| eval_json_path_owned(root, path));
            let passed = actual.as_deref() == Some(exp_str.as_str());
            if let Ok(mut st) = s_ref.lock() {
                push_assertion(
                    &mut st,
                    AssertionResult {
                        name: format!("{path} == {exp_str}"),
                        passed,
                        message: match actual {
                            Some(a) if passed => format!("匹配 ({a})"),
                            Some(a) => format!("期望 {exp_str}，实际 {a}"),
                            None => format!("字段 {path} 不存在"),
                        },
                    },
                );
            }
        });
    }
    {
        let body_ref = resp_body.clone();
        let s_ref = Arc::clone(&state);
        engine.register_fn("assertContains", move |needle: &str| {
            let passed = body_ref.contains(needle);
            if let Ok(mut st) = s_ref.lock() {
                push_assertion(
                    &mut st,
                    AssertionResult {
                        name: format!("响应包含 \"{needle}\""),
                        passed,
                        message: if passed {
                            "匹配".to_string()
                        } else {
                            format!("响应体中未找到 \"{needle}\"")
                        },
                    },
                );
            }
        });
    }
    {
        let s_ref = Arc::clone(&state);
        engine.register_fn("assertTrue", move |name: &str, cond: bool| {
            if let Ok(mut st) = s_ref.lock() {
                push_assertion(
                    &mut st,
                    AssertionResult {
                        name: name.to_string(),
                        passed: cond,
                        message: if cond {
                            "通过".to_string()
                        } else {
                            "断言条件为 false".to_string()
                        },
                    },
                );
            }
        });
    }

    // Crypto, encoding, and utilities (bounded against >4 MiB host-FFI amplification DoS)
    engine.register_fn("md5", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            compute_md5(s)
        }
    });
    engine.register_fn("sha256", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            compute_sha256(s)
        }
    });
    engine.register_fn("hmacSha256", |secret: &str, msg: &str| {
        if secret.len() > MAX_FFI_INPUT_BYTES || msg.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            compute_hmac_sha256(secret, msg)
        }
    });
    engine.register_fn("sha512", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::sha512_hex(s)
        }
    });
    engine.register_fn("hmacSha512", |secret: &str, msg: &str| {
        if secret.len() > MAX_FFI_INPUT_BYTES || msg.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::hmac_sha512_hex(secret, msg)
        }
    });
    engine.register_fn("urlEncode", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::url_encode(s)
        }
    });
    engine.register_fn("urlDecode", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::url_decode(s).unwrap_or_else(|_| s.to_string())
        }
    });
    {
        let st = Arc::clone(&state);
        engine.register_fn("assertTest", move |name: &str, passed: bool| {
            if let Ok(mut s) = st.lock() {
                push_assertion(
                    &mut s,
                    AssertionResult {
                        name: name.to_string(),
                        passed,
                        message: if passed {
                            "通过".to_string()
                        } else {
                            "断言条件为 false".to_string()
                        },
                    },
                );
            }
        });
    }
    {
        let st = Arc::clone(&state);
        engine.register_fn("setUrl", move |url: &str| {
            if url.len() <= 8192
                && let Ok(mut s) = st.lock()
            {
                s.req_url_override = Some(url.to_string());
            }
        });
    }
    {
        let st = Arc::clone(&state);
        engine.register_fn("setMethod", move |method: &str| {
            if method.len() <= 16
                && let Ok(mut s) = st.lock()
            {
                s.req_method_override = Some(method.trim().to_ascii_uppercase());
            }
        });
    }
    {
        let st = Arc::clone(&state);
        engine.register_fn("setBody", move |body: &str| {
            if body.len() <= MAX_FFI_INPUT_BYTES
                && let Ok(mut s) = st.lock()
            {
                s.req_body_override = Some(body.to_string());
            }
        });
    }
    {
        let st = Arc::clone(&state);
        engine.register_fn("setParam", move |k: &str, v: &str| {
            if !k.trim().is_empty()
                && let Ok(mut s) = st.lock()
                && s.added_params.len() < MAX_SCRIPT_HEADERS
            {
                s.added_params.push((k.trim().to_string(), v.to_string()));
            }
        });
    }
    engine.register_fn("base64Encode", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::base64_encode(s.as_bytes())
        }
    });
    engine.register_fn("base64Decode", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::base64_decode(s)
                .map(|b| String::from_utf8_lossy(&b).to_string())
                .unwrap_or_default()
        }
    });
    engine.register_fn("timestamp", || -> String {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
            .to_string()
    });
    engine.register_fn("timestamp_ms", || -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    });
    engine.register_fn("timestampSec", || -> String {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
            .to_string()
    });
    engine.register_fn("uuid", || Uuid::new_v4().to_string());

    {
        let s_ref = Arc::clone(&state);
        engine.register_fn("log", move |v: Dynamic| {
            if let Ok(mut st) = s_ref.lock() {
                push_log(&mut st, v.to_string());
            }
        });
    }

    let mut scope = Scope::new();
    scope.push("resp_status", resp_status);
    scope.push("resp_time", resp_time);
    scope.push("resp_body", resp_body);
    scope.push("status", resp_status);
    scope.push("duration", resp_time);

    let normalized = normalize_script_for_rhai(script);
    let exec_res = match compile_cached_ast(&normalized) {
        Ok(ast) => engine
            .eval_ast_with_scope::<Dynamic>(&mut scope, &ast)
            .map_err(|e| format!("{e}")),
        Err(compile_err) => Err(compile_err),
    };
    if let Err(err) = exec_res
        && let Ok(mut st) = state.lock()
    {
        let msg = format!("[Error] 脚本执行错误: {err}");
        st.logs.push(msg.clone());
        st.assertions.push(AssertionResult {
            name: "Script Execution".to_string(),
            passed: false,
            message: msg,
        });
    }

    if let Ok(st) = state.lock() {
        result = st.clone();
    }
    result
}

/// Compile-check a Rhai script offline and return `(line, col, message)` on syntax errors (#092).
pub fn check_rhai_syntax_with_position(script: &str) -> Result<(), (usize, usize, String)> {
    let engine = Engine::new();
    engine.compile(script).map(|_| ()).map_err(|e| {
        let pos = e.position();
        (
            pos.line().unwrap_or(1),
            pos.position().unwrap_or(1),
            e.to_string(),
        )
    })
}

/// Collect inherited pre/post scripts in onion order (#081):
/// - `pre_scripts`: Collection -> Folder -> ... -> Request
/// - `post_scripts`: Request -> ... -> Folder -> Collection
pub fn collect_inherited_scripts(
    node: &crate::model::TreeNode,
    all_nodes: &[crate::model::TreeNode],
) -> (Vec<String>, Vec<String>) {
    let mut chain = Vec::new();
    let mut visited = std::collections::HashSet::new();
    chain.push(node);
    visited.insert(node.id.as_str());
    let mut cur_parent = node.parent_id.as_deref();
    while let Some(pid) = cur_parent {
        if !visited.insert(pid) {
            break;
        }
        if let Some(parent) = all_nodes.iter().find(|n| n.id == pid) {
            chain.push(parent);
            cur_parent = parent.parent_id.as_deref();
        } else {
            break;
        }
    }
    let pre: Vec<String> = chain
        .iter()
        .rev()
        .filter_map(|n| n.pre_script.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let post: Vec<String> = chain
        .iter()
        .filter_map(|n| n.post_script.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    (pre, post)
}

/// Bounded HTTP sub-request descriptor callable from pre/post scripts (`sendRequest`) (#082).
#[derive(Debug, Clone)]
pub struct ScriptSubRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

/// Execute up to `max_calls` bounded HTTP sub-requests asynchronously on Tokio (#082).
pub async fn execute_script_subrequest(
    sub: &ScriptSubRequest,
    timeout_secs: u64,
    verify_ssl: bool,
) -> Result<(u16, String), String> {
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(!verify_ssl)
        .timeout(std::time::Duration::from_secs(timeout_secs.clamp(1, 30)))
        .build()
        .map_err(|e| format!("构造子请求客户端失败: {e}"))?;
    let method = reqwest::Method::from_bytes(sub.method.trim().to_uppercase().as_bytes())
        .map_err(|e| format!("无效子请求方法: {e}"))?;
    let mut rb = client.request(method, sub.url.trim());
    for (k, v) in &sub.headers {
        rb = rb.header(k.as_str(), v.as_str());
    }
    if let Some(ref b) = sub.body {
        rb = rb.body(b.clone());
    }
    let resp = rb
        .send()
        .await
        .map_err(|e| format!("脚本子请求失败: {e}"))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    Ok((status, text))
}

/// Apply added headers from a pre-request script onto a cloned node's header list.
/// Strips CR/LF control characters to prevent HTTP header injection.
pub fn apply_added_headers(headers: &mut Vec<KVItem>, added: &[(String, String)]) {
    for (k, v) in added {
        let clean_k = sanitize_header_part(k);
        let clean_v = sanitize_header_part(v);
        if clean_k.trim().is_empty() {
            continue;
        }
        if let Some(existing) = headers
            .iter_mut()
            .find(|h| h.key.eq_ignore_ascii_case(&clean_k))
        {
            existing.value = clean_v;
            existing.enabled = true;
        } else {
            headers.push(KVItem {
                id: crate::model::new_id(),
                key: clean_k,
                value: clean_v,
                enabled: true,
                description: None,
            });
        }
    }
}

/// Apply all mutations from a pre-request script (`added_headers`, `added_params`, URL/method/body overrides)
/// onto a cloned request `TreeNode`.
pub fn apply_pre_script_mutations(node: &mut crate::model::TreeNode, res: &ScriptExecutionResult) {
    apply_added_headers(&mut node.headers, &res.added_headers);
    for (k, v) in &res.added_params {
        if let Some(existing) = node.params.iter_mut().find(|p| p.key == *k) {
            existing.value = v.clone();
            existing.enabled = true;
        } else {
            node.params.push(KVItem {
                id: crate::model::new_id(),
                key: k.clone(),
                value: v.clone(),
                enabled: true,
                description: None,
            });
        }
    }
    if let Some(url) = &res.req_url_override {
        node.url = Some(url.clone());
    }
    if let Some(method) = &res.req_method_override {
        node.method = Some(method.clone());
    }
    if let Some(body) = &res.req_body_override {
        node.body = Some(body.clone());
    }
}

/// Execute a pre-request script with full read access to `req_method`, `req_url`, `req_body`.
pub fn run_pre_script_with_request(
    script: &str,
    env: &HashMap<String, String>,
    node: &crate::model::TreeNode,
) -> ScriptExecutionResult {
    if script.trim().is_empty() {
        return ScriptExecutionResult::default();
    }
    let prefix = format!(
        "let req_method = {};\nlet req_url = {};\nlet req_body = {};\n",
        serde_json::to_string(node.method_str()).unwrap_or_else(|_| "\"GET\"".to_string()),
        serde_json::to_string(node.url_str()).unwrap_or_else(|_| "\"\"".to_string()),
        serde_json::to_string(node.body_str()).unwrap_or_else(|_| "\"\"".to_string()),
    );
    let combined = format!("{prefix}{script}");
    run_script(&combined, env, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_pre_and_post_scripts_with_assertions_and_extract() {
        let env = HashMap::new();
        let pre = r#"
            pm.environment.set("traceId", "tr-001");
            setHeader("X-Trace", pm.environment.get("traceId"));
        "#;
        let pre_res = run_script(pre, &env, None);
        assert_eq!(
            pre_res.env_updates.get("traceId"),
            Some(&Some("tr-001".to_string()))
        );
        assert_eq!(
            pre_res.added_headers,
            vec![("X-Trace".into(), "tr-001".into())]
        );

        let resp = HttpResponseData {
            status: 200,
            status_text: "OK".into(),
            duration_ms: 42,
            size_bytes: 50,
            headers: vec![],
            body: r#"{"code":"0000","data":{"hxToken":"tok_xyz"}}"#.into(),
            formatted_body: String::new(),
            content_type: "application/json".into(),
            final_url: "https://api.test".into(),
            timeline: None,
            ai_metrics: None,
            raw_bytes: None,
            cached_pretty_lines: std::sync::Arc::new(Vec::new()),
            cached_raw_lines: std::sync::Arc::new(Vec::new()),
            cached_json: None,
            leak_warnings: Vec::new(),
        };
        let post = r#"
            assertStatus(200);
            assertJson("$.code", "0000");
            extract("hxToken", "$.data.hxToken");
        "#;
        let post_res = run_script(post, &env, Some(&resp));
        assert_eq!(post_res.assertions.len(), 2);
        assert!(post_res.assertions.iter().all(|a| a.passed));
        assert_eq!(
            post_res.env_updates.get("hxToken"),
            Some(&Some("tok_xyz".to_string()))
        );
        // Sensitive env key `hxToken` must be masked in logs
        assert!(post_res.logs.iter().all(|l| !l.contains("tok_xyz")));
    }

    #[test]
    fn rhai_crypto_signing_and_control_flow() {
        let mut env = HashMap::new();
        env.insert("appSecret".into(), "secret123".into());
        let script = r#"
            let ts = "1700000000";
            let secret = getEnv("appSecret");
            let sig = hmacSha256(secret, "GET:/api/orders:" + ts);
            let h = sha256("hello");
            let m = md5("hello");
            if sig.len() == 64 {
                setHeader("X-Signature", sig);
                setEnv("lastHash", h);
                setEnv("lastMd5", m);
            }
            assertTrue("sha256 length", h.len() == 64);
        "#;
        let res = run_script(script, &env, None);
        assert_eq!(res.added_headers.len(), 1);
        assert_eq!(res.added_headers[0].0, "X-Signature");
        assert_eq!(res.added_headers[0].1.len(), 64);
        assert_eq!(
            res.env_updates.get("lastMd5"),
            Some(&Some("5d41402abc4b2a76b9719d911017c592".to_string()))
        );
        assert!(res.assertions.iter().all(|a| a.passed));
    }

    #[test]
    fn normalizer_preserves_string_literals_and_date_now_is_numeric() {
        let env = HashMap::new();
        let script = r#"
            let literal = "keep console.log(Date.now()) and pm.response.code intact";
            let now = Date.now();
            assertTrue("numeric epoch ms", now > 1_000_000_000_000);
            setEnv("literalOut", literal);
        "#;
        let res = run_script(script, &env, None);
        assert!(res.assertions.iter().all(|a| a.passed));
        assert_eq!(
            res.env_updates.get("literalOut"),
            Some(&Some(
                "keep console.log(Date.now()) and pm.response.code intact".to_string()
            ))
        );
    }

    #[test]
    fn strips_crlf_masks_sensitive_logs_and_records_errors_as_failed_assertion() {
        let env = HashMap::new();
        let script = r#"
            setHeader("Authorization\r\n", "Bearer super-secret\r\nX-Injected: 1");
            setEnv("api_password", "pw12345");
        "#;
        let res = run_script(script, &env, None);
        assert_eq!(
            res.added_headers,
            vec![(
                "Authorization".into(),
                "Bearer super-secretX-Injected: 1".into()
            )]
        );
        assert!(res.logs.iter().all(|l| !l.contains("super-secret")));
        assert!(res.logs.iter().all(|l| !l.contains("pw12345")));

        let err_res = run_script("let x = ;", &env, None);
        assert!(err_res.assertions.iter().any(|a| !a.passed));
        assert!(err_res.logs.iter().any(|l| l.contains("[Error]")));
    }

    #[test]
    fn eval_json_path_supports_quoted_bracket_keys() {
        let v: Value = serde_json::json!({
            "a.b": { "c": [{"d.e": "ok"}] }
        });
        assert_eq!(
            eval_json_path(&v, r#"$["a.b"].c[0]['d.e']"#),
            Some(&Value::String("ok".into()))
        );
    }

    #[test]
    fn pre_script_reads_req_body_and_applies_set_body_mutation() {
        let mut node = crate::model::TreeNode::new_request("req-1".into(), "Login", None);
        node.method = Some("POST".into());
        node.url = Some("https://example.test/api/login".into());
        node.body = Some(r#"{"username":"demo","password":"secret123","loginType":"3"}"#.into());
        let pre = r#"
let key = "\"password\"";
let k_idx = req_body.index_of(key);
if k_idx >= 0 {
    let p1 = k_idx + key.len();
    let after_key = req_body.sub_string(p1, req_body.len() - p1);
    let colon = after_key.index_of(":");
    if colon >= 0 {
        let p2 = colon + 1;
        let after_colon = after_key.sub_string(p2, after_key.len() - p2);
        let q1 = after_colon.index_of("\"");
        if q1 >= 0 {
            let p3 = q1 + 1;
            let val_rest = after_colon.sub_string(p3, after_colon.len() - p3);
            let q2 = val_rest.index_of("\"");
            if q2 > 0 {
                let raw_pwd = val_rest.sub_string(0, q2);
                if raw_pwd.len() != 64 {
                    let hashed = sha256(raw_pwd);
                    let prefix_len = p1 + p2 + p3;
                    let new_body = req_body.sub_string(0, prefix_len)
                        + hashed
                        + val_rest.sub_string(q2, val_rest.len() - q2);
                    setBody(new_body);
                }
            }
        }
    }
}
"#;
        let res = run_pre_script_with_request(pre, &HashMap::new(), &node);
        assert!(
            res.logs.iter().all(|l| !l.contains("[Error]")),
            "unexpected script error: {:?}",
            res.logs
        );
        apply_pre_script_mutations(&mut node, &res);
        let expected_hash = compute_sha256("secret123");
        assert_eq!(
            node.body.as_deref(),
            Some(
                format!(r#"{{"username":"demo","password":"{expected_hash}","loginType":"3"}}"#)
                    .as_str()
            )
        );
    }
}

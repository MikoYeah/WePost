use crate::model::{HttpResponseData, KVItem};
use hmac::{Hmac, Mac};
use md5::{Digest as Md5Digest, Md5};
use rhai::{Dynamic, Engine, Scope};
use serde_json::Value;
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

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
    pub assertions: Vec<AssertionResult>,
    pub logs: Vec<String>,
}

/// Evaluate a simple JSONPath like `$.data.token`, `$.items[0].id`, or `data.token`.
pub fn eval_json_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let trimmed = path.trim().trim_start_matches('$').trim_start_matches('.');
    if trimmed.is_empty() {
        return Some(root);
    }
    let mut cur = root;
    for seg in trimmed.split('.') {
        if seg.is_empty() {
            continue;
        }
        let mut rest = seg;
        if let Some(br) = rest.find('[') {
            let key = &rest[..br];
            if !key.is_empty() {
                cur = cur.get(key)?;
            }
            rest = &rest[br..];
            while rest.starts_with('[') {
                let end = rest.find(']')?;
                let idx_str = &rest[1..end];
                let idx: usize = idx_str.parse().ok()?;
                cur = cur.get(idx)?;
                rest = &rest[end + 1..];
            }
        } else {
            cur = cur.get(rest)?;
        }
    }
    Some(cur)
}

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

/// Normalize JS/Postman-style aliases into Rhai-compatible syntax while preserving full Rhai power.
fn normalize_script_for_rhai(script: &str) -> String {
    let mut out = String::with_capacity(script.len() + 64);
    for raw_line in script.lines() {
        let mut line = raw_line.to_string();
        // Translate `const x = ...` / `var x = ...` at statement start to `let x = ...`
        let trimmed = line.trim_start();
        let indent_len = line.len() - trimmed.len();
        let indent = &line[..indent_len];
        if let Some(rest) = trimmed.strip_prefix("const ") {
            line = format!("{indent}let {rest}");
        } else if let Some(rest) = trimmed.strip_prefix("var ") {
            line = format!("{indent}let {rest}");
        }
        // Normalize Postman / JS built-in aliases
        let replaced = line
            .replace("pm.environment.set(", "setEnv(")
            .replace("pm.variables.set(", "setEnv(")
            .replace("pm.environment.get(", "getEnv(")
            .replace("pm.variables.get(", "getEnv(")
            .replace("pm.environment.unset(", "unsetEnv(")
            .replace("pm.request.headers.add(", "setHeader(")
            .replace("pm.request.headers.upsert(", "setHeader(")
            .replace("pm.jsonPath(", "jsonPath(")
            .replace("console.log(", "log(")
            .replace("Date.now()", "timestamp()")
            .replace("pm.response.code", "resp_status")
            .replace("pm.response.time", "resp_time")
            .replace("pm.response.text()", "resp_body");
        out.push_str(&replaced);
        out.push('\n');
    }
    out
}

/// Execute a Pre-request or Post-response script using the embedded Rhai engine
/// with full control flow (`if/else`, `for/while`, variables, functions) and built-in
/// API helpers (`setEnv`, `getEnv`, `setHeader`, `extract`, `assertStatus`, `assertJson`,
/// `md5`, `sha256`, `hmacSha256`, `base64Encode`, `base64Decode`, `timestamp`, `uuid`, `log`).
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
        r.cached_json
            .clone()
            .or_else(|| serde_json::from_str::<Value>(r.body.trim()).ok().map(Arc::new))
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
    engine.set_max_call_levels(32);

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
                st.logs.push(format!("env.{k} = {val}"));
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
                st.logs.push(format!("unset env.{k}"));
            }
        });
    }

    // Request header helper
    {
        let s_ref = Arc::clone(&state);
        engine.register_fn("setHeader", move |k: &str, v: Dynamic| {
            let val = v.to_string();
            if let Ok(mut st) = s_ref.lock() {
                st.added_headers.push((k.to_string(), val.clone()));
                st.logs.push(format!("header[{k}] = {val}"));
            }
        });
    }

    // JSONPath & extract
    {
        let j_ref = resp_json.clone();
        engine.register_fn("jsonPath", move |path: &str| -> String {
            j_ref
                .as_deref()
                .and_then(|root| eval_json_path(root, path))
                .map(value_to_plain_string)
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
                .and_then(|root| eval_json_path(root, path))
                .map(value_to_plain_string);
            match extracted {
                Some(val) => {
                    if let Ok(mut m) = e_ref.lock() {
                        m.insert(var_name.to_string(), val.clone());
                    }
                    if let Ok(mut st) = s_ref.lock() {
                        st.env_updates.insert(var_name.to_string(), Some(val.clone()));
                        st.logs.push(format!("提取 {path} → env.{var_name} = {val}"));
                    }
                    val
                }
                None => {
                    if let Ok(mut st) = s_ref.lock() {
                        st.logs.push(format!("⚠ 未找到路径 {path}，跳过提取 {var_name}"));
                    }
                    String::new()
                }
            }
        });
    }

    // Assertions
    {
        let s_ref = Arc::clone(&state);
        engine.register_fn("assertStatus", move |expected: i64| {
            let passed = resp_status == expected;
            if let Ok(mut st) = s_ref.lock() {
                st.assertions.push(AssertionResult {
                    name: format!("状态码 == {expected}"),
                    passed,
                    message: if passed {
                        format!("实际 {resp_status}")
                    } else {
                        format!("期望 {expected}，实际 {resp_status}")
                    },
                });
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
                .and_then(|root| eval_json_path(root, path))
                .map(value_to_plain_string);
            let passed = actual.as_deref() == Some(exp_str.as_str());
            if let Ok(mut st) = s_ref.lock() {
                st.assertions.push(AssertionResult {
                    name: format!("{path} == {exp_str}"),
                    passed,
                    message: match actual {
                        Some(a) if passed => format!("匹配 ({a})"),
                        Some(a) => format!("期望 {exp_str}，实际 {a}"),
                        None => format!("字段 {path} 不存在"),
                    },
                });
            }
        });
    }
    {
        let body_ref = resp_body.clone();
        let s_ref = Arc::clone(&state);
        engine.register_fn("assertContains", move |needle: &str| {
            let passed = body_ref.contains(needle);
            if let Ok(mut st) = s_ref.lock() {
                st.assertions.push(AssertionResult {
                    name: format!("响应包含 \"{needle}\""),
                    passed,
                    message: if passed {
                        "匹配".to_string()
                    } else {
                        format!("响应体中未找到 \"{needle}\"")
                    },
                });
            }
        });
    }
    {
        let s_ref = Arc::clone(&state);
        engine.register_fn("assertTrue", move |name: &str, cond: bool| {
            if let Ok(mut st) = s_ref.lock() {
                st.assertions.push(AssertionResult {
                    name: name.to_string(),
                    passed: cond,
                    message: if cond {
                        "通过".to_string()
                    } else {
                        "断言条件为 false".to_string()
                    },
                });
            }
        });
    }

    // Crypto, encoding, and utilities
    engine.register_fn("md5", |s: &str| compute_md5(s));
    engine.register_fn("sha256", |s: &str| compute_sha256(s));
    engine.register_fn("hmacSha256", |secret: &str, msg: &str| {
        compute_hmac_sha256(secret, msg)
    });
    engine.register_fn("base64Encode", |s: &str| {
        crate::toolbox::base64_encode(s.as_bytes())
    });
    engine.register_fn("base64Decode", |s: &str| {
        crate::toolbox::base64_decode(s)
            .map(|b| String::from_utf8_lossy(&b).to_string())
            .unwrap_or_default()
    });
    engine.register_fn("timestamp", || -> String {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
            .to_string()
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
                st.logs.push(v.to_string());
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
    if let Err(err) = engine.eval_with_scope::<Dynamic>(&mut scope, &normalized)
        && let Ok(mut st) = state.lock() {
            st.logs.push(format!("❌ 脚本执行错误: {err}"));
        }

    if let Ok(st) = state.lock() {
        result = st.clone();
    }
    result
}

/// Apply added headers from a pre-request script onto a cloned node's header list.
pub fn apply_added_headers(headers: &mut Vec<KVItem>, added: &[(String, String)]) {
    for (k, v) in added {
        if let Some(existing) = headers
            .iter_mut()
            .find(|h| h.key.eq_ignore_ascii_case(k))
        {
            existing.value = v.clone();
            existing.enabled = true;
        } else {
            headers.push(KVItem {
                id: crate::model::new_id(),
                key: k.clone(),
                value: v.clone(),
                enabled: true,
                description: None,
            });
        }
    }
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
}

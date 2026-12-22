use crate::model::{HttpResponseData, KVItem};
use serde_json::Value;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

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
        // Handle segments like `items[0]` or `[0]`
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

fn eval_expr(
    expr: &str,
    env: &HashMap<String, String>,
    resp: Option<&HttpResponseData>,
    resp_json: Option<&Value>,
) -> String {
    let e = expr.trim();
    // Quoted string literal
    if (e.starts_with('"') && e.ends_with('"') && e.len() >= 2)
        || (e.starts_with('\'') && e.ends_with('\'') && e.len() >= 2)
    {
        return e[1..e.len() - 1].to_string();
    }
    // Built-in functions
    if e == "timestamp()" || e == "Date.now()" {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        return ms.to_string();
    }
    if e == "uuid()" {
        return Uuid::new_v4().to_string();
    }
    if e == "pm.response.code" || e == "status" {
        return resp.map(|r| r.status.to_string()).unwrap_or_default();
    }
    if e == "pm.response.time" || e == "duration" {
        return resp.map(|r| r.duration_ms.to_string()).unwrap_or_default();
    }
    // pm.environment.get("key")
    if let Some(inner) = strip_call(e, "pm.environment.get")
        .or_else(|| strip_call(e, "pm.variables.get"))
        .or_else(|| strip_call(e, "getEnv"))
    {
        let k = eval_expr(inner, env, resp, resp_json);
        return env.get(&k).cloned().unwrap_or_default();
    }
    // pm.jsonPath("$.a.b") or jsonPath("$.a.b")
    if let Some(inner) = strip_call(e, "pm.jsonPath").or_else(|| strip_call(e, "jsonPath")) {
        let p = eval_expr(inner, env, resp, resp_json);
        if let Some(root) = resp_json {
            if let Some(v) = eval_json_path(root, &p) {
                return value_to_plain_string(v);
            }
        }
        return String::new();
    }
    // Bare JSON path starting with $.
    if e.starts_with("$.") {
        if let Some(root) = resp_json {
            if let Some(v) = eval_json_path(root, e) {
                return value_to_plain_string(v);
            }
        }
        return String::new();
    }
    e.to_string()
}

fn strip_call<'a>(s: &'a str, fn_name: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(fn_name)?.trim_start();
    let rest = rest.strip_prefix('(')?;
    let rest = rest.trim_end().strip_suffix(';').unwrap_or(rest).trim_end();
    rest.strip_suffix(')')
}

/// Split top-level comma-separated arguments respecting quotes and nested parens.
fn split_args(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut depth = 0usize;
    let mut prev_escape = false;

    for ch in raw.chars() {
        if prev_escape {
            cur.push(ch);
            prev_escape = false;
            continue;
        }
        if ch == '\\' && (in_single || in_double) {
            cur.push(ch);
            prev_escape = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            cur.push(ch);
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            cur.push(ch);
            continue;
        }
        if !in_single && !in_double {
            if ch == '(' || ch == '[' || ch == '{' {
                depth += 1;
            } else if ch == ')' || ch == ']' || ch == '}' {
                depth = depth.saturating_sub(1);
            } else if ch == ',' && depth == 0 {
                out.push(std::mem::take(&mut cur).trim().to_string());
                continue;
            }
        }
        cur.push(ch);
    }
    let tail = cur.trim().to_string();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

/// Run a Pre-request or Post-response script in pure Rust.
/// Supports Postman/Vela-compatible calls:
/// - `pm.environment.set("key", value)` / `pm.environment.unset("key")`
/// - `setHeader("X-Trace", timestamp())`
/// - `extract("token", "$.data.token")`
/// - `assertStatus(200)` / `assertJson("$.code", "0000")` / `assertContains("ok")`
/// - `console.log(...)`
pub fn run_script(
    script: &str,
    env: &HashMap<String, String>,
    resp: Option<&HttpResponseData>,
) -> ScriptExecutionResult {
    let mut result = ScriptExecutionResult::default();
    let trimmed = script.trim();
    if trimmed.is_empty() {
        return result;
    }

    let mut working_env = env.clone();
    let resp_json: Option<Value> = resp.and_then(|r| serde_json::from_str(&r.body).ok());

    for raw_line in trimmed.lines() {
        let line = raw_line.trim().trim_end_matches(';').trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }

        // pm.environment.set(k, v) / pm.variables.set(k, v) / setEnv(k, v)
        if let Some(inner) = strip_call(line, "pm.environment.set")
            .or_else(|| strip_call(line, "pm.variables.set"))
            .or_else(|| strip_call(line, "setEnv"))
        {
            let args = split_args(inner);
            if args.len() >= 2 {
                let k = eval_expr(&args[0], &working_env, resp, resp_json.as_ref());
                let v = eval_expr(&args[1], &working_env, resp, resp_json.as_ref());
                if !k.is_empty() {
                    working_env.insert(k.clone(), v.clone());
                    result.env_updates.insert(k.clone(), Some(v.clone()));
                    result.logs.push(format!("[env] {k} = {v}"));
                }
            }
            continue;
        }

        // pm.environment.unset(k)
        if let Some(inner) = strip_call(line, "pm.environment.unset")
            .or_else(|| strip_call(line, "unsetEnv"))
        {
            let k = eval_expr(inner, &working_env, resp, resp_json.as_ref());
            if !k.is_empty() {
                working_env.remove(&k);
                result.env_updates.insert(k.clone(), None);
                result.logs.push(format!("[env] unset {k}"));
            }
            continue;
        }

        // setHeader(k, v)
        if let Some(inner) = strip_call(line, "setHeader")
            .or_else(|| strip_call(line, "pm.request.headers.upsert"))
        {
            let args = split_args(inner);
            if args.len() >= 2 {
                let k = eval_expr(&args[0], &working_env, resp, resp_json.as_ref());
                let v = eval_expr(&args[1], &working_env, resp, resp_json.as_ref());
                if !k.is_empty() {
                    result.added_headers.push((k.clone(), v.clone()));
                    result.logs.push(format!("[header] {k}: {v}"));
                }
            }
            continue;
        }

        // extract("varName", "$.data.token")
        if let Some(inner) = strip_call(line, "extract") {
            let args = split_args(inner);
            if args.len() >= 2 {
                let var_name = eval_expr(&args[0], &working_env, resp, resp_json.as_ref());
                let path = eval_expr(&args[1], &working_env, resp, resp_json.as_ref());
                if let Some(root) = resp_json.as_ref() {
                    if let Some(v) = eval_json_path(root, &path) {
                        let val_s = value_to_plain_string(v);
                        working_env.insert(var_name.clone(), val_s.clone());
                        result.env_updates.insert(var_name.clone(), Some(val_s.clone()));
                        result
                            .logs
                            .push(format!("[extract] {var_name} <= {path} ({val_s})"));
                    } else {
                        result
                            .logs
                            .push(format!("[extract] 未找到路径 {path}"));
                    }
                }
            }
            continue;
        }

        // assertStatus(200)
        if let Some(inner) = strip_call(line, "assertStatus") {
            let expected = eval_expr(inner, &working_env, resp, resp_json.as_ref());
            let actual = resp.map(|r| r.status.to_string()).unwrap_or_default();
            let passed = actual == expected;
            result.assertions.push(AssertionResult {
                name: format!("状态码 == {expected}"),
                passed,
                message: if passed {
                    format!("通过 (实际 {actual})")
                } else {
                    format!("期望 {expected}，实际 {actual}")
                },
            });
            continue;
        }

        // assertJson("$.code", "0000")
        if let Some(inner) = strip_call(line, "assertJson") {
            let args = split_args(inner);
            if args.len() >= 2 {
                let path = eval_expr(&args[0], &working_env, resp, resp_json.as_ref());
                let expected = eval_expr(&args[1], &working_env, resp, resp_json.as_ref());
                let actual = resp_json
                    .as_ref()
                    .and_then(|root| eval_json_path(root, &path))
                    .map(value_to_plain_string)
                    .unwrap_or_else(|| "<undefined>".to_string());
                let passed = actual == expected;
                result.assertions.push(AssertionResult {
                    name: format!("{path} == {expected}"),
                    passed,
                    message: if passed {
                        "通过".to_string()
                    } else {
                        format!("期望 `{expected}`，实际 `{actual}`")
                    },
                });
            }
            continue;
        }

        // assertContains("success")
        if let Some(inner) = strip_call(line, "assertContains") {
            let needle = eval_expr(inner, &working_env, resp, resp_json.as_ref());
            let passed = resp.is_some_and(|r| r.body.contains(&needle));
            result.assertions.push(AssertionResult {
                name: format!("响应包含 `{needle}`"),
                passed,
                message: if passed {
                    "通过".to_string()
                } else {
                    "响应体未包含目标文本".to_string()
                },
            });
            continue;
        }

        // console.log(...)
        if let Some(inner) = strip_call(line, "console.log").or_else(|| strip_call(line, "log")) {
            let val = eval_expr(inner, &working_env, resp, resp_json.as_ref());
            result.logs.push(val);
            continue;
        }
    }

    result
}

/// Apply pre-request header additions onto a cloned header list.
pub fn apply_added_headers(headers: &mut Vec<KVItem>, added: &[(String, String)]) {
    for (k, v) in added {
        if let Some(existing) = headers.iter_mut().find(|h| h.key.eq_ignore_ascii_case(k)) {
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
        let mut env = HashMap::new();
        env.insert("baseUrl".into(), "https://api.test".into());

        let pre = r#"
            pm.environment.set("traceId", "tr-001");
            setHeader("X-Trace", pm.environment.get("traceId"));
        "#;
        let pre_res = run_script(pre, &env, None);
        assert_eq!(
            pre_res.env_updates.get("traceId"),
            Some(&Some("tr-001".to_string()))
        );
        assert_eq!(pre_res.added_headers, vec![("X-Trace".into(), "tr-001".into())]);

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
}

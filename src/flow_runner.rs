use crate::http_engine::{
    execute_request_with_options, extract_set_cookies, resolve_effective_auth, resolve_template,
};
use crate::model::{CookieRecord, EnvConfig, ProxyConfig, TreeNode};
use crate::plugins::{InstalledPlugin, execute_plugin_node};
#[cfg(test)]
use crate::script_engine::run_script;
use crate::script_engine::{
    AssertionResult, ScriptApiContext, apply_pre_script_mutations, run_pre_script_with_context,
    run_script_with_context,
};
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct FlowStep {
    pub id: String,
    pub req_id: String,
    pub enabled: bool,
    pub repeat: u32,
    pub delay_ms: u64,
    pub stop_on_fail: bool,
    pub condition: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct FlowStepResult {
    pub step_index: usize,
    pub iteration: u32,
    pub req_name: String,
    pub method: String,
    pub status: u16,
    pub duration_ms: u64,
    pub passed: bool,
    pub skipped: bool,
    pub assertions_passed: usize,
    pub assertions_total: usize,
    pub assertions: Vec<AssertionResult>,
    pub logs: Vec<String>,
    pub extracted_vars: Vec<(String, String)>,
    pub error: Option<String>,
}

/// Split `expr` by a logical delimiter (`||` or `&&`) ignoring delimiters inside quotes.
fn split_logical_outside_quotes<'a>(expr: &'a str, delim: &str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let bytes = expr.as_bytes();
    let dbytes = delim.as_bytes();
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    let mut start = 0;
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_quote = Some(b);
            i += 1;
            continue;
        }
        if i + dbytes.len() <= bytes.len() && &bytes[i..i + dbytes.len()] == dbytes {
            parts.push(&expr[start..i]);
            i += dbytes.len();
            start = i;
            continue;
        }
        i += 1;
    }
    parts.push(&expr[start..]);
    parts
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CondOp {
    Ne,
    Eq,
    Ge,
    Le,
    Gt,
    Lt,
    Contains,
}

/// Find the first comparison operator outside quotes BEFORE resolving templates.
fn split_comparison_op(expr: &str) -> Option<(&str, CondOp, &str)> {
    let bytes = expr.as_bytes();
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_quote = Some(b);
            i += 1;
            continue;
        }
        // Skip non-ASCII UTF-8 bytes safely (operators and `{{` are pure ASCII)
        if b >= 0x80 {
            i += 1;
            continue;
        }
        // Skip `{{...}}` template placeholders when scanning for operators
        if b == b'{'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'{'
            && let Some(end_rel) = expr[i + 2..].find("}}")
        {
            i += 4 + end_rel;
            continue;
        }
        let rest_bytes = &bytes[i..];
        if rest_bytes.starts_with(b"!=") {
            return Some((&expr[..i], CondOp::Ne, &expr[i + 2..]));
        }
        if rest_bytes.starts_with(b"==") {
            return Some((&expr[..i], CondOp::Eq, &expr[i + 2..]));
        }
        if rest_bytes.starts_with(b">=") {
            return Some((&expr[..i], CondOp::Ge, &expr[i + 2..]));
        }
        if rest_bytes.starts_with(b"<=") {
            return Some((&expr[..i], CondOp::Le, &expr[i + 2..]));
        }
        if rest_bytes.starts_with(b">") {
            return Some((&expr[..i], CondOp::Gt, &expr[i + 1..]));
        }
        if rest_bytes.starts_with(b"<") {
            return Some((&expr[..i], CondOp::Lt, &expr[i + 1..]));
        }
        if i > 0
            && bytes[i - 1].is_ascii_whitespace()
            && rest_bytes.len() > 8
            && rest_bytes[..8].eq_ignore_ascii_case(b"contains")
            && bytes[i + 8].is_ascii_whitespace()
        {
            return Some((&expr[..i], CondOp::Contains, &expr[i + 8..]));
        }
        i += 1;
    }
    None
}

/// Remove any unresolved `{{...}}` placeholders safely (including embedded ones).
fn strip_unresolved_placeholders(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("}}") {
            rest = &after[end + 2..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn resolve_condition_operand(raw: &str, vars: &HashMap<String, String>) -> String {
    let trimmed = raw.trim();
    let (unquoted, was_quoted) =
        if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
        {
            (&trimmed[1..trimmed.len() - 1], true)
        } else {
            (trimmed, false)
        };
    let resolved = resolve_template(unquoted, vars);
    let cleaned = strip_unresolved_placeholders(&resolved);
    if was_quoted {
        cleaned
    } else {
        cleaned.trim().to_string()
    }
}

fn eval_atomic_condition(expr: &str, vars: &HashMap<String, String>) -> bool {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return true;
    }
    if let Some((lhs_raw, op, rhs_raw)) = split_comparison_op(trimmed) {
        let lhs = resolve_condition_operand(lhs_raw, vars);
        let rhs = resolve_condition_operand(rhs_raw, vars);
        return match op {
            CondOp::Ne => lhs != rhs,
            CondOp::Eq => lhs == rhs,
            CondOp::Contains => lhs.contains(&rhs),
            CondOp::Ge => match (lhs.parse::<f64>(), rhs.parse::<f64>()) {
                (Ok(a), Ok(b)) => a >= b,
                _ => lhs >= rhs,
            },
            CondOp::Le => match (lhs.parse::<f64>(), rhs.parse::<f64>()) {
                (Ok(a), Ok(b)) => a <= b,
                _ => lhs <= rhs,
            },
            CondOp::Gt => match (lhs.parse::<f64>(), rhs.parse::<f64>()) {
                (Ok(a), Ok(b)) => a > b,
                _ => lhs > rhs,
            },
            CondOp::Lt => match (lhs.parse::<f64>(), rhs.parse::<f64>()) {
                (Ok(a), Ok(b)) => a < b,
                _ => lhs < rhs,
            },
        };
    }

    let bare = resolve_condition_operand(trimmed, vars);
    !bare.is_empty() && !bare.eq_ignore_ascii_case("false") && bare != "0"
}

/// Evaluate a branch condition like `{{token}} != ""`, `{{status}} >= 200 && {{body}} contains "ok"`,
/// or `{{a}} == 1 || {{b}} == 2`. Operators are parsed BEFORE resolving `{{vars}}` so values
/// containing `==` (e.g. Base64 tokens) never break expression splitting.
pub fn eval_flow_condition(cond: &str, vars: &HashMap<String, String>) -> bool {
    let trimmed = cond.trim();
    if trimmed.is_empty() {
        return true;
    }
    let or_branches = split_logical_outside_quotes(trimmed, "||");
    for branch in or_branches {
        let and_parts = split_logical_outside_quotes(branch, "&&");
        if and_parts
            .iter()
            .all(|part| eval_atomic_condition(part, vars))
        {
            return true;
        }
    }
    false
}

/// Extract script compile/runtime error messages from `ScriptExecutionResult::logs`.
fn collect_script_errors(logs: &[String]) -> Vec<String> {
    logs.iter()
        .filter(|l| l.contains("脚本执行错误") || l.starts_with('❌'))
        .cloned()
        .collect()
}

/// Merge newly captured `Set-Cookie` entries into the mutable flow cookie jar.
fn merge_flow_cookies(jar: &mut Vec<CookieRecord>, incoming: Vec<CookieRecord>) {
    for nc in incoming {
        if let Some(existing) = jar
            .iter_mut()
            .find(|c| c.domain == nc.domain && c.name == nc.name && c.path == nc.path)
        {
            *existing = nc;
        } else {
            jar.push(nc);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn execute_flow(
    steps: Vec<FlowStep>,
    all_nodes: Vec<TreeNode>,
    plugins: Vec<InstalledPlugin>,
    initial_env: Option<EnvConfig>,
    proxy_mode: String,
    proxy_config: ProxyConfig,
    cookies: Vec<CookieRecord>,
    timeout_secs: u64,
    verify_ssl: bool,
) -> (Vec<FlowStepResult>, HashMap<String, String>) {
    execute_flow_cancellable(
        steps,
        all_nodes,
        plugins,
        initial_env,
        proxy_mode,
        proxy_config,
        cookies,
        timeout_secs,
        verify_ssl,
        Arc::new(AtomicBool::new(false)),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn execute_flow_cancellable(
    steps: Vec<FlowStep>,
    all_nodes: Vec<TreeNode>,
    _plugins: Vec<InstalledPlugin>,
    initial_env: Option<EnvConfig>,
    proxy_mode: String,
    proxy_config: ProxyConfig,
    cookies: Vec<CookieRecord>,
    timeout_secs: u64,
    verify_ssl: bool,
    cancel: Arc<AtomicBool>,
) -> (Vec<FlowStepResult>, HashMap<String, String>) {
    let mut live_env = initial_env.unwrap_or_else(|| EnvConfig {
        id: "flow_env".to_string(),
        name: "Flow".to_string(),
        vars: HashMap::new(),
    });
    let mut live_cookies = cookies;
    let mut results: Vec<FlowStepResult> = Vec::new();

    'outer: for (idx, step) in steps.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break 'outer;
        }
        if !step.enabled {
            continue;
        }
        let Some(orig_node) = all_nodes.iter().find(|n| n.id == step.req_id) else {
            results.push(FlowStepResult {
                step_index: idx,
                iteration: 1,
                req_name: "(已删除接口)".to_string(),
                method: "ERR".to_string(),
                status: 0,
                duration_ms: 0,
                passed: false,
                skipped: false,
                assertions_passed: 0,
                assertions_total: 0,
                assertions: vec![],
                logs: vec![],
                extracted_vars: vec![],
                error: Some("接口节点不存在".to_string()),
            });
            if step.stop_on_fail {
                break 'outer;
            }
            continue;
        };

        let loops = step.repeat.clamp(1, 50);
        for iter in 1..=loops {
            if cancel.load(Ordering::Relaxed) {
                break 'outer;
            }
            if !eval_flow_condition(&step.condition, &live_env.vars) {
                results.push(FlowStepResult {
                    step_index: idx,
                    iteration: iter,
                    req_name: orig_node.name.clone(),
                    method: orig_node.method_str().to_uppercase(),
                    status: 0,
                    duration_ms: 0,
                    passed: true,
                    skipped: true,
                    assertions_passed: 0,
                    assertions_total: 0,
                    assertions: vec![],
                    logs: vec![],
                    extracted_vars: vec![],
                    error: Some(format!("条件不满足跳过: {}", step.condition)),
                });
                continue;
            }

            if step.delay_ms > 0 {
                let mut remaining = step.delay_ms.min(10_000);
                while remaining > 0 {
                    if cancel.load(Ordering::Relaxed) {
                        break 'outer;
                    }
                    let slice = remaining.min(50);
                    tokio::time::sleep(std::time::Duration::from_millis(slice)).await;
                    remaining = remaining.saturating_sub(slice);
                }
            }

            if cancel.load(Ordering::Relaxed) {
                break 'outer;
            }

            let mut node = orig_node.clone();
            if let Some((eff_auth, _)) = resolve_effective_auth(&node, &all_nodes) {
                node.auth = Some(eff_auth);
            }
            let mut extracted: Vec<(String, String)> = Vec::new();
            let mut pre_script_errors: Vec<String> = Vec::new();
            let mut step_logs: Vec<String> = Vec::new();
            let mut step_assertions: Vec<AssertionResult> = Vec::new();

            let shared_cookies = Arc::new(Mutex::new(live_cookies.clone()));
            let build_api_ctx = |caller_id: &str| {
                let mut ctx = ScriptApiContext::new(all_nodes.clone()).with_caller_id(caller_id);
                ctx.default_proxy_mode = proxy_mode.clone();
                ctx.default_proxy_config = proxy_config.clone();
                ctx.cookies = Arc::clone(&shared_cookies);
                ctx.timeout_secs = timeout_secs;
                ctx.verify_ssl = verify_ssl;
                Arc::new(ctx)
            };

            // Pre-request script (with full request read/write access & callApi support)
            if let Some(pre) = node.pre_script.clone()
                && !pre.trim().is_empty()
            {
                let vars_snap = live_env.vars.clone();
                let node_snap = node.clone();
                let api_ctx = build_api_ctx(&node.id);
                let pre_res = tokio::task::spawn_blocking(move || {
                    run_pre_script_with_context(&pre, &vars_snap, &node_snap, Some(api_ctx))
                })
                .await
                .unwrap_or_default();
                if let Ok(c) = shared_cookies.lock() {
                    live_cookies = c.clone();
                }
                pre_script_errors = collect_script_errors(&pre_res.logs);
                step_logs.extend(pre_res.logs.clone());
                step_assertions.extend(pre_res.assertions.clone());
                for (k, v) in &pre_res.env_updates {
                    match v {
                        Some(val) => {
                            live_env.vars.insert(k.clone(), val.clone());
                            extracted.push((k.clone(), val.clone()));
                        }
                        None => {
                            live_env.vars.remove(k);
                        }
                    }
                }
                apply_pre_script_mutations(&mut node, &pre_res);
            }

            let exec = if node.method_str().eq_ignore_ascii_case("PLUGIN") {
                execute_plugin_node(
                    node.clone(),
                    all_nodes.clone(),
                    live_env.vars.clone(),
                    proxy_mode.clone(),
                    proxy_config.clone(),
                )
                .await
            } else if node.method_str().eq_ignore_ascii_case("GRPC") {
                let raw_url = resolve_template(node.url_str(), &live_env.vars);
                let svc_method = node
                    .params
                    .iter()
                    .find(|p| p.key == "grpc_method" || p.key == "method")
                    .map(|p| resolve_template(&p.value, &live_env.vars))
                    .unwrap_or_default();
                let proto_path = node
                    .params
                    .iter()
                    .find(|p| p.key == "grpc_proto")
                    .map(|p| resolve_template(&p.value, &live_env.vars))
                    .filter(|s| !s.trim().is_empty());
                let plaintext = raw_url.starts_with("http://");
                let hdrs: Vec<(String, String)> = node
                    .headers
                    .iter()
                    .filter(|h| h.enabled && !h.key.trim().is_empty())
                    .map(|h| {
                        (
                            resolve_template(&h.key, &live_env.vars),
                            resolve_template(&h.value, &live_env.vars),
                        )
                    })
                    .collect();
                let body = resolve_template(node.body_str(), &live_env.vars);
                crate::grpc_engine::execute_grpc_request_with_options(
                    raw_url,
                    svc_method,
                    proto_path,
                    plaintext,
                    hdrs,
                    body,
                    node.auth.clone(),
                    live_env.vars.clone(),
                    verify_ssl,
                )
                .await
            } else {
                execute_request_with_options(
                    node.clone(),
                    Some(live_env.clone()),
                    proxy_mode.clone(),
                    proxy_config.clone(),
                    &live_cookies,
                    timeout_secs,
                    verify_ssl,
                    None,
                )
                .await
            };

            match exec {
                Ok(resp) => {
                    // Propagate Set-Cookie headers across downstream flow steps
                    let captured = extract_set_cookies(&resp.final_url, &resp.headers);
                    merge_flow_cookies(&mut live_cookies, captured);

                    if let Ok(mut c) = shared_cookies.lock() {
                        *c = live_cookies.clone();
                    }

                    let mut assertions_passed = 0usize;
                    let mut assertions_total = pre_script_errors.len();
                    let mut script_errors = pre_script_errors;

                    if let Some(post) = node.post_script.clone()
                        && !post.trim().is_empty()
                    {
                        let vars_snap = live_env.vars.clone();
                        let resp_snap = resp.clone();
                        let api_ctx = build_api_ctx(&node.id);
                        let post_res = tokio::task::spawn_blocking(move || {
                            run_script_with_context(
                                &post,
                                &vars_snap,
                                Some(&resp_snap),
                                Some(api_ctx),
                            )
                        })
                        .await
                        .unwrap_or_default();
                        if let Ok(c) = shared_cookies.lock() {
                            live_cookies = c.clone();
                        }
                        assertions_total += post_res.assertions.len();
                        assertions_passed +=
                            post_res.assertions.iter().filter(|a| a.passed).count();
                        step_assertions.extend(post_res.assertions.clone());
                        step_logs.extend(post_res.logs.clone());

                        let post_errs = collect_script_errors(&post_res.logs);
                        let already_counted = post_res.assertions.iter().any(|a| {
                            !a.passed
                                && (a.name.contains("脚本") || a.message.contains("脚本执行错误"))
                        });
                        if !post_errs.is_empty() {
                            if !already_counted {
                                assertions_total += post_errs.len();
                            }
                            script_errors.extend(post_errs);
                        }

                        for (k, v) in post_res.env_updates {
                            match v {
                                Some(val) => {
                                    live_env.vars.insert(k.clone(), val.clone());
                                    extracted.push((k, val));
                                }
                                None => {
                                    live_env.vars.remove(&k);
                                }
                            }
                        }
                    }

                    let http_ok = (200..400).contains(&resp.status);
                    let passed = http_ok
                        && assertions_passed == assertions_total
                        && script_errors.is_empty();
                    results.push(FlowStepResult {
                        step_index: idx,
                        iteration: iter,
                        req_name: orig_node.name.clone(),
                        method: orig_node.method_str().to_uppercase(),
                        status: resp.status,
                        duration_ms: resp.duration_ms,
                        passed,
                        skipped: false,
                        assertions_passed,
                        assertions_total,
                        assertions: step_assertions,
                        logs: step_logs,
                        extracted_vars: extracted,
                        error: if passed {
                            None
                        } else if !script_errors.is_empty() {
                            Some(script_errors.join("; "))
                        } else if !http_ok {
                            Some(format!("HTTP {}", resp.status))
                        } else {
                            Some(format!("断言失败 ({assertions_passed}/{assertions_total})"))
                        },
                    });
                    if !passed && step.stop_on_fail {
                        break 'outer;
                    }
                }
                Err(err) => {
                    results.push(FlowStepResult {
                        step_index: idx,
                        iteration: iter,
                        req_name: orig_node.name.clone(),
                        method: orig_node.method_str().to_uppercase(),
                        status: 0,
                        duration_ms: 0,
                        passed: false,
                        skipped: false,
                        assertions_passed: 0,
                        assertions_total: pre_script_errors.len(),
                        assertions: step_assertions,
                        logs: step_logs,
                        extracted_vars: extracted,
                        error: Some(err),
                    });
                    if step.stop_on_fail {
                        break 'outer;
                    }
                }
            }
        }
    }

    (results, live_env.vars)
}

/// Parse CSV or JSON-array data rows for data-driven Flow / Collection iterations.
pub fn parse_data_driven_rows(raw: &str) -> Result<Vec<HashMap<String, String>>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(vec![HashMap::new()]);
    }
    if trimmed.starts_with('[') {
        let arr: Vec<serde_json::Value> =
            serde_json::from_str(trimmed).map_err(|e| format!("解析 JSON 数据集失败: {e}"))?;
        let mut rows = Vec::with_capacity(arr.len());
        for item in arr {
            let mut map = HashMap::new();
            if let Some(obj) = item.as_object() {
                for (k, v) in obj {
                    let s = match v {
                        serde_json::Value::String(st) => st.clone(),
                        other => other.to_string(),
                    };
                    map.insert(k.clone(), s);
                }
            }
            rows.push(map);
        }
        return Ok(if rows.is_empty() {
            vec![HashMap::new()]
        } else {
            rows
        });
    }
    // RFC 4180 lightweight CSV parsing (handles quoted fields)
    let mut lines = trimmed.lines().filter(|l| !l.trim().is_empty());
    let Some(header_line) = lines.next() else {
        return Ok(vec![HashMap::new()]);
    };
    let headers: Vec<String> = split_csv_line(header_line)
        .into_iter()
        .map(|h| h.trim().to_string())
        .collect();
    let mut rows = Vec::new();
    for line in lines {
        let cols = split_csv_line(line);
        let mut map = HashMap::new();
        for (i, h) in headers.iter().enumerate() {
            if !h.is_empty() {
                map.insert(h.clone(), cols.get(i).cloned().unwrap_or_default());
            }
        }
        rows.push(map);
    }
    Ok(if rows.is_empty() {
        vec![HashMap::new()]
    } else {
        rows
    })
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(ch);
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch == ',' {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    out.push(cur);
    out
}

/// Export Flow execution results as a JUnit XML report for CI systems.
pub fn export_flow_junit_xml(suite_name: &str, results: &[FlowStepResult]) -> String {
    let failures = results.iter().filter(|r| !r.passed && !r.skipped).count();
    let skipped = results.iter().filter(|r| r.skipped).count();
    let total_sec: f64 = results.iter().map(|r| r.duration_ms as f64).sum::<f64>() / 1000.0;
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"{}\" tests=\"{}\" failures=\"{}\" skipped=\"{}\" time=\"{:.3}\">\n",
        esc(suite_name),
        results.len(),
        failures,
        skipped,
        total_sec
    );
    for r in results {
        xml.push_str(&format!(
            "  <testcase name=\"#{} {} [{}]\" time=\"{:.3}\"",
            r.iteration,
            esc(&r.req_name),
            esc(&r.method),
            r.duration_ms as f64 / 1000.0
        ));
        if r.skipped {
            xml.push_str(">\n    <skipped />\n  </testcase>\n");
        } else if r.passed {
            xml.push_str(" />\n");
        } else {
            xml.push_str(&format!(
                ">\n    <failure message=\"{}\" />\n  </testcase>\n",
                esc(r.error.as_deref().unwrap_or("Failed"))
            ));
        }
    }
    xml.push_str("</testsuite>\n");
    xml
}

/// Retry & poll-until policy for a Flow Runner step (#084).
#[derive(Debug, Clone, Default)]
pub struct FlowRetryPolicy {
    pub retry_count: u32,
    pub retry_delay_ms: u64,
    pub retry_on_status: Vec<u16>,
    pub poll_until_condition: String,
}

impl FlowRetryPolicy {
    pub fn should_retry(
        &self,
        attempt: u32,
        status: u16,
        passed: bool,
        vars: &HashMap<String, String>,
    ) -> bool {
        if attempt >= self.retry_count {
            return false;
        }
        if !self.poll_until_condition.trim().is_empty() {
            return !eval_flow_condition(&self.poll_until_condition, vars);
        }
        if !self.retry_on_status.is_empty() {
            return self.retry_on_status.contains(&status);
        }
        !passed
    }
}

/// DAG branching & parallel stage metadata for a Flow step (#085).
#[derive(Debug, Clone, Default)]
pub struct FlowBranchRule {
    pub on_pass_goto: Option<usize>,
    pub on_fail_goto: Option<usize>,
    pub parallel_group: Option<String>,
}

/// Compute the next step index given current index, pass/fail result, and optional DAG branch rule (#085).
pub fn resolve_next_flow_step_index(
    current_idx: usize,
    total_steps: usize,
    passed: bool,
    branch: Option<&FlowBranchRule>,
) -> Option<usize> {
    if let Some(b) = branch {
        let target = if passed {
            b.on_pass_goto
        } else {
            b.on_fail_goto
        };
        if let Some(next) = target {
            return (next < total_steps).then_some(next);
        }
    }
    let next = current_idx + 1;
    (next < total_steps).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_conditions_evaluate_vars_properly() {
        let mut vars = HashMap::new();
        vars.insert("token".into(), "abc123".into());
        vars.insert("code".into(), "0".into());
        assert!(eval_flow_condition("", &vars));
        assert!(eval_flow_condition("{{token}} != \"\"", &vars));
        assert!(eval_flow_condition("{{code}} == 0", &vars));
        assert!(!eval_flow_condition("{{code}} == 500", &vars));
        assert!(!eval_flow_condition("{{missing}} != \"\"", &vars));
    }

    #[test]
    fn flow_conditions_handle_base64_equals_numeric_contains_compound_and_embedded_missing() {
        let mut vars = HashMap::new();
        vars.insert("b64".into(), "YWJj==".into());
        vars.insert("status".into(), "201".into());
        vars.insert("msg".into(), "order created ok".into());

        // Base64 value containing `==` must not break `==` / `!=` splitting
        assert!(eval_flow_condition("{{b64}} == \"YWJj==\"", &vars));
        assert!(eval_flow_condition("{{b64}} != \"\"", &vars));
        assert!(!eval_flow_condition("{{b64}} == \"other\"", &vars));

        // Numeric and contains operators + compound && / ||
        assert!(eval_flow_condition(
            "{{status}} >= 200 && {{status}} < 300 && {{msg}} contains \"created\"",
            &vars
        ));
        assert!(!eval_flow_condition(
            "{{status}} >= 200 && {{status}} <= 200",
            &vars
        ));
        assert!(eval_flow_condition(
            "{{status}} == 404 || {{status}} > 200",
            &vars
        ));

        // Embedded unresolved placeholder cleaned safely
        assert!(eval_flow_condition(
            "prefix_{{missing}} == \"prefix_\"",
            &vars
        ));
    }

    #[test]
    fn script_compile_or_runtime_error_surfaces_in_collect_script_errors() {
        let env = HashMap::new();
        let bad = run_script("let x = ;", &env, None);
        let errs = collect_script_errors(&bad.logs);
        assert!(!errs.is_empty());
    }

    #[test]
    fn merge_flow_cookies_updates_existing_and_appends_new() {
        let mut jar = vec![CookieRecord {
            id: "1".into(),
            domain: "api.example.com".into(),
            name: "sid".into(),
            value: "old".into(),
            path: "/".into(),
            secure: false,
            http_only: false,
            same_site: None,
            expires_at: None,
            host_only: false,
        }];
        let incoming = vec![
            CookieRecord {
                id: "2".into(),
                domain: "api.example.com".into(),
                name: "sid".into(),
                value: "new_session".into(),
                path: "/".into(),
                secure: true,
                http_only: true,
                same_site: None,
                expires_at: None,
                host_only: false,
            },
            CookieRecord {
                id: "3".into(),
                domain: "api.example.com".into(),
                name: "csrf".into(),
                value: "xyz".into(),
                path: "/".into(),
                secure: false,
                http_only: false,
                same_site: None,
                expires_at: None,
                host_only: false,
            },
        ];
        merge_flow_cookies(&mut jar, incoming);
        assert_eq!(jar.len(), 2);
        assert_eq!(jar[0].value, "new_session");
        assert_eq!(jar[1].name, "csrf");
    }

    #[tokio::test]
    async fn execute_flow_cancellable_stops_immediately_when_cancelled() {
        let cancel = Arc::new(AtomicBool::new(true));
        let steps = vec![FlowStep {
            id: "s1".into(),
            req_id: "missing".into(),
            enabled: true,
            repeat: 1,
            delay_ms: 0,
            stop_on_fail: false,
            condition: String::new(),
        }];
        let (results, _) = execute_flow_cancellable(
            steps,
            vec![],
            vec![],
            None,
            "direct".into(),
            ProxyConfig::default(),
            vec![],
            5,
            true,
            cancel,
        )
        .await;
        assert!(results.is_empty());
    }
}

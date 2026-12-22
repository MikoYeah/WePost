use crate::http_engine::{execute_request_with_options, resolve_template};
use crate::model::{CookieRecord, EnvConfig, ProxyConfig, TreeNode};
use crate::plugins::{execute_plugin_node, InstalledPlugin};
use crate::script_engine::{apply_added_headers, run_script};
use std::collections::HashMap;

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
    pub extracted_vars: Vec<(String, String)>,
    pub error: Option<String>,
}

/// Evaluate a simple branch condition like `{{token}} != ""` or `{{status}} == 200` or `{{flag}}`.
pub fn eval_flow_condition(cond: &str, vars: &HashMap<String, String>) -> bool {
    let trimmed = cond.trim();
    if trimmed.is_empty() {
        return true;
    }
    let resolved = resolve_template(trimmed, vars);
    fn clean_val(s: &str) -> &str {
        let t = s.trim().trim_matches('"').trim_matches('\'');
        if t.starts_with("{{") && t.ends_with("}}") {
            ""
        } else {
            t
        }
    }
    if let Some((lhs, rhs)) = resolved.split_once("!=") {
        return clean_val(lhs) != clean_val(rhs);
    }
    if let Some((lhs, rhs)) = resolved.split_once("==") {
        return clean_val(lhs) == clean_val(rhs);
    }
    let bare = clean_val(&resolved);
    !bare.is_empty() && bare != "false" && bare != "0"
}

pub async fn execute_flow(
    steps: Vec<FlowStep>,
    all_nodes: Vec<TreeNode>,
    _plugins: Vec<InstalledPlugin>,
    initial_env: Option<EnvConfig>,
    proxy_mode: String,
    proxy_config: ProxyConfig,
    cookies: Vec<CookieRecord>,
    timeout_secs: u64,
    verify_ssl: bool,
) -> (Vec<FlowStepResult>, HashMap<String, String>) {
    let mut live_env = initial_env.unwrap_or_else(|| EnvConfig {
        id: "flow_env".to_string(),
        name: "Flow".to_string(),
        vars: HashMap::new(),
    });
    let mut results: Vec<FlowStepResult> = Vec::new();

    'outer: for (idx, step) in steps.iter().enumerate() {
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
                    extracted_vars: vec![],
                    error: Some(format!("条件不满足跳过: {}", step.condition)),
                });
                continue;
            }

            if step.delay_ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(step.delay_ms.min(10_000)))
                    .await;
            }

            let mut node = orig_node.clone();
            let mut extracted: Vec<(String, String)> = Vec::new();

            // Pre-request script
            if let Some(pre) = node.pre_script.as_deref() {
                if !pre.trim().is_empty() {
                    let pre_res = run_script(pre, &live_env.vars, None);
                    for (k, v) in pre_res.env_updates {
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
                    apply_added_headers(&mut node.headers, &pre_res.added_headers);
                }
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
            } else {
                execute_request_with_options(
                    node.clone(),
                    Some(live_env.clone()),
                    proxy_mode.clone(),
                    proxy_config.clone(),
                    &cookies,
                    timeout_secs,
                    verify_ssl,
                    None,
                )
                .await
            };

            match exec {
                Ok(resp) => {
                    let mut assertions_passed = 0usize;
                    let mut assertions_total = 0usize;
                    if let Some(post) = node.post_script.as_deref() {
                        if !post.trim().is_empty() {
                            let post_res = run_script(post, &live_env.vars, Some(&resp));
                            assertions_total = post_res.assertions.len();
                            assertions_passed =
                                post_res.assertions.iter().filter(|a| a.passed).count();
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
                    }
                    let http_ok = (200..400).contains(&resp.status);
                    let passed = http_ok && assertions_passed == assertions_total;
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
                        extracted_vars: extracted,
                        error: if passed {
                            None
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
                        assertions_total: 0,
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
}

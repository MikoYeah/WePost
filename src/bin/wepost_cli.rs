//! Native Rust `wepost-cli` — shares 100% of WePost's Rust core (`http_engine`,
//! `script_engine`, `flow_runner`, `storage`, `vault`, `exporters`, `security`, `diff`, `mcp_client`).
//!
//! Subcommands:
//!   wepost-cli run <git-dir-or-workspace-json> [--env <name>] [--var K=V] [--reporter text|json|junit] [--output <path>] [--insecure]
//!   wepost-cli audit <workspace-dir-or-json>
//!   wepost-cli export <git-dir> --format postman|openapi|markdown|json [--output <path>]
//!   wepost-cli diff <left-file> <right-file>
//!   wepost-cli mcp-probe <http-url> [--token <bearer>]

use std::collections::HashMap;
use std::path::PathBuf;
use wepost::diff::{diff_responses, format_unified_diff};
use wepost::exporters::{
    export_markdown_docs, export_openapi_3, export_postman_v21, export_wepost_json,
};
use wepost::flow_runner::{FlowStep, execute_flow};
use wepost::mcp_client::probe_http_mcp_server;
use wepost::model::{EnvConfig, ProxyConfig, WorkspaceRecord};
use wepost::security::scan_workspace_secrets;
use wepost::storage::{import_workspace_git_dir_with_envs, load_app_data};

fn print_help() {
    println!(
        "wepost-cli v{} (Native Rust)\n\n\
Usage:\n\
  wepost-cli run [dir] [--env <name>] [--var K=V] [--reporter text|json|junit] [--output <file>] [--timeout <sec>] [--insecure]\n\
  wepost-cli audit [dir]\n\
  wepost-cli export <dir> --format postman|openapi|markdown|json [--output <file>]\n\
  wepost-cli diff <left-file> <right-file>\n\
  wepost-cli mcp-probe <url> [--token <bearer>]",
        env!("CARGO_PKG_VERSION")
    );
}

fn load_workspace_from_target(target: Option<&str>) -> Result<WorkspaceRecord, String> {
    if let Some(t) = target {
        let p = PathBuf::from(t);
        if p.is_dir() {
            let (nodes, envs) = import_workspace_git_dir_with_envs(&p)?;
            let active_env_id = envs.first().map(|e| e.id.clone()).unwrap_or_default();
            return Ok(WorkspaceRecord {
                id: "cli_ws".into(),
                name: p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("WePost Workspace")
                    .to_string(),
                disk_path: Some(t.to_string()),
                nodes,
                envs,
                active_env_id,
                shared_field_notes: HashMap::new(),
            });
        }
    }
    let data = load_app_data();
    data.workspaces
        .iter()
        .find(|w| w.id == data.active_workspace_id)
        .or_else(|| data.workspaces.first())
        .cloned()
        .ok_or_else(|| "未找到可用工作区".to_string())
}

fn build_junit(results: &[wepost::flow_runner::FlowStepResult]) -> String {
    let failures = results.iter().filter(|r| !r.passed && !r.skipped).count();
    let total_sec: f64 = results.iter().map(|r| r.duration_ms as f64).sum::<f64>() / 1000.0;
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"WePost Native CLI\" tests=\"{}\" failures=\"{}\" time=\"{:.3}\">\n",
        results.len(),
        failures,
        total_sec
    );
    for r in results {
        xml.push_str(&format!(
            "  <testcase name=\"{} [{}]\" time=\"{:.3}\"",
            esc(&r.req_name),
            esc(&r.method),
            r.duration_ms as f64 / 1000.0
        ));
        if r.passed {
            xml.push_str(" />\n");
        } else {
            let msg = r.error.as_deref().unwrap_or("Request failed");
            xml.push_str(&format!(
                ">\n    <failure message=\"{}\" />\n  </testcase>\n",
                esc(msg)
            ));
        }
    }
    xml.push_str("</testsuite>\n");
    xml
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print_help();
        return;
    }

    match args[0].as_str() {
        "run" => {
            let mut target: Option<String> = None;
            let mut env_name: Option<String> = None;
            let mut reporter = "text".to_string();
            let mut output: Option<String> = None;
            let mut timeout_secs: u64 = 30;
            let mut verify_ssl = true;
            let mut extra_vars: HashMap<String, String> = HashMap::new();

            // Support CI secret overrides via WEPOST_VAR_*
            for (k, v) in std::env::vars() {
                if let Some(var_key) = k.strip_prefix("WEPOST_VAR_") {
                    extra_vars.insert(var_key.to_string(), v);
                }
            }

            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--env" => {
                        i += 1;
                        env_name = args.get(i).cloned();
                    }
                    "--var" => {
                        i += 1;
                        if let Some(pair) = args.get(i)
                            && let Some((k, v)) = pair.split_once('=')
                        {
                            extra_vars.insert(k.trim().to_string(), v.to_string());
                        }
                    }
                    "--reporter" => {
                        i += 1;
                        if let Some(r) = args.get(i) {
                            reporter = r.clone();
                        }
                    }
                    "--output" => {
                        i += 1;
                        output = args.get(i).cloned();
                    }
                    "--timeout" => {
                        i += 1;
                        if let Some(t) = args.get(i).and_then(|s| s.parse::<u64>().ok()) {
                            timeout_secs = t.clamp(5, 300);
                        }
                    }
                    "--insecure" => verify_ssl = false,
                    other if !other.starts_with('-') && target.is_none() => {
                        target = Some(other.to_string());
                    }
                    _ => {}
                }
                i += 1;
            }

            let ws = match load_workspace_from_target(target.as_deref()) {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            };

            let mut selected_env = env_name
                .as_deref()
                .and_then(|n| ws.envs.iter().find(|e| e.name.eq_ignore_ascii_case(n)))
                .or_else(|| ws.envs.iter().find(|e| e.id == ws.active_env_id))
                .or_else(|| ws.envs.first())
                .cloned()
                .unwrap_or(EnvConfig {
                    id: "cli".into(),
                    name: "CLI".into(),
                    vars: HashMap::new(),
                });
            for (k, v) in extra_vars {
                selected_env.vars.insert(k, v);
            }

            let steps: Vec<FlowStep> = ws
                .nodes
                .iter()
                .filter(|n| n.is_request() && n.is_draft != Some(true))
                .map(|n| FlowStep {
                    id: n.id.clone(),
                    req_id: n.id.clone(),
                    enabled: true,
                    repeat: 1,
                    delay_ms: 0,
                    stop_on_fail: false,
                    condition: String::new(),
                })
                .collect();

            let (results, _) = execute_flow(
                steps,
                ws.nodes.clone(),
                vec![],
                Some(selected_env),
                "auto".into(),
                ProxyConfig::default(),
                vec![],
                timeout_secs,
                verify_ssl,
            )
            .await;

            let failed = results.iter().filter(|r| !r.passed && !r.skipped).count();
            let rendered = match reporter.as_str() {
                "junit" => build_junit(&results),
                "json" => serde_json::to_string_pretty(&serde_json::json!({
                    "total": results.len(),
                    "failed": failed,
                    "passed": results.len() - failed,
                    "results": results.iter().map(|r| serde_json::json!({
                        "name": r.req_name,
                        "method": r.method,
                        "status": r.status,
                        "durationMs": r.duration_ms,
                        "passed": r.passed,
                        "assertionsPassed": r.assertions_passed,
                        "assertionsTotal": r.assertions_total,
                        "error": r.error
                    })).collect::<Vec<_>>()
                }))
                .unwrap_or_default(),
                _ => {
                    let mut out = String::new();
                    for r in &results {
                        let tag = if r.passed { "PASS" } else { "FAIL" };
                        out.push_str(&format!(
                            "[{}] {:6} {} ({} · {}ms)\n",
                            tag, r.method, r.req_name, r.status, r.duration_ms
                        ));
                    }
                    out.push_str(&format!(
                        "\nSummary: {} passed, {} failed ({} total)\n",
                        results.len() - failed,
                        failed,
                        results.len()
                    ));
                    out
                }
            };

            if let Some(out_path) = output {
                let p = PathBuf::from(&out_path);
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(e) = std::fs::write(&p, &rendered) {
                    eprintln!("Failed writing output: {e}");
                    std::process::exit(1);
                }
            } else {
                print!("{rendered}");
            }
            if failed > 0 {
                std::process::exit(1);
            }
        }
        "audit" => {
            let ws = match load_workspace_from_target(args.get(1).map(String::as_str)) {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            };
            let findings = scan_workspace_secrets(&ws);
            if findings.is_empty() {
                println!(
                    "OK: No hardcoded secrets detected in workspace `{}`.",
                    ws.name
                );
            } else {
                for f in &findings {
                    println!(
                        "[SECRET] {} ({}) -> {}: {}",
                        f.location, f.req_name, f.kind, f.preview
                    );
                }
                std::process::exit(2);
            }
        }
        "export" => {
            let dir = args.get(1).map(String::as_str);
            let mut fmt = "openapi";
            let mut output: Option<&str> = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--format" => {
                        i += 1;
                        if let Some(f) = args.get(i) {
                            fmt = f.as_str();
                        }
                    }
                    "--output" => {
                        i += 1;
                        output = args.get(i).map(String::as_str);
                    }
                    _ => {}
                }
                i += 1;
            }
            let ws = match load_workspace_from_target(dir) {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            };
            let text = match fmt {
                "postman" => export_postman_v21(&ws),
                "markdown" | "md" => export_markdown_docs(&ws),
                "json" => export_wepost_json(&ws),
                _ => export_openapi_3(&ws),
            };
            if let Some(out_path) = output {
                let p = PathBuf::from(out_path);
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&p, text);
            } else {
                println!("{text}");
            }
        }
        "diff" => {
            if args.len() < 3 {
                eprintln!("Usage: wepost-cli diff <left-file> <right-file>");
                std::process::exit(1);
            }
            let left = std::fs::read_to_string(&args[1]).unwrap_or_default();
            let right = std::fs::read_to_string(&args[2]).unwrap_or_default();
            let rep = diff_responses(&left, &right);
            if rep.is_json_semantic {
                println!("=== Semantic JSON Changes ({}) ===", rep.json_changes.len());
                for c in &rep.json_changes {
                    println!("  {:?} {}: {:?} -> {:?}", c.kind, c.path, c.left, c.right);
                }
                println!("\n=== Unified Diff ===");
            }
            print!("{}", format_unified_diff(&rep));
        }
        "mcp-probe" => {
            let Some(url) = args.get(1) else {
                eprintln!("Usage: wepost-cli mcp-probe <http-url> [--token <bearer>]");
                std::process::exit(1);
            };
            let token = args
                .windows(2)
                .find(|w| w[0] == "--token")
                .map(|w| w[1].as_str());
            match probe_http_mcp_server(url, token).await {
                Ok(probe) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&probe).unwrap_or_default()
                    );
                }
                Err(e) => {
                    eprintln!("MCP probe failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        _ => {
            print_help();
            std::process::exit(1);
        }
    }
}

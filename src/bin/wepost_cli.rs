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
use wepost::flow_runner::{FlowStep, execute_flow, export_flow_junit_xml, parse_data_driven_rows};
use wepost::mcp_client::probe_http_mcp_server;
use wepost::model::{EnvConfig, ProxyConfig, WorkspaceRecord};
use wepost::security::scan_workspace_secrets;
use wepost::storage::{import_workspace_git_dir_with_envs, load_app_data};

fn print_help() {
    println!(
        "wepost-cli v{} (Native Rust)\n\n\
Usage:\n\
  wepost-cli run [dir] [--env <name>] [--var K=V] [--reporter text|json|junit] [--output <file>] [--timeout <sec>] [--insecure]\n\
  wepost-cli audit [dir] [--format text|sarif|html] [--output <file>]\n\
  wepost-cli mock [dir] [--port <port>]\n\
  wepost-cli bench [dir] [--concurrency <n>] [--requests <n>] [--max-p95-ms <ms>] [--min-success-rate <pct>] [--insecure]\n\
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
        } else if p.is_file() {
            let raw = std::fs::read_to_string(&p).map_err(|e| format!("读取文件失败: {e}"))?;
            if let Ok(single) = serde_json::from_str::<wepost::model::TreeNode>(&raw) {
                return Ok(WorkspaceRecord {
                    id: "cli_single".into(),
                    name: single.name.clone(),
                    disk_path: Some(t.to_string()),
                    nodes: vec![single],
                    envs: vec![],
                    active_env_id: String::new(),
                    shared_field_notes: HashMap::new(),
                });
            }
            let (nodes, _) = wepost::importers::import_postman_or_openapi(&raw)?;
            return Ok(WorkspaceRecord {
                id: "cli_import".into(),
                name: p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Imported")
                    .to_string(),
                disk_path: Some(t.to_string()),
                nodes,
                envs: vec![],
                active_env_id: String::new(),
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
            let mut bail_on_fail = false;
            let mut filter_substr: Option<String> = None;
            let mut data_file: Option<String> = None;
            let mut proxy_mode = "auto".to_string();
            let mut proxy_config = ProxyConfig::default();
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
                    "--bail" => bail_on_fail = true,
                    "--filter" => {
                        i += 1;
                        filter_substr = args.get(i).cloned();
                    }
                    "--data" => {
                        i += 1;
                        data_file = args.get(i).cloned();
                    }
                    "--proxy" => {
                        i += 1;
                        if let Some(p_raw) = args.get(i)
                            && let Some(cfg) =
                                wepost::model::RequestProxyOverride::parse_custom_url(p_raw)
                        {
                            proxy_mode = "manual".to_string();
                            proxy_config = cfg;
                        }
                    }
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
                .filter(|n| {
                    filter_substr.as_deref().is_none_or(|f| {
                        n.name.to_lowercase().contains(&f.to_lowercase())
                            || n.url_str().to_lowercase().contains(&f.to_lowercase())
                    })
                })
                .map(|n| FlowStep {
                    id: n.id.clone(),
                    req_id: n.id.clone(),
                    enabled: true,
                    repeat: 1,
                    delay_ms: 0,
                    stop_on_fail: bail_on_fail,
                    condition: String::new(),
                })
                .collect();

            let data_rows: Vec<HashMap<String, String>> = if let Some(df) = data_file.as_deref() {
                match std::fs::read_to_string(df)
                    .and_then(|s| parse_data_driven_rows(&s).map_err(std::io::Error::other))
                {
                    Ok(rows) if !rows.is_empty() => rows,
                    Ok(_) => vec![HashMap::new()],
                    Err(e) => {
                        eprintln!("Error loading --data file `{df}`: {e}");
                        std::process::exit(1);
                    }
                }
            } else {
                vec![HashMap::new()]
            };

            let mut results = Vec::new();
            for row in data_rows {
                let mut iter_env = selected_env.clone();
                for (k, v) in row {
                    iter_env.vars.insert(k, v);
                }
                let (mut batch, _) = execute_flow(
                    steps.clone(),
                    ws.nodes.clone(),
                    vec![],
                    Some(iter_env),
                    proxy_mode.clone(),
                    proxy_config.clone(),
                    vec![],
                    timeout_secs,
                    verify_ssl,
                )
                .await;
                let batch_failed = batch.iter().any(|r| !r.passed && !r.skipped);
                results.append(&mut batch);
                if bail_on_fail && batch_failed {
                    break;
                }
            }

            let failed = results.iter().filter(|r| !r.passed && !r.skipped).count();
            let rendered = match reporter.as_str() {
                "junit" => export_flow_junit_xml("WePost Native CLI", &results),
                "markdown" => {
                    let mut md = format!(
                        "### WePost CLI Report ({} passed / {} failed / {} total)\n\n| Status | Method | Request | HTTP | Duration |\n| :---: | :---: | :--- | :---: | :---: |\n",
                        results.len() - failed,
                        failed,
                        results.len()
                    );
                    for r in &results {
                        let icon = if r.skipped {
                            "⏭️"
                        } else if r.passed {
                            "✅"
                        } else {
                            "❌"
                        };
                        md.push_str(&format!(
                            "| {} | `{}` | {} | {} | {}ms |\n",
                            icon, r.method, r.req_name, r.status, r.duration_ms
                        ));
                    }
                    md
                }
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
            let mut dir: Option<&str> = None;
            let mut fmt = "text";
            let mut output: Option<&str> = None;
            let mut i = 1;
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
                    other if !other.starts_with('-') && dir.is_none() => dir = Some(other),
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
            let findings = scan_workspace_secrets(&ws);
            let rendered = match fmt {
                "sarif" => Some(wepost::security::export_audit_sarif_21(&findings)),
                "html" => Some(wepost::security::export_audit_html(&findings)),
                _ => None,
            };
            if let Some(text) = rendered {
                if let Some(out_path) = output {
                    let _ = std::fs::write(out_path, &text);
                } else {
                    println!("{text}");
                }
                if !findings.is_empty() {
                    std::process::exit(2);
                }
            } else if findings.is_empty() {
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
        "mock" => {
            let mut dir: Option<&str> = None;
            let mut port: u16 = 4523;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--port" => {
                        i += 1;
                        if let Some(p) = args.get(i).and_then(|s| s.parse::<u16>().ok()) {
                            port = p;
                        }
                    }
                    other if !other.starts_with('-') && dir.is_none() => dir = Some(other),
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
            let routes = std::sync::Arc::new(std::sync::RwLock::new(
                wepost::mock_server::build_mock_routes(&ws.nodes),
            ));
            let logs = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
            println!(
                "WePost Headless Mock Server listening on http://127.0.0.1:{port} ({} routes)",
                routes.read().map(|r| r.len()).unwrap_or(0)
            );
            let _ = wepost::mock_server::run_mock_http_server(port, running, routes, logs).await;
        }
        "bench" => {
            let mut dir: Option<&str> = None;
            let mut concurrency: usize = 10;
            let mut requests: usize = 50;
            let mut max_p95_ms: Option<u64> = None;
            let mut min_success_rate: Option<f64> = None;
            let mut verify_ssl = true;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--concurrency" | "-c" => {
                        i += 1;
                        if let Some(n) = args.get(i).and_then(|s| s.parse::<usize>().ok()) {
                            concurrency = n;
                        }
                    }
                    "--requests" | "-n" => {
                        i += 1;
                        if let Some(n) = args.get(i).and_then(|s| s.parse::<usize>().ok()) {
                            requests = n;
                        }
                    }
                    "--max-p95-ms" => {
                        i += 1;
                        max_p95_ms = args.get(i).and_then(|s| s.parse::<u64>().ok());
                    }
                    "--min-success-rate" => {
                        i += 1;
                        min_success_rate = args.get(i).and_then(|s| s.parse::<f64>().ok());
                    }
                    "--insecure" => verify_ssl = false,
                    other if !other.starts_with('-') && dir.is_none() => dir = Some(other),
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
            let Some(req) = ws.nodes.iter().find(|n| n.is_request()).cloned() else {
                eprintln!("No request found to benchmark");
                std::process::exit(1);
            };
            let env = ws.envs.first().cloned();
            let report = wepost::http_engine::run_load_benchmark_with_options(
                req,
                env,
                "auto".to_string(),
                ProxyConfig::default(),
                vec![],
                concurrency,
                requests,
                verify_ssl,
            )
            .await;
            let rate = if report.total > 0 {
                (report.ok as f64) / (report.total as f64) * 100.0
            } else {
                0.0
            };
            println!(
                "Bench: total={} ok={} fail={} success={:.1}% qps={:.1} p50={}ms p95={}ms p99={}ms",
                report.total,
                report.ok,
                report.fail,
                rate,
                report.qps,
                report.p50_ms,
                report.p95_ms,
                report.p99_ms
            );
            if let Some(limit) = max_p95_ms
                && report.p95_ms > limit
            {
                eprintln!(
                    "FAIL: p95 {}ms exceeded --max-p95-ms {}ms",
                    report.p95_ms, limit
                );
                std::process::exit(2);
            }
            if let Some(min_r) = min_success_rate
                && rate < min_r
            {
                eprintln!(
                    "FAIL: success rate {:.1}% below --min-success-rate {:.1}%",
                    rate, min_r
                );
                std::process::exit(2);
            }
        }
        "plugin" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("");
            match sub {
                "init" => {
                    let id = args.get(2).map(String::as_str).unwrap_or("my-plugin");
                    let lang = args
                        .windows(2)
                        .find(|w| w[0] == "--lang")
                        .map(|w| w[1].as_str())
                        .unwrap_or("python");
                    println!(
                        "{}",
                        wepost::plugins::scaffold_plugin_manifest_json(id, lang)
                    );
                }
                "validate" => {
                    let Some(path) = args.get(2) else {
                        eprintln!("Usage: wepost-cli plugin validate <plugin.json>");
                        std::process::exit(1);
                    };
                    let raw = std::fs::read_to_string(path).unwrap_or_default();
                    match serde_json::from_str::<wepost::plugins::PluginManifest>(&raw) {
                        Ok(m) => {
                            let errs = wepost::plugins::validate_plugin_manifest(&m);
                            if errs.is_empty() {
                                println!("OK: plugin `{}` ({}) is valid.", m.id, m.version);
                            } else {
                                for e in errs {
                                    eprintln!("INVALID: {e}");
                                }
                                std::process::exit(2);
                            }
                        }
                        Err(e) => {
                            eprintln!("Parse error: {e}");
                            std::process::exit(2);
                        }
                    }
                }
                _ => {
                    eprintln!("Usage: wepost-cli plugin <init|validate> ...");
                    std::process::exit(1);
                }
            }
        }
        "init-ci" => {
            let provider = args.get(1).map(String::as_str).unwrap_or("github");
            match provider {
                "gitlab" => println!(
                    "api_tests:\n  stage: test\n  script:\n    - wepost-cli run ./api --reporter junit --output report.xml\n    - wepost-cli audit ./api --format sarif --output audit.sarif\n"
                ),
                "jenkins" => println!(
                    "pipeline {{\n  agent any\n  stages {{\n    stage('API Test') {{\n      steps {{\n        sh 'wepost-cli run ./api --reporter junit --output report.xml'\n      }}\n    }}\n  }}\n}}\n"
                ),
                _ => println!(
                    "name: WePost API Regression\non: [push, pull_request]\njobs:\n  api-test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - run: wepost-cli run ./api --reporter junit --output report.xml\n      - run: wepost-cli audit ./api --format sarif --output audit.sarif\n"
                ),
            }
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

use crate::http_engine::execute_request;
use crate::plugins::execute_plugin_node;
use crate::storage::load_app_data;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Built-in local MCP Server (JSON-RPC 2.0 over HTTP on `127.0.0.1:<port>`).
/// Lets AI coding agents (Antigravity, Claude, Cursor) list and execute WePost API requests.
pub async fn run_mcp_http_server(port: u16, running: Arc<AtomicBool>) -> Result<(), String> {
    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr)
        .await
        .map_err(|e| format!("MCP Server 监听 {addr} 失败: {e}"))?;

    while running.load(Ordering::Relaxed) {
        let accept = tokio::time::timeout(
            std::time::Duration::from_millis(500),
            listener.accept(),
        )
        .await;
        let Ok(Ok((mut stream, _))) = accept else {
            continue;
        };

        tokio::spawn(async move {
            let mut raw_bytes: Vec<u8> = Vec::new();
            let mut tmp = [0u8; 8192];
            let mut content_length: Option<usize> = None;
            let mut header_end: Option<usize> = None;
            let mut origin_hdr: Option<String> = None;
            let mut auth_hdr: Option<String> = None;
            let mut token_hdr: Option<String> = None;
            loop {
                let Ok(n) = stream.read(&mut tmp).await else {
                    return;
                };
                if n == 0 {
                    break;
                }
                raw_bytes.extend_from_slice(&tmp[..n]);
                if header_end.is_none()
                    && let Some(pos) = raw_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                        let hdr_str = String::from_utf8_lossy(&raw_bytes[..pos]);
                        for line in hdr_str.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                let kl = k.trim();
                                let val = v.trim();
                                if kl.eq_ignore_ascii_case("content-length") {
                                    content_length = val.parse::<usize>().ok();
                                } else if kl.eq_ignore_ascii_case("origin") {
                                    origin_hdr = Some(val.to_string());
                                } else if kl.eq_ignore_ascii_case("authorization") {
                                    auth_hdr = Some(val.to_string());
                                } else if kl.eq_ignore_ascii_case("x-wepost-token") {
                                    token_hdr = Some(val.to_string());
                                }
                            }
                        }
                    }
                if let Some(he) = header_end {
                    let target = content_length.unwrap_or(0);
                    if raw_bytes.len() >= he + target {
                        break;
                    }
                }
                if raw_bytes.len() > 2 * 1024 * 1024 {
                    break;
                }
            }
            if raw_bytes.is_empty() {
                return;
            }
            // Reject cross-origin requests from non-localhost web pages
            let cors_header = match origin_hdr.as_deref() {
                Some(orig)
                    if orig.starts_with("http://127.0.0.1")
                        || orig.starts_with("http://localhost")
                        || orig.starts_with("https://127.0.0.1")
                        || orig.starts_with("https://localhost") =>
                {
                    format!("Access-Control-Allow-Origin: {orig}\r\n")
                }
                Some(_) => {
                    let err_body = r#"{"error":"Forbidden cross-origin request"}"#;
                    let http = format!(
                        "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        err_body.len(),
                        err_body
                    );
                    let _ = stream.write_all(http.as_bytes()).await;
                    return;
                }
                None => String::new(),
            };
            // Optional bearer/header token gate via WEPOST_MCP_TOKEN env var
            if let Ok(expected) = std::env::var("WEPOST_MCP_TOKEN") {
                let expected = expected.trim();
                if !expected.is_empty() {
                    let bearer_ok = auth_hdr
                        .as_deref()
                        .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
                        .is_some_and(|t| t.trim() == expected);
                    let header_ok = token_hdr.as_deref().is_some_and(|t| t == expected);
                    if !bearer_ok && !header_ok {
                        let err_body = r#"{"error":"Unauthorized: invalid MCP token"}"#;
                        let http = format!(
                            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            err_body.len(),
                            err_body
                        );
                        let _ = stream.write_all(http.as_bytes()).await;
                        return;
                    }
                }
            }
            let body = if let Some(he) = header_end {
                String::from_utf8_lossy(&raw_bytes[he..]).trim().to_string()
            } else {
                String::new()
            };

            let resp_json = if body.is_empty() {
                json!({
                    "name": "WePost MCP Server",
                    "version": env!("CARGO_PKG_VERSION"),
                    "protocol": "mcp-jsonrpc-2.0",
                    "tools": ["list_requests", "get_request", "execute_request"]
                })
            } else {
                handle_jsonrpc(&body).await
            };

            let resp_str = resp_json.to_string();
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{cors_header}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_str.len(),
                resp_str
            );
            let _ = stream.write_all(http.as_bytes()).await;
        });
    }
    Ok(())
}

async fn handle_jsonrpc(body: &str) -> Value {
    let Ok(req) = serde_json::from_str::<Value>(body) else {
        return json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}});
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");

    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "serverInfo": { "name": "WePost", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": { "tools": {} }
            }
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    {
                        "name": "list_requests",
                        "description": "List saved API requests in the active WePost workspace (optional `query` filter).",
                        "inputSchema": {
                            "type": "object",
                            "properties": { "query": { "type": "string" } }
                        }
                    },
                    {
                        "name": "get_request",
                        "description": "Get full details of a WePost request by `id`.",
                        "inputSchema": {
                            "type": "object",
                            "properties": { "id": { "type": "string" } },
                            "required": ["id"]
                        }
                    },
                    {
                        "name": "execute_request",
                        "description": "Execute a saved WePost HTTP or JRPC request by `id` using the active environment.",
                        "inputSchema": {
                            "type": "object",
                            "properties": { "id": { "type": "string" } },
                            "required": ["id"]
                        }
                    }
                ]
            }
        }),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let tool = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let data = load_app_data();
            let ws = data
                .workspaces
                .iter()
                .find(|w| w.id == data.active_workspace_id)
                .or_else(|| data.workspaces.first());

            let text_out = match (tool, ws) {
                ("list_requests", Some(ws)) => {
                    let q = args
                        .get("query")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_lowercase();
                    let list: Vec<Value> = ws
                        .nodes
                        .iter()
                        .filter(|n| {
                            n.is_request()
                                && (q.is_empty()
                                    || n.name.to_lowercase().contains(&q)
                                    || n.url_str().to_lowercase().contains(&q))
                        })
                        .take(100)
                        .map(|n| {
                            json!({
                                "id": n.id,
                                "name": n.name,
                                "method": n.method_str(),
                                "url": n.url_str()
                            })
                        })
                        .collect();
                    serde_json::to_string_pretty(&list).unwrap_or_default()
                }
                ("get_request", Some(ws)) => {
                    let rid = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    match ws.nodes.iter().find(|n| n.id == rid) {
                        Some(n) => serde_json::to_string_pretty(n).unwrap_or_default(),
                        None => format!("Request `{rid}` not found"),
                    }
                }
                ("execute_request", Some(ws)) => {
                    let rid = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let env = ws
                        .envs
                        .iter()
                        .find(|e| e.id == ws.active_env_id)
                        .or_else(|| ws.envs.first())
                        .cloned();
                    match ws.nodes.iter().find(|n| n.id == rid).cloned() {
                        Some(node) => {
                            let res = if node.method_str().eq_ignore_ascii_case("PLUGIN") {
                                let vars = env.map(|e| e.vars).unwrap_or_default();
                                execute_plugin_node(
                                    node,
                                    ws.nodes.clone(),
                                    vars,
                                    data.proxy_mode.clone(),
                                    data.proxy_config.clone(),
                                )
                                .await
                            } else {
                                execute_request(
                                    node,
                                    env,
                                    data.proxy_mode.clone(),
                                    data.proxy_config.clone(),
                                    &data.cookies,
                                )
                                .await
                            };
                            match res {
                                Ok(r) => serde_json::to_string_pretty(&json!({
                                    "status": r.status,
                                    "statusText": r.status_text,
                                    "durationMs": r.duration_ms,
                                    "body": r.formatted_body
                                }))
                                .unwrap_or_default(),
                                Err(e) => format!("Execution error: {e}"),
                            }
                        }
                        None => format!("Request `{rid}` not found"),
                    }
                }
                _ => "Unknown tool or empty workspace".to_string(),
            };

            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{ "type": "text", "text": text_out }]
                }
            })
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {method}") }
        }),
    }
}

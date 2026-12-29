//! Native MCP Client engine — allows WePost (and `wepost-cli`) to connect to,
//! inspect, and invoke external MCP Servers over Streamable HTTP or Stdio.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolDescriptor {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpResourceDescriptor {
    pub uri: String,
    pub name: String,
    pub description: String,
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpPromptDescriptor {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerProbe {
    pub server_name: String,
    pub server_version: String,
    pub protocol_version: String,
    pub tools: Vec<McpToolDescriptor>,
    pub resources: Vec<McpResourceDescriptor>,
    pub prompts: Vec<McpPromptDescriptor>,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCallResult {
    pub ok: bool,
    pub duration_ms: u64,
    pub raw: Value,
    pub text: String,
}

/// Sends a single JSON-RPC 2.0 request to an HTTP / Streamable-HTTP MCP Server.
pub async fn mcp_http_rpc(
    endpoint_url: &str,
    bearer_token: Option<&str>,
    method: &str,
    params: Value,
    id: u64,
) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("创建 MCP HTTP 客户端失败: {e}"))?;
    let payload = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params
    });
    let mut rb = client
        .post(endpoint_url.trim())
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream");
    if let Some(tok) = bearer_token.map(str::trim).filter(|s| !s.is_empty()) {
        rb = rb.bearer_auth(tok);
    }
    let resp = rb
        .body(payload.to_string())
        .send()
        .await
        .map_err(|e| format!("MCP HTTP 请求失败: {e}"))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("读取 MCP 响应失败: {e}"))?;
    if !status.is_success() {
        return Err(format!("MCP HTTP {}: {}", status.as_u16(), body));
    }
    parse_mcp_http_payload(&body)
}

fn parse_mcp_http_payload(body: &str) -> Result<Value, String> {
    let trimmed = body.trim();
    if trimmed.starts_with('{') {
        return serde_json::from_str(trimmed).map_err(|e| format!("解析 MCP JSON 失败: {e}"));
    }
    // Streamable HTTP SSE framing: pick the last `data:` JSON line
    let mut last_json: Option<Value> = None;
    for line in trimmed.lines() {
        if let Some(data) = line.strip_prefix("data:")
            && let Ok(v) = serde_json::from_str::<Value>(data.trim())
        {
            last_json = Some(v);
        }
    }
    last_json.ok_or_else(|| "MCP 响应既不是 JSON 也不包含有效 SSE JSON 帧".to_string())
}

/// Probes an external HTTP MCP Server (`initialize`, `tools/list`, `resources/list`, `prompts/list`).
pub async fn probe_http_mcp_server(
    endpoint_url: &str,
    bearer_token: Option<&str>,
) -> Result<McpServerProbe, String> {
    let started = Instant::now();
    let init = mcp_http_rpc(
        endpoint_url,
        bearer_token,
        "initialize",
        json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "WePost MCP Client", "version": env!("CARGO_PKG_VERSION") }
        }),
        1,
    )
    .await?;

    let server_name = init
        .pointer("/result/serverInfo/name")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown MCP Server")
        .to_string();
    let server_version = init
        .pointer("/result/serverInfo/version")
        .and_then(|v| v.as_str())
        .unwrap_or("0.0.0")
        .to_string();
    let protocol_version = init
        .pointer("/result/protocolVersion")
        .and_then(|v| v.as_str())
        .unwrap_or("2024-11-05")
        .to_string();

    // Send `notifications/initialized` per MCP lifecycle specification (best-effort)
    let _ = mcp_http_rpc(
        endpoint_url,
        bearer_token,
        "notifications/initialized",
        json!({}),
        0,
    )
    .await;

    let tools = mcp_http_rpc(endpoint_url, bearer_token, "tools/list", json!({}), 2)
        .await
        .ok()
        .and_then(|v| {
            v.pointer("/result/tools")
                .and_then(|t| t.as_array())
                .cloned()
        })
        .unwrap_or_default()
        .into_iter()
        .map(parse_tool_descriptor)
        .collect();

    let resources = mcp_http_rpc(endpoint_url, bearer_token, "resources/list", json!({}), 3)
        .await
        .ok()
        .and_then(|v| {
            v.pointer("/result/resources")
                .and_then(|r| r.as_array())
                .cloned()
        })
        .unwrap_or_default()
        .into_iter()
        .map(parse_resource_descriptor)
        .collect();

    let prompts = mcp_http_rpc(endpoint_url, bearer_token, "prompts/list", json!({}), 4)
        .await
        .ok()
        .and_then(|v| {
            v.pointer("/result/prompts")
                .and_then(|p| p.as_array())
                .cloned()
        })
        .unwrap_or_default()
        .into_iter()
        .map(parse_prompt_descriptor)
        .collect();

    Ok(McpServerProbe {
        server_name,
        server_version,
        protocol_version,
        tools,
        resources,
        prompts,
        latency_ms: started.elapsed().as_millis() as u64,
    })
}

/// Reads a resource (`resources/read`) from an external HTTP MCP Server.
pub async fn read_http_mcp_resource(
    endpoint_url: &str,
    bearer_token: Option<&str>,
    uri: &str,
) -> Result<McpCallResult, String> {
    let started = Instant::now();
    let resp = mcp_http_rpc(
        endpoint_url,
        bearer_token,
        "resources/read",
        json!({ "uri": uri }),
        11,
    )
    .await?;
    let latency_ms = started.elapsed().as_millis() as u64;
    let contents = resp
        .pointer("/result/contents")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.get("text")
                        .and_then(|t| t.as_str())
                        .map(str::to_string)
                        .or_else(|| {
                            item.get("blob")
                                .and_then(|b| b.as_str())
                                .map(|b| format!("[binary base64: {} bytes]", b.len()))
                        })
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_else(|| serde_json::to_string_pretty(&resp).unwrap_or_default());
    Ok(McpCallResult {
        ok: resp.get("error").is_none(),
        text: contents,
        raw: resp,
        duration_ms: latency_ms,
    })
}

/// Renders a prompt (`prompts/get`) from an external HTTP MCP Server.
pub async fn get_http_mcp_prompt(
    endpoint_url: &str,
    bearer_token: Option<&str>,
    name: &str,
    arguments: Value,
) -> Result<McpCallResult, String> {
    let started = Instant::now();
    let resp = mcp_http_rpc(
        endpoint_url,
        bearer_token,
        "prompts/get",
        json!({ "name": name, "arguments": arguments }),
        12,
    )
    .await?;
    let latency_ms = started.elapsed().as_millis() as u64;
    let content_text =
        serde_json::to_string_pretty(resp.get("result").unwrap_or(&resp)).unwrap_or_default();
    Ok(McpCallResult {
        ok: resp.get("error").is_none(),
        text: content_text,
        raw: resp,
        duration_ms: latency_ms,
    })
}

/// Calls a tool (`tools/call`) on an external Stdio MCP Server via NDJSON JSON-RPC.
pub async fn call_stdio_mcp_tool(
    command: &str,
    args: &[String],
    tool_name: &str,
    arguments: Value,
) -> Result<McpCallResult, String> {
    let started = Instant::now();
    let mut cmd = tokio::process::Command::new(command);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动 Stdio MCP 进程 `{command}` 失败: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("无法打开 MCP stdin")?;
    let stdout = child.stdout.take().ok_or("无法打开 MCP stdout")?;
    let mut reader = BufReader::new(stdout).lines();

    let reqs = [
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "WePost MCP Client", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": { "name": tool_name, "arguments": arguments }
        }),
    ];
    for r in &reqs {
        stdin
            .write_all(format!("{r}\n").as_bytes())
            .await
            .map_err(|e| format!("写入 MCP stdin 失败: {e}"))?;
    }
    stdin
        .flush()
        .await
        .map_err(|e| format!("刷新 MCP stdin 失败: {e}"))?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remain.is_zero() {
            return Err("Stdio MCP 工具调用超时 (20s)".to_string());
        }
        let line = match tokio::time::timeout(remain, reader.next_line()).await {
            Ok(Ok(Some(l))) => l,
            Ok(Ok(None)) => return Err("Stdio MCP 进程提前关闭".to_string()),
            Ok(Err(e)) => return Err(format!("读取 Stdio MCP 输出失败: {e}")),
            Err(_) => return Err("Stdio MCP 工具调用超时 (20s)".to_string()),
        };
        if let Ok(val) = serde_json::from_str::<Value>(line.trim())
            && val.get("id").and_then(|v| v.as_u64()) == Some(10)
        {
            return Ok(extract_call_result(
                val,
                started.elapsed().as_millis() as u64,
            ));
        }
    }
}

/// Calls a tool on an external HTTP MCP Server.
pub async fn call_http_mcp_tool(
    endpoint_url: &str,
    bearer_token: Option<&str>,
    tool_name: &str,
    arguments: Value,
) -> Result<McpCallResult, String> {
    let started = Instant::now();
    let resp = mcp_http_rpc(
        endpoint_url,
        bearer_token,
        "tools/call",
        json!({ "name": tool_name, "arguments": arguments }),
        10,
    )
    .await?;
    Ok(extract_call_result(
        resp,
        started.elapsed().as_millis() as u64,
    ))
}

/// Probes an external Stdio MCP Server (`command` + `args`) via NDJSON JSON-RPC over stdin/stdout.
pub async fn probe_stdio_mcp_server(
    command: &str,
    args: &[String],
) -> Result<McpServerProbe, String> {
    let started = Instant::now();
    let mut cmd = tokio::process::Command::new(command);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动 Stdio MCP 进程 `{command}` 失败: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("无法打开 MCP stdin")?;
    let stdout = child.stdout.take().ok_or("无法打开 MCP stdout")?;
    let mut reader = BufReader::new(stdout).lines();

    let reqs = [
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "WePost MCP Client", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/list", "params": {} }),
        json!({ "jsonrpc": "2.0", "id": 4, "method": "prompts/list", "params": {} }),
    ];
    for r in &reqs {
        stdin
            .write_all(format!("{r}\n").as_bytes())
            .await
            .map_err(|e| format!("写入 MCP stdin 失败: {e}"))?;
    }
    stdin
        .flush()
        .await
        .map_err(|e| format!("刷新 MCP stdin 失败: {e}"))?;

    let mut responses: std::collections::HashMap<u64, Value> = std::collections::HashMap::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while responses.len() < 4 {
        let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remain.is_zero() {
            break;
        }
        match tokio::time::timeout(remain, reader.next_line()).await {
            Ok(Ok(Some(line))) => {
                if let Ok(val) = serde_json::from_str::<Value>(line.trim())
                    && let Some(id) = val.get("id").and_then(|v| v.as_u64())
                {
                    responses.insert(id, val);
                }
            }
            _ => break,
        }
    }
    let _ = child.kill().await;

    let init = responses.get(&1).cloned().unwrap_or(Value::Null);
    let tools = responses
        .get(&2)
        .and_then(|v| v.pointer("/result/tools").and_then(|t| t.as_array()))
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(parse_tool_descriptor)
        .collect();
    let resources = responses
        .get(&3)
        .and_then(|v| v.pointer("/result/resources").and_then(|r| r.as_array()))
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(parse_resource_descriptor)
        .collect();
    let prompts = responses
        .get(&4)
        .and_then(|v| v.pointer("/result/prompts").and_then(|p| p.as_array()))
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(parse_prompt_descriptor)
        .collect();

    Ok(McpServerProbe {
        server_name: init
            .pointer("/result/serverInfo/name")
            .and_then(|v| v.as_str())
            .unwrap_or(command)
            .to_string(),
        server_version: init
            .pointer("/result/serverInfo/version")
            .and_then(|v| v.as_str())
            .unwrap_or("0.0.0")
            .to_string(),
        protocol_version: init
            .pointer("/result/protocolVersion")
            .and_then(|v| v.as_str())
            .unwrap_or("2024-11-05")
            .to_string(),
        tools,
        resources,
        prompts,
        latency_ms: started.elapsed().as_millis() as u64,
    })
}

fn parse_tool_descriptor(v: Value) -> McpToolDescriptor {
    McpToolDescriptor {
        name: v
            .get("name")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        description: v
            .get("description")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        input_schema: v.get("inputSchema").cloned().unwrap_or_else(|| json!({})),
    }
}

fn parse_resource_descriptor(v: Value) -> McpResourceDescriptor {
    McpResourceDescriptor {
        uri: v
            .get("uri")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        name: v
            .get("name")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        description: v
            .get("description")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        mime_type: v
            .get("mimeType")
            .and_then(|x| x.as_str())
            .map(str::to_string),
    }
}

fn parse_prompt_descriptor(v: Value) -> McpPromptDescriptor {
    McpPromptDescriptor {
        name: v
            .get("name")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        description: v
            .get("description")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
    }
}

fn extract_call_result(raw: Value, duration_ms: u64) -> McpCallResult {
    let is_err = raw.get("error").is_some()
        || raw
            .pointer("/result/isError")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let text = if let Some(err) = raw.get("error") {
        serde_json::to_string_pretty(err).unwrap_or_else(|_| err.to_string())
    } else if let Some(arr) = raw.pointer("/result/content").and_then(|v| v.as_array()) {
        arr.iter()
            .filter_map(|item| item.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        serde_json::to_string_pretty(&raw).unwrap_or_else(|_| raw.to_string())
    };
    McpCallResult {
        ok: !is_err,
        duration_ms,
        raw,
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_json_and_sse_mcp_payloads() {
        let j = parse_mcp_http_payload(r#"{"jsonrpc":"2.0","id":1,"result":{"ok":true}}"#).unwrap();
        assert_eq!(j["result"]["ok"], true);

        let sse =
            "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[]}}\n\n";
        let s = parse_mcp_http_payload(sse).unwrap();
        assert_eq!(s["id"], 2);
    }
}

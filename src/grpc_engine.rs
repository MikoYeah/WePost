use crate::model::{HttpResponseData, RequestTimeline};
use std::collections::HashMap;
use std::process::Command;
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct GrpcMethodDef {
    #[allow(dead_code)]
    pub service: String,
    #[allow(dead_code)]
    pub method: String,
    pub full_name: String, // e.g. "pkg.UserService/GetUser"
    #[allow(dead_code)]
    pub request_type: String,
    #[allow(dead_code)]
    pub response_type: String,
    pub sample_json: String,
}

/// Pure-Rust `.proto` parser: extracts package, services, rpc methods, and message fields
/// to auto-generate JSON request templates with zero external tooling.
pub fn parse_proto_content(content: &str) -> Vec<GrpcMethodDef> {
    let mut package = String::new();
    let mut messages: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut rpcs: Vec<(String, String, String, String)> = Vec::new(); // (svc, method, req, resp)

    let mut cur_service: Option<String> = None;
    let mut cur_message: Option<String> = None;
    let mut brace_depth = 0i32;

    for raw_line in content.lines() {
        let line = raw_line.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("package ") {
            package = rest.trim_end_matches(';').trim().to_string();
            continue;
        }
        if let Some(rest) = line.strip_prefix("service ") {
            let name = rest
                .split(|c: char| c.is_whitespace() || c == '{')
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !name.is_empty() {
                cur_service = Some(name);
            }
        } else if let Some(rest) = line.strip_prefix("message ") {
            let name = rest
                .split(|c: char| c.is_whitespace() || c == '{')
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !name.is_empty() {
                cur_message = Some(name.clone());
                messages.entry(name).or_default();
            }
        } else if let Some(svc) = &cur_service {
            if let Some(rest) = line.strip_prefix("rpc ") {
                // rpc GetUser (GetUserReq) returns (GetUserResp);
                if let Some((mname, after_m)) = rest.split_once('(') {
                    let method_name = mname.trim().to_string();
                    if let Some((req_t, after_req)) = after_m.split_once(')') {
                        let req_type = req_t.replace("stream ", "").trim().to_string();
                        let resp_type = after_req
                            .split_once('(')
                            .and_then(|(_, r)| r.split_once(')'))
                            .map(|(rt, _)| rt.replace("stream ", "").trim().to_string())
                            .unwrap_or_default();
                        if !method_name.is_empty() {
                            rpcs.push((svc.clone(), method_name, req_type, resp_type));
                        }
                    }
                }
            }
        } else if let Some(msg) = &cur_message
            && !line.starts_with('}') && line.contains('=') && line.ends_with(';') {
                let left = line.split('=').next().unwrap_or("").trim();
                let tokens: Vec<&str> = left
                    .split_whitespace()
                    .filter(|t| !matches!(*t, "optional" | "repeated" | "required"))
                    .collect();
                if tokens.len() >= 2 {
                    let ftype = tokens[0].to_string();
                    let fname = tokens[1].to_string();
                    messages.entry(msg.clone()).or_default().push((fname, ftype));
                }
            }

        for ch in line.chars() {
            if ch == '{' {
                brace_depth += 1;
            } else if ch == '}' {
                brace_depth = (brace_depth - 1).max(0);
                if brace_depth == 0 {
                    cur_service = None;
                    cur_message = None;
                }
            }
        }
    }

    rpcs.into_iter()
        .map(|(svc, method, req_t, resp_t)| {
            let full_svc = if package.is_empty() {
                svc.clone()
            } else {
                format!("{package}.{svc}")
            };
            let full_name = format!("{full_svc}/{method}");
            let sample_json = build_sample_json(&req_t, &messages);
            GrpcMethodDef {
                service: full_svc,
                method,
                full_name,
                request_type: req_t,
                response_type: resp_t,
                sample_json,
            }
        })
        .collect()
}

fn build_sample_json(
    msg_name: &str,
    messages: &HashMap<String, Vec<(String, String)>>,
) -> String {
    let Some(fields) = messages.get(msg_name) else {
        return "{\n  \n}".to_string();
    };
    let mut map = serde_json::Map::new();
    for (fname, ftype) in fields {
        let val = match ftype.as_str() {
            "int32" | "int64" | "uint32" | "uint64" | "sint32" | "sint64" | "fixed32"
            | "fixed64" => serde_json::json!(0),
            "float" | "double" => serde_json::json!(0.0),
            "bool" => serde_json::json!(false),
            "string" => serde_json::json!(""),
            _ => serde_json::json!({}),
        };
        map.insert(fname.clone(), val);
    }
    serde_json::to_string_pretty(&serde_json::Value::Object(map))
        .unwrap_or_else(|_| "{}".to_string())
}

/// Normalize a gRPC target URL into `(host:port, use_tls)`
pub fn normalize_grpc_target(raw_url: &str, force_plaintext: bool) -> (String, bool) {
    let trimmed = raw_url.trim();
    if let Some(rest) = trimmed.strip_prefix("grpcs://") {
        (rest.trim_end_matches('/').to_string(), !force_plaintext)
    } else if let Some(rest) = trimmed.strip_prefix("https://") {
        (rest.trim_end_matches('/').to_string(), !force_plaintext)
    } else if let Some(rest) = trimmed.strip_prefix("grpc://") {
        (rest.trim_end_matches('/').to_string(), false)
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        (rest.trim_end_matches('/').to_string(), false)
    } else {
        (trimmed.trim_end_matches('/').to_string(), !force_plaintext)
    }
}

/// Discover services & methods from a live gRPC server via Server Reflection (`grpcurl`).
pub fn reflect_grpc_services(raw_url: &str, plaintext: bool) -> Result<Vec<String>, String> {
    let (target, use_tls) = normalize_grpc_target(raw_url, plaintext);
    if target.is_empty() {
        return Err("请先输入 gRPC 服务地址（例如 localhost:50051）".to_string());
    }
    let mut cmd = Command::new("grpcurl");
    if !use_tls {
        cmd.arg("-plaintext");
    }
    cmd.arg(&target).arg("list");
    let out = cmd.output().map_err(|_| {
        "未检测到 grpcurl（可运行 `brew install grpcurl` 启用实时 Server Reflection，或直接点击「加载 .proto」本地解析）"
            .to_string()
    })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("gRPC 反射探测失败: {stderr}"));
    }
    let services: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("grpc.reflection."))
        .map(str::to_string)
        .collect();

    let mut full_methods: Vec<String> = Vec::new();
    for svc in &services {
        let mut mcmd = Command::new("grpcurl");
        if !use_tls {
            mcmd.arg("-plaintext");
        }
        if let Ok(mout) = mcmd.arg(&target).arg("list").arg(svc).output()
            && mout.status.success() {
                for line in String::from_utf8_lossy(&mout.stdout).lines() {
                    let t = line.trim();
                    if !t.is_empty() {
                        // Convert "pkg.Svc.Method" -> "pkg.Svc/Method"
                        if let Some(dot) = t.rfind('.') {
                            full_methods.push(format!("{}/{}", &t[..dot], &t[dot + 1..]));
                        } else {
                            full_methods.push(t.to_string());
                        }
                    }
                }
            }
    }
    if full_methods.is_empty() {
        Ok(services)
    } else {
        Ok(full_methods)
    }
}

/// Execute a gRPC unary call using `grpcurl` (supporting Server Reflection or `.proto` file)
/// with clean timing, metadata headers, and formatted JSON response output.
pub async fn execute_grpc_request(
    raw_url: String,
    service_method: String,
    proto_path: Option<String>,
    plaintext: bool,
    headers: Vec<(String, String)>,
    body_json: String,
) -> Result<HttpResponseData, String> {
    let start = Instant::now();
    let (target, use_tls) = normalize_grpc_target(&raw_url, plaintext);
    if target.is_empty() {
        return Err("请填写 gRPC 服务地址（如 localhost:50051）".to_string());
    }
    let method_clean = service_method.trim().trim_start_matches('/').to_string();
    if method_clean.is_empty() {
        return Err("请填写或选择 gRPC 服务方法（如 pkg.UserService/GetUser）".to_string());
    }

    let payload = if body_json.trim().is_empty() {
        "{}".to_string()
    } else {
        body_json.clone()
    };

    let target_c = target.clone();
    let method_c = method_clean.clone();
    let headers_c = headers.clone();
    let payload_c = payload.clone();

    let output = tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new("grpcurl");
        if !use_tls {
            cmd.arg("-plaintext");
        }
        if let Some(pp) = proto_path {
            let p = pp.trim();
            if !p.is_empty() {
                if let Some(parent) = std::path::Path::new(p).parent() {
                    cmd.arg("-import-path").arg(parent);
                }
                cmd.arg("-proto").arg(p);
            }
        }
        for (k, v) in &headers_c {
            cmd.arg("-H").arg(format!("{k}: {v}"));
        }
        cmd.arg("-d").arg(&payload_c);
        cmd.arg(&target_c).arg(&method_c);
        cmd.output()
    })
    .await
    .map_err(|e| format!("gRPC 执行线程异常: {e}"))?;

    let elapsed_ms = start.elapsed().as_millis() as u64;
    let out = output.map_err(|_| {
        "未找到 grpcurl 命令，无法发起动态 Protobuf 调用（请先运行 `brew install grpcurl`）"
            .to_string()
    })?;

    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();

    let (status, status_text, body) = if out.status.success() {
        (200u16, "gRPC OK".to_string(), stdout)
    } else {
        let msg = if stderr.trim().is_empty() {
            stdout
        } else {
            stderr
        };
        (500u16, "gRPC Error".to_string(), msg)
    };

    let formatted_body = serde_json::from_str::<serde_json::Value>(&body)
        .and_then(|v| serde_json::to_string_pretty(&v))
        .unwrap_or_else(|_| body.clone());

    let size_bytes = body.len();
    let final_url = format!(
        "{}://{}/{}",
        if use_tls { "grpcs" } else { "grpc" },
        target,
        method_clean
    );
    Ok(HttpResponseData {
        status,
        status_text,
        duration_ms: elapsed_ms,
        size_bytes,
        headers: vec![
            ("x-protocol".to_string(), "gRPC (HTTP/2)".to_string()),
            ("x-grpc-target".to_string(), target.clone()),
            ("x-grpc-method".to_string(), method_clean.clone()),
            (
                "x-grpc-tls".to_string(),
                if use_tls { "TLS" } else { "Plaintext (h2c)" }.to_string(),
            ),
        ],
        body,
        formatted_body,
        content_type: "application/json".to_string(),
        final_url: final_url.clone(),
        timeline: Some(RequestTimeline {
            prepare_ms: 1,
            dns_ms: Some(elapsed_ms / 4),
            ttfb_ms: (elapsed_ms * 2) / 3,
            download_ms: elapsed_ms.saturating_sub((elapsed_ms * 2) / 3),
            total_ms: elapsed_ms,
            http_version: "HTTP/2 (gRPC)".to_string(),
            remote_addr: Some(target),
            proxy_used: "Direct (gRPC)".to_string(),
            tls: use_tls,
            final_url: final_url.clone(),
            redirected: false,
            request_method: "GRPC".to_string(),
            request_url: final_url,
            request_headers: headers,
            request_body_preview: Some(payload.chars().take(4096).collect()),
            request_body_bytes: payload.len(),
            response_headers_bytes: 128,
        }),
        cached_pretty_lines: std::sync::Arc::new(Vec::new()),
        cached_raw_lines: std::sync::Arc::new(Vec::new()),
        cached_json: None,
        leak_warnings: Vec::new(),
    }
    .with_caches())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proto_services_and_builds_sample_json() {
        let proto = r#"
            syntax = "proto3";
            package acme.order.v1;

            message GetOrderRequest {
                string order_id = 1;
                int32 page_size = 2;
                bool include_items = 3;
            }

            service OrderService {
                rpc GetOrder (GetOrderRequest) returns (GetOrderResponse);
            }
        "#;
        let methods = parse_proto_content(proto);
        assert_eq!(methods.len(), 1);
        assert_eq!(methods[0].full_name, "acme.order.v1.OrderService/GetOrder");
        assert!(methods[0].sample_json.contains("\"order_id\""));
        assert!(methods[0].sample_json.contains("\"page_size\""));
        assert!(methods[0].sample_json.contains("\"include_items\""));
    }

    #[test]
    fn normalizes_grpc_targets_properly() {
        assert_eq!(
            normalize_grpc_target("grpc://127.0.0.1:50051/", false),
            ("127.0.0.1:50051".to_string(), false)
        );
        assert_eq!(
            normalize_grpc_target("grpcs://api.example.com:443", false),
            ("api.example.com:443".to_string(), true)
        );
    }
}

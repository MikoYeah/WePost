use crate::model::{AuthConfig, HttpResponseData, RequestTimeline};
use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};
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

#[derive(Debug, Clone)]
struct ProtoField {
    name: String,
    field_type: String,
    repeated: bool,
    is_map: bool,
    map_value_type: Option<String>,
}

/// Strip `/* ... */` block comments and `// ...` line comments while preserving string literals.
fn strip_proto_comments(content: &str) -> String {
    let bytes = content.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n);
    let mut i = 0;
    let mut in_str: Option<u8> = None;
    let mut esc = false;

    while i < n {
        let b = bytes[i];
        if let Some(q) = in_str {
            let ch = content[i..].chars().next().unwrap();
            out.push(ch);
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == q {
                in_str = None;
            }
            i += ch.len_utf8();
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_str = Some(b);
            out.push(b as char);
            i += 1;
        } else if b == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < n && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            if i + 1 < n {
                i += 2;
            } else {
                break;
            }
        } else if b == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
        } else {
            let ch = content[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn parse_proto_field(line: &str) -> Option<ProtoField> {
    if !line.contains('=') || !line.ends_with(';') {
        return None;
    }
    let left = line.split('=').next()?.trim();
    if left.is_empty()
        || left.starts_with("option ")
        || left.starts_with("reserved ")
        || left.starts_with("syntax ")
        || left.starts_with("import ")
    {
        return None;
    }
    // Handle `map<K, V> field_name`
    if let Some(rest) = left.strip_prefix("map")
        && let Some(lt) = rest.find('<')
        && rest[..lt].trim().is_empty()
        && let Some(gt_rel) = rest[lt + 1..].find('>')
    {
        let map_inner = &rest[lt + 1..lt + 1 + gt_rel];
        let after_gt = rest[lt + 1 + gt_rel + 1..].trim();
        let fname = after_gt.split_whitespace().next()?.trim().to_string();
        let val_type = map_inner
            .split(',')
            .nth(1)
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "string".to_string());
        if !fname.is_empty() {
            return Some(ProtoField {
                name: fname,
                field_type: "map".to_string(),
                repeated: false,
                is_map: true,
                map_value_type: Some(val_type),
            });
        }
    }

    let raw_tokens: Vec<&str> = left.split_whitespace().collect();
    let repeated = raw_tokens.contains(&"repeated");
    let tokens: Vec<&str> = raw_tokens
        .into_iter()
        .filter(|t| !matches!(*t, "optional" | "repeated" | "required"))
        .collect();
    if tokens.len() >= 2 {
        Some(ProtoField {
            name: tokens[1].to_string(),
            field_type: tokens[0].to_string(),
            repeated,
            is_map: false,
            map_value_type: None,
        })
    } else {
        None
    }
}

/// Pure-Rust `.proto` parser: extracts package, services, rpc methods, and message fields
/// (supporting block comments, nested messages, `map<K, V>`, and `repeated` fields)
/// to auto-generate JSON request templates with zero external tooling.
pub fn parse_proto_content(content: &str) -> Vec<GrpcMethodDef> {
    let cleaned = strip_proto_comments(content);
    let mut package = String::new();
    let mut messages: HashMap<String, Vec<ProtoField>> = HashMap::new();
    let mut rpcs: Vec<(String, String, String, String)> = Vec::new(); // (svc, method, req, resp)

    #[derive(Debug, Clone)]
    enum Scope {
        Service(String),
        Message(String),
        Oneof,
        Other,
    }

    let mut stack: Vec<Scope> = Vec::new();
    let mut pending_scope: Option<Scope> = None;

    let current_message = |stack: &[Scope]| -> Option<String> {
        for s in stack.iter().rev() {
            match s {
                Scope::Message(m) => return Some(m.clone()),
                Scope::Oneof => continue,
                Scope::Service(_) | Scope::Other => return None,
            }
        }
        None
    };

    let current_service = |stack: &[Scope]| -> Option<String> {
        for s in stack.iter().rev() {
            if let Scope::Service(svc) = s {
                return Some(svc.clone());
            }
        }
        None
    };

    for raw_line in cleaned.lines() {
        let line = raw_line.trim();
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
                pending_scope = Some(Scope::Service(name));
            }
        } else if let Some(rest) = line.strip_prefix("message ") {
            let name = rest
                .split(|c: char| c.is_whitespace() || c == '{')
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !name.is_empty() {
                let qualified = if let Some(parent_msg) = current_message(&stack) {
                    format!("{parent_msg}.{name}")
                } else {
                    name.clone()
                };
                messages.entry(qualified.clone()).or_default();
                pending_scope = Some(Scope::Message(qualified));
            }
        } else if line.starts_with("oneof ") {
            pending_scope = Some(Scope::Oneof);
        } else if line.starts_with("enum ") || line.starts_with("extend ") {
            pending_scope = Some(Scope::Other);
        } else if let Some(svc) = current_service(&stack) {
            if let Some(rest) = line.strip_prefix("rpc ")
                && let Some((mname, after_m)) = rest.split_once('(')
            {
                let method_name = mname.trim().to_string();
                if let Some((req_t, after_req)) = after_m.split_once(')') {
                    let req_type = req_t.replace("stream ", "").trim().to_string();
                    let resp_type = after_req
                        .split_once('(')
                        .and_then(|(_, r)| r.split_once(')'))
                        .map(|(rt, _)| rt.replace("stream ", "").trim().to_string())
                        .unwrap_or_default();
                    if !method_name.is_empty() {
                        rpcs.push((svc, method_name, req_type, resp_type));
                    }
                }
            }
        } else if let Some(msg) = current_message(&stack)
            && !line.starts_with('}')
            && let Some(field) = parse_proto_field(line)
        {
            messages.entry(msg).or_default().push(field);
        }

        for ch in line.chars() {
            if ch == '{' {
                let sc = pending_scope.take().unwrap_or(Scope::Other);
                stack.push(sc);
            } else if ch == '}' {
                stack.pop();
                pending_scope = None;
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

fn sample_value_for_type(
    ftype: &str,
    enclosing_msg: Option<&str>,
    messages: &HashMap<String, Vec<ProtoField>>,
    depth: usize,
) -> serde_json::Value {
    match ftype {
        "int32" | "int64" | "uint32" | "uint64" | "sint32" | "sint64" | "fixed32" | "fixed64"
        | "sfixed32" | "sfixed64" => serde_json::json!(0),
        "float" | "double" => serde_json::json!(0.0),
        "bool" => serde_json::json!(false),
        "string" | "bytes" => serde_json::json!(""),
        other => {
            if depth >= 4 {
                return serde_json::json!({});
            }
            // Try nested `Enclosing.Type` first, then top-level `Type`, then suffix match
            let resolved_name = enclosing_msg
                .map(|enc| format!("{enc}.{other}"))
                .filter(|k| messages.contains_key(k))
                .or_else(|| {
                    if messages.contains_key(other) {
                        Some(other.to_string())
                    } else {
                        let short = other.rsplit('.').next().unwrap_or(other);
                        if messages.contains_key(short) {
                            Some(short.to_string())
                        } else {
                            None
                        }
                    }
                });
            if let Some(msg_key) = resolved_name {
                build_sample_value(&msg_key, messages, depth + 1)
            } else {
                serde_json::json!({})
            }
        }
    }
}

fn build_sample_value(
    msg_name: &str,
    messages: &HashMap<String, Vec<ProtoField>>,
    depth: usize,
) -> serde_json::Value {
    let Some(fields) = messages.get(msg_name) else {
        return serde_json::json!({});
    };
    let mut map = serde_json::Map::new();
    for f in fields {
        let val = if f.is_map {
            let v_sample = sample_value_for_type(
                f.map_value_type.as_deref().unwrap_or("string"),
                Some(msg_name),
                messages,
                depth,
            );
            let mut m = serde_json::Map::new();
            m.insert("key".to_string(), v_sample);
            serde_json::Value::Object(m)
        } else {
            let single = sample_value_for_type(&f.field_type, Some(msg_name), messages, depth);
            if f.repeated {
                serde_json::Value::Array(vec![single])
            } else {
                single
            }
        };
        map.insert(f.name.clone(), val);
    }
    serde_json::Value::Object(map)
}

fn build_sample_json(
    msg_name: &str,
    messages: &HashMap<String, Vec<ProtoField>>,
) -> String {
    let resolved = if messages.contains_key(msg_name) {
        Some(msg_name)
    } else {
        let short = msg_name.rsplit('.').next().unwrap_or(msg_name);
        messages.contains_key(short).then_some(short)
    };
    let Some(key) = resolved else {
        return "{\n  \n}".to_string();
    };
    let val = build_sample_value(key, messages, 0);
    serde_json::to_string_pretty(&val).unwrap_or_else(|_| "{}".to_string())
}

fn strip_target_path(rest: &str) -> String {
    rest.split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Normalize a gRPC target URL into `(host:port, use_tls)`.
/// Explicit `grpcs://`/`https://` always enables TLS; `grpc://`/`http://` always uses plaintext;
/// `force_plaintext` applies only to schemeless targets. URL paths after `host:port` are stripped.
pub fn normalize_grpc_target(raw_url: &str, force_plaintext: bool) -> (String, bool) {
    let trimmed = raw_url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("grpcs://") {
        (strip_target_path(&trimmed[8..]), true)
    } else if lower.starts_with("https://") {
        (strip_target_path(&trimmed[8..]), true)
    } else if lower.starts_with("grpc://") {
        (strip_target_path(&trimmed[7..]), false)
    } else if lower.starts_with("http://") {
        (strip_target_path(&trimmed[7..]), false)
    } else {
        (strip_target_path(trimmed), !force_plaintext)
    }
}

/// Append gRPC metadata headers derived from `AuthConfig` (Bearer / Basic / API Key),
/// avoiding duplicate `authorization` headers.
pub fn apply_grpc_auth_headers(
    auth: Option<&AuthConfig>,
    vars: &HashMap<String, String>,
    headers: &mut Vec<(String, String)>,
) {
    let Some(auth) = auth else {
        return;
    };
    let has_auth = headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("authorization"));
    let resolve = |s: &str| crate::http_engine::resolve_template(s, vars);

    match auth.auth_type.as_str() {
        "bearer" if !has_auth => {
            let tok = resolve(auth.token.as_deref().unwrap_or(""));
            if !tok.trim().is_empty() {
                headers.push(("authorization".to_string(), format!("Bearer {}", tok.trim())));
            }
        }
        "basic" if !has_auth => {
            let u = resolve(auth.username.as_deref().unwrap_or(""));
            let p = resolve(auth.password.as_deref().unwrap_or(""));
            let enc = crate::toolbox::base64_encode(format!("{u}:{p}").as_bytes());
            headers.push(("authorization".to_string(), format!("Basic {enc}")));
        }
        "apikey" if auth.api_key_in.as_deref() != Some("query") => {
            let k = resolve(auth.api_key_name.as_deref().unwrap_or("x-api-key"));
            let v = resolve(auth.api_key_value.as_deref().unwrap_or(""));
            if !k.trim().is_empty()
                && !headers.iter().any(|(hk, _)| hk.eq_ignore_ascii_case(k.trim()))
            {
                headers.push((k.trim().to_string(), v));
            }
        }
        _ => {}
    }
}

/// Pretty-print single JSON or concatenated multi-object streaming JSON from `grpcurl`.
fn format_grpc_json_output(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return body.to_string();
    }
    let stream = serde_json::Deserializer::from_str(trimmed).into_iter::<serde_json::Value>();
    let mut formatted_items = Vec::new();
    for item in stream {
        match item {
            Ok(v) => {
                if let Ok(pretty) = serde_json::to_string_pretty(&v) {
                    formatted_items.push(pretty);
                } else {
                    return body.to_string();
                }
            }
            Err(_) => {
                return body.to_string();
            }
        }
    }
    if formatted_items.is_empty() {
        body.to_string()
    } else {
        formatted_items.join("\n")
    }
}

/// Discover services & methods from a live gRPC server via Server Reflection (`grpcurl`).
pub fn reflect_grpc_services(raw_url: &str, plaintext: bool) -> Result<Vec<String>, String> {
    let (target, use_tls) = normalize_grpc_target(raw_url, plaintext);
    if target.is_empty() {
        return Err("请先输入 gRPC 服务地址（例如 localhost:50051）".to_string());
    }
    let mut cmd = Command::new("grpcurl");
    cmd.args(["-connect-timeout", "10", "-max-time", "15"]);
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
        mcmd.args(["-connect-timeout", "10", "-max-time", "15"]);
        if !use_tls {
            mcmd.arg("-plaintext");
        }
        if let Ok(mout) = mcmd.arg(&target).arg("list").arg(svc).output()
            && mout.status.success()
        {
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

/// Execute a gRPC unary/streaming call using `grpcurl` (supporting Server Reflection or `.proto` file)
/// with timeouts, stdin payload passing (`-d @`), metadata headers, and formatted JSON output.
pub async fn execute_grpc_request(
    raw_url: String,
    service_method: String,
    proto_path: Option<String>,
    plaintext: bool,
    headers: Vec<(String, String)>,
    body_json: String,
) -> Result<HttpResponseData, String> {
    execute_grpc_request_with_auth(
        raw_url,
        service_method,
        proto_path,
        plaintext,
        headers,
        body_json,
        None,
        HashMap::new(),
    )
    .await
}

/// Execute a gRPC call with optional `AuthConfig` metadata headers resolved against `vars`.
#[allow(clippy::too_many_arguments)]
pub async fn execute_grpc_request_with_auth(
    raw_url: String,
    service_method: String,
    proto_path: Option<String>,
    plaintext: bool,
    mut headers: Vec<(String, String)>,
    body_json: String,
    auth: Option<AuthConfig>,
    vars: HashMap<String, String>,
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

    apply_grpc_auth_headers(auth.as_ref(), &vars, &mut headers);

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
        cmd.args(["-connect-timeout", "10", "-max-time", "30"]);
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
        // Pass payload via stdin (`-d @`) to avoid ARG_MAX limits and `ps` exposure
        cmd.arg("-d").arg("@");
        cmd.arg(&target_c).arg(&method_c);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(payload_c.as_bytes());
        }
        child.wait_with_output()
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

    let formatted_body = format_grpc_json_output(&body);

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
            prepare_ms: 0,
            dns_ms: None,
            ttfb_ms: elapsed_ms,
            ttft_ms: None,
            generation_ms: None,
            download_ms: 0,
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
        ai_metrics: None,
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
    fn parses_proto_services_nested_maps_repeated_and_block_comments() {
        let proto = r#"
            syntax = "proto3";
            package acme.order.v1;

            /* Block comment with fake rpc
               service FakeService {
                   rpc Ignored (Foo) returns (Bar);
               }
            */
            message GetOrderRequest {
                message Filter {
                    string status = 1;
                }
                string order_id = 1;
                int32 page_size = 2;
                bool include_items = 3;
                repeated string tags = 4;
                map<string, int32> weights = 5;
                Filter filter = 6;
            }

            service OrderService {
                rpc GetOrder (GetOrderRequest) returns (GetOrderResponse);
            }
        "#;
        let methods = parse_proto_content(proto);
        assert_eq!(methods.len(), 1);
        assert_eq!(methods[0].full_name, "acme.order.v1.OrderService/GetOrder");
        let v: serde_json::Value = serde_json::from_str(&methods[0].sample_json).unwrap();
        assert_eq!(v["order_id"], "");
        assert_eq!(v["page_size"], 0);
        assert_eq!(v["include_items"], false);
        assert_eq!(v["tags"], serde_json::json!([""]));
        assert_eq!(v["weights"], serde_json::json!({"key": 0}));
        assert_eq!(v["filter"]["status"], "");
        // Nested field `status` must NOT leak onto outer message
        assert!(v.get("status").is_none());
    }

    #[test]
    fn normalizes_grpc_targets_properly() {
        assert_eq!(
            normalize_grpc_target("grpc://127.0.0.1:50051/pkg.Svc/Method", false),
            ("127.0.0.1:50051".to_string(), false)
        );
        // Explicit TLS scheme overrides force_plaintext=true
        assert_eq!(
            normalize_grpc_target("grpcs://api.example.com:443/v1", true),
            ("api.example.com:443".to_string(), true)
        );
        assert_eq!(
            normalize_grpc_target("https://api.example.com:443/", true),
            ("api.example.com:443".to_string(), true)
        );
        // Schemeless respects force_plaintext
        assert_eq!(
            normalize_grpc_target("localhost:50051/foo", true),
            ("localhost:50051".to_string(), false)
        );
        assert_eq!(
            normalize_grpc_target("localhost:50051", false),
            ("localhost:50051".to_string(), true)
        );
    }

    #[test]
    fn formats_concatenated_streaming_json_objects() {
        let raw = r#"{"id":1,"msg":"a"}{"id":2,"msg":"b"}"#;
        let out = format_grpc_json_output(raw);
        assert!(out.contains("\"id\": 1"));
        assert!(out.contains("\"id\": 2"));
        assert!(out.contains("}\n{"));
    }

    #[test]
    fn applies_grpc_auth_headers_without_duplicates() {
        let auth = AuthConfig {
            auth_type: "bearer".into(),
            token: Some("{{tok}}".into()),
            ..Default::default()
        };
        let mut vars = HashMap::new();
        vars.insert("tok".into(), "secret123".into());
        let mut hdrs = Vec::new();
        apply_grpc_auth_headers(Some(&auth), &vars, &mut hdrs);
        assert_eq!(hdrs.len(), 1);
        assert_eq!(hdrs[0], ("authorization".into(), "Bearer secret123".into()));

        // Existing Authorization header must not be duplicated
        apply_grpc_auth_headers(Some(&auth), &vars, &mut hdrs);
        assert_eq!(hdrs.len(), 1);
    }
}

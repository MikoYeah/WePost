use crate::model::TreeNode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

const MAX_MOCK_CONCURRENCY: usize = 64;
const MOCK_IO_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_MOCK_HEADER_BYTES: usize = 64 * 1024;
const MAX_MOCK_BODY_DRAIN_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct MockRoute {
    pub req_id: String,
    pub name: String,
    pub method: String,
    pub path: String,
    pub body: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MockHitLog {
    pub time: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub matched_name: String,
}

fn is_loopback_origin(origin: &str) -> bool {
    let orig = origin.trim();
    let rest = if let Some(r) = orig.strip_prefix("http://") {
        r
    } else if let Some(r) = orig.strip_prefix("https://") {
        r
    } else {
        return false;
    };
    if rest.is_empty()
        || rest.contains('@')
        || rest.contains('/')
        || rest.contains('?')
        || rest.contains('#')
        || rest.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    if let Some(v6) = rest.strip_prefix('[') {
        let Some((host, after)) = v6.split_once(']') else {
            return false;
        };
        if host != "::1" {
            return false;
        }
        return after.is_empty()
            || after
                .strip_prefix(':')
                .is_some_and(|p| !p.is_empty() && p.parse::<u16>().is_ok());
    }
    let (host, port_opt) = match rest.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (rest, None),
    };
    if let Some(p) = port_opt
        && (p.is_empty() || p.parse::<u16>().is_err())
    {
        return false;
    }
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1"
}

/// Find the first `/` that is outside `{{...}}` template expressions.
fn find_first_slash_outside_templates(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut in_tpl = false;
    while i < bytes.len() {
        if !in_tpl && i + 1 < bytes.len() && bytes[i] == b'{' && bytes[i + 1] == b'{' {
            in_tpl = true;
            i += 2;
            continue;
        }
        if in_tpl && i + 1 < bytes.len() && bytes[i] == b'}' && bytes[i + 1] == b'}' {
            in_tpl = false;
            i += 2;
            continue;
        }
        if !in_tpl && bytes[i] == b'/' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Extract normalized URL path from a raw request URL
/// (handling `{{baseUrl}}/foo?a=1`, `{{host}}:{{port}}/api`, full URLs, or bare paths).
pub fn extract_route_path(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return "/".to_string();
    }
    // Strip query & fragment
    let no_q = trimmed
        .split('?')
        .next()
        .unwrap_or(trimmed)
        .split('#')
        .next()
        .unwrap_or(trimmed);

    // Full URL with scheme (e.g. `https://example.com:8443/v1/users` or `http://{{host}}:{{port}}/api`)
    if let Some(after_scheme) = no_q.split_once("://").map(|(_, r)| r) {
        if let Some(idx) = find_first_slash_outside_templates(after_scheme) {
            return normalize_path(&after_scheme[idx..]);
        }
        return "/".to_string();
    }

    // Template host prefix like `{{baseUrl}}/api/v1/users` or `{{host}}:{{port}}/api`
    if no_q.starts_with("{{") {
        if let Some(idx) = find_first_slash_outside_templates(no_q) {
            return normalize_path(&no_q[idx..]);
        }
        return "/".to_string();
    }

    normalize_path(no_q)
}

fn normalize_path(p: &str) -> String {
    let s = p.trim();
    if s.is_empty() || s == "/" {
        return "/".to_string();
    }
    let with_slash = if s.starts_with('/') {
        s.to_string()
    } else {
        format!("/{s}")
    };
    let stripped = with_slash.trim_end_matches('/');
    if stripped.is_empty() {
        "/".to_string()
    } else {
        stripped.to_string()
    }
}

fn is_param_segment(seg: &str) -> bool {
    seg.starts_with(':') || (seg.starts_with('{') && seg.ends_with('}'))
}

fn is_wildcard_segment(seg: &str) -> bool {
    seg == "*" || seg == "**"
}

/// Match a route pattern (supporting `:id`, `{id}`, `{{id}}`, and `*` wildcard segments)
/// against an incoming request path.
pub fn path_matches(pattern: &str, actual: &str) -> bool {
    let p = normalize_path(pattern);
    let a = normalize_path(actual);
    if p.eq_ignore_ascii_case(&a) {
        return true;
    }
    let p_segs: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
    let a_segs: Vec<&str> = a.split('/').filter(|s| !s.is_empty()).collect();

    // Trailing wildcard (`*` or `**`) matches one or more remaining segments
    if let Some(&last) = p_segs.last()
        && is_wildcard_segment(last)
    {
        let prefix = &p_segs[..p_segs.len() - 1];
        if a_segs.len() < prefix.len() {
            return false;
        }
        return prefix.iter().zip(a_segs.iter()).all(|(ps, as_)| {
            is_wildcard_segment(ps) || is_param_segment(ps) || ps.eq_ignore_ascii_case(as_)
        });
    }

    if p_segs.len() != a_segs.len() {
        return false;
    }
    p_segs.iter().zip(a_segs.iter()).all(|(ps, as_)| {
        is_wildcard_segment(ps) || is_param_segment(ps) || ps.eq_ignore_ascii_case(as_)
    })
}

/// Higher tuple = more specific route (exact static segments > `:param`/`{param}` > `*` wildcards).
fn route_specificity_key(route: &MockRoute) -> (usize, usize, usize, bool) {
    let p = normalize_path(&route.path);
    let segs: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
    let mut static_count = 0usize;
    let mut param_count = 0usize;
    let mut wildcard_count = 0usize;
    for seg in &segs {
        if is_wildcard_segment(seg) {
            wildcard_count += 1;
        } else if is_param_segment(seg) {
            param_count += 1;
        } else {
            static_count += 1;
        }
    }
    // Maximize static segments, minimize wildcards, minimize params, then prefer saved example body
    (
        static_count,
        usize::MAX - wildcard_count,
        usize::MAX - param_count,
        route.body.is_some(),
    )
}

fn match_best_route<'a>(
    routes: &'a [MockRoute],
    method: &str,
    req_path: &str,
) -> Option<&'a MockRoute> {
    let mut candidates: Vec<&MockRoute> = routes
        .iter()
        .filter(|r| r.method == method && path_matches(&r.path, req_path))
        .collect();
    candidates.sort_by_key(|r| std::cmp::Reverse(route_specificity_key(r)));
    candidates.into_iter().next()
}

pub fn build_mock_routes(nodes: &[TreeNode]) -> Vec<MockRoute> {
    let mut routes: Vec<MockRoute> = nodes
        .iter()
        .filter(|n| n.is_request())
        .map(|n| MockRoute {
            req_id: n.id.clone(),
            name: n.name.clone(),
            method: n.method_str().to_uppercase(),
            path: extract_route_path(n.url_str()),
            body: n.saved_example.clone(),
        })
        .collect();
    routes.sort_by_key(|r| std::cmp::Reverse(route_specificity_key(r)));
    routes
}

fn now_hms() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let day_secs = secs % 86_400;
    let h = day_secs / 3600;
    let m = (day_secs % 3600) / 60;
    let s = day_secs % 60;
    format!("{h:02}:{m:02}:{s:02} UTC")
}

/// Built-in local Mock Server on `127.0.0.1:<port>`.
/// Serves saved response examples from the active WePost workspace with loopback-restricted CORS headers.
pub async fn run_mock_http_server(
    port: u16,
    running: Arc<AtomicBool>,
    routes: Arc<RwLock<Vec<MockRoute>>>,
    logs: Arc<Mutex<Vec<MockHitLog>>>,
) -> Result<(), String> {
    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr)
        .await
        .map_err(|e| format!("Mock Server 监听 {addr} 失败: {e}"))?;
    let semaphore = Arc::new(Semaphore::new(MAX_MOCK_CONCURRENCY));

    while running.load(Ordering::Relaxed) {
        let accept = tokio::time::timeout(Duration::from_millis(400), listener.accept()).await;
        let Ok(Ok((mut stream, _))) = accept else {
            continue;
        };

        let Ok(permit) = semaphore.clone().try_acquire_owned() else {
            // Never block the accept loop on slow clients returning 503
            tokio::spawn(async move {
                let resp = "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: 42\r\nConnection: close\r\n\r\n{\"error\":\"Mock server concurrency limit\"}";
                let _ =
                    tokio::time::timeout(Duration::from_secs(2), stream.write_all(resp.as_bytes()))
                        .await;
            });
            continue;
        };

        let routes_ref = Arc::clone(&routes);
        let logs_ref = Arc::clone(&logs);
        tokio::spawn(async move {
            let _permit = permit;
            let read_deadline = tokio::time::Instant::now() + MOCK_IO_TIMEOUT;

            // Loop until full HTTP headers (`\r\n\r\n`) are received
            let mut raw = Vec::with_capacity(4096);
            let mut tmp = [0u8; 4096];
            let mut header_end: Option<usize> = None;
            loop {
                let remaining =
                    read_deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero() {
                    return;
                }
                let Ok(Ok(n)) = tokio::time::timeout(remaining, stream.read(&mut tmp)).await else {
                    return;
                };
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&tmp[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    break;
                }
                if raw.len() > MAX_MOCK_HEADER_BYTES {
                    let resp = "HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ =
                        tokio::time::timeout(MOCK_IO_TIMEOUT, stream.write_all(resp.as_bytes()))
                            .await;
                    return;
                }
            }

            let Some(he) = header_end else {
                return;
            };

            let head = String::from_utf8_lossy(&raw[..he - 4]);
            let mut lines = head.lines();
            let first_line = lines.next().unwrap_or("");
            let mut parts = first_line.split_whitespace();
            let method = parts.next().unwrap_or("GET").to_uppercase();
            let raw_target = parts.next().unwrap_or("/");
            let req_path = extract_route_path(raw_target);

            let mut origin_hdr: Option<String> = None;
            let mut req_cors_headers: Option<String> = None;
            let mut content_length: usize = 0;
            let mut is_chunked = false;
            for line in lines {
                if let Some((k, v)) = line.split_once(':') {
                    let kl = k.trim();
                    let val = v.trim();
                    if kl.eq_ignore_ascii_case("origin") {
                        origin_hdr = Some(val.to_string());
                    } else if kl.eq_ignore_ascii_case("access-control-request-headers") {
                        req_cors_headers = Some(val.to_string());
                    } else if kl.eq_ignore_ascii_case("content-length") {
                        content_length = val.parse::<usize>().unwrap_or(0);
                    } else if kl.eq_ignore_ascii_case("transfer-encoding") {
                        is_chunked = val
                            .split(',')
                            .any(|p| p.trim().eq_ignore_ascii_case("chunked"));
                    }
                }
            }

            // Drain bounded request body cleanly (both Content-Length and chunked) to avoid TCP RST
            if is_chunked {
                let mut buf = raw[he..].to_vec();
                while !buf.windows(5).any(|w| w == b"0\r\n\r\n")
                    && buf.len() < MAX_MOCK_BODY_DRAIN_BYTES
                {
                    let remaining =
                        read_deadline.saturating_duration_since(tokio::time::Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    let Ok(Ok(n)) = tokio::time::timeout(remaining, stream.read(&mut tmp)).await
                    else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
            } else if content_length > 0 {
                let target_drain = content_length.min(MAX_MOCK_BODY_DRAIN_BYTES);
                let mut drained = raw.len().saturating_sub(he);
                while drained < target_drain {
                    let remaining =
                        read_deadline.saturating_duration_since(tokio::time::Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    let Ok(Ok(n)) = tokio::time::timeout(remaining, stream.read(&mut tmp)).await
                    else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    drained = drained.saturating_add(n);
                }
            }

            // Restrict CORS to loopback origins only (never blind `*`)
            let cors_header = match origin_hdr.as_deref() {
                Some(orig) if is_loopback_origin(orig) => {
                    format!("Access-Control-Allow-Origin: {orig}\r\nVary: Origin\r\n")
                }
                _ => String::new(),
            };

            // CORS preflight (dynamically reflect safe Access-Control-Request-Headers & log hit)
            if method == "OPTIONS" {
                if origin_hdr.is_some() && cors_header.is_empty() {
                    let resp = "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: 43\r\nConnection: close\r\n\r\n{\"error\":\"Forbidden non-loopback origin\"}";
                    let _ =
                        tokio::time::timeout(MOCK_IO_TIMEOUT, stream.write_all(resp.as_bytes()))
                            .await;
                    return;
                }
                let allow_headers = req_cors_headers
                    .filter(|h| !h.contains('\r') && !h.contains('\n') && h.len() <= 512)
                    .unwrap_or_else(|| "Content-Type, Authorization, X-Requested-With".to_string());
                let resp = format!(
                    "HTTP/1.1 204 No Content\r\n{cors_header}Access-Control-Allow-Methods: GET, POST, PUT, DELETE, PATCH, OPTIONS\r\nAccess-Control-Allow-Headers: {allow_headers}\r\nAccess-Control-Max-Age: 600\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ =
                    tokio::time::timeout(MOCK_IO_TIMEOUT, stream.write_all(resp.as_bytes())).await;
                let mut lg = logs_ref.lock().unwrap_or_else(|e| e.into_inner());
                lg.insert(
                    0,
                    MockHitLog {
                        time: now_hms(),
                        method,
                        path: req_path,
                        status: 204,
                        matched_name: "CORS Preflight".to_string(),
                    },
                );
                if lg.len() > 80 {
                    lg.truncate(80);
                }
                return;
            }

            let matched = {
                let guard = routes_ref.read().unwrap_or_else(|e| e.into_inner());
                match_best_route(&guard, &method, &req_path).cloned()
            };

            let (status, status_text, body, matched_name) = match matched {
                Some(route) => {
                    let b = route.body.unwrap_or_else(|| {
                        serde_json::json!({
                            "mock": true,
                            "matched": route.name,
                            "method": route.method,
                            "path": route.path,
                            "tip": "在 WePost 左侧「响应示例」保存示例后，Mock 将直接返回该示例数据"
                        })
                        .to_string()
                    });
                    (200u16, "OK", b, route.name)
                }
                None => {
                    let b = serde_json::json!({
                        "mock": false,
                        "error": "No matching WePost route found",
                        "method": method,
                        "path": req_path
                    })
                    .to_string();
                    (404u16, "Not Found", b, "未匹配路由".to_string())
                }
            };

            let ct = if body.trim_start().starts_with('{') || body.trim_start().starts_with('[') {
                "application/json; charset=utf-8"
            } else if body.trim_start().starts_with('<') {
                "application/xml; charset=utf-8"
            } else {
                "text/plain; charset=utf-8"
            };

            let resp = format!(
                "HTTP/1.1 {status} {status_text}\r\nContent-Type: {ct}\r\n{cors_header}X-WePost-Mock: true\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = tokio::time::timeout(MOCK_IO_TIMEOUT, stream.write_all(resp.as_bytes())).await;

            // Recover poisoned mutex cleanly
            let mut lg = logs_ref.lock().unwrap_or_else(|e| e.into_inner());
            lg.insert(
                0,
                MockHitLog {
                    time: now_hms(),
                    method,
                    path: req_path,
                    status,
                    matched_name,
                },
            );
            if lg.len() > 80 {
                lg.truncate(80);
            }
        });
    }

    Ok(())
}

/// Extended Mock route behavior: custom status, headers, latency delay, and fault injection (#087).
#[derive(Debug, Clone)]
pub struct MockRouteBehavior {
    pub status_code: u16,
    pub response_headers: Vec<(String, String)>,
    pub delay_ms: u64,
    /// Fault injection percentage (0..=100).
    pub fault_rate_pct: u8,
    pub fault_status: u16,
}

impl Default for MockRouteBehavior {
    fn default() -> Self {
        Self {
            status_code: 200,
            response_headers: Vec::new(),
            delay_ms: 0,
            fault_rate_pct: 0,
            fault_status: 500,
        }
    }
}

impl MockRouteBehavior {
    pub fn effective_status(&self, roll_0_to_99: u8) -> u16 {
        if self.fault_rate_pct > 0 && roll_0_to_99 < self.fault_rate_pct.min(100) {
            self.fault_status
        } else {
            self.status_code
        }
    }
}

/// Conditional Mock matching rule (#088).
#[derive(Debug, Clone)]
pub struct MockCondition {
    /// `"header"` | `"query"` | `"body"`
    pub source: String,
    pub key: String,
    pub equals: String,
}

/// Render a dynamic Mock response template supporting `{{req.params.<k>}}`, `{{req.query.<k>}}`,
/// `{{req.body.<path>}}`, and Faker variables (`{{$randomUUID}}`, `{{$timestamp}}`) (#088).
pub fn render_mock_response_template(
    template: &str,
    path_params: &std::collections::HashMap<String, String>,
    query_params: &std::collections::HashMap<String, String>,
    body_json: Option<&serde_json::Value>,
) -> String {
    let mut vars = std::collections::HashMap::new();
    for (k, v) in path_params {
        vars.insert(format!("req.params.{k}"), v.clone());
    }
    for (k, v) in query_params {
        vars.insert(format!("req.query.{k}"), v.clone());
    }
    if let Some(serde_json::Value::Object(map)) = body_json {
        for (k, v) in map {
            let s = v
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| v.to_string());
            vars.insert(format!("req.body.{k}"), s);
        }
    }
    crate::http_engine::resolve_template(template, &vars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_path_extraction_and_wildcard_matching() {
        assert_eq!(
            extract_route_path("{{baseUrl}}/api/order/details?id=123"),
            "/api/order/details"
        );
        assert_eq!(
            extract_route_path("{{host}}:{{port}}/api/v1/items?page=1"),
            "/api/v1/items"
        );
        assert_eq!(
            extract_route_path("http://{{host}}:{{port}}/api/health"),
            "/api/health"
        );
        assert_eq!(
            extract_route_path("https://example.com:8443/v1/users/42?ok=1"),
            "/v1/users/42"
        );
        assert!(path_matches(
            "/v1/users/:id/orders/{oid}",
            "/v1/users/99/orders/abc"
        ));
        assert!(path_matches("/v1/files/*", "/v1/files/a/b/c"));
        assert!(!path_matches("/v1/users/:id", "/v1/posts/99"));
    }

    #[test]
    fn route_matching_prefers_exact_over_param_over_wildcard() {
        let routes = vec![
            MockRoute {
                req_id: "r_wild".into(),
                name: "Wildcard".into(),
                method: "GET".into(),
                path: "/users/*".into(),
                body: Some("{\"kind\":\"wild\"}".into()),
            },
            MockRoute {
                req_id: "r_param".into(),
                name: "Param".into(),
                method: "GET".into(),
                path: "/users/:id".into(),
                body: Some("{\"kind\":\"param\"}".into()),
            },
            MockRoute {
                req_id: "r_exact".into(),
                name: "Exact".into(),
                method: "GET".into(),
                path: "/users/me".into(),
                body: Some("{\"kind\":\"exact\"}".into()),
            },
        ];

        assert_eq!(
            match_best_route(&routes, "GET", "/users/me").map(|r| r.name.as_str()),
            Some("Exact")
        );
        assert_eq!(
            match_best_route(&routes, "GET", "/users/42").map(|r| r.name.as_str()),
            Some("Param")
        );
        assert_eq!(
            match_best_route(&routes, "GET", "/users/42/avatar").map(|r| r.name.as_str()),
            Some("Wildcard")
        );
    }

    #[test]
    fn loopback_origin_restricts_cors() {
        assert!(is_loopback_origin("http://localhost:5173"));
        assert!(is_loopback_origin("http://127.0.0.1:8080"));
        assert!(is_loopback_origin("http://[::1]:3000"));
        assert!(!is_loopback_origin("https://evil.com"));
        assert!(!is_loopback_origin("http://localhost.evil.com"));
    }

    #[test]
    fn now_hms_formats_safely() {
        let s = now_hms();
        assert_eq!(s.len(), 12); // "HH:MM:SS UTC"
        assert!(s.ends_with(" UTC"));
    }
}

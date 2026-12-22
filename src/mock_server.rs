use crate::model::TreeNode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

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

/// Extract normalized URL path from a raw request URL (handling `{{baseUrl}}/foo?a=1`, full URLs, or bare paths).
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

    // Full URL with scheme
    if let Some(after_scheme) = no_q.split_once("://").map(|(_, r)| r) {
        if let Some(idx) = after_scheme.find('/') {
            return normalize_path(&after_scheme[idx..]);
        }
        return "/".to_string();
    }

    // Template prefix like `{{baseUrl}}/api/v1/users`
    if no_q.starts_with("{{") {
        if let Some(end) = no_q.find("}}") {
            let rest = &no_q[end + 2..];
            return normalize_path(rest);
        }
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
    with_slash.trim_end_matches('/').to_string()
}

/// Match a route pattern (supporting `:id`, `{id}`, `{{id}}` segments) against an incoming request path.
pub fn path_matches(pattern: &str, actual: &str) -> bool {
    let p = normalize_path(pattern);
    let a = normalize_path(actual);
    if p.eq_ignore_ascii_case(&a) {
        return true;
    }
    let p_segs: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
    let a_segs: Vec<&str> = a.split('/').filter(|s| !s.is_empty()).collect();
    if p_segs.len() != a_segs.len() {
        return false;
    }
    p_segs.iter().zip(a_segs.iter()).all(|(ps, as_)| {
        ps.starts_with(':')
            || (ps.starts_with('{') && ps.ends_with('}'))
            || ps.eq_ignore_ascii_case(as_)
    })
}

pub fn build_mock_routes(nodes: &[TreeNode]) -> Vec<MockRoute> {
    nodes
        .iter()
        .filter(|n| n.is_request())
        .map(|n| MockRoute {
            req_id: n.id.clone(),
            name: n.name.clone(),
            method: n.method_str().to_uppercase(),
            path: extract_route_path(n.url_str()),
            body: n.saved_example.clone(),
        })
        .collect()
}

fn now_hms() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let h = (secs / 3600 + 8) % 24;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

/// Built-in local Mock Server on `127.0.0.1:<port>`.
/// Serves saved response examples from the active WePost workspace with automatic CORS headers.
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

    while running.load(Ordering::Relaxed) {
        let accept = tokio::time::timeout(
            std::time::Duration::from_millis(400),
            listener.accept(),
        )
        .await;
        let Ok(Ok((mut stream, _))) = accept else {
            continue;
        };

        let routes_ref = Arc::clone(&routes);
        let logs_ref = Arc::clone(&logs);
        tokio::spawn(async move {
            let mut buf = [0u8; 8192];
            let Ok(n) = stream.read(&mut buf).await else {
                return;
            };
            if n == 0 {
                return;
            }
            let head = String::from_utf8_lossy(&buf[..n]);
            let first_line = head.lines().next().unwrap_or("");
            let mut parts = first_line.split_whitespace();
            let method = parts.next().unwrap_or("GET").to_uppercase();
            let raw_target = parts.next().unwrap_or("/");
            let req_path = extract_route_path(raw_target);

            // CORS preflight
            if method == "OPTIONS" {
                let resp = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, PUT, DELETE, PATCH, OPTIONS\r\nAccess-Control-Allow-Headers: *\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes()).await;
                return;
            }

            let matched = {
                let guard = routes_ref.read().unwrap_or_else(|e| e.into_inner());
                // Prefer exact method + path with saved_example, then any matching method + path
                guard
                    .iter()
                    .find(|r| r.method == method && path_matches(&r.path, &req_path) && r.body.is_some())
                    .or_else(|| {
                        guard
                            .iter()
                            .find(|r| r.method == method && path_matches(&r.path, &req_path))
                    })
                    .cloned()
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
                "HTTP/1.1 {status} {status_text}\r\nContent-Type: {ct}\r\nAccess-Control-Allow-Origin: *\r\nX-WePost-Mock: true\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes()).await;

            if let Ok(mut lg) = logs_ref.lock() {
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
            }
        });
    }

    Ok(())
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
            extract_route_path("https://example.com:8443/v1/users/42?ok=1"),
            "/v1/users/42"
        );
        assert!(path_matches("/v1/users/:id/orders/{oid}", "/v1/users/99/orders/abc"));
        assert!(!path_matches("/v1/users/:id", "/v1/posts/99"));
    }
}

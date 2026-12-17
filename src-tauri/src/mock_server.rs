use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, State};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, Mutex, RwLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockHeader {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockRoute {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub method: String,
    pub path: String,
    pub status: u16,
    #[serde(default)]
    pub delay_ms: u64,
    #[serde(default)]
    pub headers: Vec<MockHeader>,
    #[serde(default)]
    pub body: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MockServerStatus {
    pub running: bool,
    pub port: u16,
    pub base_url: String,
    pub route_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MockHitEvent {
    pub id: String,
    pub timestamp: u64,
    pub method: String,
    pub path: String,
    pub matched_route_name: Option<String>,
    pub status: u16,
    pub duration_ms: u64,
}

pub struct MockServerState {
    inner: Mutex<MockServerInner>,
    routes: Arc<RwLock<Vec<MockRoute>>>,
}

struct MockServerInner {
    running: bool,
    port: u16,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl Default for MockServerState {
    fn default() -> Self {
        Self {
            inner: Mutex::new(MockServerInner {
                running: false,
                port: 4523,
                shutdown_tx: None,
            }),
            routes: Arc::new(RwLock::new(Vec::new())),
        }
    }
}

fn normalize_path(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_host = if let Some(pos) = trimmed.find("://") {
        let after = &trimmed[pos + 3..];
        if let Some(slash) = after.find('/') {
            &after[slash..]
        } else {
            "/"
        }
    } else {
        trimmed
    };
    let path_only = without_host.split('?').next().unwrap_or("/");
    let mut s = if path_only.starts_with('/') {
        path_only.to_string()
    } else {
        format!("/{}", path_only)
    };
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    s
}

fn extract_param_name(segment: &str) -> Option<&str> {
    if let Some(name) = segment.strip_prefix(':') {
        if !name.is_empty() {
            return Some(name);
        }
    }
    if let Some(inner) = segment.strip_prefix("{{").and_then(|s| s.strip_suffix("}}")) {
        let trimmed = inner.trim();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }
    if let Some(inner) = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        let trimmed = inner.trim();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }
    None
}

pub fn match_mock_route<'a>(
    routes: &'a [MockRoute],
    method: &str,
    req_path: &str,
) -> Option<(&'a MockRoute, HashMap<String, String>)> {
    let norm_req = normalize_path(req_path);
    let req_segs: Vec<&str> = norm_req.split('/').filter(|s| !s.is_empty()).collect();

    for route in routes {
        if !route.enabled {
            continue;
        }
        let route_method = route.method.trim();
        if route_method != "*" && !route_method.eq_ignore_ascii_case(method) {
            continue;
        }
        let norm_route = normalize_path(&route.path);
        let route_segs: Vec<&str> = norm_route.split('/').filter(|s| !s.is_empty()).collect();
        if route_segs.len() != req_segs.len() {
            continue;
        }
        let mut params = HashMap::new();
        let mut matched = true;
        for (r_seg, q_seg) in route_segs.iter().zip(req_segs.iter()) {
            if let Some(name) = extract_param_name(r_seg) {
                params.insert(name.to_string(), (*q_seg).to_string());
            } else if r_seg != q_seg {
                matched = false;
                break;
            }
        }
        if matched {
            return Some((route, params));
        }
    }
    None
}

fn pseudo_rand(seed: &mut u64) -> u64 {
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *seed = x;
    x
}

pub fn render_mock_template(
    template: &str,
    params: &HashMap<String, String>,
    query: &HashMap<String, String>,
) -> String {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut seed = now_ms ^ 0x9E37_79B9_7F4A_7C15;

    let names = ["Alice Chen", "Bob Lin", "Clara Wu", "David Zhou", "Elena Park", "Frank Li"];
    let mut out = String::with_capacity(template.len());
    let bytes = template.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'{' && bytes[i + 1] == b'{' {
            if let Some(end_rel) = template[i + 2..].find("}}") {
                let expr = template[i + 2..i + 2 + end_rel].trim();
                let replacement: Option<String> = match expr {
                    "uuid" => {
                        let a = pseudo_rand(&mut seed);
                        let b = pseudo_rand(&mut seed);
                        Some(format!(
                            "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
                            (a >> 32) as u32,
                            ((a >> 16) & 0xffff) as u16,
                            (a & 0x0fff) as u16,
                            (((b >> 48) as u16) & 0x3fff) | 0x8000,
                            b & 0xffff_ffff_ffff
                        ))
                    }
                    "timestamp" => Some(now_ms.to_string()),
                    "isoDate" => {
                        let secs = now_ms / 1000;
                        Some(format!("{}Z", secs))
                    }
                    "randomInt" => Some(((pseudo_rand(&mut seed) % 9999) + 1).to_string()),
                    "randomBool" => Some(if pseudo_rand(&mut seed) % 2 == 0 {
                        "true".to_string()
                    } else {
                        "false".to_string()
                    }),
                    "randomName" => {
                        let idx = (pseudo_rand(&mut seed) as usize) % names.len();
                        Some(names[idx].to_string())
                    }
                    "randomEmail" => {
                        let n = (pseudo_rand(&mut seed) % 9000) + 1000;
                        Some(format!("user{}@example.com", n))
                    }
                    other => {
                        if let Some(k) = other.strip_prefix("param.") {
                            params.get(k).cloned()
                        } else if let Some(k) = other.strip_prefix("query.") {
                            query.get(k).cloned()
                        } else {
                            None
                        }
                    }
                };
                if let Some(val) = replacement {
                    out.push_str(&val);
                } else {
                    out.push_str(&template[i..i + 2 + end_rel + 2]);
                }
                i += 2 + end_rel + 2;
                continue;
            }
        }
        let ch = template[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn parse_query_map(raw_target: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Some((_, qs)) = raw_target.split_once('?') {
        for pair in qs.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            map.insert(k.to_string(), v.to_string());
        }
    }
    map
}

fn status_reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "OK",
    }
}

async fn handle_mock_connection(
    mut stream: TcpStream,
    routes: Arc<RwLock<Vec<MockRoute>>>,
    app: AppHandle,
) {
    let started = Instant::now();
    let mut buf = vec![0u8; 16 * 1024];
    let n = match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf)).await {
        Ok(Ok(n)) if n > 0 => n,
        _ => return,
    };

    let req_text = String::from_utf8_lossy(&buf[..n]);
    let first_line = req_text.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let path_only = target.split('?').next().unwrap_or("/").to_string();

    if method.eq_ignore_ascii_case("OPTIONS") {
        let resp = concat!(
            "HTTP/1.1 204 No Content\r\n",
            "Access-Control-Allow-Origin: *\r\n",
            "Access-Control-Allow-Methods: GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS\r\n",
            "Access-Control-Allow-Headers: *\r\n",
            "Content-Length: 0\r\n",
            "Connection: close\r\n\r\n"
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }

    let query = parse_query_map(&target);
    let matched_opt = {
        let guard = routes.read().await;
        match_mock_route(&guard, &method, &path_only).map(|(r, p)| (r.clone(), p))
    };

    let (status, body, extra_headers, matched_name) = if let Some((route, params)) = matched_opt {
        if route.delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(route.delay_ms.min(30_000))).await;
        }
        let rendered = render_mock_template(&route.body, &params, &query);
        (route.status, rendered, route.headers, Some(route.name))
    } else {
        let err_body = serde_json::json!({
            "error": "WePost Mock route not found",
            "method": method,
            "path": path_only
        })
        .to_string();
        (404u16, err_body, Vec::new(), None)
    };

    let mut has_content_type = false;
    let mut header_block = String::new();
    for h in &extra_headers {
        let k = h.key.trim();
        if k.is_empty() || k.eq_ignore_ascii_case("content-length") {
            continue;
        }
        if k.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
        header_block.push_str(&format!("{}: {}\r\n", k, h.value.trim()));
    }
    if !has_content_type {
        header_block.push_str("Content-Type: application/json; charset=utf-8\r\n");
    }

    let body_bytes = body.as_bytes();
    let response = format!(
        "HTTP/1.1 {} {}\r\n{}Access-Control-Allow-Origin: *\r\nX-Powered-By: WePost-Mock\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status,
        status_reason(status),
        header_block,
        body_bytes.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.write_all(body_bytes).await;

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let _ = app.emit(
        "wepost:mock-hit",
        MockHitEvent {
            id: format!("hit_{}_{}", now_ms, started.elapsed().as_nanos()),
            timestamp: now_ms,
            method,
            path: target,
            matched_route_name: matched_name,
            status,
            duration_ms: started.elapsed().as_millis() as u64,
        },
    );
}

#[tauri::command]
pub async fn start_mock_server(
    app: AppHandle,
    state: State<'_, MockServerState>,
    port: u16,
    routes: Vec<MockRoute>,
) -> Result<MockServerStatus, String> {
    if port < 1024 {
        return Err("Please choose a port >= 1024".to_string());
    }

    // Stop previous instance if running
    {
        let mut inner = state.inner.lock().await;
        if let Some(tx) = inner.shutdown_tx.take() {
            let _ = tx.send(());
        }
        inner.running = false;
    }

    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| format!("Failed to bind 127.0.0.1:{}: {}", port, e))?;

    let route_count = routes.iter().filter(|r| r.enabled).count();
    {
        let mut guard = state.routes.write().await;
        *guard = routes;
    }

    let (tx, mut rx) = oneshot::channel::<()>();
    {
        let mut inner = state.inner.lock().await;
        inner.running = true;
        inner.port = port;
        inner.shutdown_tx = Some(tx);
    }

    let routes_arc = Arc::clone(&state.routes);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut rx => {
                    break;
                }
                accept_res = listener.accept() => {
                    match accept_res {
                        Ok((stream, _)) => {
                            let r = Arc::clone(&routes_arc);
                            let a = app.clone();
                            tokio::spawn(async move {
                                handle_mock_connection(stream, r, a).await;
                            });
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    });

    Ok(MockServerStatus {
        running: true,
        port,
        base_url: format!("http://127.0.0.1:{}", port),
        route_count,
    })
}

#[tauri::command]
pub async fn update_mock_routes(
    state: State<'_, MockServerState>,
    routes: Vec<MockRoute>,
) -> Result<MockServerStatus, String> {
    let route_count = routes.iter().filter(|r| r.enabled).count();
    {
        let mut guard = state.routes.write().await;
        *guard = routes;
    }
    let inner = state.inner.lock().await;
    Ok(MockServerStatus {
        running: inner.running,
        port: inner.port,
        base_url: format!("http://127.0.0.1:{}", inner.port),
        route_count,
    })
}

#[tauri::command]
pub async fn stop_mock_server(
    state: State<'_, MockServerState>,
) -> Result<MockServerStatus, String> {
    let mut inner = state.inner.lock().await;
    if let Some(tx) = inner.shutdown_tx.take() {
        let _ = tx.send(());
    }
    inner.running = false;
    let route_count = state.routes.read().await.iter().filter(|r| r.enabled).count();
    Ok(MockServerStatus {
        running: false,
        port: inner.port,
        base_url: format!("http://127.0.0.1:{}", inner.port),
        route_count,
    })
}

#[tauri::command]
pub async fn get_mock_server_status(
    state: State<'_, MockServerState>,
) -> Result<MockServerStatus, String> {
    let inner = state.inner.lock().await;
    let route_count = state.routes.read().await.iter().filter(|r| r.enabled).count();
    Ok(MockServerStatus {
        running: inner.running,
        port: inner.port,
        base_url: format!("http://127.0.0.1:{}", inner.port),
        route_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_static_and_parameterized_mock_routes() {
        let routes = vec![
            MockRoute {
                id: "1".into(),
                name: "Get User".into(),
                enabled: true,
                method: "GET".into(),
                path: "/api/users/:id".into(),
                status: 200,
                delay_ms: 0,
                headers: vec![],
                body: r#"{"id":"{{param.id}}","page":"{{query.page}}"}"#.into(),
            },
            MockRoute {
                id: "2".into(),
                name: "Create Order".into(),
                enabled: true,
                method: "POST".into(),
                path: "https://api.example.com/v1/orders/{{orderId}}".into(),
                status: 201,
                delay_ms: 0,
                headers: vec![],
                body: r#"{"order":"{{param.orderId}}","rid":"{{uuid}}"}"#.into(),
            },
        ];

        let (matched, params) = match_mock_route(&routes, "GET", "/api/users/42").unwrap();
        assert_eq!(matched.id, "1");
        assert_eq!(params.get("id").map(String::as_str), Some("42"));

        let mut query = HashMap::new();
        query.insert("page".into(), "3".into());
        let rendered = render_mock_template(&matched.body, &params, &query);
        assert_eq!(rendered, r#"{"id":"42","page":"3"}"#);

        let (matched2, params2) = match_mock_route(&routes, "POST", "/v1/orders/ord-9").unwrap();
        assert_eq!(matched2.id, "2");
        assert_eq!(params2.get("orderId").map(String::as_str), Some("ord-9"));
        let rendered2 = render_mock_template(&matched2.body, &params2, &HashMap::new());
        assert!(rendered2.contains("\"order\":\"ord-9\""));
        assert!(!rendered2.contains("{{uuid}}"));

        assert!(match_mock_route(&routes, "DELETE", "/api/users/42").is_none());
    }
}

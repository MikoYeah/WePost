mod bruno_import;
mod mock_server;
mod plugins;
mod vela_migrate;
mod wepost_fs;

use bruno_import::{import_bruno_folder_from_disk, BrunoImportResult};
use plugins::{
    execute_plugin_request, import_plugin, list_plugins, pick_jar_files, pick_plugin_zip,
    set_plugin_enabled, uninstall_plugin, update_plugin_config,
};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, CONTENT_TYPE, COOKIE, LOCATION};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::{oneshot, Mutex};
use wepost_fs::{
    load_workspace_from_disk, save_workspace_to_disk, EnvConfigDto, TreeNodeDto,
    WorkspaceSaveResult, WorkspaceSnapshot,
};

pub struct AppState {
    pub proxy_client: reqwest::Client,
    pub direct_client: reqwest::Client,
    pub inflight: Arc<Mutex<HashMap<String, oneshot::Sender<()>>>>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MultipartFieldPayload {
    pub key: String,
    pub value: String,
    pub kind: String, // "text" | "file"
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRequestPayload {
    pub request_id: Option<String>,
    pub method: String,
    pub url: String,
    pub headers: HashMap<String, String>,
    pub body: Option<String>,
    pub multipart: Option<Vec<MultipartFieldPayload>>,
    pub timeout_ms: Option<u64>,
    pub connect_timeout_ms: Option<u64>,
    pub proxy_mode: Option<String>,
    pub proxy_url: Option<String>,
    pub no_proxy: Option<String>,
    pub verify_ssl: Option<bool>,
    pub follow_redirects: Option<bool>,
    pub client_cert_path: Option<String>,
    pub client_key_path: Option<String>,
    pub ca_cert_path: Option<String>,
    pub mtls_host_pattern: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct RequestTimeline {
    pub prepare_ms: u128,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dns_ms: Option<u128>,
    pub ttfb_ms: u128,
    pub download_ms: u128,
    pub total_ms: u128,
    pub http_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_addr: Option<String>,
    pub proxy_used: String,
    pub tls: bool,
    pub final_url: String,
    pub redirected: bool,
    pub request_method: String,
    pub request_url: String,
    pub request_headers: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_body_preview: Option<String>,
    pub request_body_bytes: usize,
    pub response_headers_bytes: usize,
}

#[derive(Serialize)]
pub struct HttpResponsePayload {
    pub status: u16,
    pub status_text: String,
    pub duration_ms: u128,
    pub size_bytes: usize,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub content_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_base64: Option<String>,
    pub is_sse: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub redirect_cookies: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeline: Option<RequestTimeline>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SseChunkEvent {
    pub request_id: String,
    pub chunk: String,
    pub elapsed_ms: u128,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SseStartEvent {
    pub request_id: String,
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub content_type: String,
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn format_error_chain(err: &dyn Error) -> String {
    let mut parts = vec![err.to_string()];
    let mut source = err.source();
    while let Some(s) = source {
        let msg = s.to_string();
        if !parts.last().is_some_and(|prev| prev == &msg) {
            parts.push(msg);
        }
        source = s.source();
    }
    parts.join(" → ")
}

fn build_sanitized_headers(raw: &HashMap<String, String>) -> HeaderMap {
    const SKIPPED_HEADERS: &[&str] = &[
        "connection",
        "keep-alive",
        "proxy-connection",
        "transfer-encoding",
        "upgrade",
        "te",
        "host",
        "content-length",
        "accept-encoding",
    ];

    let mut header_map = HeaderMap::new();
    for (k, v) in raw {
        let lower = k.trim().to_ascii_lowercase();
        if lower.is_empty() || lower.starts_with(':') || SKIPPED_HEADERS.contains(&lower.as_str()) {
            continue;
        }
        if let (Ok(name), Ok(val)) = (HeaderName::from_str(k.trim()), HeaderValue::from_str(v.trim()))
        {
            header_map.insert(name, val);
        }
    }
    header_map
}

fn guess_mime_from_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("json") => "application/json",
        Some("txt") | Some("log") => "text/plain",
        Some("csv") => "text/csv",
        Some("html") | Some("htm") => "text/html",
        Some("xml") => "application/xml",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

fn build_multipart_body(fields: &[MultipartFieldPayload]) -> Result<(String, Vec<u8>), String> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(123456789);
    let boundary = format!("----WePostFormBoundary{:x}", nonce);
    let mut body: Vec<u8> = Vec::new();

    for field in fields {
        let escaped_key = field.key.replace('"', "\\\"");
        body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
        if field.kind == "file" {
            let path = Path::new(&field.value);
            let file_bytes = fs::read(path)
                .map_err(|e| format!("Failed to read upload file '{}': {}", field.value, e))?;
            let filename = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file")
                .replace('"', "\\\"");
            let mime = guess_mime_from_path(path);
            body.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n",
                    escaped_key, filename, mime
                )
                .as_bytes(),
            );
            body.extend_from_slice(&file_bytes);
            body.extend_from_slice(b"\r\n");
        } else {
            body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{}\"\r\n\r\n", escaped_key)
                    .as_bytes(),
            );
            body.extend_from_slice(field.value.as_bytes());
            body.extend_from_slice(b"\r\n");
        }
    }

    body.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());
    let content_type = format!("multipart/form-data; boundary={}", boundary);
    Ok((content_type, body))
}

fn host_matches_rule(host: &str, rule: &str) -> bool {
    let h = host.trim().trim_matches(['[', ']']).to_ascii_lowercase();
    let r = rule.trim().trim_matches(['[', ']']).to_ascii_lowercase();
    if h.is_empty() || r.is_empty() {
        return false;
    }
    if r == "*" {
        return true;
    }
    // Strip optional port suffix from rule (e.g. "localhost:8080")
    let r_host = if let Some((left, right)) = r.rsplit_once(':') {
        if right.chars().all(|c| c.is_ascii_digit()) && !left.contains(':') {
            left
        } else {
            r.as_str()
        }
    } else {
        r.as_str()
    };
    if let Some(suffix) = r_host.strip_prefix("*.") {
        return h == suffix || h.ends_with(&format!(".{}", suffix));
    }
    if let Some(suffix) = r_host.strip_prefix('.') {
        return h == suffix || h.ends_with(&format!(".{}", suffix));
    }
    h == r_host
}

fn host_matches_pattern_list(host: &str, patterns: Option<&str>) -> bool {
    let Some(raw) = patterns else {
        return false;
    };
    raw.split([',', ';', '\n', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .any(|rule| host_matches_rule(host, rule))
}

fn should_bypass_proxy(raw_url: &str, no_proxy: Option<&str>) -> bool {
    let Some((host, _)) = extract_host_port(raw_url) else {
        return false;
    };
    host_matches_pattern_list(&host, no_proxy)
}

fn should_attach_mtls(raw_url: &str, host_pattern: Option<&str>) -> bool {
    let trimmed = host_pattern.map(str::trim).unwrap_or("");
    if trimmed.is_empty() {
        return true;
    }
    let Some((host, _)) = extract_host_port(raw_url) else {
        return true;
    };
    host_matches_pattern_list(&host, Some(trimmed))
}

fn merge_cookie_header(existing: Option<&str>, new_set_cookies: &[String]) -> Option<String> {
    let mut ordered_keys: Vec<String> = Vec::new();
    let mut map: HashMap<String, String> = HashMap::new();

    if let Some(raw) = existing {
        for pair in raw.split(';') {
            let trimmed = pair.trim();
            if let Some((k, v)) = trimmed.split_once('=') {
                let key = k.trim().to_string();
                if !key.is_empty() {
                    if !map.contains_key(&key) {
                        ordered_keys.push(key.clone());
                    }
                    map.insert(key, v.trim().to_string());
                }
            }
        }
    }

    for sc in new_set_cookies {
        let first_part = sc.split(';').next().unwrap_or("").trim();
        if let Some((k, v)) = first_part.split_once('=') {
            let key = k.trim().to_string();
            if !key.is_empty() {
                if !map.contains_key(&key) {
                    ordered_keys.push(key.clone());
                }
                map.insert(key, v.trim().to_string());
            }
        }
    }

    if ordered_keys.is_empty() {
        return None;
    }
    let joined = ordered_keys
        .into_iter()
        .filter_map(|k| map.get(&k).map(|v| format!("{}={}", k, v)))
        .collect::<Vec<_>>()
        .join("; ");
    Some(joined)
}

async fn execute_with_redirects(
    client: &reqwest::Client,
    initial_method: reqwest::Method,
    initial_url: &str,
    initial_headers: HeaderMap,
    initial_body: Option<Vec<u8>>,
    timeout: Option<Duration>,
    follow_redirects: bool,
) -> Result<(reqwest::Response, String, bool, Vec<(String, String)>), reqwest::Error> {
    let mut cur_method = initial_method;
    let mut cur_url = initial_url.to_string();
    let mut cur_headers = initial_headers;
    let mut cur_body = initial_body;
    let mut redirect_cookies: Vec<(String, String)> = Vec::new();
    let mut redirected = false;
    let max_hops = if follow_redirects { 10 } else { 0 };

    for hop in 0..=max_hops {
        let resp = execute_once(
            client,
            cur_method.clone(),
            &cur_url,
            cur_headers.clone(),
            cur_body.clone(),
            timeout,
        )
        .await?;

        let status = resp.status().as_u16();
        let is_redirect = matches!(status, 301 | 302 | 303 | 307 | 308);
        if !follow_redirects || !is_redirect || hop == max_hops {
            return Ok((resp, cur_url, redirected, redirect_cookies));
        }

        let Some(loc) = resp
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok((resp, cur_url, redirected, redirect_cookies));
        };

        // Capture Set-Cookie headers emitted during this redirect hop
        let mut hop_set_cookies: Vec<String> = Vec::new();
        for hv in resp.headers().get_all("set-cookie") {
            if let Ok(s) = hv.to_str() {
                redirect_cookies.push((cur_url.clone(), s.to_string()));
                hop_set_cookies.push(s.to_string());
            }
        }

        let next_url = match reqwest::Url::parse(&cur_url).and_then(|base| base.join(loc)) {
            Ok(u) => u.to_string(),
            Err(_) => loc.to_string(),
        };

        // Forward captured cookies to next hop if same host (or subdomain)
        if !hop_set_cookies.is_empty() {
            let prev_host = extract_host_port(&cur_url).map(|(h, _)| h.to_ascii_lowercase());
            let next_host = extract_host_port(&next_url).map(|(h, _)| h.to_ascii_lowercase());
            let same_site = match (&prev_host, &next_host) {
                (Some(a), Some(b)) => a == b || b.ends_with(&format!(".{}", a)),
                _ => false,
            };
            if same_site {
                let existing_cookie = cur_headers.get(COOKIE).and_then(|v| v.to_str().ok());
                if let Some(merged) = merge_cookie_header(existing_cookie, &hop_set_cookies) {
                    if let Ok(val) = HeaderValue::from_str(&merged) {
                        cur_headers.insert(COOKIE, val);
                    }
                }
            }
        }

        // Standard HTTP redirect semantics
        if matches!(status, 301 | 302 | 303)
            && cur_method != reqwest::Method::GET
            && cur_method != reqwest::Method::HEAD
        {
            cur_method = reqwest::Method::GET;
            cur_body = None;
            cur_headers.remove(CONTENT_TYPE);
        }

        // Drop Authorization when crossing origins
        let orig_origin = extract_host_port(&cur_url);
        let next_origin = extract_host_port(&next_url);
        if orig_origin != next_origin {
            cur_headers.remove("authorization");
        }

        cur_url = next_url;
        redirected = true;
    }

    unreachable!()
}

async fn execute_once(
    client: &reqwest::Client,
    method: reqwest::Method,
    url: &str,
    headers: HeaderMap,
    body_bytes: Option<Vec<u8>>,
    timeout: Option<Duration>,
) -> Result<reqwest::Response, reqwest::Error> {
    let mut req_builder = client.request(method, url).headers(headers);
    if let Some(t) = timeout {
        req_builder = req_builder.timeout(t);
    }
    if let Some(bytes) = body_bytes {
        if !bytes.is_empty() {
            req_builder = req_builder.body(bytes);
        }
    }
    req_builder.send().await
}

fn extract_host_port(raw_url: &str) -> Option<(String, u16)> {
    let trimmed = raw_url.trim();
    let (default_port, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (443u16, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (80u16, r)
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    if host_port.is_empty() {
        return None;
    }
    if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        let host = host_port[1..end].to_string();
        let port = host_port[end + 1..]
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(default_port);
        return Some((host, port));
    }
    if let Some((h, p)) = host_port.rsplit_once(':') {
        if let Ok(port) = p.parse::<u16>() {
            return Some((h.to_string(), port));
        }
    }
    Some((host_port.to_string(), default_port))
}

fn format_http_version(v: reqwest::Version) -> String {
    match v {
        reqwest::Version::HTTP_09 => "HTTP/0.9".to_string(),
        reqwest::Version::HTTP_10 => "HTTP/1.0".to_string(),
        reqwest::Version::HTTP_11 => "HTTP/1.1".to_string(),
        reqwest::Version::HTTP_2 => "HTTP/2.0".to_string(),
        reqwest::Version::HTTP_3 => "HTTP/3.0".to_string(),
        other => format!("{:?}", other),
    }
}

fn truncate_preview(raw: &str, max_bytes: usize) -> String {
    if raw.len() <= max_bytes {
        return raw.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !raw.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n... [truncated, {} bytes total]",
        &raw[..end],
        raw.len()
    )
}

fn build_multipart_preview(fields: &[MultipartFieldPayload]) -> String {
    fields
        .iter()
        .map(|f| {
            if f.kind == "file" {
                let path = Path::new(&f.value);
                let fname = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&f.value);
                let sz = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                format!("{}: [File: {} ({} B)]", f.key, fname, sz)
            } else {
                format!("{}: {}", f.key, f.value)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[tauri::command]
async fn send_http_request(
    app: AppHandle,
    state: State<'_, AppState>,
    payload: HttpRequestPayload,
) -> Result<HttpResponsePayload, String> {
    let start = Instant::now();
    let method_str = payload.method.to_uppercase();
    let method = reqwest::Method::from_str(&method_str)
        .map_err(|e| format!("Invalid HTTP method: {}", e))?;

    let mut header_map = build_sanitized_headers(&payload.headers);

    let mut request_body_preview: Option<String> = None;
    let body_bytes: Option<Vec<u8>> = if let Some(mp_fields) = payload.multipart {
        if !mp_fields.is_empty() {
            request_body_preview = Some(build_multipart_preview(&mp_fields));
            let (ct, bytes) = build_multipart_body(&mp_fields)?;
            if let Ok(val) = HeaderValue::from_str(&ct) {
                header_map.insert(CONTENT_TYPE, val);
            }
            Some(bytes)
        } else {
            None
        }
    } else if let Some(raw_body) = payload.body.filter(|b| !b.is_empty()) {
        request_body_preview = Some(truncate_preview(&raw_body, 32_768));
        Some(raw_body.into_bytes())
    } else {
        None
    };

    let request_body_bytes = body_bytes.as_ref().map(|b| b.len()).unwrap_or(0);
    let mut request_headers_echo: Vec<(String, String)> = header_map
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    request_headers_echo.sort_by(|a, b| a.0.cmp(&b.0));

    let timeout: Option<Duration> = match payload.timeout_ms {
        Some(0) => None,
        Some(ms) => Some(Duration::from_millis(ms)),
        None => Some(Duration::from_millis(30_000)),
    };
    let connect_timeout_ms = payload.connect_timeout_ms.unwrap_or(5_000).clamp(1_000, 60_000);
    let connect_timeout = match timeout {
        Some(t) => Duration::from_millis(connect_timeout_ms).min(t),
        None => Duration::from_millis(connect_timeout_ms),
    };
    let requested_proxy_mode = payload.proxy_mode.as_deref().unwrap_or("direct");
    let proxy_bypassed = requested_proxy_mode != "direct"
        && should_bypass_proxy(&payload.url, payload.no_proxy.as_deref());
    let proxy_mode = if proxy_bypassed {
        "direct"
    } else {
        requested_proxy_mode
    };
    let verify_ssl = payload.verify_ssl.unwrap_or(false);
    let follow_redirects = payload.follow_redirects.unwrap_or(true);
    let apply_mtls = should_attach_mtls(&payload.url, payload.mtls_host_pattern.as_deref());
    let client_cert_path = if apply_mtls {
        payload
            .client_cert_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    let client_key_path = if apply_mtls {
        payload
            .client_key_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    let ca_cert_path = if apply_mtls {
        payload
            .ca_cert_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    let has_mtls = client_cert_path.is_some() || ca_cert_path.is_some();
    let needs_custom_direct_client = verify_ssl || has_mtls || connect_timeout != Duration::from_secs(5);
    let needs_custom_proxy_client = verify_ssl || has_mtls || connect_timeout != Duration::from_secs(4);

    let build_ad_hoc_client = |use_proxy: Option<&str>, no_proxy: bool| -> Result<reqwest::Client, String> {
        let mut builder = reqwest::Client::builder()
            .danger_accept_invalid_certs(!verify_ssl)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(connect_timeout);
        if let Some(cert_file) = client_cert_path {
            let mut pem_bytes = fs::read(cert_file)
                .map_err(|e| format!("Failed to read client certificate '{}': {}", cert_file, e))?;
            if let Some(key_file) = client_key_path {
                let key_bytes = fs::read(key_file)
                    .map_err(|e| format!("Failed to read client private key '{}': {}", key_file, e))?;
                pem_bytes.push(b'\n');
                pem_bytes.extend_from_slice(&key_bytes);
            }
            let identity = reqwest::Identity::from_pem(&pem_bytes)
                .map_err(|e| format!("Invalid client PEM certificate/key: {}", e))?;
            builder = builder.identity(identity);
        }
        if let Some(ca_file) = ca_cert_path {
            let ca_bytes = fs::read(ca_file)
                .map_err(|e| format!("Failed to read custom CA certificate '{}': {}", ca_file, e))?;
            let cert = reqwest::Certificate::from_pem(&ca_bytes)
                .map_err(|e| format!("Invalid CA PEM certificate: {}", e))?;
            builder = builder.add_root_certificate(cert);
        }
        if no_proxy {
            builder = builder.no_proxy();
        } else if let Some(purl) = use_proxy {
            let proxy = reqwest::Proxy::all(purl)
                .map_err(|e| format!("Invalid proxy URL: {}", e))?;
            builder = builder.proxy(proxy);
        }
        builder
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {}", e))
    };

    let req_key = payload
        .request_id
        .unwrap_or_else(|| format!("req_{}", Instant::now().elapsed().as_nanos()));
    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();

    {
        let mut inflight = state.inflight.lock().await;
        if let Some(prev) = inflight.insert(req_key.clone(), cancel_tx) {
            let _ = prev.send(());
        }
    }

    let prepare_ms = start.elapsed().as_millis();

    // Phase 1: DNS + connect + headers (cancellable)
    let head_result = tokio::select! {
        _ = &mut cancel_rx => {
            Err("Request cancelled".to_string())
        }
        resp_res = async {
            let mut dns_ms: Option<u128> = None;
            let mut dns_resolved_addr: Option<String> = None;
            if proxy_mode == "direct" {
                if let Some((host, port)) = extract_host_port(&payload.url) {
                    if host.parse::<std::net::IpAddr>().is_err() {
                        let dns_start = Instant::now();
                        if let Ok(Ok(mut addrs)) = tokio::time::timeout(
                            Duration::from_secs(2),
                            tokio::net::lookup_host((host.as_str(), port)),
                        )
                        .await
                        {
                            dns_ms = Some(dns_start.elapsed().as_millis());
                            if let Some(addr) = addrs.next() {
                                dns_resolved_addr = Some(addr.to_string());
                            }
                        }
                    }
                }
            }

            let send_start = Instant::now();
            let ((response, final_url, redirected, redirect_cookies), proxy_used) = match proxy_mode {
                "direct" => {
                    let client = if needs_custom_direct_client {
                        Some(build_ad_hoc_client(None, true)?)
                    } else {
                        None
                    };
                    let client_ref = client.as_ref().unwrap_or(&state.direct_client);
                    let tuple = execute_with_redirects(
                        client_ref,
                        method,
                        &payload.url,
                        header_map,
                        body_bytes,
                        timeout,
                        follow_redirects,
                    )
                    .await
                    .map_err(|e| format!("Request failed: {}", format_error_chain(&e)))?;
                    let label = if proxy_bypassed {
                        "Direct (No-Proxy Bypass)".to_string()
                    } else {
                        "Direct".to_string()
                    };
                    (tuple, label)
                }
                "custom" => {
                    let proxy_url = payload
                        .proxy_url
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| "Custom proxy URL is empty".to_string())?;
                    let custom_client = build_ad_hoc_client(Some(proxy_url), false)?;
                    let tuple = execute_with_redirects(
                        &custom_client,
                        method,
                        &payload.url,
                        header_map,
                        body_bytes,
                        timeout,
                        follow_redirects,
                    )
                    .await
                    .map_err(|e| format!("Proxy request failed: {}", format_error_chain(&e)))?;
                    (tuple, format!("Proxy ({})", proxy_url))
                }
                _ => {
                    let p_client = if needs_custom_proxy_client {
                        Some(build_ad_hoc_client(None, false)?)
                    } else {
                        None
                    };
                    let p_ref = p_client.as_ref().unwrap_or(&state.proxy_client);
                    match execute_with_redirects(
                        p_ref,
                        method.clone(),
                        &payload.url,
                        header_map.clone(),
                        body_bytes.clone(),
                        timeout,
                        follow_redirects,
                    )
                    .await
                    {
                        Ok(tuple) => (tuple, "System Proxy".to_string()),
                        Err(proxy_err)
                            if proxy_err.is_connect()
                                || proxy_err.is_request()
                                || proxy_err.is_timeout() =>
                        {
                            let d_client = if needs_custom_direct_client {
                                Some(build_ad_hoc_client(None, true)?)
                            } else {
                                None
                            };
                            let d_ref = d_client.as_ref().unwrap_or(&state.direct_client);
                            let tuple = execute_with_redirects(
                                d_ref,
                                method,
                                &payload.url,
                                header_map,
                                body_bytes,
                                timeout,
                                follow_redirects,
                            )
                            .await
                            .map_err(|direct_err| {
                                format!(
                                    "Request failed: {} (direct fallback: {})",
                                    format_error_chain(&proxy_err),
                                    format_error_chain(&direct_err)
                                )
                            })?;
                            (tuple, "Direct (Proxy Fallback)".to_string())
                        }
                        Err(e) => {
                            return Err(format!("Request failed: {}", format_error_chain(&e)));
                        }
                    }
                }
            };
            let ttfb_ms = send_start.elapsed().as_millis();
            Ok::<_, String>((
                response,
                final_url,
                redirected,
                redirect_cookies,
                proxy_used,
                dns_ms,
                dns_resolved_addr,
                ttfb_ms,
            ))
        } => resp_res
    };

    // Phase 2: Stream SSE chunks or read body
    let result = match head_result {
        Err(e) => Err(e),
        Ok((
            mut response,
            final_url,
            redirected,
            redirect_cookies,
            proxy_used,
            dns_ms,
            dns_resolved_addr,
            ttfb_ms,
        )) => {
            let http_version = format_http_version(response.version());
            let remote_addr = response
                .remote_addr()
                .map(|a| a.to_string())
                .or(dns_resolved_addr);
            let tls = final_url.starts_with("https://");

            let status = response.status().as_u16();
            let status_text = response
                .status()
                .canonical_reason()
                .unwrap_or("")
                .to_string();

            let resp_headers: Vec<(String, String)> = response
                .headers()
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
                .collect();

            let response_headers_bytes: usize = resp_headers
                .iter()
                .map(|(k, v)| k.len() + 2 + v.len() + 2)
                .sum();

            let content_type = response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();

            let is_sse = content_type.to_ascii_lowercase().contains("text/event-stream");
            let dl_start = Instant::now();

            if is_sse {
                let _ = app.emit(
                    "wepost:sse-start",
                    SseStartEvent {
                        request_id: req_key.clone(),
                        status,
                        status_text: status_text.clone(),
                        headers: resp_headers.clone(),
                        content_type: content_type.clone(),
                    },
                );

                let mut full_body = String::new();
                let mut total_bytes = 0usize;
                let mut stream_err: Option<String> = None;

                loop {
                    tokio::select! {
                        _ = &mut cancel_rx => {
                            // Gracefully stop SSE stream while preserving all received events
                            break;
                        }
                        chunk_res = response.chunk() => {
                            match chunk_res {
                                Ok(Some(chunk)) => {
                                    total_bytes += chunk.len();
                                    let text = String::from_utf8_lossy(&chunk).to_string();
                                    full_body.push_str(&text);
                                    let _ = app.emit(
                                        "wepost:sse-chunk",
                                        SseChunkEvent {
                                            request_id: req_key.clone(),
                                            chunk: text,
                                            elapsed_ms: start.elapsed().as_millis(),
                                        },
                                    );
                                }
                                Ok(None) => break,
                                Err(e) => {
                                    if full_body.is_empty() {
                                        stream_err = Some(format!(
                                            "SSE stream error: {}",
                                            format_error_chain(&e)
                                        ));
                                    }
                                    break;
                                }
                            }
                        }
                    }
                }

                if let Some(err) = stream_err {
                    Err(err)
                } else {
                    let download_ms = dl_start.elapsed().as_millis();
                    let total_ms = start.elapsed().as_millis();
                    let timeline = RequestTimeline {
                        prepare_ms,
                        dns_ms,
                        ttfb_ms,
                        download_ms,
                        total_ms,
                        http_version,
                        remote_addr,
                        proxy_used,
                        tls,
                        final_url,
                        redirected,
                        request_method: method_str,
                        request_url: payload.url,
                        request_headers: request_headers_echo,
                        request_body_preview,
                        request_body_bytes,
                        response_headers_bytes,
                    };

                    Ok(HttpResponsePayload {
                        status,
                        status_text,
                        duration_ms: total_ms,
                        size_bytes: total_bytes,
                        headers: resp_headers,
                        body: full_body,
                        content_type,
                        body_base64: None,
                        is_sse: true,
                        redirect_cookies,
                        timeline: Some(timeline),
                    })
                }
            } else {
                let bytes_res = tokio::select! {
                    _ = &mut cancel_rx => Err("Request cancelled".to_string()),
                    res = response.bytes() => res
                        .map_err(|e| format!("Failed to read response body: {}", format_error_chain(&e)))
                };

                bytes_res.map(|bytes| {
                    let download_ms = dl_start.elapsed().as_millis();
                    let duration_ms = start.elapsed().as_millis();
                    let size_bytes = bytes.len();

                    let is_image = content_type.to_ascii_lowercase().starts_with("image/");
                    let body_base64 = if is_image {
                        Some(encode_base64(&bytes))
                    } else {
                        None
                    };
                    let body = if is_image {
                        format!("[Binary image response: {}, {} bytes]", content_type, size_bytes)
                    } else {
                        String::from_utf8_lossy(&bytes).to_string()
                    };

                    let timeline = RequestTimeline {
                        prepare_ms,
                        dns_ms,
                        ttfb_ms,
                        download_ms,
                        total_ms: duration_ms,
                        http_version,
                        remote_addr,
                        proxy_used,
                        tls,
                        final_url,
                        redirected,
                        request_method: method_str,
                        request_url: payload.url,
                        request_headers: request_headers_echo,
                        request_body_preview,
                        request_body_bytes,
                        response_headers_bytes,
                    };

                    HttpResponsePayload {
                        status,
                        status_text,
                        duration_ms,
                        size_bytes,
                        headers: resp_headers,
                        body,
                        content_type,
                        body_base64,
                        is_sse: false,
                        redirect_cookies,
                        timeline: Some(timeline),
                    }
                })
            }
        }
    };

    {
        let mut inflight = state.inflight.lock().await;
        inflight.remove(&req_key);
    }

    result
}

#[tauri::command]
async fn cancel_http_request(state: State<'_, AppState>, request_id: String) -> Result<bool, String> {
    let mut inflight = state.inflight.lock().await;
    if let Some(tx) = inflight.remove(&request_id) {
        let _ = tx.send(());
        Ok(true)
    } else {
        Ok(false)
    }
}

async fn pick_folder_with_prompt(prompt: &'static str) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "try\nPOSIX path of (choose folder with prompt \"{}\")\non error number -128\n\"\"\nend try",
            prompt
        );
        let output = tokio::task::spawn_blocking(move || {
            std::process::Command::new("osascript")
                .args(["-e", &script])
                .output()
        })
        .await
        .map_err(|e| format!("Folder dialog task failed: {}", e))?
        .map_err(|e| format!("Failed to open folder dialog: {}", e))?;

        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            Ok(None)
        } else {
            Ok(Some(raw.trim_end_matches('/').to_string()))
        }
    }
    #[cfg(target_os = "windows")]
    {
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.FolderBrowserDialog; $f.Description = '{}'; if ($f.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $f.SelectedPath }}",
            prompt
        );
        let output = tokio::task::spawn_blocking(move || {
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps])
                .output()
        })
        .await
        .map_err(|e| format!("Folder dialog task failed: {}", e))?
        .map_err(|e| format!("Failed to open folder dialog: {}", e))?;

        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            Ok(None)
        } else {
            Ok(Some(raw))
        }
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let title = prompt.to_string();
        let output = tokio::task::spawn_blocking(move || {
            std::process::Command::new("zenity")
                .args(["--file-selection", "--directory", &format!("--title={}", title)])
                .output()
                .or_else(|_| {
                    std::process::Command::new("kdialog")
                        .args(["--getexistingdirectory", ".", "--title", &title])
                        .output()
                })
        })
        .await
        .map_err(|e| format!("Folder dialog task failed: {}", e))?
        .map_err(|e| format!("Failed to open folder dialog: {}", e))?;

        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            Ok(None)
        } else {
            Ok(Some(raw.trim_end_matches('/').to_string()))
        }
    }
}

#[tauri::command]
async fn pick_workspace_folder() -> Result<Option<String>, String> {
    pick_folder_with_prompt("Select WePost Workspace Folder").await
}

#[tauri::command]
async fn pick_bruno_folder() -> Result<Option<String>, String> {
    pick_folder_with_prompt("Select Bruno Collection Folder").await
}

#[tauri::command]
async fn import_bruno_folder(path: String) -> Result<BrunoImportResult, String> {
    tokio::task::spawn_blocking(move || import_bruno_folder_from_disk(&path))
        .await
        .map_err(|e| format!("Bruno import task failed: {}", e))?
}

#[tauri::command]
async fn pick_upload_file() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let output = tokio::task::spawn_blocking(|| {
            std::process::Command::new("osascript")
                .args([
                    "-e",
                    r#"try
                        POSIX path of (choose file with prompt "Select File to Upload")
                    on error number -128
                        ""
                    end try"#,
                ])
                .output()
        })
        .await
        .map_err(|e| format!("File dialog task failed: {}", e))?
        .map_err(|e| format!("Failed to open file dialog: {}", e))?;

        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            Ok(None)
        } else {
            Ok(Some(raw))
        }
    }
    #[cfg(target_os = "windows")]
    {
        let output = tokio::task::spawn_blocking(|| {
            std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.OpenFileDialog; if ($f.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $f.FileName }",
                ])
                .output()
        })
        .await
        .map_err(|e| format!("File dialog task failed: {}", e))?
        .map_err(|e| format!("Failed to open file dialog: {}", e))?;

        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            Ok(None)
        } else {
            Ok(Some(raw))
        }
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let output = tokio::task::spawn_blocking(|| {
            std::process::Command::new("zenity")
                .args(["--file-selection", "--title=Select File to Upload"])
                .output()
                .or_else(|_| {
                    std::process::Command::new("kdialog")
                        .args(["--getopenfilename", "."])
                        .output()
                })
        })
        .await
        .map_err(|e| format!("File dialog task failed: {}", e))?
        .map_err(|e| format!("Failed to open file dialog: {}", e))?;

        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            Ok(None)
        } else {
            Ok(Some(raw))
        }
    }
}

#[tauri::command]
async fn load_workspace(path: String) -> Result<WorkspaceSnapshot, String> {
    tokio::task::spawn_blocking(move || load_workspace_from_disk(&path))
        .await
        .map_err(|e| format!("Workspace load task failed: {}", e))?
}

#[tauri::command]
async fn save_workspace(
    path: String,
    nodes: Vec<TreeNodeDto>,
    envs: Vec<EnvConfigDto>,
) -> Result<WorkspaceSaveResult, String> {
    tokio::task::spawn_blocking(move || save_workspace_to_disk(&path, &nodes, &envs))
        .await
        .map_err(|e| format!("Workspace save task failed: {}", e))?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrpcRequestPayload {
    pub request_id: Option<String>,
    pub endpoint: String,
    pub full_method: String,
    pub tls: bool,
    pub metadata: HashMap<String, String>,
    pub frame_base64: String,
    pub timeout_ms: Option<u64>,
    pub connect_timeout_ms: Option<u64>,
    pub proxy_mode: Option<String>,
    pub proxy_url: Option<String>,
    pub no_proxy: Option<String>,
    pub verify_ssl: Option<bool>,
    pub client_cert_path: Option<String>,
    pub client_key_path: Option<String>,
    pub ca_cert_path: Option<String>,
    pub mtls_host_pattern: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GrpcFrameEvent {
    pub request_id: String,
    pub index: usize,
    pub frame_base64: String,
    pub size_bytes: usize,
    pub elapsed_ms: u128,
}

#[derive(Serialize)]
pub struct GrpcResponsePayload {
    pub http_status: u16,
    pub grpc_status: i32,
    pub grpc_message: String,
    pub duration_ms: u128,
    pub headers: Vec<(String, String)>,
    pub frame_base64: String,
    pub frames_base64: Vec<String>,
    pub size_bytes: usize,
    pub cancelled: bool,
}

fn decode_base64_str(input: &str) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.len() % 4 != 0 {
        return Err("Invalid base64 length".to_string());
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks(4) {
        let a = val(chunk[0]).ok_or("Invalid base64 char")?;
        let b = val(chunk[1]).ok_or("Invalid base64 char")?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2]).ok_or("Invalid base64 char")?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3]).ok_or("Invalid base64 char")?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

#[tauri::command]
async fn send_grpc_request(
    app: AppHandle,
    state: State<'_, AppState>,
    payload: GrpcRequestPayload,
) -> Result<GrpcResponsePayload, String> {
    let start = Instant::now();
    let verify_ssl = payload.verify_ssl.unwrap_or(false);
    let timeout: Option<Duration> = match payload.timeout_ms {
        Some(0) => None,
        Some(ms) => Some(Duration::from_millis(ms)),
        None => Some(Duration::from_millis(30_000)),
    };
    let connect_timeout_ms = payload.connect_timeout_ms.unwrap_or(5_000).clamp(1_000, 60_000);
    let connect_timeout = match timeout {
        Some(t) => Duration::from_millis(connect_timeout_ms).min(t),
        None => Duration::from_millis(connect_timeout_ms),
    };
    let frame_bytes = decode_base64_str(&payload.frame_base64)?;

    let raw_ep = payload.endpoint.trim();
    let (scheme, clean_host) = if let Some(rest) = raw_ep.strip_prefix("https://") {
        ("https", rest.trim_end_matches('/'))
    } else if let Some(rest) = raw_ep.strip_prefix("http://") {
        ("http", rest.trim_end_matches('/'))
    } else if payload.tls {
        ("https", raw_ep.trim_end_matches('/'))
    } else {
        ("http", raw_ep.trim_end_matches('/'))
    };

    let method_path = payload.full_method.trim().trim_start_matches('/');
    let url = format!("{}://{}/{}", scheme, clean_host, method_path);

    let mut builder = reqwest::Client::builder()
        .danger_accept_invalid_certs(!verify_ssl)
        .connect_timeout(connect_timeout);

    let requested_proxy = payload.proxy_mode.as_deref().unwrap_or("direct");
    let proxy_mode = if requested_proxy != "direct"
        && should_bypass_proxy(&url, payload.no_proxy.as_deref())
    {
        "direct"
    } else {
        requested_proxy
    };

    match proxy_mode {
        "direct" => {
            builder = builder.no_proxy();
        }
        "custom" => {
            if let Some(purl) = payload
                .proxy_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let proxy = reqwest::Proxy::all(purl)
                    .map_err(|e| format!("Invalid proxy URL: {}", e))?;
                builder = builder.proxy(proxy);
            }
        }
        _ => {
            // "auto": allow system proxy env vars
        }
    }

    if scheme == "http" {
        builder = builder.http2_prior_knowledge();
    }

    if should_attach_mtls(&url, payload.mtls_host_pattern.as_deref()) {
        if let Some(cert_file) = payload
            .client_cert_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let mut pem_bytes = fs::read(cert_file)
                .map_err(|e| format!("Failed to read client certificate '{}': {}", cert_file, e))?;
            if let Some(key_file) = payload
                .client_key_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let key_bytes = fs::read(key_file)
                    .map_err(|e| format!("Failed to read client private key '{}': {}", key_file, e))?;
                pem_bytes.push(b'\n');
                pem_bytes.extend_from_slice(&key_bytes);
            }
            let identity = reqwest::Identity::from_pem(&pem_bytes)
                .map_err(|e| format!("Invalid client PEM: {}", e))?;
            builder = builder.identity(identity);
        }

        if let Some(ca_file) = payload
            .ca_cert_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let ca_bytes = fs::read(ca_file)
                .map_err(|e| format!("Failed to read CA cert '{}': {}", ca_file, e))?;
            let cert = reqwest::Certificate::from_pem(&ca_bytes)
                .map_err(|e| format!("Invalid CA PEM: {}", e))?;
            builder = builder.add_root_certificate(cert);
        }
    }

    let client = builder
        .build()
        .map_err(|e| format!("Failed to build gRPC HTTP/2 client: {}", e))?;

    let mut header_map = build_sanitized_headers(&payload.metadata);
    header_map.insert(CONTENT_TYPE, HeaderValue::from_static("application/grpc"));
    header_map.insert(
        HeaderName::from_static("te"),
        HeaderValue::from_static("trailers"),
    );
    header_map.insert(
        HeaderName::from_static("user-agent"),
        HeaderValue::from_static(concat!("wepost-grpc/", env!("CARGO_PKG_VERSION"))),
    );

    let req_key = payload
        .request_id
        .unwrap_or_else(|| format!("grpc_{}", Instant::now().elapsed().as_nanos()));
    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
    {
        let mut inflight = state.inflight.lock().await;
        if let Some(prev) = inflight.insert(req_key.clone(), cancel_tx) {
            let _ = prev.send(());
        }
    }

    let mut grpc_req = client.post(&url).headers(header_map).body(frame_bytes);
    if let Some(t) = timeout {
        grpc_req = grpc_req.timeout(t);
    }

    let send_res = tokio::select! {
        _ = &mut cancel_rx => Err("gRPC request cancelled".to_string()),
        r = grpc_req.send() => r.map_err(|e| format!("gRPC request failed: {}", format_error_chain(&e)))
    };

    let result = match send_res {
        Err(e) => Err(e),
        Ok(mut resp) => {
            let http_status = resp.status().as_u16();
            let resp_headers: Vec<(String, String)> = resp
                .headers()
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
                .collect();

            let mut grpc_status: i32 = resp
                .headers()
                .get("grpc-status")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<i32>().ok())
                .unwrap_or(if http_status == 200 { 0 } else { 2 });

            let grpc_message = resp
                .headers()
                .get("grpc-message")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();

            let mut all_raw: Vec<u8> = Vec::new();
            let mut pending: Vec<u8> = Vec::new();
            let mut frames_base64: Vec<String> = Vec::new();
            let mut cancelled = false;
            let mut stream_err: Option<String> = None;

            loop {
                tokio::select! {
                    _ = &mut cancel_rx => {
                        cancelled = true;
                        if grpc_status == 0 {
                            grpc_status = 1; // CANCELLED
                        }
                        break;
                    }
                    chunk_res = resp.chunk() => {
                        match chunk_res {
                            Ok(Some(chunk)) => {
                                all_raw.extend_from_slice(&chunk);
                                pending.extend_from_slice(&chunk);

                                // Extract every complete 5-byte length-prefixed gRPC frame as it arrives
                                while pending.len() >= 5 {
                                    let frame_len = u32::from_be_bytes([
                                        pending[1], pending[2], pending[3], pending[4],
                                    ]) as usize;
                                    let total_frame = 5 + frame_len;
                                    if pending.len() < total_frame {
                                        break;
                                    }
                                    let frame_slice: Vec<u8> = pending.drain(..total_frame).collect();
                                    let b64 = encode_base64(&frame_slice);
                                    let idx = frames_base64.len();
                                    frames_base64.push(b64.clone());
                                    let _ = app.emit(
                                        "wepost:grpc-frame",
                                        GrpcFrameEvent {
                                            request_id: req_key.clone(),
                                            index: idx,
                                            frame_base64: b64,
                                            size_bytes: frame_len,
                                            elapsed_ms: start.elapsed().as_millis(),
                                        },
                                    );
                                }
                            }
                            Ok(None) => break,
                            Err(e) => {
                                if all_raw.is_empty() {
                                    stream_err = Some(format!(
                                        "Failed to read gRPC response stream: {}",
                                        format_error_chain(&e)
                                    ));
                                }
                                break;
                            }
                        }
                    }
                }
            }

            if let Some(err) = stream_err {
                Err(err)
            } else {
                let size_bytes = all_raw.len();
                let frame_base64 = encode_base64(&all_raw);
                let duration_ms = start.elapsed().as_millis();

                Ok(GrpcResponsePayload {
                    http_status,
                    grpc_status,
                    grpc_message,
                    duration_ms,
                    headers: resp_headers,
                    frame_base64,
                    frames_base64,
                    size_bytes,
                    cancelled,
                })
            }
        }
    };

    {
        let mut inflight = state.inflight.lock().await;
        inflight.remove(&req_key);
    }

    result
}

#[tauri::command]
async fn grpc_reflect_list(endpoint: String, tls: bool) -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(move || {
        let mut cmd = std::process::Command::new("grpcurl");
        if !tls {
            cmd.arg("-plaintext");
        }
        let clean_ep = endpoint
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/');
        cmd.arg(clean_ep).arg("list");

        let output = cmd.output().map_err(|_| {
            "Server Reflection requires `grpcurl` (install via `brew install grpcurl`), or load/paste a `.proto` file directly.".to_string()
        })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                "gRPC reflection failed".to_string()
            } else {
                stderr
            });
        }
        let services: Vec<String> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with("grpc.reflection."))
            .map(String::from)
            .collect();

        let mut methods: Vec<String> = Vec::new();
        for svc in &services {
            let mut mcmd = std::process::Command::new("grpcurl");
            if !tls {
                mcmd.arg("-plaintext");
            }
            if let Ok(mout) = mcmd.arg(clean_ep).arg("list").arg(svc).output() {
                if mout.status.success() {
                    for line in String::from_utf8_lossy(&mout.stdout).lines() {
                        let m = line.trim();
                        if !m.is_empty() {
                            if let Some(idx) = m.rfind('.') {
                                methods.push(format!("{}/{}", &m[..idx], &m[idx + 1..]));
                            } else {
                                methods.push(format!("{}/{}", svc, m));
                            }
                        }
                    }
                }
            }
        }
        Ok(if methods.is_empty() { services } else { methods })
    })
    .await
    .map_err(|e| format!("Reflection task failed: {}", e))?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_name: String,
    pub release_notes: String,
    pub html_url: String,
    pub published_at: String,
    pub platform: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended_asset_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended_asset_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended_asset_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checksums_url: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDownloadResult {
    pub saved_path: String,
    pub size_bytes: usize,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressEvent {
    pub stage: String, // "downloading" | "installing" | "restarting"
    pub downloaded_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    pub percent: u8,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInstallResult {
    pub restarted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_path: Option<String>,
}

const PUBLIC_RELEASE_REPO: &str = "MikoYeah/WePost";
const WEPOST_RELEASE_TAG_PREFIX: &str = "wepost-";

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

fn extract_wepost_release_version(tag: &str) -> Option<String> {
    let trimmed = tag.trim();
    let rest = if trimmed.len() > WEPOST_RELEASE_TAG_PREFIX.len()
        && trimmed[..WEPOST_RELEASE_TAG_PREFIX.len()]
            .eq_ignore_ascii_case(WEPOST_RELEASE_TAG_PREFIX)
    {
        &trimmed[WEPOST_RELEASE_TAG_PREFIX.len()..]
    } else if trimmed.starts_with(['v', 'V']) {
        trimmed
    } else {
        return None;
    };
    let ver = rest.trim_start_matches(['v', 'V']);
    if ver.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        Some(ver.to_string())
    } else {
        None
    }
}

fn pick_latest_wepost_release(releases: &[GithubRelease]) -> Option<(&GithubRelease, String)> {
    releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let ver = extract_wepost_release_version(&r.tag_name)?;
            Some((r, ver))
        })
        .max_by(|a, b| parse_semver_tuple(&a.1).cmp(&parse_semver_tuple(&b.1)))
}

fn strip_install_notes_section(text: &str) -> String {
    let mut out = Vec::new();
    let mut skipping = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("### 安装说明") || trimmed.starts_with("### Installation Notes") {
            skipping = true;
            continue;
        }
        if skipping && (trimmed.starts_with("## ") || trimmed.starts_with("### ")) {
            skipping = false;
        }
        if !skipping {
            out.push(line);
        }
    }
    out.join("\n").trim().to_string()
}

fn split_bilingual_body(body: &str) -> (String, Option<String>) {
    if let Some(en_pos) = body.find("## Release Notes (English)") {
        let zh_part = body[..en_pos]
            .trim()
            .trim_end_matches("---")
            .trim()
            .trim_start_matches("## 更新日志（中文）")
            .trim()
            .to_string();
        let en_part = body[en_pos..]
            .trim()
            .trim_start_matches("## Release Notes (English)")
            .trim()
            .to_string();
        (zh_part, if en_part.is_empty() { None } else { Some(en_part) })
    } else {
        (
            body.trim()
                .trim_start_matches("## 更新日志（中文）")
                .trim()
                .to_string(),
            None,
        )
    }
}

fn build_cumulative_release_notes(releases: &[GithubRelease], current_version: &str) -> String {
    let cur_tuple = parse_semver_tuple(current_version);
    let mut newer: Vec<(&GithubRelease, String)> = releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let ver = extract_wepost_release_version(&r.tag_name)?;
            if parse_semver_tuple(&ver) > cur_tuple {
                Some((r, ver))
            } else {
                None
            }
        })
        .collect();

    newer.sort_by(|a, b| parse_semver_tuple(&b.1).cmp(&parse_semver_tuple(&a.1)));

    if newer.is_empty() {
        return String::new();
    }
    if newer.len() == 1 {
        return newer[0].0.body.clone().unwrap_or_default();
    }

    let mut zh_blocks: Vec<String> = Vec::new();
    let mut en_blocks: Vec<String> = Vec::new();

    for (idx, (rel, ver)) in newer.iter().enumerate() {
        let raw_body = rel.body.as_deref().unwrap_or("").trim();
        if raw_body.is_empty() {
            continue;
        }
        let date_suffix = rel
            .published_at
            .as_deref()
            .and_then(|s| s.get(..10))
            .map(|d| format!(" ({})", d))
            .unwrap_or_default();
        let heading = format!("### v{}{}", ver, date_suffix);

        let (zh_raw, en_raw) = split_bilingual_body(raw_body);
        let zh_clean = if idx == 0 {
            zh_raw
        } else {
            strip_install_notes_section(&zh_raw)
        };
        if !zh_clean.is_empty() {
            zh_blocks.push(format!("{}\n{}", heading, zh_clean));
        }

        if let Some(en) = en_raw {
            let en_clean = if idx == 0 {
                en
            } else {
                strip_install_notes_section(&en)
            };
            if !en_clean.is_empty() {
                en_blocks.push(format!("{}\n{}", heading, en_clean));
            }
        }
    }

    let mut combined = String::new();
    if !zh_blocks.is_empty() {
        combined.push_str("## 更新日志（中文）\n\n");
        combined.push_str(&zh_blocks.join("\n\n"));
    }
    if !en_blocks.is_empty() {
        if !combined.is_empty() {
            combined.push_str("\n\n---\n\n");
        }
        combined.push_str("## Release Notes (English)\n\n");
        combined.push_str(&en_blocks.join("\n\n"));
    }
    combined
}

fn parse_semver_tuple(raw: &str) -> (u64, u64, u64) {
    let clean = raw
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap_or("0.0.0");
    let mut parts = clean.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn pick_platform_asset(assets: &[GithubAsset]) -> Option<&GithubAsset> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;

    let find_by = |pred: fn(&str) -> bool| assets.iter().find(|a| pred(&a.name.to_ascii_lowercase()));

    match (os, arch) {
        ("macos", "aarch64") => find_by(|n| n.ends_with(".dmg") && (n.contains("aarch64") || n.contains("arm64")))
            .or_else(|| find_by(|n| n.ends_with(".dmg"))),
        ("macos", _) => find_by(|n| n.ends_with(".dmg") && (n.contains("x64") || n.contains("x86_64")))
            .or_else(|| find_by(|n| n.ends_with(".dmg"))),
        ("windows", _) => find_by(|n| n.ends_with("-setup.exe"))
            .or_else(|| find_by(|n| n.ends_with(".msi")))
            .or_else(|| find_by(|n| n.ends_with(".exe"))),
        ("linux", _) => find_by(|n| n.ends_with(".appimage"))
            .or_else(|| find_by(|n| n.ends_with(".deb")))
            .or_else(|| find_by(|n| n.ends_with(".rpm"))),
        _ => assets.first(),
    }
}

fn build_update_http_client(
    proxy_mode: Option<&str>,
    proxy_url: Option<&str>,
) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(10))
        .connect_timeout(Duration::from_secs(10));

    match proxy_mode.unwrap_or("auto") {
        "direct" => {
            builder = builder.no_proxy();
        }
        "custom" => {
            let purl = proxy_url
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Custom proxy URL is empty".to_string())?;
            let proxy =
                reqwest::Proxy::all(purl).map_err(|e| format!("Invalid proxy URL: {}", e))?;
            builder = builder.proxy(proxy);
        }
        _ => {
            // "auto": use system proxy settings
        }
    }

    builder
        .build()
        .map_err(|e| format!("Failed to build update client: {}", e))
}

#[tauri::command]
async fn check_app_update(
    proxy_mode: Option<String>,
    proxy_url: Option<String>,
) -> Result<UpdateCheckResult, String> {
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let api_url = format!(
        "https://api.github.com/repos/{}/releases?per_page=30",
        PUBLIC_RELEASE_REPO
    );
    let mode = proxy_mode.as_deref().unwrap_or("auto");

    let send_get = |client: &reqwest::Client| {
        client
            .get(&api_url)
            .header("User-Agent", format!("WePost/{}", current_version))
            .header("Accept", "application/vnd.github+json")
            .timeout(Duration::from_secs(12))
            .send()
    };

    let client = build_update_http_client(Some(mode), proxy_url.as_deref())?;
    let resp = match send_get(&client).await {
        Ok(r) => r,
        Err(err) if mode == "auto" => {
            let direct = build_update_http_client(Some("direct"), None)?;
            send_get(&direct)
                .await
                .map_err(|d_err| format!("Update check failed: {} (direct: {})", err, d_err))?
        }
        Err(err) if mode == "direct" => {
            let sys_proxy = build_update_http_client(Some("auto"), None)?;
            send_get(&sys_proxy)
                .await
                .map_err(|p_err| format!("Update check failed: {} (system proxy: {})", err, p_err))?
        }
        Err(err) => return Err(format!("Update check failed: {}", format_error_chain(&err))),
    };

    if !resp.status().is_success() {
        return Err(format!("GitHub API returned HTTP {}", resp.status().as_u16()));
    }

    let text = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read release metadata: {}", e))?;
    let releases: Vec<GithubRelease> = serde_json::from_str(&text)
        .map_err(|e| format!("Failed to parse release metadata: {}", e))?;

    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let Some((release, latest_version)) = pick_latest_wepost_release(&releases) else {
        return Ok(UpdateCheckResult {
            current_version: current_version.clone(),
            latest_version: current_version.clone(),
            has_update: false,
            release_name: format!("WePost v{}", current_version),
            release_notes: String::new(),
            html_url: format!("https://github.com/{}/releases", PUBLIC_RELEASE_REPO),
            published_at: String::new(),
            platform,
            recommended_asset_name: None,
            recommended_asset_url: None,
            recommended_asset_size: None,
            checksums_url: None,
        });
    };

    let has_update = parse_semver_tuple(&latest_version) > parse_semver_tuple(&current_version);
    let picked = pick_platform_asset(&release.assets);
    let checksums_url = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .map(|a| a.browser_download_url.clone());
    let release_notes = if has_update {
        let cumulative = build_cumulative_release_notes(&releases, &current_version);
        if cumulative.is_empty() {
            release.body.clone().unwrap_or_default()
        } else {
            cumulative
        }
    } else {
        release.body.clone().unwrap_or_default()
    };

    Ok(UpdateCheckResult {
        current_version,
        latest_version: latest_version.clone(),
        has_update,
        release_name: release
            .name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("WePost v{}", latest_version)),
        release_notes,
        html_url: release.html_url.clone(),
        published_at: release.published_at.clone().unwrap_or_default(),
        platform,
        recommended_asset_name: picked.map(|a| a.name.clone()),
        recommended_asset_url: picked.map(|a| a.browser_download_url.clone()),
        recommended_asset_size: picked.map(|a| a.size),
        checksums_url,
    })
}

fn resolve_downloads_dir() -> Result<std::path::PathBuf, String> {
    #[cfg(target_os = "windows")]
    let home = std::env::var_os("USERPROFILE");
    #[cfg(not(target_os = "windows"))]
    let home = std::env::var_os("HOME");

    let base = home
        .map(std::path::PathBuf::from)
        .ok_or_else(|| "Could not determine user home directory".to_string())?;
    let downloads = base.join("Downloads");
    if downloads.is_dir() {
        Ok(downloads)
    } else {
        Ok(base)
    }
}

#[tauri::command]
async fn download_update_asset(
    url: String,
    filename: String,
    proxy_mode: Option<String>,
    proxy_url: Option<String>,
) -> Result<UpdateDownloadResult, String> {
    if !url.starts_with("https://") {
        return Err("Only HTTPS download URLs are permitted".to_string());
    }
    let safe_name = Path::new(&filename)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| "Invalid download filename".to_string())?;

    let mode = proxy_mode.as_deref().unwrap_or("auto");
    let client = build_update_http_client(Some(mode), proxy_url.as_deref())?;
    let send_dl = |c: &reqwest::Client| {
        c.get(&url)
            .header("User-Agent", format!("WePost/{}", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(180))
            .send()
    };

    let resp = match send_dl(&client).await {
        Ok(r) => r,
        Err(err) if mode == "auto" => {
            let direct = build_update_http_client(Some("direct"), None)?;
            send_dl(&direct)
                .await
                .map_err(|d_err| format!("Download failed: {} (direct: {})", err, d_err))?
        }
        Err(err) if mode == "direct" => {
            let sys_proxy = build_update_http_client(Some("auto"), None)?;
            send_dl(&sys_proxy)
                .await
                .map_err(|p_err| format!("Download failed: {} (system proxy: {})", err, p_err))?
        }
        Err(err) => return Err(format!("Download failed: {}", format_error_chain(&err))),
    };

    if !resp.status().is_success() {
        return Err(format!("Download failed with HTTP {}", resp.status().as_u16()));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed to read installer payload: {}", format_error_chain(&e)))?;
    let dest = resolve_downloads_dir()?.join(safe_name);
    fs::write(&dest, &bytes)
        .map_err(|e| format!("Failed to save installer to {}: {}", dest.display(), e))?;

    let saved_path = dest.to_string_lossy().to_string();
    let _ = reveal_in_finder(saved_path.clone()).await;

    Ok(UpdateDownloadResult {
        saved_path,
        size_bytes: bytes.len(),
    })
}

#[cfg(target_os = "macos")]
fn resolve_macos_app_bundle() -> std::path::PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.as_path();
        while let Some(parent) = cur.parent() {
            if parent
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("app"))
            {
                return parent.to_path_buf();
            }
            cur = parent;
        }
    }
    std::path::PathBuf::from("/Applications/WePost.app")
}

fn is_official_release_url(url: &str) -> bool {
    url.starts_with(&format!("https://github.com/{}/", PUBLIC_RELEASE_REPO))
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

fn parse_expected_sha256(checksums_text: &str, filename: &str) -> Option<String> {
    for line in checksums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name == filename && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

#[tauri::command]
async fn install_and_restart_update(
    app: AppHandle,
    url: String,
    filename: String,
    checksums_url: Option<String>,
    proxy_mode: Option<String>,
    proxy_url: Option<String>,
) -> Result<UpdateInstallResult, String> {
    if !is_official_release_url(&url) {
        return Err("Update URL must originate from official WePost GitHub Releases".to_string());
    }
    let safe_name = Path::new(&filename)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| "Invalid installer filename".to_string())?
        .to_string();

    let _ = app.emit(
        "wepost:update-progress",
        UpdateProgressEvent {
            stage: "downloading".to_string(),
            downloaded_bytes: 0,
            total_bytes: None,
            percent: 0,
        },
    );

    let mode = proxy_mode.as_deref().unwrap_or("auto");
    let client = build_update_http_client(Some(mode), proxy_url.as_deref())?;
    let send_dl = |c: &reqwest::Client| {
        c.get(&url)
            .header("User-Agent", format!("WePost/{}", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(300))
            .send()
    };

    let mut resp = match send_dl(&client).await {
        Ok(r) => r,
        Err(err) if mode == "auto" => {
            let direct = build_update_http_client(Some("direct"), None)?;
            send_dl(&direct)
                .await
                .map_err(|d_err| format!("Download failed: {} (direct: {})", err, d_err))?
        }
        Err(err) if mode == "direct" => {
            let sys_proxy = build_update_http_client(Some("auto"), None)?;
            send_dl(&sys_proxy)
                .await
                .map_err(|p_err| format!("Download failed: {} (system proxy: {})", err, p_err))?
        }
        Err(err) => return Err(format!("Download failed: {}", format_error_chain(&err))),
    };

    if !resp.status().is_success() {
        return Err(format!("Download failed with HTTP {}", resp.status().as_u16()));
    }

    let total_bytes = resp.content_length();
    let pid = std::process::id();
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let temp_installer = std::env::temp_dir().join(format!("wepost_upd_{}_{}_{}", pid, nonce, safe_name));

    let mut file = fs::File::create(&temp_installer)
        .map_err(|e| format!("Failed to create temporary update file: {}", e))?;
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();

    use sha2::{Digest, Sha256};
    use std::io::Write;
    let mut hasher = Sha256::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Download stream interrupted: {}", format_error_chain(&e)))?
    {
        file.write_all(&chunk)
            .map_err(|e| format!("Failed writing update file: {}", e))?;
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;
        if last_emit.elapsed() >= Duration::from_millis(90) {
            let percent = total_bytes
                .filter(|&t| t > 0)
                .map(|t| ((downloaded.saturating_mul(100)) / t).min(99) as u8)
                .unwrap_or(0);
            let _ = app.emit(
                "wepost:update-progress",
                UpdateProgressEvent {
                    stage: "downloading".to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes,
                    percent,
                },
            );
            last_emit = Instant::now();
        }
    }
    drop(file);

    if downloaded < 100_000 {
        let _ = fs::remove_file(&temp_installer);
        return Err("Downloaded installer appears incomplete or invalid".to_string());
    }

    if let Some(cs_url) = checksums_url.as_deref().filter(|u| is_official_release_url(u)) {
        if let Ok(cs_resp) = client
            .get(cs_url)
            .header("User-Agent", format!("WePost/{}", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(15))
            .send()
            .await
        {
            if cs_resp.status().is_success() {
                if let Ok(cs_text) = cs_resp.text().await {
                    if let Some(expected) = parse_expected_sha256(&cs_text, &safe_name) {
                        let actual: String = hasher
                            .finalize()
                            .iter()
                            .map(|b| format!("{:02x}", b))
                            .collect();
                        if actual != expected {
                            let _ = fs::remove_file(&temp_installer);
                            return Err(format!(
                                "Installer SHA-256 mismatch (expected {}, got {})",
                                &expected[..12],
                                &actual[..12]
                            ));
                        }
                    }
                }
            }
        }
    }

    let _ = app.emit(
        "wepost:update-progress",
        UpdateProgressEvent {
            stage: "installing".to_string(),
            downloaded_bytes: downloaded,
            total_bytes: Some(downloaded),
            percent: 100,
        },
    );

    #[cfg(target_os = "macos")]
    {
        let dmg_path = temp_installer.clone();
        let target_app = resolve_macos_app_bundle();
        let mount_dir = std::env::temp_dir().join(format!("wepost_mnt_{}_{}", pid, nonce));
        let staged_app = std::env::temp_dir().join(format!("WePost_staged_{}_{}.app", pid, nonce));

        let stage_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
            fs::create_dir_all(&mount_dir)
                .map_err(|e| format!("Failed to create mount point: {}", e))?;

            let attach = std::process::Command::new("hdiutil")
                .args([
                    "attach",
                    &dmg_path.to_string_lossy(),
                    "-nobrowse",
                    "-readonly",
                    "-mountpoint",
                    &mount_dir.to_string_lossy(),
                ])
                .output()
                .map_err(|e| format!("Failed to invoke hdiutil: {}", e))?;

            if !attach.status.success() {
                let _ = fs::remove_dir_all(&mount_dir);
                let _ = fs::remove_file(&dmg_path);
                return Err(format!(
                    "Failed to mount DMG: {}",
                    String::from_utf8_lossy(&attach.stderr).trim()
                ));
            }

            // Locate *.app bundle inside mounted DMG
            let mut found_app: Option<std::path::PathBuf> = None;
            if let Ok(entries) = fs::read_dir(&mount_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("app"))
                    {
                        found_app = Some(p);
                        break;
                    }
                }
            }

            let copy_result = match found_app {
                Some(src_app) => {
                    let _ = fs::remove_dir_all(&staged_app);
                    let ditto = std::process::Command::new("ditto")
                        .arg(&src_app)
                        .arg(&staged_app)
                        .output()
                        .map_err(|e| format!("Failed to stage app bundle: {}", e))?;
                    if !ditto.status.success() {
                        Err(format!(
                            "Failed to extract WePost.app: {}",
                            String::from_utf8_lossy(&ditto.stderr).trim()
                        ))
                    } else {
                        let _ = std::process::Command::new("xattr")
                            .args(["-cr", &staged_app.to_string_lossy()])
                            .output();
                        Ok(())
                    }
                }
                None => Err("Could not locate WePost.app inside downloaded DMG".to_string()),
            };

            let _ = std::process::Command::new("hdiutil")
                .args(["detach", &mount_dir.to_string_lossy(), "-force"])
                .output();
            let _ = fs::remove_dir_all(&mount_dir);
            let _ = fs::remove_file(&dmg_path);

            copy_result
        })
        .await
        .map_err(|e| format!("Install task failed: {}", e))?;

        stage_res?;

        let _ = app.emit(
            "wepost:update-progress",
            UpdateProgressEvent {
                stage: "restarting".to_string(),
                downloaded_bytes: downloaded,
                total_bytes: Some(downloaded),
                percent: 100,
            },
        );

        let staged_str = std::env::temp_dir()
            .join(format!("WePost_staged_{}_{}.app", pid, nonce))
            .to_string_lossy()
            .to_string();
        let target_str = target_app.to_string_lossy().to_string();

        let helper_script = r#"
PID="$1"
STAGED="$2"
TARGET="$3"
i=0
while kill -0 "$PID" 2>/dev/null && [ $i -lt 60 ]; do
  sleep 0.15
  i=$((i + 1))
done
if rm -rf "${TARGET}.bak" 2>/dev/null \
   && ([ ! -e "$TARGET" ] || mv "$TARGET" "${TARGET}.bak" 2>/dev/null) \
   && ditto "$STAGED" "$TARGET" 2>/dev/null; then
  rm -rf "$STAGED" "${TARGET}.bak" 2>/dev/null || true
  xattr -cr "$TARGET" 2>/dev/null || true
  open -n "$TARGET"
else
  if [ -e "${TARGET}.bak" ] && [ ! -e "$TARGET" ]; then
    mv "${TARGET}.bak" "$TARGET" 2>/dev/null || true
  fi
  osascript - "$STAGED" "$TARGET" <<'APPLESCRIPT' && open -n "$TARGET"
on run argv
  set stagedPath to quoted form of (item 1 of argv)
  set targetPath to quoted form of (item 2 of argv)
  set bakPath to quoted form of ((item 2 of argv) & ".bak")
  set cmd to "rm -rf " & bakPath & " && ([ ! -e " & targetPath & " ] || mv " & targetPath & " " & bakPath & ") && (ditto " & stagedPath & " " & targetPath & " || (([ ! -e " & targetPath & " ] && [ -e " & bakPath & " ] && mv " & bakPath & " " & targetPath & "); exit 1)) && rm -rf " & stagedPath & " " & bakPath & " && xattr -cr " & targetPath
  do shell script cmd with administrator privileges
end run
APPLESCRIPT
fi
"#;

        std::process::Command::new("sh")
            .args(["-c", helper_script, "wepost-updater", &pid.to_string(), &staged_str, &target_str])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to spawn updater helper: {}", e))?;

        let app_handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(220)).await;
            app_handle.exit(0);
        });

        return Ok(UpdateInstallResult {
            restarted: true,
            saved_path: None,
        });
    }

    #[cfg(target_os = "windows")]
    {
        let current_exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let installer_str = temp_installer.to_string_lossy().to_string();
        let is_msi = safe_name.to_ascii_lowercase().ends_with(".msi");

        let _ = app.emit(
            "wepost:update-progress",
            UpdateProgressEvent {
                stage: "restarting".to_string(),
                downloaded_bytes: downloaded,
                total_bytes: Some(downloaded),
                percent: 100,
            },
        );

        let ps_cmd = if is_msi {
            format!(
                "Wait-Process -Id {} -ErrorAction SilentlyContinue; Start-Process -FilePath 'msiexec.exe' -ArgumentList '/i','\"{}\"', '/passive' -Wait; Remove-Item -Force -ErrorAction SilentlyContinue '{}'; if (Test-Path '{}') {{ Start-Process -FilePath '{}' }}",
                pid, installer_str, installer_str, current_exe, current_exe
            )
        } else {
            format!(
                "Wait-Process -Id {} -ErrorAction SilentlyContinue; Start-Process -FilePath '{}' -ArgumentList '/S' -Wait; Remove-Item -Force -ErrorAction SilentlyContinue '{}'; if (Test-Path '{}') {{ Start-Process -FilePath '{}' }}",
                pid, installer_str, installer_str, current_exe, current_exe
            )
        };

        std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to launch Windows silent updater: {}", e))?;

        let app_handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(220)).await;
            app_handle.exit(0);
        });

        return Ok(UpdateInstallResult {
            restarted: true,
            saved_path: None,
        });
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let is_appimage = safe_name.to_ascii_lowercase().ends_with(".appimage");
        if is_appimage {
            if let Ok(appimage_path) = std::env::var("APPIMAGE") {
                if !appimage_path.trim().is_empty() {
                    let _ = std::process::Command::new("chmod")
                        .args(["+x", &temp_installer.to_string_lossy()])
                        .output();
                    let _ = app.emit(
                        "wepost:update-progress",
                        UpdateProgressEvent {
                            stage: "restarting".to_string(),
                            downloaded_bytes: downloaded,
                            total_bytes: Some(downloaded),
                            percent: 100,
                        },
                    );
                    let helper = r#"
PID="$1"; NEWF="$2"; TARGET="$3"
i=0
while kill -0 "$PID" 2>/dev/null && [ $i -lt 60 ]; do sleep 0.15; i=$((i+1)); done
mv -f "$NEWF" "$TARGET" && chmod +x "$TARGET" && nohup "$TARGET" >/dev/null 2>&1 &
"#;
                    std::process::Command::new("sh")
                        .args([
                            "-c",
                            helper,
                            "wepost-updater",
                            &pid.to_string(),
                            &temp_installer.to_string_lossy(),
                            &appimage_path,
                        ])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                        .map_err(|e| format!("Failed to launch AppImage updater: {}", e))?;

                    let app_handle = app.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(220)).await;
                        app_handle.exit(0);
                    });

                    return Ok(UpdateInstallResult {
                        restarted: true,
                        saved_path: None,
                    });
                }
            }
        }

        // Fallback for .deb / .rpm: save to Downloads and reveal
        let dest = resolve_downloads_dir()?.join(&safe_name);
        fs::copy(&temp_installer, &dest)
            .map_err(|e| format!("Failed to save installer to {}: {}", dest.display(), e))?;
        let _ = fs::remove_file(&temp_installer);
        let saved_path = dest.to_string_lossy().to_string();
        let _ = reveal_in_finder(saved_path.clone()).await;

        Ok(UpdateInstallResult {
            restarted: false,
            saved_path: Some(saved_path),
        })
    }
}

#[tauri::command]
async fn open_external_url(url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only http/https URLs can be opened".to_string());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {}", e))?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &url])
            .spawn()
            .map_err(|e| format!("Failed to open browser: {}", e))?;
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {}", e))?;
    }
    Ok(())
}

#[tauri::command]
async fn open_local_installer(path: String) -> Result<(), String> {
    let p = Path::new(&path);
    if !p.is_file() {
        return Err("Installer file not found".to_string());
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "dmg" | "exe" | "msi" | "appimage" | "deb" | "rpm") {
        return Err("Unsupported installer file type".to_string());
    }
    let downloads = resolve_downloads_dir()?;
    let canon_file = fs::canonicalize(p).map_err(|e| format!("Invalid installer path: {}", e))?;
    let canon_dl = fs::canonicalize(&downloads).unwrap_or(downloads);
    if !canon_file.starts_with(&canon_dl) {
        return Err("Installer must reside in the Downloads folder".to_string());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&canon_file)
            .spawn()
            .map_err(|e| format!("Failed to open installer: {}", e))?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &canon_file.to_string_lossy()])
            .spawn()
            .map_err(|e| format!("Failed to open installer: {}", e))?;
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&canon_file)
            .spawn()
            .map_err(|e| format!("Failed to open installer: {}", e))?;
    }
    Ok(())
}

#[tauri::command]
async fn reveal_in_finder(path: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let p = Path::new(&path);
        let mut cmd = std::process::Command::new("open");
        if p.is_file() {
            cmd.arg("-R").arg(&path);
        } else {
            cmd.arg(&path);
        }
        cmd.spawn()
            .map_err(|e| format!("Failed to open Finder: {}", e))?;
    }
    #[cfg(target_os = "windows")]
    {
        let p = Path::new(&path);
        let mut cmd = std::process::Command::new("explorer");
        if p.is_file() {
            cmd.arg(format!("/select,{}", path));
        } else {
            cmd.arg(&path);
        }
        cmd.spawn()
            .map_err(|e| format!("Failed to open Explorer: {}", e))?;
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let target = Path::new(&path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or(path);
        std::process::Command::new("xdg-open")
            .arg(&target)
            .spawn()
            .map_err(|e| format!("Failed to open file manager: {}", e))?;
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let proxy_client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(4))
        .pool_max_idle_per_host(8)
        .build()
        .expect("failed to build proxy reqwest client");

    let direct_client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(5))
        .pool_max_idle_per_host(8)
        .build()
        .expect("failed to build direct reqwest client");

    let state = AppState {
        proxy_client,
        direct_client,
        inflight: Arc::new(Mutex::new(HashMap::new())),
    };

    tauri::Builder::default()
        .manage(state)
        .manage(mock_server::MockServerState::default())
        .invoke_handler(tauri::generate_handler![
            send_http_request,
            cancel_http_request,
            send_grpc_request,
            grpc_reflect_list,
            check_app_update,
            download_update_asset,
            install_and_restart_update,
            open_local_installer,
            open_external_url,
            pick_workspace_folder,
            pick_bruno_folder,
            import_bruno_folder,
            pick_upload_file,
            load_workspace,
            save_workspace,
            reveal_in_finder,
            list_plugins,
            import_plugin,
            set_plugin_enabled,
            update_plugin_config,
            uninstall_plugin,
            pick_plugin_zip,
            pick_jar_files,
            execute_plugin_request,
            mock_server::start_mock_server,
            mock_server::update_mock_routes,
            mock_server::stop_mock_server,
            mock_server::get_mock_server_status,
            vela_migrate::detect_vela_data,
            vela_migrate::import_vela_data
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_proxy_and_mtls_host_matching() {
        let rules = Some("localhost, 127.0.0.1, ::1, *.local, .internal.corp");
        assert!(should_bypass_proxy("http://localhost:3000/api", rules));
        assert!(should_bypass_proxy("http://127.0.0.1:8080/health", rules));
        assert!(should_bypass_proxy("https://api.service.local/v1", rules));
        assert!(should_bypass_proxy("https://auth.internal.corp/login", rules));
        assert!(!should_bypass_proxy("https://api.github.com/repos", rules));

        assert!(should_attach_mtls("https://api.github.com", None));
        assert!(should_attach_mtls("https://api.github.com", Some("")));
        assert!(should_attach_mtls("https://pay.internal.corp/v1", Some("*.internal.corp")));
        assert!(!should_attach_mtls("https://api.github.com", Some("*.internal.corp")));
    }

    #[test]
    fn merges_redirect_cookies_properly() {
        let merged = merge_cookie_header(
            Some("theme=dark; sid=old"),
            &[
                "sid=new123; Path=/; HttpOnly".to_string(),
                "csrf=xyz; Secure".to_string(),
            ],
        );
        assert_eq!(merged.as_deref(), Some("theme=dark; sid=new123; csrf=xyz"));
    }

    #[test]
    fn filters_wepost_releases_from_repo() {
        assert_eq!(extract_wepost_release_version("wepost-v0.7.5").as_deref(), Some("0.7.5"));
        assert_eq!(extract_wepost_release_version("WePost-V1.2.3").as_deref(), Some("1.2.3"));
        assert_eq!(extract_wepost_release_version("v0.8.5").as_deref(), Some("0.8.5"));
        assert_eq!(extract_wepost_release_version("weshell-v1.0.0"), None);
        assert_eq!(extract_wepost_release_version("aether-v0.3.2"), None);
        assert_eq!(extract_wepost_release_version("wepost-latest"), None);

        let make_rel = |tag: &str, draft: bool, prerelease: bool| GithubRelease {
            tag_name: tag.to_string(),
            name: Some(tag.to_string()),
            body: None,
            html_url: format!("https://github.com/MikoYeah/WePost/releases/tag/{}", tag),
            published_at: None,
            draft,
            prerelease,
            assets: vec![],
        };

        let releases = vec![
            make_rel("weshell-v2.0.0", false, false),
            make_rel("aether-v1.0.0", false, false),
            make_rel("v0.8.0", true, false),
            make_rel("v0.9.0", false, true),
            make_rel("v0.7.4", false, false),
            make_rel("v0.7.6", false, false),
        ];
        let picked = pick_latest_wepost_release(&releases).expect("should pick wepost release");
        assert_eq!(picked.0.tag_name, "v0.7.6");
        assert_eq!(picked.1, "0.7.6");
    }

    #[test]
    fn aggregates_cumulative_release_notes_across_versions() {
        let make_rel = |tag: &str, body: &str| GithubRelease {
            tag_name: tag.to_string(),
            name: Some(tag.to_string()),
            body: Some(body.to_string()),
            html_url: format!("https://github.com/MikoYeah/WePost/releases/tag/{}", tag),
            published_at: Some("2026-12-16T03:00:00Z".to_string()),
            draft: false,
            prerelease: false,
            assets: vec![],
        };

        let releases = vec![
            make_rel("wepost-v0.8.2", "## 更新日志（中文）\n- 旧版本 0.8.2"),
            make_rel(
                "wepost-v0.8.3",
                "## 更新日志（中文）\n- 0.8.3 文档预览\n### 安装说明\n- 安装 0.8.3\n---\n## Release Notes (English)\n- 0.8.3 Docs preview",
            ),
            make_rel(
                "wepost-v0.8.4",
                "## 更新日志（中文）\n- 0.8.4 自定义背景\n### 安装说明\n- 安装 0.8.4\n---\n## Release Notes (English)\n- 0.8.4 Custom bg",
            ),
        ];

        let notes = build_cumulative_release_notes(&releases, "0.8.2");
        assert!(notes.contains("### v0.8.4 (2026-12-16)"));
        assert!(notes.contains("### v0.8.3 (2026-12-16)"));
        assert!(notes.contains("0.8.4 自定义背景"));
        assert!(notes.contains("0.8.3 文档预览"));
        assert!(notes.contains("0.8.4 Custom bg"));
        assert!(notes.contains("0.8.3 Docs preview"));
        assert!(!notes.contains("旧版本 0.8.2"));
        // Intermediate version install notes stripped, latest kept
        assert!(notes.contains("安装 0.8.4"));
        assert!(!notes.contains("安装 0.8.3"));
        // Newest version appears before older version
        assert!(notes.find("v0.8.4").unwrap() < notes.find("v0.8.3").unwrap());
    }
}

use crate::http_engine::execute_request_with_options;
use crate::model::{AppData, KVItem, TreeNode, WatermarkPluginPreset, WorkspaceRecord, new_id};
use crate::plugins::execute_plugin_node;
use crate::storage::{load_app_data, save_app_data};
use crate::vault::{is_sensitive_env_key, is_sensitive_header_name};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

const MAX_MCP_CONCURRENCY: usize = 32;
const MAX_MCP_REQUEST_BYTES: usize = 2 * 1024 * 1024;
const MCP_IO_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_CACHED_BODY_BYTES: usize = 256 * 1024;
const MAX_MCP_RETURN_BODY_BYTES: usize = 64 * 1024;

static MCP_RMW_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static MCP_TOKEN_CACHE: OnceLock<String> = OnceLock::new();

fn mcp_rmw_lock() -> &'static tokio::sync::Mutex<()> {
    MCP_RMW_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Returns the active Bearer token for the embedded HTTP MCP server.
/// Priority: `WEPOST_MCP_TOKEN` env var -> persisted `app_data_dir()/mcp.token` (0o600) -> auto-generated 256-bit hex token.
pub fn mcp_auth_token() -> String {
    if let Ok(env_tok) = std::env::var("WEPOST_MCP_TOKEN") {
        let trimmed = env_tok.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    MCP_TOKEN_CACHE
        .get_or_init(|| {
            let path = crate::storage::app_data_dir().join("mcp.token");
            if let Ok(existing) = std::fs::read_to_string(&path) {
                let t = existing.trim();
                if t.len() >= 32 {
                    return t.to_string();
                }
            }
            let generated = format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            );
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            if let Ok(mut f) = opts.open(&path) {
                use std::io::Write;
                let _ = f.write_all(generated.as_bytes());
                let _ = f.sync_all();
            }
            generated
        })
        .clone()
}

/// Snapshot of the latest HTTP / JRPC / gRPC response for a request, shared live with external AI via MCP.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedResponseSnapshot {
    pub req_id: String,
    pub req_name: String,
    pub method: String,
    pub url: String,
    pub status: u16,
    pub status_text: String,
    pub duration_ms: u128,
    pub size_bytes: usize,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub truncated: bool,
    pub timestamp_ms: u64,
    pub error: Option<String>,
    pub assertions: Vec<(String, bool, String)>,
    pub script_logs: Vec<String>,
}

/// Live UI mutation queued by an external AI via MCP so the running WePost window updates immediately.
#[derive(Clone, Debug)]
pub enum McpUiMutation {
    UpdateFieldNotes {
        req_id: String,
        notes: HashMap<String, String>,
        share_workspace: bool,
        replace: bool,
    },
    SetRequestScripts {
        req_id: String,
        pre_script: Option<String>,
        post_script: Option<String>,
    },
    SetRequestDocs {
        req_id: String,
        docs: String,
    },
    UpsertRequest {
        node: TreeNode,
        new_collection: Option<TreeNode>,
        open_in_tab: bool,
    },
    SetEnvVars {
        env_name: Option<String>,
        set_vars: HashMap<String, String>,
        delete_keys: Vec<String>,
    },
    SaveWatermarkPlugin {
        plugin: WatermarkPluginPreset,
        apply: bool,
        text: Option<String>,
        subtitle: Option<String>,
    },
    SyncExecutedResponse {
        snapshot: CachedResponseSnapshot,
    },
}

/// Thread-safe live bridge between the GPUI desktop app and the embedded Tokio MCP HTTP server.
pub struct McpBridge {
    active_ws_id: RwLock<String>,
    active_req_id: RwLock<Option<String>>,
    app_snapshot: RwLock<Option<Arc<AppData>>>,
    last_responses: RwLock<HashMap<String, CachedResponseSnapshot>>,
    latest_executed_req_id: RwLock<Option<String>>,
    pending_mutations: Mutex<Vec<McpUiMutation>>,
    wakeup_tx: Mutex<Option<tokio::sync::mpsc::UnboundedSender<()>>>,
}

impl Default for McpBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl McpBridge {
    pub fn new() -> Self {
        Self {
            active_ws_id: RwLock::new(String::new()),
            active_req_id: RwLock::new(None),
            app_snapshot: RwLock::new(None),
            last_responses: RwLock::new(HashMap::new()),
            latest_executed_req_id: RwLock::new(None),
            pending_mutations: Mutex::new(Vec::new()),
            wakeup_tx: Mutex::new(None),
        }
    }

    /// Sync the live in-memory `AppData` snapshot from the GPUI main thread so MCP
    /// reads never race with pending async disk writes or return stale on-disk data.
    pub fn sync_app_snapshot(&self, data: &AppData) {
        if let Ok(mut g) = self.app_snapshot.write() {
            *g = Some(Arc::new(data.clone()));
        }
    }

    /// Read the latest in-memory `AppData` snapshot synced by the GPUI app (if available).
    pub fn snapshot_app_data(&self) -> Option<Arc<AppData>> {
        self.app_snapshot.read().ok().and_then(|g| g.clone())
    }

    pub fn register_wakeup(&self, tx: tokio::sync::mpsc::UnboundedSender<()>) {
        if let Ok(mut g) = self.wakeup_tx.lock() {
            *g = Some(tx);
        }
    }

    pub fn set_active_context(&self, ws_id: String, req_id: Option<String>) {
        if let Ok(mut w) = self.active_ws_id.write() {
            *w = ws_id;
        }
        if let Ok(mut r) = self.active_req_id.write() {
            *r = req_id;
        }
    }

    pub fn active_req_id(&self) -> Option<String> {
        self.active_req_id.read().ok().and_then(|g| g.clone())
    }

    pub fn active_ws_id(&self) -> Option<String> {
        self.active_ws_id
            .read()
            .ok()
            .map(|g| g.clone())
            .filter(|s| !s.is_empty())
    }

    pub fn record_response(&self, mut snap: CachedResponseSnapshot) {
        if snap.body.len() > MAX_CACHED_BODY_BYTES {
            let mut cut = MAX_CACHED_BODY_BYTES;
            while cut > 0 && !snap.body.is_char_boundary(cut) {
                cut -= 1;
            }
            snap.body.truncate(cut);
            snap.truncated = true;
        }
        let rid = snap.req_id.clone();
        if let Ok(mut map) = self.last_responses.write() {
            map.insert(rid.clone(), snap);
            // Bound memory to 64 cached responses
            if map.len() > 64
                && let Some(oldest_key) = map
                    .iter()
                    .min_by_key(|(_, v)| v.timestamp_ms)
                    .map(|(k, _)| k.clone())
            {
                map.remove(&oldest_key);
            }
        }
        if let Ok(mut latest) = self.latest_executed_req_id.write() {
            *latest = Some(rid);
        }
    }

    pub fn get_response(&self, req_id: Option<&str>) -> Option<CachedResponseSnapshot> {
        let map = self.last_responses.read().ok()?;
        if let Some(id) = req_id.filter(|s| !s.trim().is_empty()) {
            return map.get(id).cloned();
        }
        if let Some(active) = self.active_req_id()
            && let Some(hit) = map.get(&active)
        {
            return Some(hit.clone());
        }
        if let Ok(latest) = self.latest_executed_req_id.read()
            && let Some(ref lid) = *latest
        {
            return map.get(lid).cloned();
        }
        None
    }

    pub fn push_mutation(&self, m: McpUiMutation) {
        if let Ok(mut q) = self.pending_mutations.lock() {
            q.push(m);
        }
        if let Ok(tx_g) = self.wakeup_tx.lock()
            && let Some(ref tx) = *tx_g
        {
            let _ = tx.send(());
        }
    }

    pub fn drain_mutations(&self) -> Vec<McpUiMutation> {
        if let Ok(mut q) = self.pending_mutations.lock() {
            std::mem::take(&mut *q)
        } else {
            Vec::new()
        }
    }
}

/// Shared SVG watermark sanitizer used by both UI and MCP `save_watermark_plugin`.
pub fn sanitize_custom_watermark_svg(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("SVG template is empty");
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.contains("<svg") || !lower.contains("</svg>") {
        return Err("Template must contain <svg>...</svg>");
    }
    for forbidden in [
        "<script",
        "javascript:",
        "<foreignobject",
        "<iframe",
        "<embed",
        "<object",
        "<use",
        "<animate",
        "<set",
        "xlink:href",
        "data:text/html",
        "url(",
        "href=\"http",
        "href='http",
    ] {
        if lower.contains(forbidden) {
            return Err("Unsafe SVG construct rejected");
        }
    }
    // Reject any `on<event>=` inline event handler attribute (e.g. `onload=`, `onfocus=`, `onbegin=`)
    let bytes = lower.as_bytes();
    for i in 0..bytes.len().saturating_sub(3) {
        if bytes[i] == b'o'
            && bytes[i + 1] == b'n'
            && (i == 0 || bytes[i - 1].is_ascii_whitespace() || bytes[i - 1] == b'/')
            && bytes[i + 2].is_ascii_alphabetic()
        {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                j += 1;
            }
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'=' {
                return Err("Unsafe SVG event handler rejected");
            }
        }
    }
    Ok(trimmed.to_string())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff: u8 = (a.len() != b.len()) as u8;
    let max_len = a.len().max(b.len());
    for i in 0..max_len {
        let ab = if i < a.len() { a[i] } else { 0 };
        let bb = if i < b.len() { b[i] } else { 0 };
        diff |= std::hint::black_box(ab ^ bb);
    }
    std::hint::black_box(diff) == 0
}

fn is_loopback_authority(authority: &str) -> bool {
    let auth = authority.trim();
    if auth.is_empty()
        || auth.contains('@')
        || auth.contains('/')
        || auth.contains('?')
        || auth.contains('#')
        || auth.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }

    if let Some(rest) = auth.strip_prefix('[') {
        let Some((host_v6, after)) = rest.split_once(']') else {
            return false;
        };
        if host_v6 != "::1" {
            return false;
        }
        if after.is_empty() {
            return true;
        }
        return after
            .strip_prefix(':')
            .is_some_and(|p| !p.is_empty() && p.parse::<u16>().is_ok());
    }

    let (host, port_opt) = match auth.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (auth, None),
    };
    if let Some(port_str) = port_opt
        && (port_str.is_empty() || port_str.parse::<u16>().is_err())
    {
        return false;
    }
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1"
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
    is_loopback_authority(rest)
}

fn decode_chunked_body(data: &[u8], max_bytes: usize) -> Result<Option<Vec<u8>>, &'static str> {
    let mut out = Vec::new();
    let mut pos = 0;
    loop {
        let Some(rel_crlf) = data[pos..].windows(2).position(|w| w == b"\r\n") else {
            return Ok(None);
        };
        let size_line =
            std::str::from_utf8(&data[pos..pos + rel_crlf]).map_err(|_| "invalid chunk size")?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_size =
            usize::from_str_radix(size_hex, 16).map_err(|_| "invalid chunk size hex")?;
        pos += rel_crlf + 2;

        if chunk_size == 0 {
            if data[pos..].starts_with(b"\r\n") {
                return Ok(Some(out));
            }
            if data[pos..].windows(4).any(|w| w == b"\r\n\r\n") {
                return Ok(Some(out));
            }
            return Ok(None);
        }

        if out.len().saturating_add(chunk_size) > max_bytes {
            return Err("payload too large");
        }
        if data.len() < pos + chunk_size + 2 {
            return Ok(None);
        }
        out.extend_from_slice(&data[pos..pos + chunk_size]);
        if &data[pos + chunk_size..pos + chunk_size + 2] != b"\r\n" {
            return Err("missing chunk CRLF");
        }
        pos += chunk_size + 2;
    }
}

fn redact_request_for_mcp(node: &TreeNode) -> TreeNode {
    let mut clean = node.clone();
    if let Some(auth) = clean.auth.as_mut() {
        if let Some(t) = auth.token.as_mut()
            && !t.trim().is_empty()
        {
            *t = "[REDACTED]".to_string();
        }
        if let Some(p) = auth.password.as_mut()
            && !p.trim().is_empty()
        {
            *p = "[REDACTED]".to_string();
        }
        if let Some(v) = auth.api_key_value.as_mut()
            && !v.trim().is_empty()
        {
            *v = "[REDACTED]".to_string();
        }
        if let Some(s) = auth.oauth2_client_secret.as_mut()
            && !s.trim().is_empty()
        {
            *s = "[REDACTED]".to_string();
        }
    }
    for h in &mut clean.headers {
        if is_sensitive_header_name(&h.key) && !h.value.trim().is_empty() {
            h.value = "[REDACTED]".to_string();
        }
    }
    clean
}

fn redact_response_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(k, v)| {
            if is_sensitive_header_name(k) && !v.trim().is_empty() {
                (k.clone(), "[REDACTED]".to_string())
            } else {
                (k.clone(), v.clone())
            }
        })
        .collect()
}

fn redact_env_vars(vars: &HashMap<String, String>) -> HashMap<String, String> {
    vars.iter()
        .map(|(k, v)| {
            if is_sensitive_env_key(k) && !v.trim().is_empty() {
                (k.clone(), "[REDACTED]".to_string())
            } else {
                (k.clone(), v.clone())
            }
        })
        .collect()
}

fn find_active_ws_idx(data: &AppData, bridge: &McpBridge) -> Option<usize> {
    let target_id = bridge
        .active_ws_id()
        .unwrap_or_else(|| data.active_workspace_id.clone());
    data.workspaces
        .iter()
        .position(|w| w.id == target_id)
        .or_else(|| (!data.workspaces.is_empty()).then_some(0))
}

fn resolve_target_req_id(args: &Value, bridge: &McpBridge, ws: &WorkspaceRecord) -> Option<String> {
    if let Some(id) = args
        .get("id")
        .or_else(|| args.get("req_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(id.to_string());
    }
    if let Some(active) = bridge.active_req_id()
        && ws.nodes.iter().any(|n| n.id == active && n.is_request())
    {
        return Some(active);
    }
    ws.nodes
        .iter()
        .find(|n| n.is_request())
        .map(|n| n.id.clone())
}

fn node_folder_path(ws: &WorkspaceRecord, node_id: &str) -> String {
    let map: HashMap<&str, &TreeNode> = ws.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut parts = Vec::new();
    let mut cur = map.get(node_id).and_then(|n| n.parent_id.as_deref());
    let mut guard = 0;
    while let Some(pid) = cur {
        guard += 1;
        if guard > 32 {
            break;
        }
        if let Some(p) = map.get(pid) {
            parts.push(p.name.clone());
            cur = p.parent_id.as_deref();
        } else {
            break;
        }
    }
    parts.reverse();
    parts.join(" / ")
}

async fn write_http_response(
    stream: &mut tokio::net::TcpStream,
    status: &str,
    extra_headers: &str,
    body: &str,
) {
    let http = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = tokio::time::timeout(MCP_IO_TIMEOUT, stream.write_all(http.as_bytes())).await;
}

/// Built-in local MCP Server (JSON-RPC 2.0 over HTTP on `127.0.0.1:<port>`).
/// Exposes 12 deep read/write tools bridged live into the running WePost desktop UI.
pub async fn run_mcp_http_server(
    port: u16,
    running: Arc<AtomicBool>,
    bridge: Arc<McpBridge>,
) -> Result<(), String> {
    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr)
        .await
        .map_err(|e| format!("MCP Server 监听 {addr} 失败: {e}"))?;
    let semaphore = Arc::new(Semaphore::new(MAX_MCP_CONCURRENCY));

    while running.load(Ordering::Relaxed) {
        let accept = tokio::time::timeout(Duration::from_millis(500), listener.accept()).await;
        let Ok(Ok((mut stream, _))) = accept else {
            continue;
        };

        let Ok(permit) = semaphore.clone().try_acquire_owned() else {
            write_http_response(
                &mut stream,
                "503 Service Unavailable",
                "",
                r#"{"error":"Too many concurrent MCP connections"}"#,
            )
            .await;
            continue;
        };

        let bridge_req = Arc::clone(&bridge);
        tokio::spawn(async move {
            let _permit = permit;
            let mut raw_bytes: Vec<u8> = Vec::new();
            let mut tmp = [0u8; 8192];
            let mut method = String::new();
            let mut content_length: Option<usize> = None;
            let mut is_chunked = false;
            let mut header_end: Option<usize> = None;
            let mut origin_hdr: Option<String> = None;
            let mut host_hdr: Option<String> = None;
            let mut auth_hdr: Option<String> = None;
            let mut token_hdr: Option<String> = None;
            let mut payload_too_large = false;
            let mut decoded_chunked: Option<Vec<u8>> = None;

            let read_deadline = tokio::time::Instant::now() + MCP_IO_TIMEOUT;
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
                raw_bytes.extend_from_slice(&tmp[..n]);

                if raw_bytes.len() > MAX_MCP_REQUEST_BYTES {
                    payload_too_large = true;
                    break;
                }

                if header_end.is_none()
                    && let Some(pos) = raw_bytes.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    header_end = Some(pos + 4);
                    let hdr_str = String::from_utf8_lossy(&raw_bytes[..pos]);
                    let mut lines = hdr_str.lines();
                    if let Some(first) = lines.next() {
                        method = first
                            .split_whitespace()
                            .next()
                            .unwrap_or("GET")
                            .to_ascii_uppercase();
                    }
                    for line in lines {
                        if let Some((k, v)) = line.split_once(':') {
                            let kl = k.trim();
                            let val = v.trim();
                            if kl.eq_ignore_ascii_case("content-length") {
                                content_length = val.parse::<usize>().ok();
                            } else if kl.eq_ignore_ascii_case("transfer-encoding") {
                                is_chunked = val
                                    .split(',')
                                    .any(|p| p.trim().eq_ignore_ascii_case("chunked"));
                            } else if kl.eq_ignore_ascii_case("origin") {
                                origin_hdr = Some(val.to_string());
                            } else if kl.eq_ignore_ascii_case("host") {
                                host_hdr = Some(val.to_string());
                            } else if kl.eq_ignore_ascii_case("authorization") {
                                auth_hdr = Some(val.to_string());
                            } else if kl.eq_ignore_ascii_case("x-wepost-token") {
                                token_hdr = Some(val.to_string());
                            }
                        }
                    }
                    if let Some(cl) = content_length
                        && cl > MAX_MCP_REQUEST_BYTES
                    {
                        payload_too_large = true;
                        break;
                    }
                }

                if let Some(he) = header_end {
                    if is_chunked {
                        match decode_chunked_body(&raw_bytes[he..], MAX_MCP_REQUEST_BYTES) {
                            Ok(Some(decoded)) => {
                                decoded_chunked = Some(decoded);
                                break;
                            }
                            Ok(None) => {}
                            Err("payload too large") => {
                                payload_too_large = true;
                                break;
                            }
                            Err(_) => {
                                write_http_response(
                                    &mut stream,
                                    "400 Bad Request",
                                    "",
                                    r#"{"error":"Malformed chunked request body"}"#,
                                )
                                .await;
                                return;
                            }
                        }
                    } else {
                        let target = content_length.unwrap_or(0);
                        if raw_bytes.len() >= he.saturating_add(target) {
                            break;
                        }
                    }
                }
            }

            if payload_too_large {
                write_http_response(
                    &mut stream,
                    "413 Payload Too Large",
                    "",
                    r#"{"error":"Request payload exceeds 2 MB limit"}"#,
                )
                .await;
                return;
            }
            if raw_bytes.is_empty() || header_end.is_none() {
                return;
            }

            // Strict Host header validation (required to block DNS rebinding & HTTP/1.0 Host omission)
            match host_hdr.as_deref() {
                Some(host) if is_loopback_authority(host) => {}
                _ => {
                    write_http_response(
                        &mut stream,
                        "403 Forbidden",
                        "",
                        r#"{"error":"Missing or forbidden Host header"}"#,
                    )
                    .await;
                    return;
                }
            }

            // Reject browser cross-origin requests by default (prevents arbitrary localhost web pages from calling MCP).
            // Only explicitly allow origins listed in WEPOST_MCP_ALLOW_ORIGINS.
            let cors_header = match origin_hdr.as_deref() {
                Some(orig) => {
                    let allowed_list =
                        std::env::var("WEPOST_MCP_ALLOW_ORIGINS").unwrap_or_default();
                    let explicitly_allowed = is_loopback_origin(orig)
                        && allowed_list
                            .split(',')
                            .map(str::trim)
                            .any(|a| !a.is_empty() && a.eq_ignore_ascii_case(orig));
                    if explicitly_allowed {
                        format!("Access-Control-Allow-Origin: {orig}\r\nVary: Origin\r\n")
                    } else {
                        write_http_response(
                            &mut stream,
                            "403 Forbidden",
                            "",
                            r#"{"error":"Forbidden cross-origin request to local MCP server"}"#,
                        )
                        .await;
                        return;
                    }
                }
                None => String::new(),
            };

            if method == "OPTIONS" {
                let preflight = format!(
                    "HTTP/1.1 204 No Content\r\n{cors_header}Access-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization, X-WePost-Token\r\nAccess-Control-Max-Age: 600\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ =
                    tokio::time::timeout(MCP_IO_TIMEOUT, stream.write_all(preflight.as_bytes()))
                        .await;
                return;
            }

            // Require Bearer / X-WePost-Token authentication by default unless WEPOST_MCP_ALLOW_UNAUTH=1
            let allow_unauth = std::env::var("WEPOST_MCP_ALLOW_UNAUTH")
                .ok()
                .is_some_and(|v| v.trim() == "1" || v.eq_ignore_ascii_case("true"));
            if !allow_unauth {
                let expected = mcp_auth_token();
                let expected_bytes = expected.as_bytes();
                let bearer_ok = auth_hdr
                    .as_deref()
                    .and_then(|v| {
                        let t = v.trim();
                        if t.to_ascii_lowercase().starts_with("bearer ") {
                            Some(t[7..].trim())
                        } else {
                            None
                        }
                    })
                    .is_some_and(|t| constant_time_eq(t.as_bytes(), expected_bytes));
                let header_ok = token_hdr
                    .as_deref()
                    .is_some_and(|t| constant_time_eq(t.trim().as_bytes(), expected_bytes));
                if !bearer_ok && !header_ok {
                    write_http_response(
                        &mut stream,
                        "401 Unauthorized",
                        &cors_header,
                        r#"{"error":"Unauthorized: provide Authorization: Bearer <token> or X-WePost-Token"}"#,
                    )
                    .await;
                    return;
                }
            }

            let body = if let Some(decoded) = decoded_chunked {
                String::from_utf8_lossy(&decoded).trim().to_string()
            } else if let Some(he) = header_end {
                let end = match content_length {
                    Some(cl) => raw_bytes.len().min(he.saturating_add(cl)),
                    None => raw_bytes.len(),
                };
                String::from_utf8_lossy(&raw_bytes[he..end])
                    .trim()
                    .to_string()
            } else {
                String::new()
            };

            if body.is_empty() {
                let info = json!({
                    "name": "WePost MCP Server",
                    "version": env!("CARGO_PKG_VERSION"),
                    "protocol": "mcp-jsonrpc-2.0",
                    "tools": [
                        "get_active_context",
                        "get_workspace_overview",
                        "list_requests",
                        "get_request",
                        "execute_request",
                        "get_last_response",
                        "update_field_notes",
                        "set_request_scripts",
                        "set_request_docs",
                        "upsert_request",
                        "manage_env_vars",
                        "save_watermark_plugin"
                    ]
                })
                .to_string();
                write_http_response(&mut stream, "200 OK", &cors_header, &info).await;
                return;
            }

            match handle_jsonrpc(&body, &bridge_req).await {
                JsonRpcOutcome::Accepted => {
                    let resp = format!(
                        "HTTP/1.1 202 Accepted\r\n{cors_header}Content-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = tokio::time::timeout(MCP_IO_TIMEOUT, stream.write_all(resp.as_bytes()))
                        .await;
                }
                JsonRpcOutcome::Response(resp_json) => {
                    let resp_str = resp_json.to_string();
                    write_http_response(&mut stream, "200 OK", &cors_header, &resp_str).await;
                }
            }
        });
    }
    Ok(())
}

enum JsonRpcOutcome {
    Accepted,
    Response(Value),
}

fn mcp_tools_schema() -> Value {
    json!([
        {
            "name": "get_active_context",
            "description": "Get the currently open WePost workspace, active environment (sensitive values redacted), currently focused request tab, and whether a response is cached. Always call this first when the user refers to 'the current request' / '当前接口'.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "get_workspace_overview",
            "description": "Get a compact overview of the active WePost workspace: collections, folders, request counts, environments, installed protocol plugins, and watermark configuration.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "list_requests",
            "description": "List saved API requests in the active WePost workspace with folder path, method, and URL. Supports optional `query` and `collection` filters.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Case-insensitive filter matched against name, URL, or folder path." },
                    "collection": { "type": "string", "description": "Optional collection/folder name filter." },
                    "limit": { "type": "integer", "description": "Max items to return (default 100, max 300)." }
                }
            }
        },
        {
            "name": "get_request",
            "description": "Get full details of a WePost request (sensitive auth tokens & headers redacted). Omit `id` to inspect the currently active request in WePost.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Optional request ID. Defaults to the currently active request." }
                }
            }
        },
        {
            "name": "execute_request",
            "description": "Execute a saved WePost HTTP or JRPC/plugin request using the active environment, cache the response live into WePost, and return status, duration, headers, and formatted body.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Optional request ID. Defaults to the currently active request." }
                }
            }
        },
        {
            "name": "get_last_response",
            "description": "Get the most recent cached response (status, duration, headers, formatted body, assertions, script logs, or error) for debugging or writing field notes/assertions. Omit `id` to read the active request's (or most recently executed) response.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Optional request ID. Defaults to active or most recently executed request." }
                }
            }
        },
        {
            "name": "update_field_notes",
            "description": "Batch-add or update inline JSON response field comments (e.g. {\"orderNo\": \"订单编号\", \"status\": \"状态码\"}) for a request and immediately refresh the live WePost UI. Omit `id` to target the currently active request.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Optional request ID. Defaults to the currently active request." },
                    "notes": {
                        "type": "object",
                        "additionalProperties": { "type": "string" },
                        "description": "Map of JSON field names to concise human-readable descriptions."
                    },
                    "share_workspace": { "type": "boolean", "description": "Also merge notes into workspace shared_field_notes so other requests reuse them (default false)." },
                    "replace": { "type": "boolean", "description": "If true, replace existing notes instead of merging (default false)." }
                },
                "required": ["notes"]
            }
        },
        {
            "name": "set_request_scripts",
            "description": "Write or update Rhai pre-request and/or post-response scripts for a request and immediately reflect them in WePost UI. Built-in Rhai helpers: getEnv(k), setEnv(k, v), md5(s), sha256(s), hmacSha256(key, msg), rsaEncryptNoPadding(plain, modHex, expHex [, reverseBytes]), rsaEncryptJs(plain, modHex, expHex), sm4EncryptEcb(plain, keyHex), oaSm4Encrypt(plain, ottId, ottToken), base64Encode(s), base64Decode(s), uuid(), timestamp(), log(msg), assertStatus(code), assertJsonPath(path, expected), extractJsonPath(path, envKey), jsonPath(path).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Optional request ID. Defaults to the currently active request." },
                    "pre_script": { "type": "string", "description": "Rhai script executed before sending the request (e.g. signing, nonce, timestamp)." },
                    "post_script": { "type": "string", "description": "Rhai script executed after response arrives (e.g. assertStatus(200), extractJsonPath)." }
                }
            }
        },
        {
            "name": "set_request_docs",
            "description": "Write or update Markdown API documentation for a request and immediately refresh WePost UI.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Optional request ID. Defaults to the currently active request." },
                    "docs": { "type": "string", "description": "Markdown documentation content." }
                },
                "required": ["docs"]
            }
        },
        {
            "name": "upsert_request",
            "description": "Create a new API request (or update an existing one by `id`) directly from API docs, specs, or natural language, and open it live in WePost.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Existing request ID to update; omit to create a new request." },
                    "name": { "type": "string", "description": "Display name of the request." },
                    "method": { "type": "string", "description": "HTTP/protocol method: GET, POST, PUT, DELETE, PATCH, GQL, GRPC, WS, SSE, or PLUGIN." },
                    "url": { "type": "string", "description": "Request URL (supports {{envVar}} templates)." },
                    "collection_name": { "type": "string", "description": "Target collection name (auto-created if it doesn't exist)." },
                    "parent_id": { "type": "string", "description": "Optional parent collection/folder ID." },
                    "headers": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "key": { "type": "string" },
                                "value": { "type": "string" },
                                "enabled": { "type": "boolean" },
                                "description": { "type": "string" }
                            },
                            "required": ["key", "value"]
                        }
                    },
                    "params": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "key": { "type": "string" },
                                "value": { "type": "string" },
                                "enabled": { "type": "boolean" },
                                "description": { "type": "string" }
                            },
                            "required": ["key", "value"]
                        }
                    },
                    "body": { "type": "string" },
                    "body_type": { "type": "string", "description": "none, json, xml, text, form-data, or urlencoded." },
                    "form_params": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "key": { "type": "string" },
                                "value": { "type": "string" },
                                "enabled": { "type": "boolean" },
                                "description": { "type": "string" }
                            },
                            "required": ["key", "value"]
                        }
                    },
                    "plugin_protocol": { "type": "string" },
                    "plugin_payload": { "type": "object" },
                    "pre_script": { "type": "string" },
                    "post_script": { "type": "string" },
                    "docs": { "type": "string" },
                    "response_notes": {
                        "type": "object",
                        "additionalProperties": { "type": "string" }
                    },
                    "open_in_tab": { "type": "boolean", "description": "Immediately open & focus this request in WePost UI (default true)." }
                },
                "required": ["name", "url"]
            }
        },
        {
            "name": "manage_env_vars",
            "description": "List environments (sensitive values redacted) or set/delete environment variables in the active or named environment, live-synced to WePost UI.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "env_name": { "type": "string", "description": "Optional environment name; defaults to active environment." },
                    "set_vars": {
                        "type": "object",
                        "additionalProperties": { "type": "string" },
                        "description": "Variables to create or update."
                    },
                    "delete_keys": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Variable keys to remove."
                    }
                }
            }
        },
        {
            "name": "save_watermark_plugin",
            "description": "Create or update a custom SVG watermark style plugin in WePost and optionally apply it live right away. Must be valid <svg xmlns=\"http://www.w3.org/2000/svg\" width=\"...\" height=\"...\" viewBox=\"...\">...</svg> with no <script>, event handlers, <foreignObject>, or external URLs. Supported template placeholders: {{text}}, {{subtitle}}, {{env}}, {{date}}, {{time}}, {{workspace}}, {{version}}, {{angle}}.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Display name of the watermark style plugin." },
                    "description": { "type": "string", "description": "Short description of the visual style." },
                    "svg_template": { "type": "string", "description": "Complete safe SVG tile markup." },
                    "apply": { "type": "boolean", "description": "Immediately activate and apply this watermark on the live WePost canvas (default true)." },
                    "text": { "type": "string", "description": "Optional main watermark text to set alongside applying." },
                    "subtitle": { "type": "string", "description": "Optional subtitle text to set alongside applying." }
                },
                "required": ["name", "svg_template"]
            }
        }
    ])
}

fn parse_kv_array(val: Option<&Value>) -> Vec<KVItem> {
    let Some(arr) = val.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let key = item.get("key")?.as_str()?.trim();
            if key.is_empty() {
                return None;
            }
            Some(KVItem {
                id: new_id(),
                key: key.to_string(),
                value: item
                    .get("value")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                enabled: item
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                description: item
                    .get("description")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
            })
        })
        .collect()
}

async fn handle_jsonrpc(body: &str, bridge: &Arc<McpBridge>) -> JsonRpcOutcome {
    let Ok(req) = serde_json::from_str::<Value>(body) else {
        return JsonRpcOutcome::Response(
            json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
        );
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");

    match method {
        "notifications/initialized" => JsonRpcOutcome::Accepted,
        "ping" => JsonRpcOutcome::Response(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        })),
        "initialize" => JsonRpcOutcome::Response(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "serverInfo": { "name": "WePost", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": {
                    "tools": {},
                    "resources": {},
                    "prompts": {}
                }
            }
        })),
        "tools/list" => JsonRpcOutcome::Response(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": mcp_tools_schema()
            }
        })),
        "resources/list" => JsonRpcOutcome::Response(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "resources": [
                    {
                        "uri": "wepost://workspace/overview",
                        "name": "Active Workspace Overview",
                        "description": "Collections, folders, endpoints and environments in the active WePost workspace",
                        "mimeType": "application/json"
                    },
                    {
                        "uri": "wepost://workspace/field-notes",
                        "name": "Workspace Shared Field Dictionary",
                        "description": "Shared JSON response field comments across the active workspace",
                        "mimeType": "application/json"
                    },
                    {
                        "uri": "wepost://workspace/environments",
                        "name": "Workspace Environments (Redacted)",
                        "description": "Environments and variables with sensitive keys redacted",
                        "mimeType": "application/json"
                    }
                ]
            }
        })),
        "resources/read" => {
            let uri = req
                .get("params")
                .and_then(|p| p.get("uri"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let data = if let Some(snap) = bridge.snapshot_app_data() {
                (*snap).clone()
            } else {
                tokio::task::spawn_blocking(load_app_data)
                    .await
                    .unwrap_or_default()
            };
            let ws_idx = find_active_ws_idx(&data, bridge);
            let content = match (uri, ws_idx.and_then(|i| data.workspaces.get(i))) {
                ("wepost://workspace/overview", Some(ws)) => json!({
                    "workspaceId": ws.id,
                    "name": ws.name,
                    "requestCount": ws.nodes.iter().filter(|n| n.is_request()).count(),
                    "folderCount": ws.nodes.iter().filter(|n| !n.is_request()).count(),
                    "activeEnvId": ws.active_env_id,
                    "environments": ws.envs.iter().map(|e| e.name.as_str()).collect::<Vec<_>>()
                })
                .to_string(),
                ("wepost://workspace/field-notes", Some(ws)) => {
                    serde_json::to_string_pretty(&ws.shared_field_notes)
                        .unwrap_or_else(|_| "{}".into())
                }
                ("wepost://workspace/environments", Some(ws)) => {
                    let envs: Vec<Value> = ws
                        .envs
                        .iter()
                        .map(|e| json!({ "id": e.id, "name": e.name, "vars": redact_env_vars(&e.vars) }))
                        .collect();
                    serde_json::to_string_pretty(&envs).unwrap_or_else(|_| "[]".into())
                }
                _ => {
                    return JsonRpcOutcome::Response(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": format!("Unknown resource URI: {uri}") }
                    }));
                }
            };
            JsonRpcOutcome::Response(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "contents": [{
                        "uri": uri,
                        "mimeType": "application/json",
                        "text": content
                    }]
                }
            }))
        }
        "prompts/list" => JsonRpcOutcome::Response(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "prompts": [
                    {
                        "name": "generate_assertions",
                        "description": "Generate Rhai post-response assertions for the active WePost request based on its latest response"
                    },
                    {
                        "name": "document_response_fields",
                        "description": "Infer Chinese/English field descriptions from the active response JSON and save via update_field_notes"
                    },
                    {
                        "name": "debug_failed_request",
                        "description": "Inspect the active request config, environment, and latest response/error to diagnose failures"
                    }
                ]
            }
        })),
        "prompts/get" => {
            let pname = req
                .get("params")
                .and_then(|p| p.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let text = match pname {
                "generate_assertions" => {
                    "Call get_active_context and get_last_response, then write thorough Rhai assertions (assertStatus, assertJsonPath) using set_request_scripts."
                }
                "document_response_fields" => {
                    "Call get_last_response, inspect every JSON field in the response body, and call update_field_notes with concise descriptions."
                }
                "debug_failed_request" => {
                    "Call get_active_context, get_request, and get_last_response to diagnose the root cause of the failure and suggest a fix."
                }
                _ => {
                    return JsonRpcOutcome::Response(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": format!("Unknown prompt: {pname}") }
                    }));
                }
            };
            JsonRpcOutcome::Response(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "messages": [{
                        "role": "user",
                        "content": { "type": "text", "text": text }
                    }]
                }
            }))
        }
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let tool = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));

            // Serialize read-modify-write tool calls; prefer live in-memory snapshot from GPUI app
            // to eliminate disk read/write races, and sync back after tool execution.
            let _rmw_guard = mcp_rmw_lock().lock().await;
            let mut data = if let Some(snap) = bridge.snapshot_app_data() {
                (*snap).clone()
            } else {
                tokio::task::spawn_blocking(load_app_data)
                    .await
                    .unwrap_or_default()
            };
            let ws_idx = find_active_ws_idx(&data, bridge);

            let (text_out, is_error) =
                execute_mcp_tool(tool, &args, &mut data, ws_idx, bridge).await;
            if !is_error {
                bridge.sync_app_snapshot(&data);
            }

            let result_obj = if is_error {
                json!({
                    "content": [{ "type": "text", "text": text_out }],
                    "isError": true
                })
            } else {
                json!({
                    "content": [{ "type": "text", "text": text_out }]
                })
            };

            JsonRpcOutcome::Response(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result_obj
            }))
        }
        _ => JsonRpcOutcome::Response(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {method}") }
        })),
    }
}

async fn execute_mcp_tool(
    tool: &str,
    args: &Value,
    data: &mut AppData,
    ws_idx: Option<usize>,
    bridge: &Arc<McpBridge>,
) -> (String, bool) {
    match tool {
        "get_active_context" => {
            let Some(idx) = ws_idx else {
                return ("No active workspace found".to_string(), true);
            };
            let ws = &data.workspaces[idx];
            let active_env = ws
                .envs
                .iter()
                .find(|e| e.id == ws.active_env_id)
                .or_else(|| ws.envs.first());
            let active_rid = resolve_target_req_id(&json!({}), bridge, ws);
            let active_req_summary = active_rid.as_deref().and_then(|rid| {
                ws.nodes.iter().find(|n| n.id == rid).map(|n| {
                    json!({
                        "id": n.id,
                        "name": n.name,
                        "folderPath": node_folder_path(ws, &n.id),
                        "method": n.method_str(),
                        "url": n.url_str(),
                        "bodyType": n.body_type_str(),
                        "pluginProtocol": n.plugin_protocol,
                        "hasPreScript": n.pre_script.as_deref().is_some_and(|s| !s.trim().is_empty()),
                        "hasPostScript": n.post_script.as_deref().is_some_and(|s| !s.trim().is_empty()),
                        "hasDocs": n.docs.as_deref().is_some_and(|s| !s.trim().is_empty()),
                        "fieldNotesCount": n.response_notes.len(),
                        "hasCachedResponse": bridge.get_response(Some(&n.id)).is_some()
                    })
                })
            });
            let out = json!({
                "workspace": {
                    "id": ws.id,
                    "name": ws.name,
                    "requestCount": ws.nodes.iter().filter(|n| n.is_request()).count(),
                    "sharedFieldNotesCount": ws.shared_field_notes.len()
                },
                "activeEnvironment": active_env.map(|e| json!({
                    "id": e.id,
                    "name": e.name,
                    "vars": redact_env_vars(&e.vars)
                })),
                "activeRequest": active_req_summary,
                "openTabsCount": data.open_tabs.len(),
                "hasAnyCachedResponse": bridge.get_response(None).is_some()
            });
            (
                serde_json::to_string_pretty(&out).unwrap_or_default(),
                false,
            )
        }

        "get_workspace_overview" => {
            let Some(idx) = ws_idx else {
                return ("No active workspace found".to_string(), true);
            };
            let ws = &data.workspaces[idx];
            let collections: Vec<Value> = ws
                .nodes
                .iter()
                .filter(|n| !n.is_request() && n.parent_id.is_none())
                .map(|c| {
                    let direct_children = ws
                        .nodes
                        .iter()
                        .filter(|x| x.parent_id.as_deref() == Some(c.id.as_str()))
                        .count();
                    json!({
                        "id": c.id,
                        "name": c.name,
                        "type": c.node_type,
                        "directChildren": direct_children
                    })
                })
                .collect();
            let envs: Vec<Value> = ws
                .envs
                .iter()
                .map(|e| {
                    json!({
                        "id": e.id,
                        "name": e.name,
                        "active": e.id == ws.active_env_id,
                        "varKeys": e.vars.keys().collect::<Vec<_>>()
                    })
                })
                .collect();
            let out = json!({
                "workspaceName": ws.name,
                "totalRequests": ws.nodes.iter().filter(|n| n.is_request()).count(),
                "collections": collections,
                "environments": envs,
                "watermark": {
                    "mode": data.watermark_mode,
                    "text": data.watermark_text,
                    "subtitle": data.watermark_subtitle,
                    "style": data.watermark_style,
                    "savedPluginsCount": data.watermark_plugins.len()
                }
            });
            (
                serde_json::to_string_pretty(&out).unwrap_or_default(),
                false,
            )
        }

        "list_requests" => {
            let Some(idx) = ws_idx else {
                return ("Empty workspace".to_string(), true);
            };
            let ws = &data.workspaces[idx];
            let q = args
                .get("query")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let col_filter = args
                .get("collection")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .map(|n| (n as usize).clamp(1, 300))
                .unwrap_or(100);
            let list: Vec<Value> = ws
                .nodes
                .iter()
                .filter(|n| n.is_request() && n.is_draft != Some(true))
                .filter_map(|n| {
                    let fpath = node_folder_path(ws, &n.id);
                    if !col_filter.is_empty() && !fpath.to_lowercase().contains(&col_filter) {
                        return None;
                    }
                    if !q.is_empty()
                        && !n.name.to_lowercase().contains(&q)
                        && !n.url_str().to_lowercase().contains(&q)
                        && !fpath.to_lowercase().contains(&q)
                    {
                        return None;
                    }
                    Some(json!({
                        "id": n.id,
                        "name": n.name,
                        "folderPath": fpath,
                        "method": n.method_str(),
                        "url": n.url_str(),
                        "fieldNotesCount": n.response_notes.len(),
                        "hasScripts": n.pre_script.as_deref().is_some_and(|s| !s.trim().is_empty())
                            || n.post_script.as_deref().is_some_and(|s| !s.trim().is_empty())
                    }))
                })
                .take(limit)
                .collect();
            (
                serde_json::to_string_pretty(&list).unwrap_or_default(),
                false,
            )
        }

        "get_request" => {
            let Some(idx) = ws_idx else {
                return ("Empty workspace".to_string(), true);
            };
            let ws = &data.workspaces[idx];
            let Some(rid) = resolve_target_req_id(args, bridge, ws) else {
                return (
                    "No request specified and workspace has no requests".to_string(),
                    true,
                );
            };
            match ws.nodes.iter().find(|n| n.id == rid) {
                Some(n) => {
                    let redacted = redact_request_for_mcp(n);
                    (
                        serde_json::to_string_pretty(&redacted).unwrap_or_default(),
                        false,
                    )
                }
                None => (format!("Request `{rid}` not found"), true),
            }
        }

        "execute_request" => {
            let Some(idx) = ws_idx else {
                return ("Empty workspace".to_string(), true);
            };
            let ws = &data.workspaces[idx];
            let Some(rid) = resolve_target_req_id(args, bridge, ws) else {
                return (
                    "No request specified and no active request found".to_string(),
                    true,
                );
            };
            let env_override = args.get("env_name").and_then(|v| v.as_str());
            let mut env = env_override
                .and_then(|name| ws.envs.iter().find(|e| e.name.eq_ignore_ascii_case(name)))
                .or_else(|| ws.envs.iter().find(|e| e.id == ws.active_env_id))
                .or_else(|| ws.envs.first())
                .cloned();
            match ws.nodes.iter().find(|n| n.id == rid).cloned() {
                Some(mut node) if node.is_request() => {
                    if let Some((eff_auth, _)) =
                        crate::http_engine::resolve_effective_auth(&node, &ws.nodes)
                    {
                        node.auth = Some(eff_auth);
                    }
                    let mut script_logs: Vec<String> = Vec::new();
                    let mut assertions: Vec<(String, bool, String)> = Vec::new();
                    let mut live_vars = env.as_ref().map(|e| e.vars.clone()).unwrap_or_default();
                    let shared_cookies =
                        std::sync::Arc::new(std::sync::Mutex::new(data.cookies.clone()));
                    let build_mcp_api_ctx = |caller_id: &str| {
                        let mut ctx = crate::script_engine::ScriptApiContext::new(ws.nodes.clone())
                            .with_caller_id(caller_id);
                        ctx.request_proxy_overrides =
                            std::sync::Arc::new(data.request_proxy_overrides.clone());
                        ctx.saved_proxy_presets =
                            std::sync::Arc::new(data.saved_proxy_presets.clone());
                        ctx.proxy_profiles = std::sync::Arc::new(data.proxy_profiles.clone());
                        ctx.default_proxy_mode = data.proxy_mode.clone();
                        ctx.default_proxy_config = data.proxy_config.clone();
                        ctx.cookies = std::sync::Arc::clone(&shared_cookies);
                        ctx.timeout_secs = data.timeout_secs;
                        ctx.verify_ssl = data.verify_ssl;
                        ctx.auto_trace_header = data.auto_trace_header;
                        std::sync::Arc::new(ctx)
                    };

                    if let Some(pre) = node.pre_script.clone()
                        && !pre.trim().is_empty()
                    {
                        let vars_snap = live_vars.clone();
                        let node_snap = node.clone();
                        let api_ctx = build_mcp_api_ctx(&node.id);
                        let pre_res = tokio::task::spawn_blocking(move || {
                            crate::script_engine::run_pre_script_with_context(
                                &pre,
                                &vars_snap,
                                &node_snap,
                                Some(api_ctx),
                            )
                        })
                        .await
                        .unwrap_or_default();
                        script_logs.extend(pre_res.logs.clone());
                        for a in &pre_res.assertions {
                            assertions.push((a.name.clone(), a.passed, a.message.clone()));
                        }
                        for (k, v) in &pre_res.env_updates {
                            match v {
                                Some(val) => {
                                    live_vars.insert(k.clone(), val.clone());
                                }
                                None => {
                                    live_vars.remove(k);
                                }
                            }
                        }
                        crate::script_engine::apply_pre_script_mutations(&mut node, &pre_res);
                        if let Some(e) = env.as_mut() {
                            e.vars = live_vars.clone();
                        } else if !live_vars.is_empty() {
                            env = Some(crate::model::EnvConfig {
                                id: "mcp_temp_env".to_string(),
                                name: "MCP".to_string(),
                                vars: live_vars.clone(),
                            });
                        }
                    }

                    let live_cookies = shared_cookies
                        .lock()
                        .map(|c| c.clone())
                        .unwrap_or_else(|_| data.cookies.clone());
                    let req_name = node.name.clone();
                    let req_method = node.method_str().to_string();
                    let req_url = node.url_str().to_string();
                    let res = if node.method_str().eq_ignore_ascii_case("PLUGIN") {
                        execute_plugin_node(
                            node.clone(),
                            ws.nodes.clone(),
                            live_vars.clone(),
                            data.proxy_mode.clone(),
                            data.proxy_config.clone(),
                        )
                        .await
                    } else {
                        execute_request_with_options(
                            node.clone(),
                            env.clone(),
                            data.proxy_mode.clone(),
                            data.proxy_config.clone(),
                            &live_cookies,
                            data.timeout_secs,
                            data.verify_ssl,
                            None,
                        )
                        .await
                    };
                    let ts = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    match res {
                        Ok(r) => {
                            if let Some(post) = node.post_script.clone()
                                && !post.trim().is_empty()
                            {
                                let vars_snap = live_vars.clone();
                                let resp_snap = r.clone();
                                let api_ctx = build_mcp_api_ctx(&node.id);
                                let post_res = tokio::task::spawn_blocking(move || {
                                    crate::script_engine::run_script_with_context(
                                        &post,
                                        &vars_snap,
                                        Some(&resp_snap),
                                        Some(api_ctx),
                                    )
                                })
                                .await
                                .unwrap_or_default();
                                script_logs.extend(post_res.logs);
                                for a in post_res.assertions {
                                    assertions.push((a.name, a.passed, a.message));
                                }
                            }
                            let (ret_body, body_truncated) =
                                if r.formatted_body.len() > MAX_MCP_RETURN_BODY_BYTES {
                                    let mut cut = MAX_MCP_RETURN_BODY_BYTES;
                                    while cut > 0 && !r.formatted_body.is_char_boundary(cut) {
                                        cut -= 1;
                                    }
                                    (
                                        format!(
                                            "{}\n/* [MCP truncated at {} bytes of {}] */",
                                            &r.formatted_body[..cut],
                                            cut,
                                            r.formatted_body.len()
                                        ),
                                        true,
                                    )
                                } else {
                                    (r.formatted_body.clone(), false)
                                };
                            let snap = CachedResponseSnapshot {
                                req_id: rid.clone(),
                                req_name,
                                method: req_method,
                                url: r.final_url.clone(),
                                status: r.status,
                                status_text: r.status_text.clone(),
                                duration_ms: r.duration_ms as u128,
                                size_bytes: r.size_bytes,
                                headers: r.headers.clone(),
                                body: r.formatted_body.clone(),
                                truncated: false,
                                timestamp_ms: ts,
                                error: None,
                                assertions: assertions.clone(),
                                script_logs: script_logs.clone(),
                            };
                            bridge.record_response(snap.clone());
                            bridge.push_mutation(McpUiMutation::SyncExecutedResponse {
                                snapshot: snap,
                            });
                            (
                                serde_json::to_string_pretty(&json!({
                                    "reqId": rid,
                                    "status": r.status,
                                    "statusText": r.status_text,
                                    "durationMs": r.duration_ms,
                                    "sizeBytes": r.size_bytes,
                                    "truncated": body_truncated,
                                    "headers": redact_response_headers(&r.headers),
                                    "body": ret_body
                                }))
                                .unwrap_or_default(),
                                false,
                            )
                        }
                        Err(e) => {
                            let snap = CachedResponseSnapshot {
                                req_id: rid.clone(),
                                req_name,
                                method: req_method,
                                url: req_url,
                                status: 0,
                                status_text: "Error".to_string(),
                                duration_ms: 0,
                                size_bytes: 0,
                                headers: Vec::new(),
                                body: String::new(),
                                truncated: false,
                                timestamp_ms: ts,
                                error: Some(e.clone()),
                                assertions: Vec::new(),
                                script_logs: Vec::new(),
                            };
                            bridge.record_response(snap);
                            (format!("Execution error: {e}"), true)
                        }
                    }
                }
                Some(_) => (format!("Node `{rid}` is not an executable request"), true),
                None => (format!("Request `{rid}` not found"), true),
            }
        }

        "get_last_response" => {
            let requested_id = args
                .get("id")
                .or_else(|| args.get("req_id"))
                .and_then(|v| v.as_str());
            match bridge.get_response(requested_id) {
                Some(mut snap) => {
                    snap.headers = redact_response_headers(&snap.headers);
                    (serde_json::to_string_pretty(&snap).unwrap_or_default(), false)
                }
                None => (
                    "No cached response yet in this session. Ask the user to send the request or call `execute_request` first."
                        .to_string(),
                    true,
                ),
            }
        }

        "update_field_notes" => {
            let Some(idx) = ws_idx else {
                return ("Empty workspace".to_string(), true);
            };
            let Some(notes_obj) = args.get("notes").and_then(|v| v.as_object()) else {
                return (
                    "Missing required object parameter `notes`".to_string(),
                    true,
                );
            };
            let share_workspace = args
                .get("share_workspace")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let replace = args
                .get("replace")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mut notes = HashMap::new();
            for (k, v) in notes_obj {
                let key = k.trim();
                if !key.is_empty()
                    && let Some(val) = v.as_str()
                {
                    notes.insert(key.to_string(), val.trim().to_string());
                }
            }
            if notes.is_empty() {
                return (
                    "`notes` map contains no valid string entries".to_string(),
                    true,
                );
            }
            let ws = &mut data.workspaces[idx];
            let Some(rid) = resolve_target_req_id(args, bridge, ws) else {
                return ("No target request found".to_string(), true);
            };
            let Some(node) = ws.nodes.iter_mut().find(|n| n.id == rid && n.is_request()) else {
                return (format!("Request `{rid}` not found"), true);
            };
            if replace {
                node.response_notes.clear();
            }
            for (k, v) in &notes {
                if v.is_empty() {
                    node.response_notes.remove(k);
                } else {
                    node.response_notes.insert(k.clone(), v.clone());
                }
            }
            let req_name = node.name.clone();
            let total_notes = node.response_notes.len();
            if share_workspace {
                for (k, v) in &notes {
                    if !v.is_empty() {
                        ws.shared_field_notes.insert(k.clone(), v.clone());
                    }
                }
            }
            if let Err(e) = save_app_data(data) {
                return (format!("Failed to persist data: {e}"), true);
            }
            bridge.push_mutation(McpUiMutation::UpdateFieldNotes {
                req_id: rid.clone(),
                notes: notes.clone(),
                share_workspace,
                replace,
            });
            (
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "reqId": rid,
                    "reqName": req_name,
                    "updatedCount": notes.len(),
                    "totalNotesOnRequest": total_notes,
                    "sharedToWorkspace": share_workspace
                }))
                .unwrap_or_default(),
                false,
            )
        }

        "set_request_scripts" => {
            let Some(idx) = ws_idx else {
                return ("Empty workspace".to_string(), true);
            };
            let pre_script = args
                .get("pre_script")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let post_script = args
                .get("post_script")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if pre_script.is_none() && post_script.is_none() {
                return (
                    "Provide at least one of `pre_script` or `post_script`".to_string(),
                    true,
                );
            }
            let ws = &mut data.workspaces[idx];
            let Some(rid) = resolve_target_req_id(args, bridge, ws) else {
                return ("No target request found".to_string(), true);
            };
            let Some(node) = ws.nodes.iter_mut().find(|n| n.id == rid && n.is_request()) else {
                return (format!("Request `{rid}` not found"), true);
            };
            if let Some(ref pre) = pre_script {
                node.pre_script = if pre.trim().is_empty() {
                    None
                } else {
                    Some(pre.clone())
                };
            }
            if let Some(ref post) = post_script {
                node.post_script = if post.trim().is_empty() {
                    None
                } else {
                    Some(post.clone())
                };
            }
            let req_name = node.name.clone();
            if let Err(e) = save_app_data(data) {
                return (format!("Failed to persist data: {e}"), true);
            }
            bridge.push_mutation(McpUiMutation::SetRequestScripts {
                req_id: rid.clone(),
                pre_script,
                post_script,
            });
            (
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "reqId": rid,
                    "reqName": req_name,
                    "message": "Scripts updated and live-synced to WePost UI"
                }))
                .unwrap_or_default(),
                false,
            )
        }

        "set_request_docs" => {
            let Some(idx) = ws_idx else {
                return ("Empty workspace".to_string(), true);
            };
            let Some(docs) = args.get("docs").and_then(|v| v.as_str()) else {
                return ("Missing required string parameter `docs`".to_string(), true);
            };
            let ws = &mut data.workspaces[idx];
            let Some(rid) = resolve_target_req_id(args, bridge, ws) else {
                return ("No target request found".to_string(), true);
            };
            let Some(node) = ws.nodes.iter_mut().find(|n| n.id == rid && n.is_request()) else {
                return (format!("Request `{rid}` not found"), true);
            };
            node.docs = if docs.trim().is_empty() {
                None
            } else {
                Some(docs.to_string())
            };
            let req_name = node.name.clone();
            if let Err(e) = save_app_data(data) {
                return (format!("Failed to persist data: {e}"), true);
            }
            bridge.push_mutation(McpUiMutation::SetRequestDocs {
                req_id: rid.clone(),
                docs: docs.to_string(),
            });
            (
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "reqId": rid,
                    "reqName": req_name
                }))
                .unwrap_or_default(),
                false,
            )
        }

        "upsert_request" => {
            let Some(idx) = ws_idx else {
                return ("Empty workspace".to_string(), true);
            };
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            if name.is_empty() {
                return ("Missing required parameter `name`".to_string(), true);
            }
            let open_in_tab = args
                .get("open_in_tab")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let existing_id = args
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let ws = &mut data.workspaces[idx];
            let mut new_collection: Option<TreeNode> = None;

            let parent_id = if let Some(pid) = args
                .get("parent_id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                Some(pid.to_string())
            } else if let Some(col_name) = args
                .get("collection_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if let Some(found) = ws
                    .nodes
                    .iter()
                    .find(|n| !n.is_request() && n.name.eq_ignore_ascii_case(col_name))
                {
                    Some(found.id.clone())
                } else {
                    let cid = new_id();
                    let col = TreeNode::new_collection(cid.clone(), col_name);
                    ws.nodes.push(col.clone());
                    new_collection = Some(col);
                    Some(cid)
                }
            } else {
                ws.nodes
                    .iter()
                    .find(|n| !n.is_request() && n.parent_id.is_none())
                    .map(|n| n.id.clone())
            };

            let mut node = if let Some(eid) = existing_id
                && let Some(ex) = ws
                    .nodes
                    .iter()
                    .find(|n| n.id == eid && n.is_request())
                    .cloned()
            {
                ex
            } else {
                TreeNode::new_request(new_id(), name, parent_id.clone())
            };

            let is_update = existing_id.is_some_and(|eid| ws.nodes.iter().any(|n| n.id == eid));
            node.name = name.to_string();
            if !url.is_empty() {
                node.url = Some(url.to_string());
            }
            if let Some(m) = args.get("method").and_then(|v| v.as_str()) {
                node.method = Some(m.trim().to_uppercase());
            }
            if !is_update {
                node.parent_id = parent_id;
            }
            if args.get("headers").is_some() {
                node.headers = parse_kv_array(args.get("headers"));
            }
            if args.get("params").is_some() {
                node.params = parse_kv_array(args.get("params"));
            }
            if args.get("form_params").is_some() {
                node.form_params = parse_kv_array(args.get("form_params"));
            }
            if let Some(b) = args.get("body").and_then(|v| v.as_str()) {
                node.body = Some(b.to_string());
                if args.get("body_type").is_none() && !b.trim().is_empty() {
                    node.body_type = Some("json".to_string());
                }
            }
            if let Some(bt) = args.get("body_type").and_then(|v| v.as_str()) {
                node.body_type = Some(bt.to_string());
            }
            if let Some(pp) = args.get("plugin_protocol").and_then(|v| v.as_str()) {
                node.plugin_protocol = Some(pp.to_string());
            }
            if let Some(pl) = args.get("plugin_payload").and_then(|v| v.as_object()) {
                let mut map = HashMap::new();
                for (k, v) in pl {
                    map.insert(k.clone(), v.clone());
                }
                node.plugin_payload = Some(map);
            }
            if let Some(pre) = args.get("pre_script").and_then(|v| v.as_str()) {
                node.pre_script = Some(pre.to_string());
            }
            if let Some(post) = args.get("post_script").and_then(|v| v.as_str()) {
                node.post_script = Some(post.to_string());
            }
            if let Some(docs) = args.get("docs").and_then(|v| v.as_str()) {
                node.docs = Some(docs.to_string());
            }
            if let Some(rn) = args.get("response_notes").and_then(|v| v.as_object()) {
                for (k, v) in rn {
                    if let Some(s) = v.as_str() {
                        node.response_notes.insert(k.clone(), s.to_string());
                    }
                }
            }

            if let Some(pos) = ws.nodes.iter().position(|n| n.id == node.id) {
                ws.nodes[pos] = node.clone();
            } else {
                ws.nodes.push(node.clone());
            }
            if let Err(e) = save_app_data(data) {
                return (format!("Failed to persist data: {e}"), true);
            }
            let out_id = node.id.clone();
            let out_name = node.name.clone();
            bridge.push_mutation(McpUiMutation::UpsertRequest {
                node,
                new_collection,
                open_in_tab,
            });
            (
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "action": if is_update { "updated" } else { "created" },
                    "id": out_id,
                    "name": out_name,
                    "openedInTab": open_in_tab
                }))
                .unwrap_or_default(),
                false,
            )
        }

        "manage_env_vars" => {
            let Some(idx) = ws_idx else {
                return ("Empty workspace".to_string(), true);
            };
            let env_name = args
                .get("env_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let mut set_vars = HashMap::new();
            if let Some(obj) = args.get("set_vars").and_then(|v| v.as_object()) {
                for (k, v) in obj {
                    let key = k.trim();
                    if !key.is_empty()
                        && let Some(val) = v.as_str()
                    {
                        set_vars.insert(key.to_string(), val.to_string());
                    }
                }
            }
            let delete_keys: Vec<String> = args
                .get("delete_keys")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();

            let ws = &mut data.workspaces[idx];
            let target_env_idx = if let Some(ref ename) = env_name {
                ws.envs
                    .iter()
                    .position(|e| e.name.eq_ignore_ascii_case(ename))
            } else {
                ws.envs
                    .iter()
                    .position(|e| e.id == ws.active_env_id)
                    .or_else(|| (!ws.envs.is_empty()).then_some(0))
            };
            let Some(eidx) = target_env_idx else {
                return ("Target environment not found".to_string(), true);
            };
            let mutated = !set_vars.is_empty() || !delete_keys.is_empty();
            if mutated {
                let env = &mut ws.envs[eidx];
                for (k, v) in &set_vars {
                    env.vars.insert(k.clone(), v.clone());
                }
                for k in &delete_keys {
                    env.vars.remove(k);
                }
                if let Err(e) = save_app_data(data) {
                    return (format!("Failed to persist data: {e}"), true);
                }
                bridge.push_mutation(McpUiMutation::SetEnvVars {
                    env_name: Some(data.workspaces[idx].envs[eidx].name.clone()),
                    set_vars,
                    delete_keys,
                });
            }
            let env = &data.workspaces[idx].envs[eidx];
            (
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "environment": env.name,
                    "vars": redact_env_vars(&env.vars)
                }))
                .unwrap_or_default(),
                false,
            )
        }

        "save_watermark_plugin" => {
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            let svg_raw = args
                .get("svg_template")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if name.is_empty() {
                return ("Missing required parameter `name`".to_string(), true);
            }
            let safe_svg = match sanitize_custom_watermark_svg(svg_raw) {
                Ok(s) => s,
                Err(e) => return (format!("Invalid SVG watermark template: {e}"), true),
            };
            let description = args
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("AI-generated SVG watermark plugin")
                .to_string();
            let apply = args.get("apply").and_then(|v| v.as_bool()).unwrap_or(true);
            let text = args
                .get("text")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let subtitle = args
                .get("subtitle")
                .and_then(|v| v.as_str())
                .map(str::to_string);

            let plugin = if let Some(existing) = data
                .watermark_plugins
                .iter_mut()
                .find(|p| p.name.eq_ignore_ascii_case(name))
            {
                existing.description = description;
                existing.svg_template = safe_svg.clone();
                existing.clone()
            } else {
                let p = WatermarkPluginPreset {
                    id: new_id(),
                    name: name.to_string(),
                    description,
                    svg_template: safe_svg.clone(),
                };
                data.watermark_plugins.push(p.clone());
                p
            };

            if apply {
                data.watermark_mode = "custom_svg".to_string();
                data.watermark_custom_svg = safe_svg;
                data.watermark_active_plugin_id = Some(plugin.id.clone());
                if let Some(ref t) = text {
                    data.watermark_text = t.clone();
                }
                if let Some(ref st) = subtitle {
                    data.watermark_subtitle = st.clone();
                }
            }
            if let Err(e) = save_app_data(data) {
                return (format!("Failed to persist data: {e}"), true);
            }
            bridge.push_mutation(McpUiMutation::SaveWatermarkPlugin {
                plugin: plugin.clone(),
                apply,
                text,
                subtitle,
            });
            (
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "pluginId": plugin.id,
                    "name": plugin.name,
                    "appliedLive": apply
                }))
                .unwrap_or_default(),
                false,
            )
        }

        _ => (format!("Unknown MCP tool `{tool}`"), true),
    }
}

/// MCP 2025-06-18 / Streamable HTTP & write-permission policy helpers (#231, #232, #233, #234, #237).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpPermissionTier {
    ReadOnly,
    WriteConfirm,
    FullAccess,
}

/// Classify whether an MCP tool name performs a mutating or network-executing action (#232, #466).
pub fn is_mutating_mcp_tool(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "execute_request"
            | "upsert_request"
            | "manage_env_vars"
            | "set_request_scripts"
            | "set_request_docs"
            | "update_field_notes"
            | "save_watermark_plugin"
            | "run_flow"
            | "import_api_spec"
    )
}

/// Check if an MCP tool call is permitted under the active `McpPermissionTier` (#232, #466).
pub fn check_mcp_tool_permission(tier: McpPermissionTier, tool_name: &str) -> Result<(), String> {
    if tier == McpPermissionTier::ReadOnly && is_mutating_mcp_tool(tool_name) {
        return Err(format!(
            "MCP 当前处于只读模式，已拒绝写/执行工具 `{tool_name}`"
        ));
    }
    Ok(())
}

/// Resource templates exposed by MCP `resources/templates/list` (#237).
pub fn mcp_resource_templates() -> Value {
    json!({
        "resourceTemplates": [
            {
                "uriTemplate": "wepost://request/{id}",
                "name": "Request Definition",
                "mimeType": "application/json"
            },
            {
                "uriTemplate": "wepost://response/{id}",
                "name": "Latest Response Snapshot",
                "mimeType": "application/json"
            },
            {
                "uriTemplate": "wepost://environment/{name}",
                "name": "Environment Variables (Redacted)",
                "mimeType": "application/json"
            }
        ]
    })
}

/// Generate a typed form schema descriptor from an MCP tool's JSON Schema `inputSchema` (#233).
#[derive(Debug, Clone)]
pub struct McpFormField {
    pub name: String,
    pub field_type: String,
    pub required: bool,
    pub description: String,
    pub enum_values: Vec<String>,
}

pub fn parse_mcp_input_schema_fields(input_schema: &Value) -> Vec<McpFormField> {
    let required_set: std::collections::HashSet<String> = input_schema
        .get("required")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut fields = Vec::new();
    if let Some(props) = input_schema.get("properties").and_then(|v| v.as_object()) {
        for (k, prop) in props {
            let ftype = prop
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("string")
                .to_string();
            let desc = prop
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let enum_values = prop
                .get("enum")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            fields.push(McpFormField {
                name: k.clone(),
                field_type: ftype,
                required: required_set.contains(k),
                description: desc,
                enum_values,
            });
        }
    }
    fields.sort_by(|a, b| {
        b.required
            .cmp(&a.required)
            .then_with(|| a.name.cmp(&b.name))
    });
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AuthConfig, EnvConfig};

    #[test]
    fn strict_loopback_origin_and_host_validation() {
        assert!(is_loopback_origin("http://localhost"));
        assert!(is_loopback_origin("http://localhost:3000"));
        assert!(is_loopback_origin("https://127.0.0.1:4524"));
        assert!(is_loopback_origin("http://[::1]:8080"));
        assert!(is_loopback_authority("localhost:4524"));
        assert!(is_loopback_authority("127.0.0.1"));
        assert!(is_loopback_authority("[::1]:4524"));

        assert!(!is_loopback_origin("http://localhost.evil.com"));
        assert!(!is_loopback_origin("http://127.0.0.1.evil.com:4524"));
        assert!(!is_loopback_origin("http://localhost@evil.com"));
        assert!(!is_loopback_origin("http://localhost:99999"));
        assert!(!is_loopback_origin("http://localhost/path"));
        assert!(!is_loopback_authority("evil.com:4524"));
        assert!(!is_loopback_authority("localhost.attacker.tld"));
    }

    #[test]
    fn constant_time_eq_and_chunked_decoding() {
        assert!(constant_time_eq(b"secret-token", b"secret-token"));
        assert!(!constant_time_eq(b"secret-token", b"secret-tokeN"));
        assert!(!constant_time_eq(b"short", b"longer"));

        let chunked = b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let decoded = decode_chunked_body(chunked, 1024).unwrap().unwrap();
        assert_eq!(decoded, b"hello world");
    }

    #[test]
    fn get_request_redacts_sensitive_auth_and_headers() {
        let node = TreeNode {
            id: "r1".into(),
            name: "Auth Req".into(),
            node_type: "request".into(),
            parent_id: None,
            method: Some("GET".into()),
            url: Some("https://api.example.com".into()),
            headers: vec![
                KVItem {
                    id: "h1".into(),
                    key: "Authorization".into(),
                    value: "Bearer top-secret".into(),
                    enabled: true,
                    description: None,
                },
                KVItem {
                    id: "h2".into(),
                    key: "X-Api-Key".into(),
                    value: "key-123".into(),
                    enabled: true,
                    description: None,
                },
                KVItem {
                    id: "h3".into(),
                    key: "Accept".into(),
                    value: "application/json".into(),
                    enabled: true,
                    description: None,
                },
            ],
            params: vec![],
            body: None,
            body_type: None,
            form_params: vec![],
            auth: Some(AuthConfig {
                auth_type: "bearer".into(),
                token: Some("tok-secret".into()),
                password: Some("pw-secret".into()),
                api_key_value: Some("api-secret".into()),
                oauth2_client_secret: Some("oauth-secret".into()),
                ..Default::default()
            }),
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: None,
            post_script: None,
            docs: None,
            saved_example: None,
            response_notes: HashMap::new(),
            is_draft: None,
        };

        let safe = redact_request_for_mcp(&node);
        let auth = safe.auth.unwrap();
        assert_eq!(auth.token.as_deref(), Some("[REDACTED]"));
        assert_eq!(auth.password.as_deref(), Some("[REDACTED]"));
        assert_eq!(auth.api_key_value.as_deref(), Some("[REDACTED]"));
        assert_eq!(auth.oauth2_client_secret.as_deref(), Some("[REDACTED]"));
        assert_eq!(safe.headers[0].value, "[REDACTED]");
        assert_eq!(safe.headers[1].value, "[REDACTED]");
        assert_eq!(safe.headers[2].value, "application/json");
    }

    #[tokio::test]
    async fn handles_notifications_initialized_and_ping() {
        let bridge = Arc::new(McpBridge::new());
        let notif = handle_jsonrpc(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            &bridge,
        )
        .await;
        assert!(matches!(notif, JsonRpcOutcome::Accepted));

        let ping = handle_jsonrpc(r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#, &bridge).await;
        match ping {
            JsonRpcOutcome::Response(v) => {
                assert_eq!(v["id"], json!(7));
                assert_eq!(v["result"], json!({}));
            }
            JsonRpcOutcome::Accepted => panic!("expected ping response"),
        }

        let tools_res =
            handle_jsonrpc(r#"{"jsonrpc":"2.0","id":8,"method":"tools/list"}"#, &bridge).await;
        match tools_res {
            JsonRpcOutcome::Response(v) => {
                let tools = v["result"]["tools"].as_array().unwrap();
                assert_eq!(tools.len(), 12);
                let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
                assert!(names.contains(&"get_active_context"));
                assert!(names.contains(&"get_last_response"));
                assert!(names.contains(&"update_field_notes"));
                assert!(names.contains(&"set_request_scripts"));
                assert!(names.contains(&"upsert_request"));
                assert!(names.contains(&"save_watermark_plugin"));
            }
            JsonRpcOutcome::Accepted => panic!("expected tools/list response"),
        }
    }

    #[test]
    fn bridge_caches_responses_and_queues_mutations() {
        let bridge = McpBridge::new();
        bridge.set_active_context("ws1".into(), Some("r1".into()));
        assert_eq!(bridge.active_ws_id().as_deref(), Some("ws1"));
        assert_eq!(bridge.active_req_id().as_deref(), Some("r1"));

        bridge.record_response(CachedResponseSnapshot {
            req_id: "r1".into(),
            req_name: "Order Detail".into(),
            method: "GET".into(),
            url: "https://api.example.com/orders/1".into(),
            status: 200,
            status_text: "OK".into(),
            duration_ms: 42,
            size_bytes: 18,
            headers: vec![("Set-Cookie".into(), "sid=abc".into())],
            body: r#"{"orderNo":"123"}"#.into(),
            truncated: false,
            timestamp_ms: 1000,
            error: None,
            assertions: vec![],
            script_logs: vec![],
        });

        let cached = bridge.get_response(None).unwrap();
        assert_eq!(cached.status, 200);
        assert_eq!(cached.req_id, "r1");
        let redacted_hdrs = redact_response_headers(&cached.headers);
        assert_eq!(redacted_hdrs[0].1, "[REDACTED]");

        assert!(sanitize_custom_watermark_svg("<svg><script>alert(1)</script></svg>").is_err());
        assert!(sanitize_custom_watermark_svg(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><text>{{text}}</text></svg>"#
        )
        .is_ok());

        let mut env_vars = HashMap::new();
        env_vars.insert("baseUrl".into(), "https://api.example.com".into());
        env_vars.insert("api_secret".into(), "top-secret".into());
        let env = EnvConfig {
            id: "e1".into(),
            name: "Dev".into(),
            vars: env_vars,
        };
        let safe_env = redact_env_vars(&env.vars);
        assert_eq!(safe_env["baseUrl"], "https://api.example.com");
        assert_eq!(safe_env["api_secret"], "[REDACTED]");
    }
}

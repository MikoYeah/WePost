use futures_util::{SinkExt, StreamExt};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const MAX_REALTIME_EVENTS: usize = 2000;
const MAX_REALTIME_TOTAL_BYTES: usize = 16 * 1024 * 1024;
const WS_PING_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventDir {
    Sent,
    Received,
    System,
    Error,
}

#[derive(Debug, Clone)]
pub struct RealtimeEvent {
    pub timestamp: String,
    pub direction: EventDir,
    pub event_type: Option<String>,
    pub payload: String,
    #[allow(dead_code)]
    pub size_bytes: usize,
}

enum WsOutCommand {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Close,
}

pub struct RealtimeSession {
    #[allow(dead_code)]
    pub protocol: String, // "WS" | "SSE"
    #[allow(dead_code)]
    pub url: String,
    pub connected: Arc<AtomicBool>,
    pub events: Arc<Mutex<Vec<RealtimeEvent>>>,
    /// Monotonic event sequence counter so UI always detects updates even after hitting the 2000-event cap.
    pub version: Arc<AtomicU64>,
    /// Optional event-driven async wake channel so UI refreshes without busy polling.
    pub wake_rx: Option<async_channel::Receiver<()>>,
    tx: Option<mpsc::UnboundedSender<WsOutCommand>>,
    pub abort_handle: tokio::task::AbortHandle,
}

impl Drop for RealtimeSession {
    fn drop(&mut self) {
        self.connected.store(false, Ordering::Relaxed);
        if let Some(tx) = &self.tx {
            let _ = tx.send(WsOutCommand::Close);
        }
        self.abort_handle.abort();
    }
}

impl RealtimeSession {
    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }

    pub fn event_version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }

    pub fn send_text(&self, text: String) -> Result<(), String> {
        let Some(tx) = &self.tx else {
            return Err("当前会话不支持发送消息".to_string());
        };
        if !self.is_connected() {
            return Err("连接已断开".to_string());
        }
        tx.send(WsOutCommand::Text(text.clone()))
            .map_err(|e| format!("发送失败: {e}"))?;
        push_event(
            &self.events,
            &self.version,
            None,
            EventDir::Sent,
            None,
            text,
        );
        Ok(())
    }

    pub fn send_binary(&self, data: Vec<u8>) -> Result<(), String> {
        let Some(tx) = &self.tx else {
            return Err("当前会话不支持发送二进制帧".to_string());
        };
        if !self.is_connected() {
            return Err("连接已断开".to_string());
        }
        let preview = format_binary_preview(&data);
        tx.send(WsOutCommand::Binary(data))
            .map_err(|e| format!("发送二进制帧失败: {e}"))?;
        push_event(
            &self.events,
            &self.version,
            None,
            EventDir::Sent,
            Some("binary".to_string()),
            preview,
        );
        Ok(())
    }

    pub fn send_ping(&self, payload: Vec<u8>) -> Result<(), String> {
        let Some(tx) = &self.tx else {
            return Err("当前会话不支持发送 Ping".to_string());
        };
        if !self.is_connected() {
            return Err("连接已断开".to_string());
        }
        tx.send(WsOutCommand::Ping(payload))
            .map_err(|e| format!("发送 Ping 失败: {e}"))?;
        push_event(
            &self.events,
            &self.version,
            None,
            EventDir::System,
            Some("ping".to_string()),
            "已手动发送 Ping 帧".to_string(),
        );
        Ok(())
    }

    /// Gracefully sends a WebSocket Close frame when applicable, then ensures task cleanup.
    pub fn disconnect(&self) {
        self.connected.store(false, Ordering::Relaxed);
        if let Some(tx) = &self.tx {
            let _ = tx.send(WsOutCommand::Close);
        } else {
            self.abort_handle.abort();
        }
        push_event(
            &self.events,
            &self.version,
            None,
            EventDir::System,
            Some("closed".to_string()),
            "连接已手动断开".to_string(),
        );
    }

    pub fn snapshot_events(&self) -> Vec<RealtimeEvent> {
        self.events.lock().map(|v| v.clone()).unwrap_or_default()
    }

    pub fn clear_events(&self) {
        if let Ok(mut v) = self.events.lock() {
            v.clear();
        }
        self.version.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn now_hms() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let local = secs + 8 * 3600;
    let h = (local / 3600) % 24;
    let m = (local / 60) % 60;
    let s = local % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn format_binary_preview(bytes: &[u8]) -> String {
    const PREVIEW_CAP: usize = 512;
    let shown = &bytes[..bytes.len().min(PREVIEW_CAP)];
    let hex_str: String = shown
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ");
    if bytes.len() > PREVIEW_CAP {
        format!(
            "<Binary {} bytes · first {}B hex>\n{} ...",
            bytes.len(),
            PREVIEW_CAP,
            hex_str
        )
    } else {
        format!("<Binary {} bytes>\n{}", bytes.len(), hex_str)
    }
}

/// Connect to a WebSocket endpoint (`ws://` or `wss://`) on the given Tokio runtime,
/// with automatic keep-alive Ping, graceful Close handshake, binary hex preview, and event-driven UI wakeups.
pub fn connect_websocket(
    rt: &tokio::runtime::Runtime,
    url: String,
    headers: Vec<(String, String)>,
) -> RealtimeSession {
    connect_websocket_with_options(rt, url, headers, true, None)
}

/// Connect to a WebSocket endpoint with explicit TLS verification (`verify_ssl`),
/// shared enterprise CA/mTLS (`WEPOST_CA_CERT_PEM` / `WEPOST_CLIENT_CERT_PEM`),
/// and optional HTTP CONNECT / SOCKS5h proxy tunnel.
pub fn connect_websocket_with_options(
    rt: &tokio::runtime::Runtime,
    url: String,
    headers: Vec<(String, String)>,
    verify_ssl: bool,
    proxy_url: Option<String>,
) -> RealtimeSession {
    let connected = Arc::new(AtomicBool::new(false));
    let version = Arc::new(AtomicU64::new(1));
    let events = Arc::new(Mutex::new(vec![RealtimeEvent {
        timestamp: now_hms(),
        direction: EventDir::System,
        event_type: Some("connecting".to_string()),
        payload: format!("正在连接 WebSocket: {url} ..."),
        size_bytes: 0,
    }]));
    let (tx, mut rx) = mpsc::unbounded_channel::<WsOutCommand>();
    let (wake_tx, wake_rx) = async_channel::bounded::<()>(4);

    let connected_bg = connected.clone();
    let events_bg = events.clone();
    let version_bg = version.clone();
    let url_bg = url.clone();

    let handle = rt.spawn(async move {
        let mut req = match url_bg.clone().into_client_request() {
            Ok(r) => r,
            Err(e) => {
                push_event(
                    &events_bg,
                    &version_bg,
                    Some(&wake_tx),
                    EventDir::Error,
                    None,
                    format!("无效 WebSocket URL: {e}"),
                );
                return;
            }
        };
        for (k, v) in headers {
            if let (Ok(hn), Ok(hv)) = (
                tokio_tungstenite::tungstenite::http::header::HeaderName::from_bytes(k.as_bytes()),
                tokio_tungstenite::tungstenite::http::header::HeaderValue::from_str(&v),
            ) {
                req.headers_mut().insert(hn, hv);
            }
        }

        let tls_cfg = Arc::new(crate::grpc_engine::build_tls_client_config_with_alpn(
            verify_ssl,
            vec![b"http/1.1".to_vec()],
        ));
        let connector = tokio_tungstenite::Connector::Rustls(tls_cfg);

        let connect_result = if let Some(ref p_url) = proxy_url
            && !p_url.trim().is_empty()
        {
            let uri = req.uri();
            let host = uri.host().unwrap_or("").to_string();
            let is_wss = uri
                .scheme_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("wss") || s.eq_ignore_ascii_case("https"));
            let port = uri.port_u16().unwrap_or(if is_wss { 443 } else { 80 });
            match crate::grpc_engine::connect_tcp_via_proxy(&host, port, Some(p_url)).await {
                Ok(tcp) => {
                    tokio_tungstenite::client_async_tls_with_config(
                        req,
                        tcp,
                        None,
                        Some(connector),
                    )
                    .await
                    .map_err(|e| format!("{e}"))
                }
                Err(e) => Err(e),
            }
        } else {
            tokio_tungstenite::connect_async_tls_with_config(req, None, false, Some(connector))
                .await
                .map_err(|e| format!("{e}"))
        };

        let ws_stream = match connect_result {
            Ok((stream, resp)) => {
                connected_bg.store(true, Ordering::Relaxed);
                push_event(
                    &events_bg,
                    &version_bg,
                    Some(&wake_tx),
                    EventDir::System,
                    Some("open".to_string()),
                    format!("已连接 (HTTP {})", resp.status()),
                );
                stream
            }
            Err(e) => {
                push_event(
                    &events_bg,
                    &version_bg,
                    Some(&wake_tx),
                    EventDir::Error,
                    None,
                    format!("连接失败: {e}"),
                );
                return;
            }
        };

        let (mut write, mut read) = ws_stream.split();
        let mut ping_interval = tokio::time::interval(WS_PING_INTERVAL);
        ping_interval.tick().await; // skip immediate tick

        loop {
            tokio::select! {
                _ = ping_interval.tick() => {
                    if let Err(e) = write.send(Message::Ping(Vec::new().into())).await {
                        push_event(&events_bg, &version_bg, Some(&wake_tx), EventDir::Error, None, format!("心跳 Ping 失败: {e}"));
                        break;
                    }
                    let _ = write.flush().await;
                }
                maybe_msg = read.next() => {
                    match maybe_msg {
                        Some(Ok(Message::Text(txt))) => {
                            push_event(&events_bg, &version_bg, Some(&wake_tx), EventDir::Received, Some("text".to_string()), txt.to_string());
                        }
                        Some(Ok(Message::Binary(bin))) => {
                            push_event(
                                &events_bg,
                                &version_bg,
                                Some(&wake_tx),
                                EventDir::Received,
                                Some("binary".to_string()),
                                format_binary_preview(&bin),
                            );
                        }
                        Some(Ok(Message::Ping(p))) => {
                            push_event(&events_bg, &version_bg, Some(&wake_tx), EventDir::System, Some("ping".to_string()), "收到 Ping".to_string());
                            if let Err(e) = write.send(Message::Pong(p)).await {
                                push_event(&events_bg, &version_bg, Some(&wake_tx), EventDir::Error, None, format!("发送 Pong 失败: {e}"));
                                break;
                            }
                            let _ = write.flush().await;
                        }
                        Some(Ok(Message::Pong(_))) => {
                            push_event(&events_bg, &version_bg, Some(&wake_tx), EventDir::System, Some("pong".to_string()), "收到 Pong".to_string());
                        }
                        Some(Ok(Message::Close(frame))) => {
                            let reason = frame
                                .map(|f| format!("{} {}", f.code, f.reason))
                                .unwrap_or_else(|| "正常关闭".to_string());
                            push_event(
                                &events_bg,
                                &version_bg,
                                Some(&wake_tx),
                                EventDir::System,
                                Some("close".to_string()),
                                format!("服务端关闭连接: {reason}"),
                            );
                            let _ = write.send(Message::Close(None)).await;
                            let _ = write.flush().await;
                            break;
                        }
                        Some(Ok(_)) => {}
                        Some(Err(e)) => {
                            push_event(&events_bg, &version_bg, Some(&wake_tx), EventDir::Error, None, format!("读取错误: {e}"));
                            break;
                        }
                        None => {
                            push_event(
                                &events_bg,
                                &version_bg,
                                Some(&wake_tx),
                                EventDir::System,
                                Some("close".to_string()),
                                "连接已关闭".to_string(),
                            );
                            break;
                        }
                    }
                }
                maybe_out = rx.recv() => {
                    match maybe_out {
                        Some(WsOutCommand::Text(out_msg)) => {
                            if let Err(e) = write.send(Message::Text(out_msg.into())).await {
                                push_event(&events_bg, &version_bg, Some(&wake_tx), EventDir::Error, None, format!("发送失败: {e}"));
                                break;
                            }
                        }
                        Some(WsOutCommand::Binary(bin)) => {
                            if let Err(e) = write.send(Message::Binary(bin.into())).await {
                                push_event(&events_bg, &version_bg, Some(&wake_tx), EventDir::Error, None, format!("发送二进制帧失败: {e}"));
                                break;
                            }
                            let _ = write.flush().await;
                        }
                        Some(WsOutCommand::Ping(p)) => {
                            if let Err(e) = write.send(Message::Ping(p.into())).await {
                                push_event(&events_bg, &version_bg, Some(&wake_tx), EventDir::Error, None, format!("发送 Ping 失败: {e}"));
                                break;
                            }
                            let _ = write.flush().await;
                        }
                        Some(WsOutCommand::Close) | None => {
                            let _ = tokio::time::timeout(
                                Duration::from_secs(2),
                                write.send(Message::Close(None)),
                            )
                            .await;
                            let _ = tokio::time::timeout(Duration::from_secs(1), write.flush()).await;
                            break;
                        }
                    }
                }
            }
        }
        connected_bg.store(false, Ordering::Relaxed);
        let _ = wake_tx.try_send(());
    });

    RealtimeSession {
        protocol: "WS".to_string(),
        url,
        connected,
        events,
        version,
        wake_rx: Some(wake_rx),
        tx: Some(tx),
        abort_handle: handle.abort_handle(),
    }
}

#[derive(Default)]
struct SseByteDecoder {
    raw_buf: Vec<u8>,
    cur_event: Option<String>,
    cur_data: Vec<String>,
    last_event_id: Option<String>,
    retry_ms: Option<u64>,
}

impl SseByteDecoder {
    fn feed_bytes(&mut self, bytes: &[u8]) -> Vec<(Option<String>, String)> {
        self.raw_buf.extend_from_slice(bytes);
        let mut emitted = Vec::new();
        while let Some(pos) = self.raw_buf.iter().position(|&b| b == b'\n') {
            let line_end = if pos > 0 && self.raw_buf[pos - 1] == b'\r' {
                pos - 1
            } else {
                pos
            };
            let line = String::from_utf8_lossy(&self.raw_buf[..line_end]).into_owned();
            self.raw_buf.drain(..=pos);
            self.process_line(line, &mut emitted);
        }
        emitted
    }

    fn finish(&mut self, clean_eof: bool) -> Vec<(Option<String>, String)> {
        let mut emitted = Vec::new();
        if clean_eof && !self.raw_buf.is_empty() {
            let line_end = if self.raw_buf.last() == Some(&b'\r') {
                self.raw_buf.len() - 1
            } else {
                self.raw_buf.len()
            };
            let line = String::from_utf8_lossy(&self.raw_buf[..line_end]).into_owned();
            self.raw_buf.clear();
            if !line.is_empty() {
                self.process_line(line, &mut emitted);
            }
        } else {
            self.raw_buf.clear();
        }
        if clean_eof && !self.cur_data.is_empty() {
            let ev = self
                .cur_event
                .take()
                .or_else(|| Some("message".to_string()));
            emitted.push((ev, self.cur_data.join("\n")));
            self.cur_data.clear();
        } else {
            self.cur_data.clear();
        }
        self.cur_event = None;
        emitted
    }

    fn process_line(&mut self, line: String, emitted: &mut Vec<(Option<String>, String)>) {
        if line.is_empty() {
            if !self.cur_data.is_empty() {
                let ev = self
                    .cur_event
                    .take()
                    .or_else(|| Some("message".to_string()));
                emitted.push((ev, self.cur_data.join("\n")));
                self.cur_data.clear();
            } else {
                self.cur_event = None;
            }
        } else if let Some(ev) = line.strip_prefix("event:") {
            self.cur_event = Some(ev.strip_prefix(' ').unwrap_or(ev).trim().to_string());
        } else if let Some(d) = line.strip_prefix("data:") {
            self.cur_data
                .push(d.strip_prefix(' ').unwrap_or(d).to_string());
        } else if let Some(id) = line.strip_prefix("id:") {
            let clean = id.strip_prefix(' ').unwrap_or(id).trim();
            if !clean.contains('\0') {
                self.last_event_id = Some(clean.to_string());
            }
        } else if let Some(retry) = line.strip_prefix("retry:") {
            if let Ok(ms) = retry.trim().parse::<u64>() {
                self.retry_ms = Some(ms.clamp(100, 60_000));
            }
        } else if !line.starts_with(':') {
            emitted.push((Some("chunk".to_string()), line));
        }
    }
}

/// Connect to an SSE (Server-Sent Events) / HTTP streaming endpoint (respecting TLS verification).
pub fn connect_sse(
    rt: &tokio::runtime::Runtime,
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
) -> RealtimeSession {
    connect_sse_with_options(rt, method, url, headers, body, true)
}

pub fn connect_sse_with_options(
    rt: &tokio::runtime::Runtime,
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
    verify_ssl: bool,
) -> RealtimeSession {
    connect_sse_with_proxy(rt, method, url, headers, body, verify_ssl, None)
}

pub fn connect_sse_with_proxy(
    rt: &tokio::runtime::Runtime,
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
    verify_ssl: bool,
    proxy_url: Option<String>,
) -> RealtimeSession {
    let connected = Arc::new(AtomicBool::new(false));
    let version = Arc::new(AtomicU64::new(1));
    let events = Arc::new(Mutex::new(vec![RealtimeEvent {
        timestamp: now_hms(),
        direction: EventDir::System,
        event_type: Some("connecting".to_string()),
        payload: format!("正在建立 SSE 流式连接: {url} ..."),
        size_bytes: 0,
    }]));
    let (wake_tx, wake_rx) = async_channel::bounded::<()>(4);

    let connected_bg = connected.clone();
    let events_bg = events.clone();
    let version_bg = version.clone();
    let url_bg = url.clone();

    let handle = rt.spawn(async move {
        let mut builder = reqwest::Client::builder()
            .danger_accept_invalid_certs(!verify_ssl)
            .connect_timeout(Duration::from_secs(10));
        if let Some(ref p_url) = proxy_url
            && !p_url.trim().is_empty()
            && let Ok(p) = reqwest::Proxy::all(p_url.trim())
        {
            builder = builder.proxy(p);
        }
        if let Ok(ca_path) = std::env::var("WEPOST_CA_CERT_PEM")
            && !ca_path.trim().is_empty()
            && let Ok(pem_bytes) = std::fs::read(ca_path.trim())
            && let Ok(certs) = reqwest::Certificate::from_pem_bundle(&pem_bytes)
        {
            for c in certs {
                builder = builder.add_root_certificate(c);
            }
        }
        let client = builder.build().unwrap_or_else(|_| reqwest::Client::new());

        let has_non_empty_body = body.as_deref().is_some_and(|b| !b.is_empty());
        let mut m = reqwest::Method::from_bytes(method.as_bytes()).unwrap_or(reqwest::Method::GET);
        if has_non_empty_body && m == reqwest::Method::GET {
            m = reqwest::Method::POST;
        }
        let has_accept = headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("accept"));
        let has_ct = headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"));

        let mut req = client.request(m.clone(), &url_bg);
        if !has_accept {
            req = req.header("Accept", "text/event-stream");
        }
        for (k, v) in headers {
            req = req.header(k, v);
        }
        if let Some(b) = body
            && !b.is_empty()
        {
            if !has_ct && m == reqwest::Method::POST {
                req = req.header("Content-Type", "application/json");
            }
            req = req.body(b);
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                push_event(
                    &events_bg,
                    &version_bg,
                    Some(&wake_tx),
                    EventDir::Error,
                    None,
                    format!("SSE 连接失败: {e}"),
                );
                return;
            }
        };

        let status = resp.status();
        if !status.is_success() {
            let err_body = resp.text().await.unwrap_or_default();
            push_event(
                &events_bg,
                &version_bg,
                Some(&wake_tx),
                EventDir::Error,
                Some(status.as_u16().to_string()),
                format!("HTTP {status}: {err_body}"),
            );
            return;
        }

        connected_bg.store(true, Ordering::Relaxed);
        push_event(
            &events_bg,
            &version_bg,
            Some(&wake_tx),
            EventDir::System,
            Some("open".to_string()),
            format!("流式连接已建立 (HTTP {status})"),
        );

        let mut stream = resp.bytes_stream();
        let mut decoder = SseByteDecoder::default();
        let mut stream_had_error = false;

        while let Some(chunk_res) = stream.next().await {
            match chunk_res {
                Ok(bytes) => {
                    for (ev_type, payload) in decoder.feed_bytes(&bytes) {
                        push_event(
                            &events_bg,
                            &version_bg,
                            Some(&wake_tx),
                            EventDir::Received,
                            ev_type,
                            payload,
                        );
                    }
                }
                Err(e) => {
                    stream_had_error = true;
                    push_event(
                        &events_bg,
                        &version_bg,
                        Some(&wake_tx),
                        EventDir::Error,
                        None,
                        format!("流读取中断: {e}"),
                    );
                    break;
                }
            }
        }

        for (ev_type, payload) in decoder.finish(!stream_had_error) {
            push_event(
                &events_bg,
                &version_bg,
                Some(&wake_tx),
                EventDir::Received,
                ev_type,
                payload,
            );
        }
        connected_bg.store(false, Ordering::Relaxed);
        let id_hint = decoder
            .last_event_id
            .map(|id| format!(" (Last-Event-ID: {id})"))
            .unwrap_or_default();
        push_event(
            &events_bg,
            &version_bg,
            Some(&wake_tx),
            EventDir::System,
            Some("end".to_string()),
            format!("流式响应已结束{id_hint}"),
        );
    });

    RealtimeSession {
        protocol: "SSE".to_string(),
        url,
        connected,
        events,
        version,
        wake_rx: Some(wake_rx),
        tx: None,
        abort_handle: handle.abort_handle(),
    }
}

fn push_event(
    events: &Arc<Mutex<Vec<RealtimeEvent>>>,
    version: &Arc<AtomicU64>,
    wake_tx: Option<&async_channel::Sender<()>>,
    direction: EventDir,
    event_type: Option<String>,
    payload: String,
) {
    let size_bytes = payload.len();
    if let Ok(mut list) = events.lock() {
        list.push(RealtimeEvent {
            timestamp: now_hms(),
            direction,
            event_type,
            payload,
            size_bytes,
        });
        if list.len() > MAX_REALTIME_EVENTS {
            let drain_n = list.len() - MAX_REALTIME_EVENTS;
            list.drain(0..drain_n);
        }
        // Enforce total byte budget so high-frequency large messages never OOM
        let mut total_bytes: usize = list.iter().map(|e| e.size_bytes).sum();
        while total_bytes > MAX_REALTIME_TOTAL_BYTES && list.len() > 1 {
            let removed = list.remove(0);
            total_bytes = total_bytes.saturating_sub(removed.size_bytes);
        }
    }
    version.fetch_add(1, Ordering::Relaxed);
    if let Some(tx) = wake_tx {
        let _ = tx.try_send(());
    }
}

/// Package a GraphQL query and variables JSON string into a standard JSON request body.
/// Reconnect backoff configuration for SSE / WebSocket (#038).
#[derive(Debug, Clone)]
pub struct ReconnectConfig {
    pub enabled: bool,
    pub max_retries: u32,
    pub base_delay_ms: u64,
    pub max_delay_ms: u64,
}

impl Default for ReconnectConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_retries: 5,
            base_delay_ms: 1000,
            max_delay_ms: 30_000,
        }
    }
}

impl ReconnectConfig {
    pub fn backoff_delay_ms(&self, attempt: u32, server_retry_ms: Option<u64>) -> u64 {
        if let Some(sr) = server_retry_ms {
            return sr.clamp(100, self.max_delay_ms.max(100));
        }
        let mult = 1u64.checked_shl(attempt.min(10)).unwrap_or(1024);
        self.base_delay_ms
            .saturating_mul(mult)
            .min(self.max_delay_ms.max(100))
    }
}

/// Build Auth + Cookie Jar handshake headers for WebSocket / SSE connections (#039).
pub fn build_realtime_auth_and_cookie_headers(
    auth: Option<&crate::model::AuthConfig>,
    vars: &std::collections::HashMap<String, String>,
    cookies: &[crate::model::CookieRecord],
    url: &str,
    subprotocol: Option<&str>,
    existing: &[(String, String)],
) -> Vec<(String, String)> {
    let mut out = existing.to_vec();
    crate::grpc_engine::apply_grpc_auth_headers(auth, vars, &mut out);
    if let Some(proto) = subprotocol.map(str::trim).filter(|s| !s.is_empty())
        && !out
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("sec-websocket-protocol"))
    {
        out.push(("Sec-WebSocket-Protocol".to_string(), proto.to_string()));
    }
    let has_cookie = out.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie"));
    if !has_cookie
        && let Ok(parsed) = reqwest::Url::parse(url)
        && let Some(host) = parsed.host_str()
    {
        let host_l = host.to_ascii_lowercase();
        let path = parsed.path();
        let is_tls = matches!(parsed.scheme(), "https" | "wss");
        let pairs: Vec<String> = cookies
            .iter()
            .filter(|c| {
                let d = c.domain.trim_start_matches('.').to_ascii_lowercase();
                let domain_ok = if c.host_only {
                    host_l == d
                } else {
                    host_l == d || host_l.ends_with(&format!(".{d}"))
                };
                domain_ok && path.starts_with(c.path.as_str()) && (!c.secure || is_tls)
            })
            .map(|c| format!("{}={}", c.name, c.value))
            .collect();
        if !pairs.is_empty() {
            out.push(("Cookie".to_string(), pairs.join("; ")));
        }
    }
    out
}

/// Millisecond-precision timestamp `HH:MM:SS.mmm` for real-time event streams (#043).
pub fn now_hms_millis() -> String {
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs() + 8 * 3600;
    let ms = dur.subsec_millis();
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        (secs / 3600) % 24,
        (secs / 60) % 60,
        secs % 60,
        ms
    )
}

/// Filter real-time WS/SSE events by direction and keyword (#044).
pub fn filter_realtime_events<'a>(
    events: &'a [RealtimeEvent],
    dir: Option<EventDir>,
    keyword: &str,
) -> Vec<&'a RealtimeEvent> {
    let kw = keyword.trim().to_ascii_lowercase();
    events
        .iter()
        .filter(|e| {
            dir.is_none_or(|d| e.direction == d)
                && (kw.is_empty()
                    || e.payload.to_ascii_lowercase().contains(&kw)
                    || e.event_type
                        .as_deref()
                        .is_some_and(|t| t.to_ascii_lowercase().contains(&kw)))
        })
        .collect()
}

/// Lightweight Socket.IO v4 / Engine.IO event packet parser (`42["event", payload]`) (#048).
pub fn parse_socketio_v4_event(frame: &str) -> Option<(String, serde_json::Value)> {
    let rest = frame.trim().strip_prefix("42")?;
    let json_part = if rest.starts_with('/') {
        rest.split_once(',').map(|(_, r)| r)?
    } else {
        rest
    };
    let arr: serde_json::Value = serde_json::from_str(json_part).ok()?;
    let items = arr.as_array()?;
    let ev_name = items.first()?.as_str()?.to_string();
    let payload = items.get(1).cloned().unwrap_or(serde_json::Value::Null);
    Some((ev_name, payload))
}

pub fn build_graphql_payload(query: &str, variables_json: &str) -> String {
    build_graphql_payload_checked(query, variables_json, None).unwrap_or_else(|_| {
        serde_json::to_string(&serde_json::json!({
            "query": query,
            "variables": {}
        }))
        .unwrap_or_else(|_| "{}".to_string())
    })
}

/// Strict GraphQL payload builder that validates `variables_json` and supports optional `operationName`.
pub fn build_graphql_payload_checked(
    query: &str,
    variables_json: &str,
    operation_name: Option<&str>,
) -> Result<String, String> {
    let vars: serde_json::Value = if variables_json.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(variables_json)
            .map_err(|e| format!("GraphQL Variables JSON 语法错误: {e}"))?
    };
    let mut obj = serde_json::Map::new();
    obj.insert(
        "query".to_string(),
        serde_json::Value::String(query.to_string()),
    );
    obj.insert("variables".to_string(), vars);
    if let Some(op) = operation_name.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert(
            "operationName".to_string(),
            serde_json::Value::String(op.to_string()),
        );
    }
    serde_json::to_string(&serde_json::Value::Object(obj))
        .map_err(|e| format!("序列化 GraphQL 请求失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_graphql_json_payload() {
        let out = build_graphql_payload("query { user(id: $id) { name } }", "{\"id\": 42}");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["variables"]["id"], 42);
        assert!(v["query"].as_str().unwrap().contains("user(id: $id)"));
    }

    #[test]
    fn sse_decoder_preserves_split_utf8_cjk_leading_spaces_and_event_id() {
        let mut dec = SseByteDecoder::default();
        let line = "id: ev-42\nretry: 1500\nevent: delta\ndata:   你好世界\n\n";
        let raw = line.as_bytes();
        let split_at = "id: ev-42\nretry: 1500\nevent: delta\ndata:   ".len() + 1;
        let out1 = dec.feed_bytes(&raw[..split_at]);
        assert!(out1.is_empty());
        let out2 = dec.feed_bytes(&raw[split_at..]);
        assert_eq!(out2.len(), 1);
        assert_eq!(out2[0].0.as_deref(), Some("delta"));
        assert_eq!(out2[0].1, "  你好世界");
        assert_eq!(dec.last_event_id.as_deref(), Some("ev-42"));
        assert_eq!(dec.retry_ms, Some(1500));
    }

    #[test]
    fn sse_decoder_resets_event_type_on_blank_line_without_data() {
        let mut dec = SseByteDecoder::default();
        let out = dec.feed_bytes(b"event: custom\n\ndata: hello\n\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0.as_deref(), Some("message"));
        assert_eq!(out[0].1, "hello");
    }

    #[test]
    fn push_event_and_send_text_enforce_2000_cap_and_bump_version() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let handle = rt.spawn(async {});
        let session = RealtimeSession {
            protocol: "WS".to_string(),
            url: "ws://localhost/test".to_string(),
            connected: Arc::new(AtomicBool::new(true)),
            events: Arc::new(Mutex::new(Vec::new())),
            version: Arc::new(AtomicU64::new(0)),
            wake_rx: None,
            tx: Some(tx),
            abort_handle: handle.abort_handle(),
        };
        for i in 0..2050 {
            session.send_text(format!("msg-{i}")).unwrap();
        }
        let snap = session.snapshot_events();
        assert_eq!(snap.len(), 2000);
        assert_eq!(snap.last().unwrap().payload, "msg-2049");
        assert_eq!(session.event_version(), 2050);
    }
}

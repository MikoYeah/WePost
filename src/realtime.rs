use futures_util::{SinkExt, StreamExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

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

pub struct RealtimeSession {
    #[allow(dead_code)]
    pub protocol: String, // "WS" | "SSE"
    #[allow(dead_code)]
    pub url: String,
    pub connected: Arc<AtomicBool>,
    pub events: Arc<Mutex<Vec<RealtimeEvent>>>,
    pub tx: Option<mpsc::UnboundedSender<String>>,
    pub abort_handle: tokio::task::AbortHandle,
}

impl Drop for RealtimeSession {
    fn drop(&mut self) {
        self.connected.store(false, Ordering::Relaxed);
        self.abort_handle.abort();
    }
}

impl RealtimeSession {
    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }

    pub fn send_text(&self, text: String) -> Result<(), String> {
        let Some(tx) = &self.tx else {
            return Err("当前会话不支持发送消息".to_string());
        };
        if !self.is_connected() {
            return Err("连接已断开".to_string());
        }
        tx.send(text.clone())
            .map_err(|e| format!("发送失败: {e}"))?;
        push_event(&self.events, EventDir::Sent, None, text);
        Ok(())
    }

    pub fn disconnect(&self) {
        self.connected.store(false, Ordering::Relaxed);
        self.abort_handle.abort();
        push_event(
            &self.events,
            EventDir::System,
            Some("closed".to_string()),
            "连接已手动断开".to_string(),
        );
    }

    pub fn snapshot_events(&self) -> Vec<RealtimeEvent> {
        self.events
            .lock()
            .map(|v| v.clone())
            .unwrap_or_default()
    }

    pub fn clear_events(&self) {
        if let Ok(mut v) = self.events.lock() {
            v.clear();
        }
    }
}

pub fn now_hms() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Approximate local time (UTC+8 fallback if no chrono)
    let local = secs + 8 * 3600;
    let h = (local / 3600) % 24;
    let m = (local / 60) % 60;
    let s = local % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

/// Connect to a WebSocket endpoint (`ws://` or `wss://`) on the given Tokio runtime.
pub fn connect_websocket(
    rt: &tokio::runtime::Runtime,
    url: String,
    headers: Vec<(String, String)>,
) -> RealtimeSession {
    let connected = Arc::new(AtomicBool::new(false));
    let events = Arc::new(Mutex::new(vec![RealtimeEvent {
        timestamp: now_hms(),
        direction: EventDir::System,
        event_type: Some("connecting".to_string()),
        payload: format!("正在连接 WebSocket: {url} ..."),
        size_bytes: 0,
    }]));
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    let connected_bg = connected.clone();
    let events_bg = events.clone();
    let url_bg = url.clone();

    let handle = rt.spawn(async move {
        let mut req = match url_bg.clone().into_client_request() {
            Ok(r) => r,
            Err(e) => {
                push_event(&events_bg, EventDir::Error, None, format!("无效 WebSocket URL: {e}"));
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

        let ws_stream = match tokio_tungstenite::connect_async(req).await {
            Ok((stream, resp)) => {
                connected_bg.store(true, Ordering::Relaxed);
                push_event(
                    &events_bg,
                    EventDir::System,
                    Some("open".to_string()),
                    format!("已连接 (HTTP {})", resp.status()),
                );
                stream
            }
            Err(e) => {
                push_event(&events_bg, EventDir::Error, None, format!("连接失败: {e}"));
                return;
            }
        };

        let (mut write, mut read) = ws_stream.split();

        loop {
            tokio::select! {
                maybe_msg = read.next() => {
                    match maybe_msg {
                        Some(Ok(Message::Text(txt))) => {
                            push_event(&events_bg, EventDir::Received, Some("text".to_string()), txt.to_string());
                        }
                        Some(Ok(Message::Binary(bin))) => {
                            push_event(
                                &events_bg,
                                EventDir::Received,
                                Some("binary".to_string()),
                                format!("<Binary {} bytes>", bin.len()),
                            );
                        }
                        Some(Ok(Message::Ping(p))) => {
                            push_event(&events_bg, EventDir::System, Some("ping".to_string()), "收到 Ping".to_string());
                            if let Err(e) = write.send(Message::Pong(p)).await {
                                push_event(&events_bg, EventDir::Error, None, format!("发送 Pong 失败: {e}"));
                                break;
                            }
                            let _ = write.flush().await;
                        }
                        Some(Ok(Message::Pong(_))) => {
                            push_event(&events_bg, EventDir::System, Some("pong".to_string()), "收到 Pong".to_string());
                        }
                        Some(Ok(Message::Close(frame))) => {
                            let reason = frame
                                .map(|f| format!("{} {}", f.code, f.reason))
                                .unwrap_or_else(|| "正常关闭".to_string());
                            push_event(
                                &events_bg,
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
                            push_event(&events_bg, EventDir::Error, None, format!("读取错误: {e}"));
                            break;
                        }
                        None => {
                            push_event(
                                &events_bg,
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
                        Some(out_msg) => {
                            if let Err(e) = write.send(Message::Text(out_msg.into())).await {
                                push_event(&events_bg, EventDir::Error, None, format!("发送失败: {e}"));
                                break;
                            }
                        }
                        None => {
                            let _ = write.send(Message::Close(None)).await;
                            let _ = write.flush().await;
                            break;
                        }
                    }
                }
            }
        }
        connected_bg.store(false, Ordering::Relaxed);
    });

    RealtimeSession {
        protocol: "WS".to_string(),
        url,
        connected,
        events,
        tx: Some(tx),
        abort_handle: handle.abort_handle(),
    }
}

#[derive(Default)]
struct SseByteDecoder {
    raw_buf: Vec<u8>,
    cur_event: Option<String>,
    cur_data: Vec<String>,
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

    fn finish(&mut self) -> Vec<(Option<String>, String)> {
        let mut emitted = Vec::new();
        if !self.raw_buf.is_empty() {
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
        }
        if !self.cur_data.is_empty() {
            let ev = self.cur_event.take().or_else(|| Some("message".to_string()));
            emitted.push((ev, self.cur_data.join("\n")));
            self.cur_data.clear();
        }
        self.cur_event = None;
        emitted
    }

    fn process_line(&mut self, line: String, emitted: &mut Vec<(Option<String>, String)>) {
        if line.is_empty() {
            if !self.cur_data.is_empty() {
                let ev = self.cur_event.take().or_else(|| Some("message".to_string()));
                emitted.push((ev, self.cur_data.join("\n")));
                self.cur_data.clear();
            } else {
                // Reset pending event type on blank line even if no data lines were seen
                self.cur_event = None;
            }
        } else if let Some(ev) = line.strip_prefix("event:") {
            self.cur_event = Some(ev.strip_prefix(' ').unwrap_or(ev).trim().to_string());
        } else if let Some(d) = line.strip_prefix("data:") {
            // WHATWG SSE spec: strip at most ONE leading U+0020 SPACE after `data:`
            self.cur_data.push(d.strip_prefix(' ').unwrap_or(d).to_string());
        } else if !line.starts_with(':') && !line.starts_with("id:") && !line.starts_with("retry:") {
            // Fallback for non-SSE raw streaming lines (e.g. NDJSON)
            emitted.push((Some("chunk".to_string()), line));
        }
    }
}

/// Connect to an SSE (Server-Sent Events) / HTTP streaming endpoint.
pub fn connect_sse(
    rt: &tokio::runtime::Runtime,
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
) -> RealtimeSession {
    let connected = Arc::new(AtomicBool::new(false));
    let events = Arc::new(Mutex::new(vec![RealtimeEvent {
        timestamp: now_hms(),
        direction: EventDir::System,
        event_type: Some("connecting".to_string()),
        payload: format!("正在建立 SSE 流式连接: {url} ..."),
        size_bytes: 0,
    }]));

    let connected_bg = connected.clone();
    let events_bg = events.clone();
    let url_bg = url.clone();

    let handle = rt.spawn(async move {
        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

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
                push_event(&events_bg, EventDir::Error, None, format!("SSE 连接失败: {e}"));
                return;
            }
        };

        let status = resp.status();
        if !status.is_success() {
            let err_body = resp.text().await.unwrap_or_default();
            push_event(
                &events_bg,
                EventDir::Error,
                Some(status.as_u16().to_string()),
                format!("HTTP {status}: {err_body}"),
            );
            return;
        }

        connected_bg.store(true, Ordering::Relaxed);
        push_event(
            &events_bg,
            EventDir::System,
            Some("open".to_string()),
            format!("流式连接已建立 (HTTP {status})"),
        );

        let mut stream = resp.bytes_stream();
        let mut decoder = SseByteDecoder::default();

        while let Some(chunk_res) = stream.next().await {
            match chunk_res {
                Ok(bytes) => {
                    for (ev_type, payload) in decoder.feed_bytes(&bytes) {
                        push_event(&events_bg, EventDir::Received, ev_type, payload);
                    }
                }
                Err(e) => {
                    push_event(&events_bg, EventDir::Error, None, format!("流读取中断: {e}"));
                    break;
                }
            }
        }

        for (ev_type, payload) in decoder.finish() {
            push_event(&events_bg, EventDir::Received, ev_type, payload);
        }
        connected_bg.store(false, Ordering::Relaxed);
        push_event(
            &events_bg,
            EventDir::System,
            Some("end".to_string()),
            "流式响应已结束".to_string(),
        );
    });

    RealtimeSession {
        protocol: "SSE".to_string(),
        url,
        connected,
        events,
        tx: None,
        abort_handle: handle.abort_handle(),
    }
}

fn push_event(
    events: &Arc<Mutex<Vec<RealtimeEvent>>>,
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
        if list.len() > 2000 {
            let drain_n = list.len() - 2000;
            list.drain(0..drain_n);
        }
    }
}

/// Package a GraphQL query and variables JSON string into a standard JSON request body.
pub fn build_graphql_payload(query: &str, variables_json: &str) -> String {
    let vars: serde_json::Value = if variables_json.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(variables_json).unwrap_or(serde_json::json!({}))
    };
    serde_json::to_string(&serde_json::json!({
        "query": query,
        "variables": vars
    }))
    .unwrap_or_else(|_| "{}".to_string())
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
    fn sse_decoder_preserves_split_utf8_cjk_and_leading_spaces() {
        let mut dec = SseByteDecoder::default();
        let line = "event: delta\ndata:   你好世界\n\n";
        let raw = line.as_bytes();
        // Split right in the middle of the multi-byte UTF-8 sequence for '你'
        let split_at = "event: delta\ndata:   ".len() + 1;
        let out1 = dec.feed_bytes(&raw[..split_at]);
        assert!(out1.is_empty());
        let out2 = dec.feed_bytes(&raw[split_at..]);
        assert_eq!(out2.len(), 1);
        assert_eq!(out2[0].0.as_deref(), Some("delta"));
        // Strips at most ONE space after `data:`, preserving the remaining two spaces
        assert_eq!(out2[0].1, "  你好世界");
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
    fn push_event_and_send_text_enforce_2000_cap() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let handle = rt.spawn(async {});
        let session = RealtimeSession {
            protocol: "WS".to_string(),
            url: "ws://localhost/test".to_string(),
            connected: Arc::new(AtomicBool::new(true)),
            events: Arc::new(Mutex::new(Vec::new())),
            tx: Some(tx),
            abort_handle: handle.abort_handle(),
        };
        for i in 0..2050 {
            session.send_text(format!("msg-{i}")).unwrap();
        }
        let snap = session.snapshot_events();
        assert_eq!(snap.len(), 2000);
        assert_eq!(snap.last().unwrap().payload, "msg-2049");
    }
}

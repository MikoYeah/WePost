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
        let size_bytes = text.len();
        tx.send(text.clone())
            .map_err(|e| format!("发送失败: {e}"))?;
        if let Ok(mut list) = self.events.lock() {
            list.push(RealtimeEvent {
                timestamp: now_hms(),
                direction: EventDir::Sent,
                event_type: None,
                payload: text,
                size_bytes,
            });
        }
        Ok(())
    }

    pub fn disconnect(&self) {
        self.connected.store(false, Ordering::Relaxed);
        self.abort_handle.abort();
        if let Ok(mut list) = self.events.lock() {
            list.push(RealtimeEvent {
                timestamp: now_hms(),
                direction: EventDir::System,
                event_type: Some("closed".to_string()),
                payload: "连接已手动断开".to_string(),
                size_bytes: 0,
            });
        }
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
        let events_rx = events_bg.clone();
        let connected_rx = connected_bg.clone();

        let read_task = tokio::spawn(async move {
            while let Some(msg_res) = read.next().await {
                match msg_res {
                    Ok(Message::Text(txt)) => {
                        let s = txt.to_string();
                        push_event(&events_rx, EventDir::Received, Some("text".to_string()), s);
                    }
                    Ok(Message::Binary(bin)) => {
                        push_event(
                            &events_rx,
                            EventDir::Received,
                            Some("binary".to_string()),
                            format!("<Binary {} bytes>", bin.len()),
                        );
                    }
                    Ok(Message::Ping(_)) => {
                        push_event(&events_rx, EventDir::System, Some("ping".to_string()), "收到 Ping".to_string());
                    }
                    Ok(Message::Pong(_)) => {
                        push_event(&events_rx, EventDir::System, Some("pong".to_string()), "收到 Pong".to_string());
                    }
                    Ok(Message::Close(frame)) => {
                        let reason = frame
                            .map(|f| format!("{} {}", f.code, f.reason))
                            .unwrap_or_else(|| "正常关闭".to_string());
                        push_event(&events_rx, EventDir::System, Some("close".to_string()), format!("服务端关闭连接: {reason}"));
                        break;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        push_event(&events_rx, EventDir::Error, None, format!("读取错误: {e}"));
                        break;
                    }
                }
            }
            connected_rx.store(false, Ordering::Relaxed);
        });

        while let Some(out_msg) = rx.recv().await {
            if let Err(e) = write.send(Message::Text(out_msg.into())).await {
                push_event(&events_bg, EventDir::Error, None, format!("发送失败: {e}"));
                break;
            }
        }
        connected_bg.store(false, Ordering::Relaxed);
        read_task.abort();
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

        let m = reqwest::Method::from_bytes(method.as_bytes()).unwrap_or(reqwest::Method::GET);
        let mut req = client.request(m, &url_bg).header("Accept", "text/event-stream");
        for (k, v) in headers {
            req = req.header(k, v);
        }
        if let Some(b) = body {
            if !b.is_empty() {
                req = req.body(b);
            }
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
        let mut buf = String::new();
        let mut cur_event: Option<String> = None;
        let mut cur_data: Vec<String> = Vec::new();

        while let Some(chunk_res) = stream.next().await {
            match chunk_res {
                Ok(bytes) => {
                    buf.push_str(&String::from_utf8_lossy(&bytes));
                    while let Some(pos) = buf.find('\n') {
                        let line = buf[..pos].trim_end_matches('\r').to_string();
                        buf.drain(..=pos);
                        if line.is_empty() {
                            if !cur_data.is_empty() {
                                let payload = cur_data.join("\n");
                                push_event(
                                    &events_bg,
                                    EventDir::Received,
                                    cur_event.take().or_else(|| Some("message".to_string())),
                                    payload,
                                );
                                cur_data.clear();
                            }
                        } else if let Some(ev) = line.strip_prefix("event:") {
                            cur_event = Some(ev.trim().to_string());
                        } else if let Some(d) = line.strip_prefix("data:") {
                            cur_data.push(d.trim_start().to_string());
                        } else if !line.starts_with(':') && !line.starts_with("id:") && !line.starts_with("retry:") {
                            // Fallback for non-SSE raw streaming lines (e.g. NDJSON)
                            push_event(&events_bg, EventDir::Received, Some("chunk".to_string()), line);
                        }
                    }
                }
                Err(e) => {
                    push_event(&events_bg, EventDir::Error, None, format!("流读取中断: {e}"));
                    break;
                }
            }
        }

        if !cur_data.is_empty() {
            push_event(
                &events_bg,
                EventDir::Received,
                cur_event.take().or_else(|| Some("message".to_string())),
                cur_data.join("\n"),
            );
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
}

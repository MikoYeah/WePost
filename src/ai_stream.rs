//! AI / LLM Streaming (SSE & NDJSON) and non-streaming response analyzer.
//! Supports OpenAI Chat Completions, OpenAI Responses API, Anthropic Messages,
//! Google Gemini (`streamGenerateContent`), DeepSeek / Qwen / Moonshot / OpenRouter
//! (`reasoning_content` & `<think>`), and Ollama NDJSON.

use crate::model::{AiGeneratedImage, AiSseEventItem, AiStreamMetrics};
use serde_json::Value;

const MAX_RECORDED_EVENTS: usize = 600;
const MAX_EXTRACTED_IMAGES: usize = 8;

/// Sniff image MIME type from decoded magic bytes.
pub fn detect_image_mime_from_bytes(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.len() >= 26 && bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else if bytes.starts_with(b"<svg") || bytes.starts_with(b"<?xml") {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]);
        if head.contains("<svg") {
            Some("image/svg+xml")
        } else {
            None
        }
    } else {
        None
    }
}

/// Decode a `data:image/...;base64,...` URI or raw Base64 image string into `(mime_type, raw_bytes)`.
pub fn decode_image_b64_or_data_uri(
    raw: &str,
    hint_mime: Option<&str>,
) -> Option<(String, Vec<u8>)> {
    let trimmed = raw.trim();
    if trimmed.len() < 40 || trimmed.len() > 24 * 1024 * 1024 {
        return None;
    }
    let (uri_mime, b64) = if let Some(rest) = trimmed.strip_prefix("data:") {
        let (meta, payload) = rest.split_once(',')?;
        if !meta.to_ascii_lowercase().contains("base64") {
            return None;
        }
        let mime = meta.split(';').next().unwrap_or("").trim();
        if !mime.to_ascii_lowercase().starts_with("image/") {
            return None;
        }
        (Some(mime.to_string()), payload.trim())
    } else {
        // Fast prefix check when no hint_mime is provided, avoiding decoding arbitrary long text
        if hint_mime.is_none() {
            let starts_like_img = trimmed.starts_with("iVBOR")
                || trimmed.starts_with("/9j/")
                || trimmed.starts_with("R0lGOD")
                || trimmed.starts_with("UklGR")
                || trimmed.starts_with("Qk")
                || trimmed.starts_with("PHN2Zy");
            if !starts_like_img {
                return None;
            }
        }
        (None, trimmed)
    };
    let bytes = crate::toolbox::base64_decode(b64).ok()?;
    if bytes.len() < 16 {
        return None;
    }
    let detected = detect_image_mime_from_bytes(&bytes);
    let mime = detected
        .map(str::to_string)
        .or(uri_mime)
        .or_else(|| hint_mime.map(str::to_string))?;
    if detected.is_none() && !mime.to_ascii_lowercase().starts_with("image/") {
        return None;
    }
    Some((mime, bytes))
}

/// Walk a parsed JSON response (up to depth 8) and extract up to 8 embedded Base64 images
/// as `(json_path, mime_type, raw_bytes)`.
pub fn extract_embedded_json_images(val: &Value) -> Vec<(String, String, Vec<u8>)> {
    fn walk(v: &Value, path: &str, depth: usize, out: &mut Vec<(String, String, Vec<u8>)>) {
        if depth > 8 || out.len() >= MAX_EXTRACTED_IMAGES {
            return;
        }
        match v {
            Value::String(s) => {
                if let Some((mime, bytes)) = decode_image_b64_or_data_uri(s, None) {
                    out.push((path.to_string(), mime, bytes));
                }
            }
            Value::Object(map) => {
                let sibling_mime = map
                    .get("mimeType")
                    .or_else(|| map.get("mime_type"))
                    .or_else(|| map.get("media_type"))
                    .and_then(|m| m.as_str())
                    .filter(|m| m.to_ascii_lowercase().starts_with("image/"));
                for (k, child) in map {
                    if out.len() >= MAX_EXTRACTED_IMAGES {
                        break;
                    }
                    let next_path = format!("{path}.{k}");
                    if let Value::String(s) = child
                        && let Some(hm) = sibling_mime
                        && matches!(
                            k.as_str(),
                            "data" | "b64_json" | "base64" | "image" | "imageBase64"
                        )
                    {
                        if let Some((mime, bytes)) = decode_image_b64_or_data_uri(s, Some(hm)) {
                            out.push((next_path, mime, bytes));
                            continue;
                        }
                    }
                    walk(child, &next_path, depth + 1, out);
                }
            }
            Value::Array(arr) => {
                for (i, child) in arr.iter().enumerate() {
                    if out.len() >= MAX_EXTRACTED_IMAGES {
                        break;
                    }
                    walk(child, &format!("{path}[{i}]"), depth + 1, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(val, "$", 0, &mut out);
    out
}

/// Extract inline `![alt](data:image/...;base64,...)` images from Markdown text.
pub fn extract_markdown_data_uri_images(text: &str) -> Vec<(String, String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(bang) = rest.find("![") {
        if out.len() >= MAX_EXTRACTED_IMAGES {
            break;
        }
        let after_bang = &rest[bang + 2..];
        let Some(close_br) = after_bang.find("](") else {
            break;
        };
        let alt = after_bang[..close_br].trim();
        let after_paren = &after_bang[close_br + 2..];
        let Some(close_p) = after_paren.find(')') else {
            break;
        };
        let uri = after_paren[..close_p].trim();
        if uri.starts_with("data:image/")
            && let Some((mime, bytes)) = decode_image_b64_or_data_uri(uri, None)
        {
            let label = if alt.is_empty() {
                format!("图片 #{}", out.len() + 1)
            } else {
                alt.to_string()
            };
            out.push((label, mime, bytes));
        }
        rest = &after_paren[close_p + 1..];
    }
    out
}

/// Remove verbose `![alt](data:image/...;base64,...)` spans from Markdown once they are
/// rendered natively in the AI image gallery so Base64 payloads do not flood the prose view.
pub fn strip_markdown_data_uri_images(text: &str) -> String {
    if !text.contains("data:image/") {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(bang) = rest.find("![") {
        let after_bang = &rest[bang + 2..];
        let Some(close_br) = after_bang.find("](") else {
            break;
        };
        let after_paren = &after_bang[close_br + 2..];
        let Some(close_p) = after_paren.find(')') else {
            break;
        };
        let uri = after_paren[..close_p].trim();
        if uri.starts_with("data:image/") {
            out.push_str(&rest[..bang]);
            rest = &after_paren[close_p + 1..];
        } else {
            let keep_end = bang + 2 + close_br + 2 + close_p + 1;
            out.push_str(&rest[..keep_end]);
            rest = &rest[keep_end..];
        }
    }
    out.push_str(rest);
    out
}

/// Streaming accumulator fed incrementally as HTTP chunks arrive.
pub struct AiStreamAccumulator {
    raw_buf: Vec<u8>,
    cur_event: Option<String>,
    cur_data: Vec<String>,
    metrics: AiStreamMetrics,
    recognized_ai: bool,
    /// Tracks inline `<think>...</think>` tag state inside `content` deltas.
    in_inline_think: bool,
    inline_tag_buf: String,
    /// OpenAI streamed tool calls indexed by `index`.
    tool_slots: Vec<(String, String)>,
    first_token_elapsed_ms: Option<u64>,
    last_token_elapsed_ms: Option<u64>,
}

impl AiStreamAccumulator {
    #[allow(dead_code)]
    pub fn new(ttfb_ms: u64) -> Self {
        Self::with_requested_model(ttfb_ms, None)
    }

    pub fn with_requested_model(ttfb_ms: u64, requested_model: Option<String>) -> Self {
        Self {
            raw_buf: Vec::new(),
            cur_event: None,
            cur_data: Vec::new(),
            metrics: AiStreamMetrics {
                provider: "SSE".to_string(),
                requested_model,
                is_streaming: true,
                ttfb_ms,
                ..Default::default()
            },
            recognized_ai: false,
            in_inline_think: false,
            inline_tag_buf: String::new(),
            tool_slots: Vec::new(),
            first_token_elapsed_ms: None,
            last_token_elapsed_ms: None,
        }
    }

    /// Feed incoming HTTP chunk bytes along with `elapsed_ms` measured from `send_start`.
    /// Returns `true` if the very first content/reasoning token was just observed in this chunk.
    pub fn feed_bytes(&mut self, bytes: &[u8], elapsed_ms: u64) -> bool {
        let had_ttft = self.metrics.ttft_ms.is_some();
        self.raw_buf.extend_from_slice(bytes);
        while let Some(pos) = self.raw_buf.iter().position(|&b| b == b'\n') {
            let line_end = if pos > 0 && self.raw_buf[pos - 1] == b'\r' {
                pos - 1
            } else {
                pos
            };
            let line = String::from_utf8_lossy(&self.raw_buf[..line_end]).into_owned();
            self.raw_buf.drain(..=pos);
            self.process_line(&line, elapsed_ms);
        }
        !had_ttft && self.metrics.ttft_ms.is_some()
    }

    /// Flush remaining buffered bytes when the stream closes.
    pub fn finish(&mut self, elapsed_ms: u64) {
        if !self.raw_buf.is_empty() {
            let line_end = if self.raw_buf.last() == Some(&b'\r') {
                self.raw_buf.len() - 1
            } else {
                self.raw_buf.len()
            };
            let line = String::from_utf8_lossy(&self.raw_buf[..line_end]).into_owned();
            self.raw_buf.clear();
            if !line.is_empty() {
                self.process_line(&line, elapsed_ms);
            }
        }
        if !self.cur_data.is_empty() {
            let ev = self.cur_event.take();
            let payload = self.cur_data.join("\n");
            self.cur_data.clear();
            self.handle_payload(ev.as_deref(), &payload, elapsed_ms);
        }
        self.flush_inline_tag_buf();
        self.metrics.is_streaming = false;
        self.recompute_timing(elapsed_ms);
    }

    pub fn is_recognized_ai(&self) -> bool {
        self.recognized_ai
    }

    pub fn snapshot(&mut self, elapsed_ms: u64) -> Option<AiStreamMetrics> {
        if !self.recognized_ai && self.metrics.chunk_count == 0 {
            return None;
        }
        self.recompute_timing(elapsed_ms);
        let mut snap = self.metrics.clone();
        snap.tool_calls = self
            .tool_slots
            .iter()
            .filter(|(n, a)| !n.is_empty() || !a.is_empty())
            .cloned()
            .collect();
        Some(snap)
    }

    fn process_line(&mut self, line: &str, elapsed_ms: u64) {
        if line.is_empty() {
            if !self.cur_data.is_empty() {
                let ev = self.cur_event.take();
                let payload = self.cur_data.join("\n");
                self.cur_data.clear();
                self.handle_payload(ev.as_deref(), &payload, elapsed_ms);
            } else {
                self.cur_event = None;
            }
        } else if let Some(ev) = line.strip_prefix("event:") {
            self.cur_event = Some(ev.strip_prefix(' ').unwrap_or(ev).trim().to_string());
        } else if let Some(d) = line.strip_prefix("data:") {
            self.cur_data
                .push(d.strip_prefix(' ').unwrap_or(d).to_string());
        } else if !line.starts_with(':') && !line.starts_with("id:") && !line.starts_with("retry:")
        {
            // NDJSON / JSONL streaming line (e.g. Ollama `/api/chat` or `/api/generate`)
            let trimmed = line.trim();
            if trimmed.starts_with('{') && trimmed.ends_with('}') {
                self.handle_payload(Some("ndjson"), trimmed, elapsed_ms);
            }
        }
    }

    fn record_event(&mut self, elapsed_ms: u64, kind: &str, preview: String) {
        self.metrics.chunk_count += 1;
        let is_critical_tail = matches!(kind, "usage" | "done" | "tool" | "error");
        let trimmed: String = preview.chars().take(180).collect();
        let item = AiSseEventItem {
            seq: self.metrics.chunk_count,
            elapsed_ms,
            kind: kind.to_string(),
            preview: trimmed,
        };
        if self.metrics.events.len() < MAX_RECORDED_EVENTS {
            self.metrics.events.push(item);
        } else if is_critical_tail {
            // Preserve distinct tail slots for tool/usage/error/done so `done` never overwrites `usage`
            if let Some(existing) = self
                .metrics
                .events
                .iter_mut()
                .rev()
                .take(8)
                .find(|ev| ev.kind == kind)
            {
                *existing = item;
            } else if let Some(slot) = self
                .metrics
                .events
                .iter_mut()
                .rev()
                .take(8)
                .find(|ev| !matches!(ev.kind.as_str(), "usage" | "done" | "tool" | "error"))
            {
                *slot = item;
            } else if let Some(last_slot) = self.metrics.events.last_mut() {
                *last_slot = item;
            }
        }
    }

    fn mark_first_token(&mut self, elapsed_ms: u64, is_content: bool) {
        if self.metrics.ttft_ms.is_none() {
            self.metrics.ttft_ms = Some(elapsed_ms);
            self.first_token_elapsed_ms = Some(elapsed_ms);
        }
        if is_content && self.metrics.ttfc_ms.is_none() {
            self.metrics.ttfc_ms = Some(elapsed_ms);
        }
        self.last_token_elapsed_ms = Some(elapsed_ms);
        self.metrics.token_chunks += 1;
    }

    /// Append a `content` delta while transparently splitting inline `<think>...</think>` blocks.
    fn push_content_with_inline_think(&mut self, delta: &str, elapsed_ms: u64) {
        if delta.is_empty() {
            return;
        }
        // Fast path when no `<` or `>` or pending tag buffer and not inside `<think>`
        if !self.in_inline_think && self.inline_tag_buf.is_empty() && !delta.contains('<') {
            self.metrics.content_text.push_str(delta);
            self.mark_first_token(elapsed_ms, true);
            return;
        }
        self.inline_tag_buf.push_str(delta);
        loop {
            if self.in_inline_think {
                if let Some(pos) = self.inline_tag_buf.find("</think>") {
                    let thought = self.inline_tag_buf[..pos].to_string();
                    if !thought.is_empty() {
                        self.metrics.reasoning_text.push_str(&thought);
                        self.mark_first_token(elapsed_ms, false);
                    }
                    self.inline_tag_buf.drain(..pos + "</think>".len());
                    self.in_inline_think = false;
                } else {
                    // Keep at most 8 trailing chars in case `</think>` spans chunks
                    let safe_len = safe_prefix_len(&self.inline_tag_buf, "</think>".len());
                    if safe_len > 0 {
                        let thought = self.inline_tag_buf[..safe_len].to_string();
                        self.metrics.reasoning_text.push_str(&thought);
                        self.mark_first_token(elapsed_ms, false);
                        self.inline_tag_buf.drain(..safe_len);
                    }
                    break;
                }
            } else if let Some(pos) = self.inline_tag_buf.find("<think>") {
                let pre = self.inline_tag_buf[..pos].to_string();
                if !pre.trim().is_empty() || !self.metrics.content_text.is_empty() {
                    self.metrics.content_text.push_str(&pre);
                    if !pre.is_empty() {
                        self.mark_first_token(elapsed_ms, true);
                    }
                }
                self.inline_tag_buf.drain(..pos + "<think>".len());
                self.in_inline_think = true;
            } else {
                let safe_len = safe_prefix_len(&self.inline_tag_buf, "<think>".len());
                if safe_len > 0 {
                    let txt = self.inline_tag_buf[..safe_len].to_string();
                    self.metrics.content_text.push_str(&txt);
                    self.mark_first_token(elapsed_ms, true);
                    self.inline_tag_buf.drain(..safe_len);
                }
                break;
            }
        }
    }

    fn flush_inline_tag_buf(&mut self) {
        if self.inline_tag_buf.is_empty() {
            return;
        }
        let rest = std::mem::take(&mut self.inline_tag_buf);
        if self.in_inline_think {
            self.metrics.reasoning_text.push_str(&rest);
        } else {
            self.metrics.content_text.push_str(&rest);
        }
    }

    fn recompute_timing(&mut self, now_elapsed_ms: u64) {
        let end_ms = if self.metrics.is_streaming {
            now_elapsed_ms
        } else {
            self.last_token_elapsed_ms.unwrap_or(now_elapsed_ms)
        };
        if let Some(first_ms) = self.first_token_elapsed_ms {
            let gen_ms = end_ms.saturating_sub(first_ms);
            self.metrics.generation_ms = gen_ms;
            let gen_secs = (gen_ms as f64) / 1000.0;
            if gen_secs >= 0.05 {
                if let Some(comp) = self.metrics.completion_tokens.filter(|&c| c > 0) {
                    self.metrics.tokens_per_sec = Some((comp as f64) / gen_secs);
                    self.metrics.is_tps_estimated = false;
                } else if self.metrics.token_chunks > 1 {
                    self.metrics.tokens_per_sec =
                        Some((self.metrics.token_chunks as f64) / gen_secs);
                    self.metrics.is_tps_estimated = true;
                }
            }
        }
    }

    fn handle_payload(&mut self, event_name: Option<&str>, raw: &str, elapsed_ms: u64) {
        let payload = raw.trim();
        if payload.is_empty() {
            return;
        }
        if payload == "[DONE]" {
            self.recognized_ai = true;
            self.record_event(elapsed_ms, "done", "[DONE]".to_string());
            return;
        }
        let Ok(val) = serde_json::from_str::<Value>(payload) else {
            self.record_event(
                elapsed_ms,
                event_name.unwrap_or("event"),
                payload.to_string(),
            );
            return;
        };

        // 1. OpenAI Responses API (`type`: `response.*`)
        if let Some(ev_type) = val
            .get("type")
            .and_then(|v| v.as_str())
            .or(event_name)
            .filter(|t| t.starts_with("response."))
        {
            self.recognized_ai = true;
            self.metrics.provider = "OpenAI Responses".to_string();
            if let Some(m) = val.pointer("/response/model").and_then(|v| v.as_str()) {
                self.metrics.model = Some(m.to_string());
            }
            match ev_type {
                "response.output_text.delta" => {
                    if let Some(d) = val.get("delta").and_then(|v| v.as_str()) {
                        self.push_content_with_inline_think(d, elapsed_ms);
                        self.record_event(elapsed_ms, "content", d.to_string());
                        return;
                    }
                }
                "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                    if let Some(d) = val.get("delta").and_then(|v| v.as_str()) {
                        self.metrics.reasoning_text.push_str(d);
                        self.mark_first_token(elapsed_ms, false);
                        self.record_event(elapsed_ms, "reasoning", d.to_string());
                        return;
                    }
                }
                "response.completed" | "response.incomplete" => {
                    if let Some(u) = val.pointer("/response/usage") {
                        self.extract_usage(u);
                    }
                    if let Some(st) = val.pointer("/response/status").and_then(|v| v.as_str()) {
                        self.metrics.finish_reason = Some(st.to_string());
                    }
                    self.record_event(elapsed_ms, "done", ev_type.to_string());
                    return;
                }
                _ => {
                    self.record_event(elapsed_ms, "event", ev_type.to_string());
                    return;
                }
            }
        }

        // 2. Anthropic Messages SSE (`message_start`, `content_block_delta`, `message_delta`, `message_stop`)
        if let Some(ev_type) = val.get("type").and_then(|v| v.as_str())
            && matches!(
                ev_type,
                "message_start"
                    | "content_block_start"
                    | "content_block_delta"
                    | "content_block_stop"
                    | "message_delta"
                    | "message_stop"
                    | "ping"
            )
        {
            self.recognized_ai = true;
            self.metrics.provider = "Anthropic".to_string();
            match ev_type {
                "message_start" => {
                    if let Some(m) = val.pointer("/message/model").and_then(|v| v.as_str()) {
                        self.metrics.model = Some(m.to_string());
                    }
                    if let Some(u) = val.pointer("/message/usage") {
                        self.extract_usage(u);
                    }
                    self.record_event(elapsed_ms, "event", "message_start".to_string());
                }
                "content_block_start" => {
                    let blk_type = val
                        .pointer("/content_block/type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    match blk_type {
                        "tool_use" => {
                            let name = val
                                .pointer("/content_block/name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("tool")
                                .to_string();
                            self.tool_slots.push((name.clone(), String::new()));
                            self.record_event(elapsed_ms, "tool", format!("tool_use: {name}"));
                        }
                        "thinking" => {
                            if let Some(t) = val
                                .pointer("/content_block/thinking")
                                .and_then(|v| v.as_str())
                                && !t.is_empty()
                            {
                                self.metrics.reasoning_text.push_str(t);
                                self.mark_first_token(elapsed_ms, false);
                                self.record_event(elapsed_ms, "reasoning", t.to_string());
                            }
                        }
                        "text" => {
                            if let Some(t) =
                                val.pointer("/content_block/text").and_then(|v| v.as_str())
                                && !t.is_empty()
                            {
                                self.push_content_with_inline_think(t, elapsed_ms);
                                self.record_event(elapsed_ms, "content", t.to_string());
                            }
                        }
                        _ => {}
                    }
                }
                "content_block_delta" => {
                    let delta_type = val
                        .pointer("/delta/type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    match delta_type {
                        "thinking_delta" => {
                            if let Some(t) = val.pointer("/delta/thinking").and_then(|v| v.as_str())
                            {
                                self.metrics.reasoning_text.push_str(t);
                                self.mark_first_token(elapsed_ms, false);
                                self.record_event(elapsed_ms, "reasoning", t.to_string());
                            }
                        }
                        "text_delta" => {
                            if let Some(t) = val.pointer("/delta/text").and_then(|v| v.as_str()) {
                                self.push_content_with_inline_think(t, elapsed_ms);
                                self.record_event(elapsed_ms, "content", t.to_string());
                            }
                        }
                        "input_json_delta" => {
                            if let Some(j) =
                                val.pointer("/delta/partial_json").and_then(|v| v.as_str())
                            {
                                if let Some(last) = self.tool_slots.last_mut() {
                                    last.1.push_str(j);
                                }
                                self.mark_first_token(elapsed_ms, true);
                                self.record_event(elapsed_ms, "tool", j.to_string());
                            }
                        }
                        _ => {
                            if let Some(t) = val.pointer("/delta/text").and_then(|v| v.as_str()) {
                                self.push_content_with_inline_think(t, elapsed_ms);
                                self.record_event(elapsed_ms, "content", t.to_string());
                            }
                        }
                    }
                }
                "message_delta" => {
                    if let Some(sr) = val.pointer("/delta/stop_reason").and_then(|v| v.as_str()) {
                        self.metrics.finish_reason = Some(sr.to_string());
                    }
                    if let Some(u) = val.get("usage") {
                        self.extract_usage(u);
                    }
                    self.record_event(elapsed_ms, "usage", "message_delta".to_string());
                }
                "message_stop" => {
                    self.record_event(elapsed_ms, "done", "message_stop".to_string());
                }
                _ => {}
            }
            return;
        }

        // 3. Google Gemini (`candidates` + `usageMetadata`)
        if let Some(cands) = val.get("candidates").and_then(|v| v.as_array()) {
            self.recognized_ai = true;
            self.metrics.provider = "Gemini".to_string();
            if let Some(m) = val.get("modelVersion").and_then(|v| v.as_str()) {
                self.metrics.model = Some(m.to_string());
            }
            if let Some(u) = val.get("usageMetadata") {
                self.extract_usage(u);
            }
            if let Some(c0) = cands.first() {
                if let Some(fr) = c0.get("finishReason").and_then(|v| v.as_str())
                    && !fr.is_empty()
                {
                    self.metrics.finish_reason = Some(fr.to_string());
                }
                if let Some(parts) = c0.pointer("/content/parts").and_then(|v| v.as_array()) {
                    for part in parts {
                        let is_thought = part
                            .get("thought")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        if let Some(txt) = part.get("text").and_then(|v| v.as_str())
                            && !txt.is_empty()
                        {
                            if is_thought {
                                self.metrics.reasoning_text.push_str(txt);
                                self.mark_first_token(elapsed_ms, false);
                                self.record_event(elapsed_ms, "reasoning", txt.to_string());
                            } else {
                                self.push_content_with_inline_think(txt, elapsed_ms);
                                self.record_event(elapsed_ms, "content", txt.to_string());
                            }
                        } else if let Some(inline) =
                            part.get("inlineData").or_else(|| part.get("inline_data"))
                        {
                            let hint_mime = inline
                                .get("mimeType")
                                .or_else(|| inline.get("mime_type"))
                                .and_then(|v| v.as_str());
                            if let Some(b64) = inline.get("data").and_then(|v| v.as_str())
                                && let Some((mime, bytes)) =
                                    decode_image_b64_or_data_uri(b64, hint_mime)
                            {
                                let idx = self.metrics.generated_images.len() + 1;
                                let byte_len = bytes.len();
                                self.metrics.generated_images.push(AiGeneratedImage {
                                    label: format!("生成图片 #{idx}"),
                                    mime_type: mime.clone(),
                                    bytes: Some(std::sync::Arc::new(bytes)),
                                    url: None,
                                    revised_prompt: None,
                                });
                                self.mark_first_token(elapsed_ms, true);
                                self.record_event(
                                    elapsed_ms,
                                    "image",
                                    format!("{mime} ({byte_len} bytes)"),
                                );
                            }
                        } else if let Some(fc) = part.get("functionCall") {
                            let fname = fc
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("function")
                                .to_string();
                            let args = fc.get("args").map(|v| v.to_string()).unwrap_or_default();
                            self.tool_slots.push((fname.clone(), args.clone()));
                            self.mark_first_token(elapsed_ms, true);
                            self.record_event(elapsed_ms, "tool", format!("{fname}({args})"));
                        }
                    }
                }
            }
            return;
        }

        // 4. OpenAI Chat Completions compatible (OpenAI, DeepSeek, Qwen, Moonshot, OpenRouter, vLLM, Azure)
        if let Some(choices) = val.get("choices").and_then(|v| v.as_array()) {
            self.recognized_ai = true;
            if self.metrics.provider == "SSE" {
                self.metrics.provider = "OpenAI".to_string();
            }
            if let Some(m) = val.get("model").and_then(|v| v.as_str())
                && !m.is_empty()
            {
                self.metrics.model = Some(m.to_string());
            }
            if let Some(u) = val.get("usage")
                && u.is_object()
            {
                self.extract_usage(u);
                if choices.is_empty() {
                    self.record_event(
                        elapsed_ms,
                        "usage",
                        format!(
                            "tokens: {} / {}",
                            self.metrics.prompt_tokens.unwrap_or(0),
                            self.metrics.completion_tokens.unwrap_or(0)
                        ),
                    );
                }
            }
            if let Some(c0) = choices.first() {
                if let Some(fr) = c0.get("finish_reason").and_then(|v| v.as_str())
                    && !fr.is_empty()
                {
                    self.metrics.finish_reason = Some(fr.to_string());
                }
                if let Some(delta) = c0.get("delta") {
                    // Reasoning / Thinking tokens (DeepSeek-R1 `reasoning_content`, OpenRouter/vLLM `reasoning`)
                    if let Some(r) = delta
                        .get("reasoning_content")
                        .or_else(|| delta.get("reasoning"))
                        .or_else(|| delta.get("thinking"))
                        .and_then(|v| v.as_str())
                        && !r.is_empty()
                    {
                        self.metrics.reasoning_text.push_str(r);
                        self.mark_first_token(elapsed_ms, false);
                        self.record_event(elapsed_ms, "reasoning", r.to_string());
                    }
                    // Answer content delta
                    if let Some(c) = delta.get("content").and_then(|v| v.as_str())
                        && !c.is_empty()
                    {
                        self.push_content_with_inline_think(c, elapsed_ms);
                        self.record_event(elapsed_ms, "content", c.to_string());
                    }
                    // Streamed tool_calls
                    if let Some(tcs) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                        for tc in tcs {
                            let idx =
                                tc.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                            while self.tool_slots.len() <= idx {
                                self.tool_slots.push((String::new(), String::new()));
                            }
                            if let Some(name) =
                                tc.pointer("/function/name").and_then(|v| v.as_str())
                            {
                                self.tool_slots[idx].0.push_str(name);
                            }
                            if let Some(args) =
                                tc.pointer("/function/arguments").and_then(|v| v.as_str())
                            {
                                self.tool_slots[idx].1.push_str(args);
                                self.mark_first_token(elapsed_ms, true);
                                self.record_event(elapsed_ms, "tool", args.to_string());
                            }
                        }
                    }
                } else if let Some(txt) = c0.get("text").and_then(|v| v.as_str())
                    && !txt.is_empty()
                {
                    // Legacy completions API
                    self.push_content_with_inline_think(txt, elapsed_ms);
                    self.record_event(elapsed_ms, "content", txt.to_string());
                }
            }
            return;
        }

        // 5. Ollama NDJSON (`/api/chat` & `/api/generate`)
        if val.get("model").is_some()
            && (val.get("message").is_some()
                || val.get("response").is_some()
                || val.get("done").is_some())
        {
            self.recognized_ai = true;
            self.metrics.provider = "Ollama".to_string();
            if let Some(m) = val.get("model").and_then(|v| v.as_str()) {
                self.metrics.model = Some(m.to_string());
            }
            if let Some(t) = val
                .pointer("/message/thinking")
                .or_else(|| val.get("thinking"))
                .and_then(|v| v.as_str())
                && !t.is_empty()
            {
                self.metrics.reasoning_text.push_str(t);
                self.mark_first_token(elapsed_ms, false);
                self.record_event(elapsed_ms, "reasoning", t.to_string());
            }
            if let Some(c) = val
                .pointer("/message/content")
                .or_else(|| val.get("response"))
                .and_then(|v| v.as_str())
                && !c.is_empty()
            {
                self.push_content_with_inline_think(c, elapsed_ms);
                self.record_event(elapsed_ms, "content", c.to_string());
            }
            if val.get("done").and_then(|v| v.as_bool()) == Some(true) {
                if let Some(dr) = val.get("done_reason").and_then(|v| v.as_str()) {
                    self.metrics.finish_reason = Some(dr.to_string());
                }
                if let Some(pe) = val.get("prompt_eval_count").and_then(|v| v.as_u64()) {
                    self.metrics.prompt_tokens = Some(pe);
                }
                if let Some(ec) = val.get("eval_count").and_then(|v| v.as_u64()) {
                    self.metrics.completion_tokens = Some(ec);
                }
                if let (Some(p), Some(c)) =
                    (self.metrics.prompt_tokens, self.metrics.completion_tokens)
                {
                    self.metrics.total_tokens = Some(p + c);
                }
                self.record_event(elapsed_ms, "done", "done: true".to_string());
            }
            return;
        }

        // Generic SSE JSON event fallback
        self.record_event(
            elapsed_ms,
            event_name.unwrap_or("event"),
            payload.to_string(),
        );
    }

    fn extract_usage(&mut self, u: &Value) {
        let cache_creation = u
            .get("cache_creation_input_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if let Some(p) = u
            .get("prompt_tokens")
            .or_else(|| u.get("input_tokens"))
            .or_else(|| u.get("promptTokenCount"))
            .and_then(|v| v.as_u64())
        {
            self.metrics.prompt_tokens = Some(p.saturating_add(cache_creation));
        }
        if let Some(c) = u
            .get("completion_tokens")
            .or_else(|| u.get("output_tokens"))
            .or_else(|| u.get("candidatesTokenCount"))
            .and_then(|v| v.as_u64())
        {
            self.metrics.completion_tokens = Some(c);
        }
        if let Some(t) = u
            .get("total_tokens")
            .or_else(|| u.get("totalTokenCount"))
            .and_then(|v| v.as_u64())
        {
            self.metrics.total_tokens = Some(t);
        } else if let (Some(p), Some(c)) =
            (self.metrics.prompt_tokens, self.metrics.completion_tokens)
        {
            self.metrics.total_tokens = Some(p + c);
        }
        if let Some(r) = u
            .pointer("/completion_tokens_details/reasoning_tokens")
            .or_else(|| u.pointer("/output_tokens_details/reasoning_tokens"))
            .or_else(|| u.get("thoughtsTokenCount"))
            .and_then(|v| v.as_u64())
            && r > 0
        {
            self.metrics.reasoning_tokens = Some(r);
        }
        if let Some(cached) = u
            .pointer("/prompt_tokens_details/cached_tokens")
            .or_else(|| u.get("cache_read_input_tokens"))
            .or_else(|| u.get("cachedContentTokenCount"))
            .and_then(|v| v.as_u64())
            && cached > 0
        {
            self.metrics.cached_tokens = Some(cached);
        }
        self.metrics.estimated_cost_usd = estimate_llm_cost_usd(
            self.metrics
                .model
                .as_deref()
                .or(self.metrics.requested_model.as_deref()),
            self.metrics.prompt_tokens,
            self.metrics.completion_tokens,
            self.metrics.cached_tokens,
        );
    }
}

/// Estimates USD cost per completion using approximate public per-1M token list pricing.
pub fn estimate_llm_cost_usd(
    model: Option<&str>,
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
    cached_tokens: Option<u64>,
) -> Option<f64> {
    let m = model?.to_ascii_lowercase();
    let (in_per_m, out_per_m, cache_discount): (f64, f64, f64) =
        if m.contains("gpt-4o-mini") || m.contains("gpt-4.1-mini") {
            (0.15, 0.60, 0.50)
        } else if m.contains("gpt-4o") || m.contains("gpt-4.1") {
            (2.50, 10.00, 0.50)
        } else if m.contains("o3-mini") || m.contains("o4-mini") {
            (1.10, 4.40, 0.50)
        } else if m.contains("claude-3-5-haiku") || m.contains("claude-haiku") {
            (0.80, 4.00, 0.10)
        } else if m.contains("claude-3-5-sonnet")
            || m.contains("claude-3-7-sonnet")
            || m.contains("claude-sonnet-4")
        {
            (3.00, 15.00, 0.10)
        } else if m.contains("claude-opus") {
            (15.00, 75.00, 0.10)
        } else if m.contains("gemini-2.5-flash") || m.contains("gemini-2.0-flash") {
            (0.15, 0.60, 0.25)
        } else if m.contains("gemini-2.5-pro") || m.contains("gemini-1.5-pro") {
            (1.25, 10.00, 0.25)
        } else if m.contains("deepseek-reasoner") || m.contains("deepseek-r1") {
            (0.55, 2.19, 0.25)
        } else if m.contains("deepseek-chat") || m.contains("deepseek-v3") {
            (0.27, 1.10, 0.25)
        } else if m.contains("qwen-max") {
            (1.60, 6.40, 0.50)
        } else if m.contains("qwen-plus") || m.contains("qwen-turbo") {
            (0.40, 1.20, 0.50)
        } else {
            return None;
        };

    let p = prompt_tokens.unwrap_or(0) as f64;
    let cached = (cached_tokens.unwrap_or(0) as f64).min(p);
    let uncached = (p - cached).max(0.0);
    let c = completion_tokens.unwrap_or(0) as f64;
    let usd =
        (uncached * in_per_m + cached * in_per_m * cache_discount + c * out_per_m) / 1_000_000.0;
    Some(usd)
}

/// Multi-model / multi-prompt parallel Evaluation Matrix runner (AI-Native Eval Matrix).
#[derive(Debug, Clone)]
pub struct EvalMatrixTarget {
    pub label: String,
    pub model_name: String,
    pub node: crate::model::TreeNode,
}

#[derive(Debug, Clone)]
pub struct EvalMatrixRow {
    pub label: String,
    pub model: String,
    pub status: u16,
    pub duration_ms: u64,
    pub ttft_ms: Option<u64>,
    pub tokens_per_sec: Option<f64>,
    pub total_tokens: Option<u64>,
    pub estimated_cost_usd: Option<f64>,
    pub content: String,
    pub error: Option<String>,
}

/// Runs the same prompt concurrently against multiple LLM targets and collects side-by-side latency/token/cost metrics.
/// Streaming variant of `run_eval_matrix` that emits each `EvalMatrixRow` incrementally as it finishes
/// and respects a shared cancellation flag.
#[allow(clippy::too_many_arguments)]
pub async fn run_eval_matrix_streaming(
    targets: Vec<EvalMatrixTarget>,
    env: Option<crate::model::EnvConfig>,
    proxy_mode: String,
    proxy_config: crate::model::ProxyConfig,
    cookies: Vec<crate::model::CookieRecord>,
    timeout_secs: u64,
    verify_ssl: bool,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    progress_tx: Option<tokio::sync::mpsc::UnboundedSender<EvalMatrixRow>>,
) -> Vec<EvalMatrixRow> {
    let mut handles = Vec::with_capacity(targets.len());
    for t in targets {
        let env_c = env.clone();
        let pm = proxy_mode.clone();
        let pc = proxy_config.clone();
        let ck = cookies.clone();
        let cancel_c = std::sync::Arc::clone(&cancel);
        let tx_c = progress_tx.clone();
        handles.push(tokio::spawn(async move {
            if cancel_c.load(std::sync::atomic::Ordering::Relaxed) {
                let row = EvalMatrixRow {
                    label: t.label,
                    model: t.model_name,
                    status: 0,
                    duration_ms: 0,
                    ttft_ms: None,
                    tokens_per_sec: None,
                    total_tokens: None,
                    estimated_cost_usd: None,
                    content: String::new(),
                    error: Some("评测已取消".to_string()),
                };
                if let Some(tx) = tx_c {
                    let _ = tx.send(row.clone());
                }
                return row;
            }
            let res = crate::http_engine::execute_request_with_options(
                t.node,
                env_c,
                pm,
                pc,
                &ck,
                timeout_secs,
                verify_ssl,
                None,
            )
            .await;
            let row = match res {
                Ok(resp) => {
                    let ai = resp.ai_metrics.as_ref();
                    let content = ai
                        .map(|m| m.content_text.clone())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| resp.formatted_body.clone());
                    EvalMatrixRow {
                        label: t.label,
                        model: ai.and_then(|m| m.model.clone()).unwrap_or(t.model_name),
                        status: resp.status,
                        duration_ms: resp.duration_ms,
                        ttft_ms: ai.and_then(|m| m.ttft_ms),
                        tokens_per_sec: ai.and_then(|m| m.tokens_per_sec),
                        total_tokens: ai.and_then(|m| m.total_tokens),
                        estimated_cost_usd: ai.and_then(|m| m.estimated_cost_usd),
                        content,
                        error: None,
                    }
                }
                Err(e) => EvalMatrixRow {
                    label: t.label,
                    model: t.model_name,
                    status: 0,
                    duration_ms: 0,
                    ttft_ms: None,
                    tokens_per_sec: None,
                    total_tokens: None,
                    estimated_cost_usd: None,
                    content: String::new(),
                    error: Some(e),
                },
            };
            if let Some(tx) = tx_c {
                let _ = tx.send(row.clone());
            }
            row
        }));
    }
    let mut rows = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(r) = h.await {
            rows.push(r);
        }
    }
    rows
}

pub async fn run_eval_matrix(
    targets: Vec<EvalMatrixTarget>,
    env: Option<crate::model::EnvConfig>,
    proxy_mode: String,
    proxy_config: crate::model::ProxyConfig,
    cookies: Vec<crate::model::CookieRecord>,
    timeout_secs: u64,
    verify_ssl: bool,
) -> Vec<EvalMatrixRow> {
    let mut handles = Vec::with_capacity(targets.len());
    for t in targets {
        let env_c = env.clone();
        let pm = proxy_mode.clone();
        let pc = proxy_config.clone();
        let ck = cookies.clone();
        handles.push(tokio::spawn(async move {
            let res = crate::http_engine::execute_request_with_options(
                t.node,
                env_c,
                pm,
                pc,
                &ck,
                timeout_secs,
                verify_ssl,
                None,
            )
            .await;
            match res {
                Ok(resp) => {
                    let ai = resp.ai_metrics.as_ref();
                    let content = ai
                        .map(|m| m.content_text.clone())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| resp.formatted_body.clone());
                    EvalMatrixRow {
                        label: t.label,
                        model: ai.and_then(|m| m.model.clone()).unwrap_or(t.model_name),
                        status: resp.status,
                        duration_ms: resp.duration_ms,
                        ttft_ms: ai.and_then(|m| m.ttft_ms),
                        tokens_per_sec: ai.and_then(|m| m.tokens_per_sec),
                        total_tokens: ai.and_then(|m| m.total_tokens),
                        estimated_cost_usd: ai.and_then(|m| m.estimated_cost_usd),
                        content,
                        error: None,
                    }
                }
                Err(e) => EvalMatrixRow {
                    label: t.label,
                    model: t.model_name,
                    status: 0,
                    duration_ms: 0,
                    ttft_ms: None,
                    tokens_per_sec: None,
                    total_tokens: None,
                    estimated_cost_usd: None,
                    content: String::new(),
                    error: Some(e),
                },
            }
        }));
    }
    let mut rows = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(r) = h.await {
            rows.push(r);
        }
    }
    rows
}

/// Safe prefix byte length leaving up to `keep_tail` chars buffered for cross-chunk tag matching.
fn safe_prefix_len(s: &str, keep_tail: usize) -> usize {
    let char_count = s.chars().count();
    if char_count <= keep_tail {
        return 0;
    }
    let take_chars = char_count - keep_tail;
    s.char_indices()
        .nth(take_chars)
        .map(|(idx, _)| idx)
        .unwrap_or(0)
}

/// Extract `"model"` string from a JSON request body (if present).
pub fn extract_requested_model(req_body: Option<&str>) -> Option<String> {
    let raw = req_body?.trim();
    if !raw.starts_with('{') {
        return None;
    }
    let val: Value = serde_json::from_str(raw).ok()?;
    val.get("model")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Detect and parse non-streaming AI JSON responses (OpenAI / Anthropic / Gemini / Ollama)
/// so even `stream: false` LLM calls get Token Usage, Thinking & Markdown preview!
pub fn parse_non_streaming_ai_json(
    body: &str,
    ttfb_ms: u64,
    duration_ms: u64,
    requested_model: Option<String>,
) -> Option<AiStreamMetrics> {
    let trimmed = body.trim();
    if !trimmed.starts_with('{') || trimmed.len() > 24 * 1024 * 1024 {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;

    let mut acc = AiStreamAccumulator::with_requested_model(ttfb_ms, requested_model);
    acc.metrics.is_streaming = false;

    // 0. OpenAI Images Generation / Edits API (`{ "created": ..., "data": [ { "b64_json" | "url", "revised_prompt"? } ] }`)
    if let Some(arr) = val.get("data").and_then(|v| v.as_array())
        && !arr.is_empty()
        && arr.iter().any(|item| {
            item.get("b64_json").and_then(|v| v.as_str()).is_some()
                || (item.get("url").and_then(|v| v.as_str()).is_some()
                    && (val.get("created").is_some() || item.get("revised_prompt").is_some()))
        })
    {
        acc.recognized_ai = true;
        acc.metrics.provider = "OpenAI Images".to_string();
        acc.metrics.model = val
            .get("model")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| acc.metrics.requested_model.clone());
        if let Some(u) = val.get("usage") {
            acc.extract_usage(u);
        }
        for (i, item) in arr.iter().take(MAX_EXTRACTED_IMAGES).enumerate() {
            let revised = item
                .get("revised_prompt")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if let Some(b64) = item.get("b64_json").and_then(|v| v.as_str())
                && let Some((mime, bytes)) = decode_image_b64_or_data_uri(b64, Some("image/png"))
            {
                acc.metrics.generated_images.push(AiGeneratedImage {
                    label: format!("生成图片 #{}", i + 1),
                    mime_type: mime,
                    bytes: Some(std::sync::Arc::new(bytes)),
                    url: None,
                    revised_prompt: revised,
                });
            } else if let Some(u) = item.get("url").and_then(|v| v.as_str()) {
                acc.metrics.generated_images.push(AiGeneratedImage {
                    label: format!("生成图片 #{}", i + 1),
                    mime_type: "image/png".to_string(),
                    bytes: None,
                    url: Some(u.to_string()),
                    revised_prompt: revised,
                });
            }
        }
        if !acc.metrics.generated_images.is_empty() {
            acc.metrics.generation_ms = duration_ms;
            acc.metrics.finish_reason = Some("image_generated".to_string());
            return Some(acc.metrics);
        }
    }

    // OpenAI Chat Completions non-streaming
    if let Some(choices) = val.get("choices").and_then(|v| v.as_array())
        && let Some(c0) = choices.first()
        && let Some(msg) = c0.get("message")
    {
        acc.recognized_ai = true;
        acc.metrics.provider = "OpenAI".to_string();
        acc.metrics.model = val
            .get("model")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        acc.metrics.finish_reason = c0
            .get("finish_reason")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        if let Some(r) = msg
            .get("reasoning_content")
            .or_else(|| msg.get("reasoning"))
            .and_then(|v| v.as_str())
            && !r.is_empty()
        {
            acc.metrics.reasoning_text.push_str(r);
        }
        if let Some(c) = msg.get("content").and_then(|v| v.as_str()) {
            acc.push_content_with_inline_think(c, duration_ms);
            acc.flush_inline_tag_buf();
            for (lbl, mime, bytes) in extract_markdown_data_uri_images(c) {
                acc.metrics.generated_images.push(AiGeneratedImage {
                    label: lbl,
                    mime_type: mime,
                    bytes: Some(std::sync::Arc::new(bytes)),
                    url: None,
                    revised_prompt: None,
                });
            }
        } else if let Some(parts) = msg.get("content").and_then(|v| v.as_array()) {
            for p in parts {
                if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                    acc.push_content_with_inline_think(t, duration_ms);
                } else if let Some(url) = p
                    .pointer("/image_url/url")
                    .or_else(|| p.get("image_url"))
                    .and_then(|v| v.as_str())
                {
                    if let Some((mime, bytes)) = decode_image_b64_or_data_uri(url, None) {
                        let idx = acc.metrics.generated_images.len() + 1;
                        acc.metrics.generated_images.push(AiGeneratedImage {
                            label: format!("生成图片 #{idx}"),
                            mime_type: mime,
                            bytes: Some(std::sync::Arc::new(bytes)),
                            url: None,
                            revised_prompt: None,
                        });
                    } else if url.starts_with("http://") || url.starts_with("https://") {
                        let idx = acc.metrics.generated_images.len() + 1;
                        acc.metrics.generated_images.push(AiGeneratedImage {
                            label: format!("生成图片 #{idx}"),
                            mime_type: "image/png".to_string(),
                            bytes: None,
                            url: Some(url.to_string()),
                            revised_prompt: None,
                        });
                    }
                }
            }
            acc.flush_inline_tag_buf();
        }
        if let Some(imgs) = msg.get("images").and_then(|v| v.as_array()) {
            for img_item in imgs.iter().take(MAX_EXTRACTED_IMAGES) {
                let raw_url = img_item
                    .pointer("/image_url/url")
                    .or_else(|| img_item.get("url"))
                    .or_else(|| img_item.get("b64_json"))
                    .and_then(|v| v.as_str());
                if let Some(u) = raw_url {
                    if let Some((mime, bytes)) = decode_image_b64_or_data_uri(u, Some("image/png"))
                    {
                        let idx = acc.metrics.generated_images.len() + 1;
                        acc.metrics.generated_images.push(AiGeneratedImage {
                            label: format!("生成图片 #{idx}"),
                            mime_type: mime,
                            bytes: Some(std::sync::Arc::new(bytes)),
                            url: None,
                            revised_prompt: None,
                        });
                    } else if u.starts_with("http://") || u.starts_with("https://") {
                        let idx = acc.metrics.generated_images.len() + 1;
                        acc.metrics.generated_images.push(AiGeneratedImage {
                            label: format!("生成图片 #{idx}"),
                            mime_type: "image/png".to_string(),
                            bytes: None,
                            url: Some(u.to_string()),
                            revised_prompt: None,
                        });
                    }
                }
            }
        }
        if let Some(tcs) = msg.get("tool_calls").and_then(|v| v.as_array()) {
            for tc in tcs {
                let name = tc
                    .pointer("/function/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("tool")
                    .to_string();
                let args = tc
                    .pointer("/function/arguments")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                acc.tool_slots.push((name, args));
            }
        }
        if let Some(u) = val.get("usage") {
            acc.extract_usage(u);
        }
        acc.metrics.ttft_ms = None; // Non-streaming cannot isolate TTFT from total
        acc.metrics.generation_ms = duration_ms;
        if let Some(comp) = acc.metrics.completion_tokens.filter(|&c| c > 0)
            && duration_ms >= 50
        {
            acc.metrics.tokens_per_sec = Some((comp as f64) / (duration_ms as f64 / 1000.0));
            acc.metrics.is_tps_estimated = false;
        }
        let mut snap = acc.metrics;
        snap.tool_calls = acc.tool_slots;
        return Some(snap);
    }

    // Anthropic Messages non-streaming
    if val.get("type").and_then(|v| v.as_str()) == Some("message")
        && let Some(content) = val.get("content").and_then(|v| v.as_array())
    {
        acc.recognized_ai = true;
        acc.metrics.provider = "Anthropic".to_string();
        acc.metrics.model = val
            .get("model")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        acc.metrics.finish_reason = val
            .get("stop_reason")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        for blk in content {
            match blk.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "thinking" => {
                    if let Some(t) = blk.get("thinking").and_then(|v| v.as_str()) {
                        acc.metrics.reasoning_text.push_str(t);
                    }
                }
                "text" => {
                    if let Some(t) = blk.get("text").and_then(|v| v.as_str()) {
                        acc.metrics.content_text.push_str(t);
                    }
                }
                "image" => {
                    let hint = blk.pointer("/source/media_type").and_then(|v| v.as_str());
                    if let Some(b64) = blk.pointer("/source/data").and_then(|v| v.as_str())
                        && let Some((mime, bytes)) = decode_image_b64_or_data_uri(b64, hint)
                    {
                        let idx = acc.metrics.generated_images.len() + 1;
                        acc.metrics.generated_images.push(AiGeneratedImage {
                            label: format!("生成图片 #{idx}"),
                            mime_type: mime,
                            bytes: Some(std::sync::Arc::new(bytes)),
                            url: None,
                            revised_prompt: None,
                        });
                    }
                }
                "tool_use" => {
                    let name = blk
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("tool")
                        .to_string();
                    let args = blk.get("input").map(|v| v.to_string()).unwrap_or_default();
                    acc.tool_slots.push((name, args));
                }
                _ => {}
            }
        }
        if let Some(u) = val.get("usage") {
            acc.extract_usage(u);
        }
        acc.metrics.ttft_ms = None;
        acc.metrics.generation_ms = duration_ms;
        if let Some(comp) = acc.metrics.completion_tokens.filter(|&c| c > 0)
            && duration_ms >= 50
        {
            acc.metrics.tokens_per_sec = Some((comp as f64) / (duration_ms as f64 / 1000.0));
        }
        let mut snap = acc.metrics;
        snap.tool_calls = acc.tool_slots;
        return Some(snap);
    }

    // Google Gemini non-streaming (works with or without usageMetadata, including image generation)
    if val
        .get("candidates")
        .and_then(|v| v.as_array())
        .is_some_and(|c| !c.is_empty())
    {
        acc.handle_payload(None, trimmed, duration_ms);
        acc.flush_inline_tag_buf();
        acc.metrics.ttft_ms = None;
        acc.metrics.generation_ms = duration_ms;
        if let Some(comp) = acc.metrics.completion_tokens.filter(|&c| c > 0)
            && duration_ms >= 50
        {
            acc.metrics.tokens_per_sec = Some((comp as f64) / (duration_ms as f64 / 1000.0));
        }
        let mut snap = acc.metrics;
        snap.tool_calls = acc.tool_slots;
        return Some(snap);
    }

    None
}

/// Format millisecond duration cleanly (`412ms` or `1.42s`).
pub fn format_ms_compact(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        format!("{:.2}s", (ms as f64) / 1000.0)
    }
}

/// Semantic visual tone for a localized AI finish reason indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiFinishTone {
    Ok,
    Warn,
    Accent,
    Err,
    Muted,
}

/// Map raw protocol finish reasons (`end_turn`, `stop`, `max_tokens`, `tool_use`, etc.)
/// to calm, localized UI labels, rich tooltips preserving the raw wire token, and semantic tone.
pub fn format_ai_finish_reason(raw: &str, lang: &str) -> (String, String, AiFinishTone) {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let is_en = lang.eq_ignore_ascii_case("en");
    let is_tw = lang.eq_ignore_ascii_case("zh-tw");

    let pick = |zh: &str, tw: &str, en: &str| -> String {
        if is_en {
            en.to_string()
        } else if is_tw {
            tw.to_string()
        } else {
            zh.to_string()
        }
    };

    match lower.as_str() {
        "stop" | "end_turn" | "stop_sequence" => (
            pick("已完成", "已完成", "Completed"),
            if is_en {
                format!("Normal completion (finish_reason: {trimmed})")
            } else {
                format!("正常生成结束 (finish_reason: {trimmed})")
            },
            AiFinishTone::Ok,
        ),
        "length" | "max_tokens" => (
            pick("达上限截断", "達上限截斷", "Max Tokens"),
            if is_en {
                format!("Truncated at max_tokens limit (finish_reason: {trimmed})")
            } else {
                format!("达到最大输出限制被截断 (finish_reason: {trimmed})")
            },
            AiFinishTone::Warn,
        ),
        "tool_calls" | "tool_use" | "function_call" => (
            pick("工具调用", "工具呼叫", "Tool Call"),
            if is_en {
                format!("Model requested tool execution (finish_reason: {trimmed})")
            } else {
                format!("模型请求调用工具 (finish_reason: {trimmed})")
            },
            AiFinishTone::Accent,
        ),
        "content_filter" | "safety" | "recitation" | "refusal" => (
            pick("内容拦截", "內容攔截", "Filtered"),
            if is_en {
                format!("Stopped by content safety filter (finish_reason: {trimmed})")
            } else {
                format!("触发内容安全策略拦截 (finish_reason: {trimmed})")
            },
            AiFinishTone::Err,
        ),
        "cancelled" | "canceled" => (
            pick("已取消", "已取消", "Cancelled"),
            if is_en {
                format!("Request cancelled by user (finish_reason: {trimmed})")
            } else {
                format!("请求已手动取消 (finish_reason: {trimmed})")
            },
            AiFinishTone::Muted,
        ),
        "image_generated" => (
            pick("已出图", "已出圖", "Image Ready"),
            if is_en {
                format!("Image generated successfully (finish_reason: {trimmed})")
            } else {
                format!("图片生成完成 (finish_reason: {trimmed})")
            },
            AiFinishTone::Ok,
        ),
        _ => (
            trimmed.to_string(),
            if is_en {
                format!("Finish reason: {trimmed}")
            } else {
                format!("结束原因: {trimmed}")
            },
            AiFinishTone::Muted,
        ),
    }
}

/// Adaptive 60 FPS smooth streaming text reveal controller (Antigravity / Codex style).
/// Decouples coarse network SSE bursts (e.g. 300–600 char chunks every ~1s) from visual rendering
/// using proportional catch-up velocity so text glides out continuously at 60 FPS without pausing
/// or jumping in blocks, while keeping true network metrics untouched.
#[derive(Debug, Clone)]
pub struct AiSmoothReveal {
    pub req_id: String,
    pub shown_reasoning_chars: usize,
    pub shown_content_chars: usize,
    pub auto_follow_scroll: bool,
    pub last_tick: std::time::Instant,
}

impl AiSmoothReveal {
    pub fn new(req_id: String) -> Self {
        Self {
            req_id,
            shown_reasoning_chars: 0,
            shown_content_chars: 0,
            auto_follow_scroll: true,
            last_tick: std::time::Instant::now(),
        }
    }

    pub fn is_caught_up(&self, reasoning: &str, content: &str) -> bool {
        self.shown_reasoning_chars >= reasoning.chars().count()
            && self.shown_content_chars >= content.chars().count()
    }

    /// Advance visual cursors based on wall-clock delta since the previous frame.
    /// Returns `true` if any visible character count changed.
    pub fn advance(
        &mut self,
        reasoning: &str,
        content: &str,
        is_streaming: bool,
        thinking_collapsed: bool,
    ) -> bool {
        let now = std::time::Instant::now();
        let dt = now
            .duration_since(self.last_tick)
            .as_secs_f64()
            .clamp(0.004, 0.1);
        self.last_tick = now;
        self.advance_with_dt(reasoning, content, is_streaming, thinking_collapsed, dt)
    }

    /// Deterministic frame-advance step (also used by unit tests).
    pub fn advance_with_dt(
        &mut self,
        reasoning: &str,
        content: &str,
        is_streaming: bool,
        thinking_collapsed: bool,
        dt_secs: f64,
    ) -> bool {
        let target_r = reasoning.chars().count();
        let target_c = content.chars().count();
        let prev_r = self.shown_reasoning_chars;
        let prev_c = self.shown_content_chars;

        if self.shown_reasoning_chars > target_r {
            self.shown_reasoning_chars = target_r;
        }
        if self.shown_content_chars > target_c {
            self.shown_content_chars = target_c;
        }

        if thinking_collapsed && self.shown_reasoning_chars < target_r {
            self.shown_reasoning_chars = target_r;
        }

        if self.shown_reasoning_chars < target_r {
            // Fast-drain reasoning tail once main answer begins or stream completes
            let fast_drain = !is_streaming || target_c > 0;
            self.shown_reasoning_chars = Self::step_channel(
                self.shown_reasoning_chars,
                target_r,
                dt_secs,
                is_streaming && !fast_drain,
            );
        } else if self.shown_content_chars < target_c {
            self.shown_content_chars =
                Self::step_channel(self.shown_content_chars, target_c, dt_secs, is_streaming);
        }

        self.shown_reasoning_chars != prev_r || self.shown_content_chars != prev_c
    }

    fn step_channel(shown: usize, target: usize, dt_secs: f64, steady_stream: bool) -> usize {
        let backlog = target.saturating_sub(shown);
        if backlog == 0 {
            return target;
        }
        // Proportional catch-up horizon:
        // - During live streaming (tau = 0.55s): smoothly bridges 0.8–1.5s gaps between coarse chunks.
        // - On stream finish / drain (tau = 0.16s): glides the final tail to rest in ~0.25s without snapping.
        let (tau, min_rate) = if steady_stream {
            (0.55_f64, 55.0_f64)
        } else {
            (0.16_f64, 220.0_f64)
        };
        let rate = ((backlog as f64) / tau).max(min_rate);
        let step = (rate * dt_secs).round().max(1.0) as usize;
        (shown + step).min(target)
    }
}

/// Slice a UTF-8 string up to `max_chars` Unicode scalar values without splitting
/// double inline Markdown markers (`**`, `__`, `` `` ``) across adjacent frames.
pub fn slice_chars_smooth(text: &str, max_chars: usize) -> &str {
    if max_chars == 0 || text.is_empty() {
        return "";
    }
    let mut iter = text.char_indices();
    let Some((mut cut_byte, ch)) = iter.nth(max_chars) else {
        return text;
    };
    // Avoid flashing a dangling half of `**` or `__` for a single 16ms frame
    if matches!(ch, '*' | '_' | '`') && cut_byte > 0 {
        let prev = text[..cut_byte].chars().next_back();
        if prev == Some(ch) {
            cut_byte += ch.len_utf8();
        }
    }
    &text[..cut_byte]
}

/// Extended AI evaluation parameters (System Prompt + sampling hyperparameters) (#208, #209, #211).
#[derive(Debug, Clone, Default)]
pub struct EvalHyperParams {
    pub system_prompt: String,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub max_tokens: Option<u32>,
}

/// Custom model pricing entry supporting USD / CNY multi-currency billing (#210).
#[derive(Debug, Clone)]
pub struct ModelPricing {
    pub model_prefix: String,
    pub input_per_1m_usd: f64,
    pub output_per_1m_usd: f64,
    pub cached_input_per_1m_usd: f64,
}

/// Extended model cost estimator supporting GPT-5/o3, Claude 4.5, Gemini 2.5, DeepSeek V3/R1, Qwen3,
/// user overrides, and USD/CNY currency conversion (#210).
pub fn estimate_llm_cost_with_overrides(
    model: &str,
    prompt_tokens: u64,
    completion_tokens: u64,
    cached_tokens: u64,
    custom_prices: &[ModelPricing],
    usd_to_cny: Option<f64>,
) -> Option<f64> {
    let m = model.to_ascii_lowercase();
    let (in_rate, out_rate, cache_rate) = if let Some(ov) = custom_prices
        .iter()
        .find(|p| m.contains(&p.model_prefix.to_ascii_lowercase()))
    {
        (
            ov.input_per_1m_usd,
            ov.output_per_1m_usd,
            ov.cached_input_per_1m_usd,
        )
    } else if m.contains("gpt-5") || m.contains("o3") {
        (2.5, 10.0, 0.625)
    } else if m.contains("claude-4") || m.contains("claude-sonnet-4") {
        (3.0, 15.0, 0.30)
    } else if m.contains("gemini-2.5-pro") {
        (1.25, 10.0, 0.31)
    } else if m.contains("gemini-2.5-flash") {
        (0.15, 0.60, 0.0375)
    } else if m.contains("deepseek-r1") || m.contains("deepseek-reasoner") {
        (0.55, 2.19, 0.14)
    } else if m.contains("deepseek") || m.contains("qwen3") {
        (0.27, 1.10, 0.07)
    } else {
        return None;
    };
    let non_cached = prompt_tokens.saturating_sub(cached_tokens);
    let usd = (non_cached as f64 / 1_000_000.0) * in_rate
        + (cached_tokens as f64 / 1_000_000.0) * cache_rate
        + (completion_tokens as f64 / 1_000_000.0) * out_rate;
    Some(match usd_to_cny {
        Some(rate) if rate > 0.0 => usd * rate,
        _ => usd,
    })
}

/// Parse OpenAI Responses API non-streaming / event payloads (`output_text`, `response.output_item.added`, etc.) (#205).
pub fn extract_openai_responses_text(val: &serde_json::Value) -> Option<String> {
    if let Some(s) = val.get("output_text").and_then(|v| v.as_str())
        && !s.is_empty()
    {
        return Some(s.to_string());
    }
    if let Some(arr) = val.get("output").and_then(|v| v.as_array()) {
        let mut parts = Vec::new();
        for item in arr {
            if let Some(contents) = item.get("content").and_then(|v| v.as_array()) {
                for c in contents {
                    if let Some(t) = c.get("text").and_then(|v| v.as_str()) {
                        parts.push(t.to_string());
                    }
                }
            }
        }
        if !parts.is_empty() {
            return Some(parts.join(""));
        }
    }
    None
}

/// Dataset Eval row + rule assertion evaluator (`contains`, `json_valid`, `max_latency_ms`) (#212, #213).
#[derive(Debug, Clone)]
pub struct EvalDatasetRow {
    pub id: String,
    pub prompt: String,
    pub expected_contains: Option<String>,
    pub require_json: bool,
    pub max_latency_ms: Option<u64>,
}

pub fn evaluate_dataset_assertion(
    row: &EvalDatasetRow,
    output: &str,
    latency_ms: u64,
) -> (bool, String) {
    if let Some(limit) = row.max_latency_ms
        && latency_ms > limit
    {
        return (false, format!("延迟 {latency_ms}ms 超过阈值 {limit}ms"));
    }
    if row.require_json && serde_json::from_str::<serde_json::Value>(output.trim()).is_err() {
        return (false, "输出不是合法 JSON".to_string());
    }
    if let Some(ref exp) = row.expected_contains
        && !exp.is_empty()
        && !output.contains(exp.as_str())
    {
        return (false, format!("输出未包含期望文本: {exp}"));
    }
    (true, "PASS".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_stream_tracks_ttft_reasoning_content_tools_and_usage() {
        let mut acc = AiStreamAccumulator::new(120);
        let c1 = b"data: {\"id\":\"1\",\"model\":\"deepseek-r1\",\"choices\":[{\"delta\":{\"reasoning_content\":\"\xe6\x80\x9d\xe8\x80\x83\"}}]}\n\n";
        assert!(acc.feed_bytes(c1, 450)); // First token!
        let c2 = b"data: {\"id\":\"1\",\"model\":\"deepseek-r1\",\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n";
        assert!(!acc.feed_bytes(c2, 1100));
        let c3 = b"data: {\"id\":\"1\",\"model\":\"deepseek-r1\",\"choices\":[{\"delta\":{\"content\":\"World\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"id\":\"1\",\"choices\":[],\"usage\":{\"prompt_tokens\":120,\"completion_tokens\":80,\"total_tokens\":200,\"completion_tokens_details\":{\"reasoning_tokens\":30}}}\n\ndata: [DONE]\n\n";
        acc.feed_bytes(c3, 2100);
        acc.finish(2100);

        let snap = acc.snapshot(2100).expect("should recognize OpenAI SSE");
        assert_eq!(snap.provider, "OpenAI");
        assert_eq!(snap.model.as_deref(), Some("deepseek-r1"));
        assert_eq!(snap.ttft_ms, Some(450));
        assert_eq!(snap.ttfc_ms, Some(1100));
        assert_eq!(snap.generation_ms, 1650);
        assert_eq!(snap.reasoning_text, "思考");
        assert_eq!(snap.content_text, "Hello World");
        assert_eq!(snap.prompt_tokens, Some(120));
        assert_eq!(snap.completion_tokens, Some(80));
        assert_eq!(snap.reasoning_tokens, Some(30));
        assert_eq!(snap.finish_reason.as_deref(), Some("stop"));
        assert!(!snap.is_tps_estimated);
        assert!(snap.tokens_per_sec.unwrap() > 40.0);
    }

    #[test]
    fn anthropic_stream_parses_thinking_and_text_deltas() {
        let mut acc = AiStreamAccumulator::new(90);
        acc.feed_bytes(
            b"event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-sonnet-4\",\"usage\":{\"input_tokens\":42,\"cache_read_input_tokens\":10}}}\n\n",
            110,
        );
        assert!(acc.feed_bytes(
            b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Let me think\"}}\n\n",
            320,
        ));
        acc.feed_bytes(
            b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Answer!\"}}\n\n",
            820,
        );
        acc.feed_bytes(
            b"event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":25}}\n\n",
            1320,
        );
        acc.finish(1320);

        let snap = acc.snapshot(1320).unwrap();
        assert_eq!(snap.provider, "Anthropic");
        assert_eq!(snap.model.as_deref(), Some("claude-sonnet-4"));
        assert_eq!(snap.ttft_ms, Some(320));
        assert_eq!(snap.ttfc_ms, Some(820));
        assert_eq!(snap.reasoning_text, "Let me think");
        assert_eq!(snap.content_text, "Answer!");
        assert_eq!(snap.prompt_tokens, Some(42));
        assert_eq!(snap.completion_tokens, Some(25));
        assert_eq!(snap.cached_tokens, Some(10));
        assert_eq!(snap.finish_reason.as_deref(), Some("end_turn"));
    }

    #[test]
    fn gemini_and_inline_think_and_ollama_ndjson_work() {
        // Gemini SSE with thought part
        let mut g = AiStreamAccumulator::new(80);
        g.feed_bytes(
            b"data: {\"modelVersion\":\"gemini-2.5-pro\",\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"plan\",\"thought\":true}]}}]}\n\n",
            280,
        );
        g.feed_bytes(
            b"data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"done\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":50,\"candidatesTokenCount\":20,\"thoughtsTokenCount\":12}}\n\n",
            780,
        );
        g.finish(780);
        let gs = g.snapshot(780).unwrap();
        assert_eq!(gs.provider, "Gemini");
        assert_eq!(gs.reasoning_text, "plan");
        assert_eq!(gs.content_text, "done");
        assert_eq!(gs.reasoning_tokens, Some(12));

        // Ollama NDJSON with inline <think> tag split across chunks
        let mut o = AiStreamAccumulator::new(50);
        o.feed_bytes(
            b"{\"model\":\"deepseek-r1:8b\",\"message\":{\"content\":\"<thi\"}}\n",
            150,
        );
        o.feed_bytes(
            b"{\"model\":\"deepseek-r1:8b\",\"message\":{\"content\":\"nk>step1</think>final\"}}\n",
            300,
        );
        o.feed_bytes(
            b"{\"model\":\"deepseek-r1:8b\",\"done\":true,\"done_reason\":\"stop\",\"prompt_eval_count\":10,\"eval_count\":15}\n",
            500,
        );
        o.finish(500);
        let os = o.snapshot(500).unwrap();
        assert_eq!(os.provider, "Ollama");
        assert_eq!(os.reasoning_text, "step1");
        assert_eq!(os.content_text, "final");
        assert_eq!(os.completion_tokens, Some(15));
    }

    #[test]
    fn non_streaming_openai_json_extracts_metrics() {
        let raw = r#"{"id":"chatcmpl-1","model":"gpt-4.1","choices":[{"index":0,"message":{"role":"assistant","content":"Hi there!"},"finish_reason":"stop"}],"usage":{"prompt_tokens":18,"completion_tokens":4,"total_tokens":22}}"#;
        let m = parse_non_streaming_ai_json(raw, 210, 620, Some("gpt-4.1".into()))
            .expect("should parse non-streaming");
        assert_eq!(m.provider, "OpenAI");
        assert_eq!(m.model.as_deref(), Some("gpt-4.1"));
        assert_eq!(m.requested_model.as_deref(), Some("gpt-4.1"));
        assert_eq!(m.content_text, "Hi there!");
        assert_eq!(m.total_tokens, Some(22));
    }

    #[test]
    fn gateway_model_routing_mismatch_is_preserved() {
        let req = r#"{"model":"claude-opus-5","stream":true,"messages":[{"role":"user","content":"hi"}]}"#;
        let req_model = extract_requested_model(Some(req));
        assert_eq!(req_model.as_deref(), Some("claude-opus-5"));
        let mut acc = AiStreamAccumulator::with_requested_model(100, req_model);
        acc.feed_bytes(
            b"event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"gemini-4-neon\",\"usage\":{\"input_tokens\":10}}}\n\n",
            120,
        );
        acc.feed_bytes(
            b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"hello\"}}\n\n",
            250,
        );
        acc.finish(260);
        let snap = acc.snapshot(260).unwrap();
        assert_eq!(snap.requested_model.as_deref(), Some("claude-opus-5"));
        assert_eq!(snap.model.as_deref(), Some("gemini-4-neon"));
    }

    #[test]
    fn extracts_ai_and_json_embedded_images_across_providers() {
        // Minimal valid 1x1 PNG (67 bytes)
        const PNG_1X1_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        let data_uri = format!("data:image/png;base64,{PNG_1X1_B64}");

        // 1. OpenAI Images Generation (`b64_json`)
        let oai_img = format!(
            r#"{{"created":1730000000,"data":[{{"b64_json":"{PNG_1X1_B64}","revised_prompt":"A sleek robot"}}]}}"#
        );
        let m1 = parse_non_streaming_ai_json(&oai_img, 100, 900, Some("gpt-image-1".into()))
            .expect("OpenAI image response should parse");
        assert_eq!(m1.provider, "OpenAI Images");
        assert_eq!(m1.generated_images.len(), 1);
        assert_eq!(m1.generated_images[0].mime_type, "image/png");
        assert_eq!(
            m1.generated_images[0].revised_prompt.as_deref(),
            Some("A sleek robot")
        );
        assert!(m1.generated_images[0].bytes.is_some());

        // 2. Gemini image generation (`inlineData`)
        let gem_img = format!(
            r#"{{"candidates":[{{"content":{{"parts":[{{"text":"Here is your image:"}},{{"inlineData":{{"mimeType":"image/png","data":"{PNG_1X1_B64}"}}}}]}},"finishReason":"STOP"}}],"modelVersion":"gemini-2.5-flash-image"}}"#
        );
        let m2 = parse_non_streaming_ai_json(&gem_img, 80, 700, None)
            .expect("Gemini image response should parse");
        assert_eq!(m2.provider, "Gemini");
        assert_eq!(m2.content_text, "Here is your image:");
        assert_eq!(m2.generated_images.len(), 1);
        assert_eq!(m2.generated_images[0].mime_type, "image/png");

        // 3. OpenAI Chat with inline Markdown data URI image + stripping
        let chat_md = format!("生成结果如下：\n\n![海报]({data_uri})\n\n完成！");
        let chat_json = serde_json::json!({
            "model": "nano-banana",
            "choices": [{
                "index": 0,
                "message": { "role": "assistant", "content": chat_md },
                "finish_reason": "stop"
            }]
        })
        .to_string();
        let m3 = parse_non_streaming_ai_json(&chat_json, 50, 400, None)
            .expect("Chat markdown image should parse");
        assert_eq!(m3.generated_images.len(), 1);
        assert_eq!(m3.generated_images[0].label, "海报");
        let cleaned = strip_markdown_data_uri_images(&m3.content_text);
        assert!(!cleaned.contains("data:image/png"));
        assert!(cleaned.contains("生成结果如下："));
        assert!(cleaned.contains("完成！"));

        // 4. Generic JSON embedded Base64 images (raw PNG base64 + data URI)
        let generic_val = serde_json::json!({
            "code": 0,
            "imageBase64": PNG_1X1_B64,
            "data": { "avatar": data_uri }
        });
        let embedded = extract_embedded_json_images(&generic_val);
        assert_eq!(embedded.len(), 2);
        assert!(
            embedded
                .iter()
                .any(|(p, m, _)| p == "$.imageBase64" && m == "image/png")
        );
        assert!(
            embedded
                .iter()
                .any(|(p, m, _)| p == "$.data.avatar" && m == "image/png")
        );
    }

    #[test]
    fn finish_reason_localizes_wire_tokens() {
        let (lbl, tip, tone) = format_ai_finish_reason("end_turn", "zh-CN");
        assert_eq!(lbl, "已完成");
        assert!(tip.contains("end_turn"));
        assert_eq!(tone, AiFinishTone::Ok);

        let (lbl_en, _, tone_en) = format_ai_finish_reason("STOP", "en");
        assert_eq!(lbl_en, "Completed");
        assert_eq!(tone_en, AiFinishTone::Ok);

        let (lbl_len, tip_len, tone_len) = format_ai_finish_reason("max_tokens", "zh-CN");
        assert_eq!(lbl_len, "达上限截断");
        assert!(tip_len.contains("max_tokens"));
        assert_eq!(tone_len, AiFinishTone::Warn);

        let (lbl_tool, _, tone_tool) = format_ai_finish_reason("tool_use", "zh-CN");
        assert_eq!(lbl_tool, "工具调用");
        assert_eq!(tone_tool, AiFinishTone::Accent);

        let (lbl_safe, _, tone_safe) = format_ai_finish_reason("SAFETY", "zh-CN");
        assert_eq!(lbl_safe, "内容拦截");
        assert_eq!(tone_safe, AiFinishTone::Err);

        let (lbl_custom, tip_custom, tone_custom) =
            format_ai_finish_reason("custom_pause", "zh-CN");
        assert_eq!(lbl_custom, "custom_pause");
        assert!(tip_custom.contains("custom_pause"));
        assert_eq!(tone_custom, AiFinishTone::Muted);
    }

    #[test]
    fn smooth_reveal_glides_coarse_chunks_without_block_jumps() {
        let mut r = AiSmoothReveal::new("req-1".to_string());
        let thinking: String = "思考内容测试".repeat(60); // 360 CJK chars in a single coarse SSE chunk
        let answer: String = "Hello **world**! ".repeat(25); // 425 ASCII chars

        // Frame 1 (16ms): should reveal only a small smooth slice, NOT all 360 chars at once
        assert!(r.advance_with_dt(&thinking, "", true, false, 0.016));
        assert!(r.shown_reasoning_chars > 0 && r.shown_reasoning_chars < 30);
        assert_eq!(r.shown_content_chars, 0);

        // Simulate 40 frames (~640ms) during streaming -> steady smooth progression
        for _ in 0..40 {
            r.advance_with_dt(&thinking, "", true, false, 0.016);
        }
        assert!(r.shown_reasoning_chars > 150 && r.shown_reasoning_chars < 360);

        // Once stream finishes with both thinking & answer, fast-drain reaches exact 100% smoothly
        for _ in 0..120 {
            r.advance_with_dt(&thinking, &answer, false, false, 0.016);
        }
        assert!(r.is_caught_up(&thinking, &answer));

        // UTF-8 & Markdown marker safety on slice_chars_smooth
        assert_eq!(slice_chars_smooth("你好世界", 2), "你好");
        // Cutting between the two `*` of `**bold**` (index 3) nudges forward past the pair
        assert_eq!(slice_chars_smooth("hi **bold**", 4), "hi **");
    }
}

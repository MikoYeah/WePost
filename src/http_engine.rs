use crate::model::{CookieRecord, EnvConfig, HttpResponseData, ProxyConfig, TreeNode};
use futures_util::StreamExt;
use reqwest::Method;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub fn resolve_template(input: &str, vars: &HashMap<String, String>) -> String {
    let mut current = input.to_string();
    // Support up to 3 levels of nested {{var}} references (e.g. {{host}}/{{prefix}})
    for _ in 0..3 {
        let mut out = String::with_capacity(current.len());
        let bytes = current.as_bytes();
        let mut i = 0;
        let mut changed = false;
        while i < bytes.len() {
            if i + 1 < bytes.len()
                && bytes[i] == b'{'
                && bytes[i + 1] == b'{'
                && let Some(end_rel) = current[i + 2..].find("}}")
            {
                // Handle triple+ braces like `{{{id}}}` by shifting one `{` out and restarting at inner `{{`.
                if i + 2 < bytes.len() && bytes[i + 2] == b'{' {
                    out.push('{');
                    i += 1;
                    continue;
                }
                let inner = &current[i + 2..i + 2 + end_rel];
                // If another `{{` precedes `}}` (e.g. `{{unclosed {{id}}`), emit prefix and restart at inner `{{`.
                if let Some(next_open) = inner.find("{{") {
                    out.push_str(&current[i..i + 2 + next_open]);
                    i += 2 + next_open;
                    continue;
                }
                let key = inner.trim();
                let found = vars.get(key).cloned().or_else(|| {
                    vars.iter()
                        .find(|(k, _)| k.trim() == key)
                        .map(|(_, v)| v.clone())
                });
                if let Some(val) = found {
                    out.push_str(&val);
                    changed = true;
                } else if let Some(dyn_val) = resolve_dynamic_var(key) {
                    out.push_str(&dyn_val);
                    changed = true;
                } else {
                    out.push_str(&current[i..i + 2 + end_rel + 2]);
                }
                i += 2 + end_rel + 2;
                continue;
            }
            let ch = current[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
        current = out;
        if !changed || !current.contains("{{") {
            break;
        }
    }
    current
}

fn resolve_dynamic_var(key: &str) -> Option<String> {
    match key {
        "$timestamp" => {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            Some(secs.to_string())
        }
        "$timestampMs" => {
            let ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            Some(ms.to_string())
        }
        "$uuid" | "$guid" => Some(uuid::Uuid::new_v4().to_string()),
        "$randomInt" => {
            let n = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() % 10000)
                .unwrap_or(42);
            Some(n.to_string())
        }
        _ => None,
    }
}

/// Pretty-format JSON, tolerating unquoted `{{var}}` template placeholders.
pub fn format_json_pretty(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        return serde_json::to_string_pretty(&val).map_err(|e| e.to_string());
    }
    // Temporarily replace unquoted `{{...}}` placeholders with unique string sentinels
    let mut masked = String::with_capacity(trimmed.len() + 32);
    let mut sentinels: Vec<(String, String)> = Vec::new();
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut esc = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            let ch = trimmed[i..].chars().next().unwrap();
            masked.push(ch);
            i += ch.len_utf8();
        } else if b == b'"' {
            in_str = true;
            masked.push('"');
            i += 1;
        } else if b == b'{' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            if let Some(end_rel) = trimmed[i + 2..].find("}}") {
                let tpl = &trimmed[i..i + 4 + end_rel];
                let sentinel = format!("__WEPOST_TPL_{}__", sentinels.len());
                masked.push('"');
                masked.push_str(&sentinel);
                masked.push('"');
                sentinels.push((format!("\"{sentinel}\""), tpl.to_string()));
                i += 4 + end_rel;
                continue;
            }
            masked.push('{');
            i += 1;
        } else {
            let ch = trimmed[i..].chars().next().unwrap();
            masked.push(ch);
            i += ch.len_utf8();
        }
    }
    let val = serde_json::from_str::<serde_json::Value>(&masked).map_err(|e| e.to_string())?;
    let mut pretty = serde_json::to_string_pretty(&val).map_err(|e| e.to_string())?;
    for (quoted_sentinel, orig) in sentinels {
        pretty = pretty.replace(&quoted_sentinel, &orig);
    }
    Ok(pretty)
}

/// Normalize whitespace inside an XML tag (outside quoted attribute values).
fn normalize_xml_tag(tag: &str) -> String {
    let mut out = String::with_capacity(tag.len());
    let mut in_quote: Option<char> = None;
    let mut prev_ws = false;
    for ch in tag.chars() {
        if let Some(q) = in_quote {
            out.push(ch);
            if ch == q {
                in_quote = None;
            }
            prev_ws = false;
        } else if ch == '"' || ch == '\'' {
            in_quote = Some(ch);
            out.push(ch);
            prev_ws = false;
        } else if ch.is_whitespace() {
            if !prev_ws && !out.is_empty() {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            if (ch == '>' || ch == '/') && prev_ws && out.ends_with(' ') && ch == '>' {
                out.pop();
            }
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

/// Pretty-format XML / SOAP / HTML with 2-space indentation, preserving inline `<tag>text</tag>`,
/// comments, CDATA, processing instructions, and `{{var}}` placeholders.
pub fn format_xml_pretty(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if !trimmed.contains('<') || !trimmed.contains('>') {
        return Err("未检测到有效的 XML 标签".to_string());
    }

    #[derive(Debug)]
    enum XmlTok {
        Pi(String),
        Doctype(String),
        Comment(String),
        Cdata(String),
        Open(String),
        Close(String),
        SelfClose(String),
        Text(String),
    }

    let mut tokens: Vec<XmlTok> = Vec::new();
    let bytes = trimmed.as_bytes();
    let mut i = 0usize;
    let n = bytes.len();

    while i < n {
        if bytes[i] == b'<' {
            if trimmed[i..].starts_with("<!--") {
                if let Some(end) = trimmed[i + 4..].find("-->") {
                    tokens.push(XmlTok::Comment(trimmed[i..i + 7 + end].to_string()));
                    i += 7 + end;
                } else {
                    return Err("XML 注释未闭合 (缺少 -->)".to_string());
                }
            } else if trimmed[i..].starts_with("<![CDATA[") {
                if let Some(end) = trimmed[i + 9..].find("]]>") {
                    tokens.push(XmlTok::Cdata(trimmed[i..i + 12 + end].to_string()));
                    i += 12 + end;
                } else {
                    return Err("CDATA 区块未闭合 (缺少 ]]>)".to_string());
                }
            } else if trimmed[i..].starts_with("<?") {
                if let Some(end) = trimmed[i + 2..].find("?>") {
                    tokens.push(XmlTok::Pi(normalize_xml_tag(&trimmed[i..i + 4 + end])));
                    i += 4 + end;
                } else {
                    return Err("XML 声明未闭合 (缺少 ?>)".to_string());
                }
            } else {
                // Find closing '>' outside quotes (and track [...] inside <!DOCTYPE ...> internal DTD subsets)
                let is_bang_decl = trimmed[i..].starts_with("<!");
                let mut j = i + 1;
                let mut quote: Option<u8> = None;
                let mut bracket_depth: usize = 0;
                while j < n {
                    let b = bytes[j];
                    if let Some(q) = quote {
                        if b == q {
                            quote = None;
                        }
                    } else if b == b'"' || b == b'\'' {
                        quote = Some(b);
                    } else if is_bang_decl && b == b'[' {
                        bracket_depth += 1;
                    } else if is_bang_decl && b == b']' {
                        bracket_depth = bracket_depth.saturating_sub(1);
                    } else if b == b'>' && bracket_depth == 0 {
                        break;
                    }
                    j += 1;
                }
                if j >= n {
                    return Err("XML 标签未闭合 (缺少 >)".to_string());
                }
                let raw_tag = &trimmed[i..=j];
                let norm = normalize_xml_tag(raw_tag);
                if norm.starts_with("</") {
                    tokens.push(XmlTok::Close(norm));
                } else if norm.starts_with("<!") {
                    tokens.push(XmlTok::Doctype(norm));
                } else if norm.ends_with("/>") || is_html_void_tag(&norm) {
                    tokens.push(XmlTok::SelfClose(norm));
                } else {
                    tokens.push(XmlTok::Open(norm));
                }
                i = j + 1;
            }
        } else {
            let start = i;
            while i < n && bytes[i] != b'<' {
                i += 1;
            }
            let txt = trimmed[start..i].trim();
            if !txt.is_empty() {
                tokens.push(XmlTok::Text(txt.to_string()));
            }
        }
    }

    let mut out = String::with_capacity(trimmed.len() + 64);
    let mut indent: usize = 0;
    let mut k = 0usize;

    let push_indent = |buf: &mut String, lvl: usize| {
        for _ in 0..lvl {
            buf.push_str("  ");
        }
    };

    while k < tokens.len() {
        match &tokens[k] {
            XmlTok::Pi(s) | XmlTok::Doctype(s) | XmlTok::Comment(s) | XmlTok::Cdata(s) => {
                if !out.is_empty() {
                    out.push('\n');
                }
                push_indent(&mut out, indent);
                out.push_str(s);
                k += 1;
            }
            XmlTok::SelfClose(s) => {
                if !out.is_empty() {
                    out.push('\n');
                }
                push_indent(&mut out, indent);
                out.push_str(s);
                k += 1;
            }
            XmlTok::Open(open) => {
                if !out.is_empty() {
                    out.push('\n');
                }
                push_indent(&mut out, indent);
                out.push_str(open);
                // Keep `<tag>text</tag>` or `<tag></tag>` compact on one line
                if k + 2 < tokens.len()
                    && let XmlTok::Text(txt) = &tokens[k + 1]
                    && !txt.contains('\n')
                    && let XmlTok::Close(close) = &tokens[k + 2]
                {
                    out.push_str(txt);
                    out.push_str(close);
                    k += 3;
                    continue;
                }
                if k + 1 < tokens.len()
                    && let XmlTok::Close(close) = &tokens[k + 1]
                {
                    out.push_str(close);
                    k += 2;
                    continue;
                }
                indent += 1;
                k += 1;
            }
            XmlTok::Close(close) => {
                indent = indent.saturating_sub(1);
                if !out.is_empty() {
                    out.push('\n');
                }
                push_indent(&mut out, indent);
                out.push_str(close);
                k += 1;
            }
            XmlTok::Text(txt) => {
                if !out.is_empty() {
                    out.push('\n');
                }
                push_indent(&mut out, indent);
                out.push_str(txt);
                k += 1;
            }
        }
    }
    Ok(out)
}

fn is_html_void_tag(open_tag: &str) -> bool {
    let inner = open_tag
        .trim_start_matches('<')
        .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .next()
        .unwrap_or("");
    matches!(
        inner.to_ascii_lowercase().as_str(),
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// Pretty-format GraphQL queries / mutations / subscriptions with 2-space block indentation.
pub fn format_graphql_pretty(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(trimmed.len() + 32);
    let mut indent = 0usize;
    let mut in_str = false;
    let mut esc = false;
    let mut in_comment = false;
    let mut paren_depth = 0usize;
    let mut at_line_start = true;
    let mut prev_space = false;

    let push_indent = |buf: &mut String, lvl: usize| {
        for _ in 0..lvl {
            buf.push_str("  ");
        }
    };

    let mut i = 0usize;
    while i < len {
        let ch = chars[i];
        if in_comment {
            if ch == '\n' {
                in_comment = false;
                out.push('\n');
                at_line_start = true;
                prev_space = false;
            } else {
                out.push(ch);
            }
            i += 1;
            continue;
        }
        if in_str {
            out.push(ch);
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        // Preserve triple-quoted GraphQL block strings `"""..."""` verbatim
        if ch == '"' && i + 2 < len && chars[i + 1] == '"' && chars[i + 2] == '"' {
            if at_line_start {
                push_indent(&mut out, indent);
                at_line_start = false;
            }
            out.push_str("\"\"\"");
            i += 3;
            while i < len {
                if chars[i] == '\\'
                    && i + 3 < len
                    && chars[i + 1] == '"'
                    && chars[i + 2] == '"'
                    && chars[i + 3] == '"'
                {
                    out.push_str("\\\"\"\"");
                    i += 4;
                } else if chars[i] == '"'
                    && i + 2 < len
                    && chars[i + 1] == '"'
                    && chars[i + 2] == '"'
                {
                    out.push_str("\"\"\"");
                    i += 3;
                    break;
                } else {
                    out.push(chars[i]);
                    i += 1;
                }
            }
            prev_space = false;
            continue;
        }
        // Preserve `{{var}}` template placeholders intact without splitting braces
        if ch == '{' && i + 1 < len && chars[i + 1] == '{' {
            let mut end_idx = None;
            let mut j = i + 2;
            while j + 1 < len {
                if chars[j] == '}' && chars[j + 1] == '}' {
                    end_idx = Some(j);
                    break;
                }
                j += 1;
            }
            if let Some(end) = end_idx {
                if at_line_start {
                    push_indent(&mut out, indent);
                    at_line_start = false;
                }
                for &c in &chars[i..=end + 1] {
                    out.push(c);
                }
                i = end + 2;
                prev_space = false;
                continue;
            }
        }
        match ch {
            '#' => {
                if at_line_start {
                    push_indent(&mut out, indent);
                    at_line_start = false;
                } else if !out.ends_with(' ') {
                    out.push(' ');
                }
                out.push('#');
                in_comment = true;
                prev_space = false;
            }
            '"' => {
                if at_line_start {
                    push_indent(&mut out, indent);
                    at_line_start = false;
                }
                out.push('"');
                in_str = true;
                prev_space = false;
            }
            '(' => {
                if at_line_start {
                    push_indent(&mut out, indent);
                    at_line_start = false;
                }
                paren_depth += 1;
                out.push('(');
                prev_space = false;
            }
            ')' => {
                paren_depth = paren_depth.saturating_sub(1);
                if out.ends_with(' ') {
                    out.pop();
                }
                out.push(')');
                prev_space = false;
            }
            '{' => {
                if at_line_start {
                    push_indent(&mut out, indent);
                } else if !out.ends_with(' ') {
                    out.push(' ');
                }
                out.push('{');
                out.push('\n');
                indent += 1;
                at_line_start = true;
                prev_space = false;
            }
            '}' => {
                indent = indent.saturating_sub(1);
                while out.ends_with(' ') {
                    out.pop();
                }
                if !at_line_start && !out.is_empty() {
                    out.push('\n');
                }
                push_indent(&mut out, indent);
                out.push('}');
                out.push('\n');
                at_line_start = true;
                prev_space = false;
            }
            '\n' | '\r' => {
                if paren_depth > 0 {
                    if !prev_space && !out.ends_with('(') {
                        out.push(' ');
                        prev_space = true;
                    }
                } else if !at_line_start {
                    while out.ends_with(' ') {
                        out.pop();
                    }
                    out.push('\n');
                    at_line_start = true;
                    prev_space = false;
                }
            }
            c if c.is_whitespace() => {
                if !at_line_start && !prev_space && !out.ends_with('(') {
                    out.push(' ');
                    prev_space = true;
                }
            }
            _ => {
                if at_line_start {
                    push_indent(&mut out, indent);
                    at_line_start = false;
                }
                out.push(ch);
                prev_space = false;
            }
        }
        i += 1;
    }
    out.trim_end().to_string()
}

pub fn format_body_pretty(raw: &str, content_type: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let ct = content_type.to_ascii_lowercase();
    if ct.contains("event-stream") || trimmed.starts_with("data:") {
        return format_sse_stream(trimmed);
    }
    if (ct.contains("json") || trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(pretty) = format_json_pretty(trimmed)
    {
        return pretty;
    }
    if (ct.contains("xml")
        || ct.contains("soap")
        || ct.contains("html")
        || trimmed.starts_with('<'))
        && let Ok(pretty) = format_xml_pretty(trimmed)
    {
        return pretty;
    }
    raw.to_string()
}

/// Parse SSE (`text/event-stream`) chunks and stitch AI/LLM `delta.content` or `text` tokens.
pub fn format_sse_stream(raw: &str) -> String {
    let mut stitched = String::new();
    let mut event_count = 0usize;
    for line in raw.lines() {
        let l = line.trim();
        let Some(data) = l.strip_prefix("data:") else {
            continue;
        };
        let payload = data.trim();
        if payload.is_empty() || payload == "[DONE]" {
            continue;
        }
        event_count += 1;
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(payload) {
            // OpenAI chat completion delta
            if let Some(c) = val
                .pointer("/choices/0/delta/content")
                .and_then(|v| v.as_str())
            {
                stitched.push_str(c);
            } else if let Some(c) = val.pointer("/delta/text").and_then(|v| v.as_str()) {
                // Anthropic SSE delta
                stitched.push_str(c);
            } else if let Some(c) = val
                .pointer("/candidates/0/content/parts/0/text")
                .and_then(|v| v.as_str())
            {
                // Gemini SSE delta
                stitched.push_str(c);
            }
        }
    }
    if !stitched.is_empty() {
        format!(
            "=== AI SSE 流式合并内容 ({event_count} events) ===\n{stitched}\n\n=== 原始 SSE 事件流 ===\n{raw}"
        )
    } else {
        raw.to_string()
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + (doe as i64) - 719468
}

fn parse_month_name(s: &str) -> Option<u32> {
    match s.to_ascii_lowercase().as_str() {
        "jan" => Some(1),
        "feb" => Some(2),
        "mar" => Some(3),
        "apr" => Some(4),
        "may" => Some(5),
        "jun" => Some(6),
        "jul" => Some(7),
        "aug" => Some(8),
        "sep" => Some(9),
        "oct" => Some(10),
        "nov" => Some(11),
        "dec" => Some(12),
        _ => None,
    }
}

/// Parse RFC 7231 / RFC 6265 HTTP date (`Expires` attribute) into Unix timestamp seconds.
fn parse_http_date(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let after_dow = trimmed
        .split_once(',')
        .map(|(_, r)| r.trim())
        .unwrap_or(trimmed);
    let tokens: Vec<&str> = after_dow
        .split(|c: char| c.is_whitespace() || c == '-')
        .filter(|t| !t.is_empty())
        .collect();
    // IMF-fixdate / RFC 850: `21 Oct 2015 07:28:00 GMT` or `21-Oct-15 07:28:00 GMT`
    let (day, month, year, time_str) = if tokens.len() >= 4
        && let Ok(d) = tokens[0].parse::<u32>()
        && let Some(m) = parse_month_name(tokens[1])
        && let Ok(y_raw) = tokens[2].parse::<i64>()
    {
        let y = if y_raw < 70 {
            2000 + y_raw
        } else if y_raw < 100 {
            1900 + y_raw
        } else {
            y_raw
        };
        (d, m, y, tokens[3])
    } else if tokens.len() >= 5
        && let Some(m) = parse_month_name(tokens[1])
        && let Ok(d) = tokens[2].parse::<u32>()
        && let Ok(y) = tokens[4].parse::<i64>()
    {
        // asctime: `Wed Oct 21 07:28:00 2015`
        (d, m, y, tokens[3])
    } else {
        return None;
    };

    if !(1..=31).contains(&day) || !(1..=12).contains(&month) || year < 1970 {
        return None;
    }
    let mut tparts = time_str.split(':');
    let hour: i64 = tparts.next()?.parse().ok()?;
    let min: i64 = tparts.next()?.parse().ok()?;
    let sec: i64 = tparts.next()?.parse().ok()?;
    if !(0..24).contains(&hour) || !(0..60).contains(&min) || !(0..=60).contains(&sec) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3600 + min * 60 + sec)
}

/// RFC 6265 cookie matching: domain normalization, path boundary, Secure flag, and expiration.
pub fn cookie_matches(
    c: &CookieRecord,
    host: &str,
    req_path: &str,
    is_https: bool,
    now_secs: i64,
) -> bool {
    if c.secure && !is_https {
        return false;
    }
    if let Some(exp) = c.expires_at
        && exp <= now_secs
    {
        return false;
    }
    let dom = c.domain.trim().trim_start_matches('.').to_ascii_lowercase();
    let host_lc = host.trim().to_ascii_lowercase();
    if dom.is_empty() || !(host_lc == dom || host_lc.ends_with(&format!(".{dom}"))) {
        return false;
    }
    let c_path = if c.path.is_empty() {
        "/"
    } else {
        c.path.as_str()
    };
    req_path == c_path
        || c_path == "/"
        || (req_path.starts_with(c_path)
            && (c_path.ends_with('/') || req_path.as_bytes().get(c_path.len()) == Some(&b'/')))
}

/// Extract `Set-Cookie` headers from a response into `CookieRecord` items,
/// parsing `Domain`, `Path`, `Max-Age`, `Expires`, `Secure`, `HttpOnly`, and `SameSite`.
pub fn extract_set_cookies(final_url: &str, headers: &[(String, String)]) -> Vec<CookieRecord> {
    let req_host = reqwest::Url::parse(final_url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
        .unwrap_or_default();
    if req_host.is_empty() {
        return Vec::new();
    }
    let now_secs = now_unix_secs();
    let mut out = Vec::new();
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("set-cookie") {
            continue;
        }
        let mut parts = v.split(';');
        let first = parts.next().unwrap_or("").trim();
        let Some((name, val)) = first.split_once('=') else {
            continue;
        };
        let n = name.trim().to_string();
        if n.is_empty() {
            continue;
        }

        let mut cookie_domain = req_host.clone();
        let mut domain_rejected = false;
        let mut path = "/".to_string();
        let mut secure = false;
        let mut http_only = false;
        let mut same_site: Option<String> = None;
        let mut expires_at: Option<i64> = None;
        let mut has_max_age = false;

        for attr in parts {
            let attr = attr.trim();
            if attr.is_empty() {
                continue;
            }
            let (ak, av) = attr
                .split_once('=')
                .map(|(a, b)| (a.trim(), Some(b.trim())))
                .unwrap_or((attr, None));
            match ak.to_ascii_lowercase().as_str() {
                "domain" => {
                    if let Some(d_raw) = av {
                        let d = d_raw.trim_start_matches('.').to_ascii_lowercase();
                        if !d.is_empty() {
                            if req_host == d || req_host.ends_with(&format!(".{d}")) {
                                cookie_domain = d;
                            } else {
                                domain_rejected = true;
                            }
                        }
                    }
                }
                "path" => {
                    if let Some(p) = av
                        && p.starts_with('/')
                    {
                        path = p.to_string();
                    }
                }
                "max-age" => {
                    if let Some(ma) = av
                        && let Ok(secs) = ma.parse::<i64>()
                    {
                        has_max_age = true;
                        expires_at = if secs <= 0 {
                            Some(0)
                        } else {
                            Some(now_secs.saturating_add(secs))
                        };
                    }
                }
                "expires" => {
                    if !has_max_age
                        && let Some(exp_str) = av
                        && let Some(ts) = parse_http_date(exp_str)
                    {
                        expires_at = Some(ts);
                    }
                }
                "secure" => {
                    secure = true;
                }
                "httponly" => {
                    http_only = true;
                }
                "samesite" => {
                    if let Some(ss) = av
                        && !ss.is_empty()
                    {
                        same_site = Some(ss.to_string());
                    }
                }
                _ => {}
            }
        }

        if domain_rejected {
            continue;
        }

        out.push(CookieRecord {
            id: crate::model::new_id(),
            domain: cookie_domain,
            name: n,
            value: val.trim().to_string(),
            path,
            secure,
            http_only,
            same_site,
            expires_at,
        });
    }
    out
}

fn has_url_scheme(s: &str) -> bool {
    let Some(idx) = s.find("://") else {
        return false;
    };
    let scheme = &s[..idx];
    let mut bytes = scheme.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

/// Build the final resolved URL without duplicating query parameters that are already synced into `node.params`.
pub fn build_final_url(node: &TreeNode, vars: &HashMap<String, String>) -> Result<String, String> {
    let raw_url = resolve_template(node.url_str(), vars).trim().to_string();
    if raw_url.is_empty() {
        return Err("请求 URL 不能为空".to_string());
    }
    let normalized_url = if has_url_scheme(&raw_url) {
        raw_url
    } else {
        format!("http://{raw_url}")
    };

    let has_any_param_key = node.params.iter().any(|p| !p.key.trim().is_empty());
    let enabled_params: Vec<(String, String)> = node
        .params
        .iter()
        .filter(|p| p.enabled && !p.key.trim().is_empty())
        .map(|p| {
            (
                resolve_template(&p.key, vars),
                resolve_template(&p.value, vars),
            )
        })
        .collect();

    let mut req_url =
        reqwest::Url::parse(&normalized_url).map_err(|e| format!("无效请求 URL: {e}"))?;

    if has_any_param_key {
        req_url.set_query(None);
        if !enabled_params.is_empty() {
            let mut pairs = req_url.query_pairs_mut();
            for (k, v) in &enabled_params {
                pairs.append_pair(k, v);
            }
        }
    }

    if let Some(auth) = &node.auth
        && auth.auth_type == "apikey"
        && auth.api_key_in.as_deref() == Some("query")
    {
        let k = resolve_template(auth.api_key_name.as_deref().unwrap_or("api_key"), vars);
        let v = resolve_template(auth.api_key_value.as_deref().unwrap_or(""), vars);
        if !k.trim().is_empty() {
            req_url.query_pairs_mut().append_pair(&k, &v);
        }
    }

    Ok(req_url.to_string())
}

fn sha256_hex(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for p in parts {
        hasher.update(p.as_bytes());
        hasher.update(b"\x1f");
    }
    hex::encode(hasher.finalize())
}

fn redact_secret(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= 8 {
        "••••".to_string()
    } else {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}••••{tail}")
    }
}

fn sanitize_multipart_param(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\r' => out.push_str("%0D"),
            '\n' => out.push_str("%0A"),
            '"' => out.push_str("%22"),
            _ => out.push(ch),
        }
    }
    out
}

async fn read_upload_file_async(path: std::path::PathBuf) -> Result<Vec<u8>, String> {
    const MAX_UPLOAD_BYTES: u64 = 50 * 1024 * 1024;
    let display = path.display().to_string();
    tokio::task::spawn_blocking(move || {
        let meta =
            std::fs::metadata(&path).map_err(|e| format!("读取上传文件 `{display}` 失败: {e}"))?;
        if meta.len() > MAX_UPLOAD_BYTES {
            return Err(format!(
                "上传文件 `{display}` 超过 50 MB 大小限制 ({} 字节)",
                meta.len()
            ));
        }
        std::fs::read(&path).map_err(|e| format!("读取上传文件 `{display}` 失败: {e}"))
    })
    .await
    .map_err(|e| format!("异步读取上传文件失败: {e}"))?
}

fn proxy_label_and_url(
    proxy_mode: &str,
    proxy_config: &ProxyConfig,
) -> Result<(String, Option<String>), String> {
    if proxy_mode == "direct" {
        Ok(("直连 (Direct)".to_string(), None))
    } else if proxy_mode == "manual" {
        let host = proxy_config.host.trim();
        if host.is_empty() {
            return Err(
                "已启用手动代理，但未填写代理服务器地址（请前往「设置 → 网络」配置）".to_string(),
            );
        }
        let scheme = if proxy_config.scheme.trim().is_empty() {
            "http"
        } else {
            proxy_config.scheme.trim()
        };
        let port = proxy_config.port.trim();
        let proxy_url = if port.is_empty() {
            format!("{scheme}://{host}")
        } else {
            format!("{scheme}://{host}:{port}")
        };
        Ok((format!("手动代理 ({proxy_url})"), Some(proxy_url)))
    } else {
        Ok(("系统代理 (Auto)".to_string(), None))
    }
}

fn build_reqwest_client(
    proxy_mode: &str,
    proxy_config: &ProxyConfig,
    proxy_url_opt: Option<&str>,
    verify_ssl: bool,
    pool_max_idle: usize,
) -> Result<reqwest::Client, String> {
    let mut client_builder = reqwest::Client::builder()
        .danger_accept_invalid_certs(!verify_ssl)
        .connect_timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(pool_max_idle);

    // Optional enterprise custom CA certificate via WEPOST_CA_CERT_PEM
    if let Ok(ca_path) = std::env::var("WEPOST_CA_CERT_PEM") {
        let p = ca_path.trim();
        if !p.is_empty()
            && let Ok(pem) = std::fs::read(p)
            && let Ok(cert) = reqwest::Certificate::from_pem(&pem)
        {
            client_builder = client_builder.add_root_certificate(cert);
        }
    }

    if proxy_mode == "direct" {
        client_builder = client_builder.no_proxy();
    } else if proxy_mode == "manual"
        && let Some(proxy_url) = proxy_url_opt
    {
        let mut proxy = reqwest::Proxy::all(proxy_url)
            .map_err(|e| format!("无效的手动代理地址 `{proxy_url}`: {e}"))?;
        if !proxy_config.username.is_empty() {
            proxy = proxy.basic_auth(&proxy_config.username, &proxy_config.password);
        }
        if !proxy_config.no_proxy.trim().is_empty() {
            proxy = proxy.no_proxy(reqwest::NoProxy::from_string(proxy_config.no_proxy.trim()));
        }
        client_builder = client_builder.no_proxy().proxy(proxy);
    }

    client_builder
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))
}

/// Generates a RFC 7636 PKCE (code_verifier, S256 code_challenge) pair for OAuth 2.0 Authorization Code flow.
pub fn generate_pkce_pair() -> (String, String) {
    use sha2::{Digest, Sha256};
    let mut raw = Vec::with_capacity(48);
    raw.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    raw.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    raw.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    let verifier = crate::toolbox::base64_encode(&raw)
        .replace('+', "-")
        .replace('/', "_")
        .replace('=', "");
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = crate::toolbox::base64_encode(&digest)
        .replace('+', "-")
        .replace('/', "_")
        .replace('=', "");
    (verifier, challenge)
}

/// Formats current UTC time as AWS SigV4 `x-amz-date` (`YYYYMMDDTHHMMSSZ`).
pub fn utc_now_amz_date() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let day_secs = secs.rem_euclid(86_400);
    let hh = day_secs / 3600;
    let mm = (day_secs % 3600) / 60;
    let ss = day_secs % 60;
    // Howard Hinnant civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}{m:02}{d:02}T{hh:02}{mm:02}{ss:02}Z")
}

/// Computes AWS Signature Version 4 `Authorization` + `x-amz-date` headers.
#[allow(clippy::too_many_arguments)]
pub fn compute_aws_sigv4_headers(
    method: &str,
    url: &str,
    access_key: &str,
    secret_key: &str,
    region: &str,
    service: &str,
    payload: &[u8],
    amz_date: &str,
) -> Result<Vec<(String, String)>, String> {
    use hmac::{Hmac, Mac};
    use sha2::{Digest, Sha256};
    type HmacSha256 = Hmac<Sha256>;

    let parsed = reqwest::Url::parse(url).map_err(|e| format!("无效 URL: {e}"))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "URL 缺少主机名".to_string())?;
    let host_header = match parsed.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.to_string(),
    };
    let canonical_uri = if parsed.path().is_empty() {
        "/"
    } else {
        parsed.path()
    };
    let mut q_pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(k, v)| (url_encode_component(&k), url_encode_component(&v)))
        .collect();
    q_pairs.sort();
    let canonical_query = q_pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");

    let payload_hash = hex::encode(Sha256::digest(payload));
    let canonical_headers = format!("host:{host_header}\nx-amz-date:{amz_date}\n");
    let signed_headers = "host;x-amz-date";
    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method.to_ascii_uppercase(),
        canonical_uri,
        canonical_query,
        canonical_headers,
        signed_headers,
        payload_hash
    );

    let date_stamp = amz_date.get(..8).unwrap_or(amz_date);
    let scope = format!("{date_stamp}/{region}/{service}/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        hex::encode(Sha256::digest(canonical_request.as_bytes()))
    );

    let hmac_sign = |key: &[u8], data: &[u8]| -> Vec<u8> {
        let mut m = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC key");
        m.update(data);
        m.finalize().into_bytes().to_vec()
    };
    let k_date = hmac_sign(
        format!("AWS4{secret_key}").as_bytes(),
        date_stamp.as_bytes(),
    );
    let k_region = hmac_sign(&k_date, region.as_bytes());
    let k_service = hmac_sign(&k_region, service.as_bytes());
    let k_signing = hmac_sign(&k_service, b"aws4_request");
    let signature = hex::encode(hmac_sign(&k_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );
    Ok(vec![
        ("x-amz-date".to_string(), amz_date.to_string()),
        ("x-amz-content-sha256".to_string(), payload_hash),
        ("Authorization".to_string(), authorization),
    ])
}

async fn fetch_oauth2_token(
    client: &reqwest::Client,
    token_url: &str,
    client_id: &str,
    client_secret: &str,
    scope: &str,
) -> Result<String, String> {
    static OAUTH2_CACHE: OnceLock<Mutex<HashMap<String, (String, Instant)>>> = OnceLock::new();
    let cache = OAUTH2_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let cache_key = sha256_hex(&[token_url, client_id, client_secret, scope]);

    if let Ok(map) = cache.lock()
        && let Some((tok, exp)) = map.get(&cache_key)
        && Instant::now() < *exp
    {
        return Ok(tok.clone());
    }

    let mut dummy = reqwest::Url::parse("http://localhost/").unwrap();
    {
        let mut qp = dummy.query_pairs_mut();
        qp.append_pair("grant_type", "client_credentials");
        qp.append_pair("client_id", client_id);
        qp.append_pair("client_secret", client_secret);
        if !scope.trim().is_empty() {
            qp.append_pair("scope", scope);
        }
    }
    let form_body = dummy.query().unwrap_or("").to_string();
    let token_resp = client
        .post(token_url.trim())
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form_body)
        .send()
        .await
        .map_err(|e| format!("OAuth 2.0 获取 Token 失败: {e}"))?;
    let status = token_resp.status();
    let token_text = token_resp
        .text()
        .await
        .map_err(|e| format!("读取 OAuth 2.0 响应失败: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "OAuth 2.0 获取 Token 失败 (HTTP {}): {}",
            status.as_u16(),
            token_text.chars().take(512).collect::<String>()
        ));
    }
    let tok_json: serde_json::Value = serde_json::from_str(&token_text)
        .map_err(|e| format!("解析 OAuth 2.0 Token JSON 失败: {e}"))?;
    let Some(access_tok) = tok_json.get("access_token").and_then(|v| v.as_str()) else {
        return Err(format!("OAuth 2.0 响应缺少 access_token: {token_text}"));
    };
    let expires_in = tok_json
        .get("expires_in")
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .unwrap_or(0);
    let ttl_secs = expires_in.saturating_sub(30);
    if ttl_secs > 0
        && let Ok(mut map) = cache.lock()
    {
        if map.len() > 64 {
            let now = Instant::now();
            map.retain(|_, (_, exp)| *exp > now);
        }
        map.insert(
            cache_key,
            (
                access_tok.to_string(),
                Instant::now() + Duration::from_secs(ttl_secs),
            ),
        );
    }
    Ok(access_tok.to_string())
}

pub async fn execute_request(
    node: TreeNode,
    env: Option<EnvConfig>,
    proxy_mode: String,
    proxy_config: ProxyConfig,
    cookies: &[CookieRecord],
) -> Result<HttpResponseData, String> {
    execute_request_with_options(node, env, proxy_mode, proxy_config, cookies, 30, true, None).await
}

#[allow(clippy::too_many_arguments)]
pub async fn execute_request_with_options(
    node: TreeNode,
    env: Option<EnvConfig>,
    proxy_mode: String,
    proxy_config: ProxyConfig,
    cookies: &[CookieRecord],
    timeout_secs: u64,
    verify_ssl: bool,
    stream_tx: Option<tokio::sync::mpsc::UnboundedSender<HttpResponseData>>,
) -> Result<HttpResponseData, String> {
    let total_start = Instant::now();
    let vars = env.map(|e| e.vars).unwrap_or_default();
    let url_with_params = build_final_url(&node, &vars)?;

    let raw_method = node.method_str().to_uppercase();
    let is_gql = raw_method == "GQL";
    let method = if is_gql {
        Method::POST
    } else {
        Method::from_bytes(raw_method.as_bytes()).map_err(|e| format!("无效 HTTP 方法: {e}"))?
    };

    let clamped_timeout = timeout_secs.clamp(5, 300);
    let (proxy_used_label, proxy_url_opt) = proxy_label_and_url(&proxy_mode, &proxy_config)?;

    // Check CLIENT_POOL without coupling timeout so keep-alive connections are reused across timeouts.
    let cred_hash = sha256_hex(&[&proxy_config.username, &proxy_config.password]);
    let ca_env = std::env::var("WEPOST_CA_CERT_PEM").unwrap_or_default();
    let pool_key = format!(
        "{proxy_mode}|{}|{}|{}|{}|{}|{verify_ssl}|{ca_env}",
        proxy_config.scheme.trim(),
        proxy_config.host.trim(),
        proxy_config.port.trim(),
        cred_hash,
        proxy_config.no_proxy.trim()
    );
    static CLIENT_POOL: OnceLock<Mutex<HashMap<String, reqwest::Client>>> = OnceLock::new();
    let pool = CLIENT_POOL.get_or_init(|| Mutex::new(HashMap::new()));
    let client = if proxy_mode == "auto" {
        // Auto system proxy may switch dynamically (VPN/Wi-Fi); reuse pooled client only for direct/manual
        build_reqwest_client(
            &proxy_mode,
            &proxy_config,
            proxy_url_opt.as_deref(),
            verify_ssl,
            16,
        )?
    } else if let Some(cached) = pool.lock().ok().and_then(|m| m.get(&pool_key).cloned()) {
        cached
    } else {
        let built = build_reqwest_client(
            &proxy_mode,
            &proxy_config,
            proxy_url_opt.as_deref(),
            verify_ssl,
            16,
        )?;
        if let Ok(mut m) = pool.lock() {
            if m.len() > 24 {
                m.clear();
            }
            m.insert(pool_key, built.clone());
        }
        built
    };

    let body_type = node.body_type_str();
    let is_form_data = !is_gql && body_type == "form-data";

    let mut req_builder = client
        .request(method.clone(), &url_with_params)
        .timeout(Duration::from_secs(clamped_timeout));
    let mut sent_headers: Vec<(String, String)> = Vec::new();
    let mut has_ct = false;
    let mut has_auth_hdr = false;
    let mut has_cookie_hdr = false;
    for h in &node.headers {
        if !h.enabled || h.key.trim().is_empty() {
            continue;
        }
        let k = resolve_template(&h.key, &vars);
        let v = resolve_template(&h.value, &vars);
        // For multipart form-data, always replace any pre-existing Content-Type with the boundary header
        if is_form_data && k.eq_ignore_ascii_case("content-type") {
            continue;
        }
        if k.eq_ignore_ascii_case("content-type") {
            has_ct = true;
        }
        if k.eq_ignore_ascii_case("authorization") {
            has_auth_hdr = true;
        }
        if k.eq_ignore_ascii_case("cookie") {
            has_cookie_hdr = true;
        }
        sent_headers.push((k.clone(), v.clone()));
        req_builder = req_builder.header(k, v);
    }

    // Apply Auth header (Bearer / Basic / API Key / OAuth2), avoiding duplicate Authorization headers
    if let Some(auth) = &node.auth {
        match auth.auth_type.as_str() {
            "bearer" if !has_auth_hdr => {
                let tok = resolve_template(auth.token.as_deref().unwrap_or(""), &vars);
                if !tok.trim().is_empty() {
                    sent_headers.push((
                        "Authorization".to_string(),
                        format!("Bearer {}", redact_secret(tok.trim())),
                    ));
                    req_builder = req_builder.bearer_auth(tok);
                }
            }
            "basic" if !has_auth_hdr => {
                let user = resolve_template(auth.username.as_deref().unwrap_or(""), &vars);
                let pass = resolve_template(auth.password.as_deref().unwrap_or(""), &vars);
                sent_headers.push((
                    "Authorization".to_string(),
                    format!("Basic [REDACTED user={user}]"),
                ));
                req_builder = req_builder.basic_auth(user, Some(pass));
            }
            "apikey" if auth.api_key_in.as_deref() != Some("query") => {
                let k =
                    resolve_template(auth.api_key_name.as_deref().unwrap_or("X-API-Key"), &vars);
                let v = resolve_template(auth.api_key_value.as_deref().unwrap_or(""), &vars);
                let already = sent_headers
                    .iter()
                    .any(|(hk, _)| hk.eq_ignore_ascii_case(k.trim()));
                if !k.trim().is_empty() && !already {
                    sent_headers.push((k.clone(), redact_secret(&v)));
                    req_builder = req_builder.header(k, v);
                }
            }
            "oauth2" if !has_auth_hdr => {
                let token_url =
                    resolve_template(auth.oauth2_token_url.as_deref().unwrap_or(""), &vars);
                let client_id =
                    resolve_template(auth.oauth2_client_id.as_deref().unwrap_or(""), &vars);
                let client_secret =
                    resolve_template(auth.oauth2_client_secret.as_deref().unwrap_or(""), &vars);
                let scope = resolve_template(auth.oauth2_scope.as_deref().unwrap_or(""), &vars);
                if !token_url.trim().is_empty() && !client_id.trim().is_empty() {
                    let access_tok = fetch_oauth2_token(
                        &client,
                        token_url.trim(),
                        &client_id,
                        &client_secret,
                        &scope,
                    )
                    .await?;
                    sent_headers.push((
                        "Authorization".to_string(),
                        format!("Bearer {}", redact_secret(&access_tok)),
                    ));
                    req_builder = req_builder.bearer_auth(access_tok);
                }
            }
            _ => {}
        }
    }

    // Auto-attach matching Cookie Jar entries if user didn't set an explicit Cookie header
    if !has_cookie_hdr
        && !cookies.is_empty()
        && let Ok(parsed_url) = reqwest::Url::parse(&url_with_params)
        && let Some(host) = parsed_url.host_str()
    {
        let req_path = parsed_url.path();
        let is_https = parsed_url.scheme().eq_ignore_ascii_case("https");
        let now_secs = now_unix_secs();
        let matched: Vec<(&str, &str)> = cookies
            .iter()
            .filter(|c| cookie_matches(c, host, req_path, is_https, now_secs))
            .map(|c| (c.name.as_str(), c.value.as_str()))
            .collect();
        if !matched.is_empty() {
            let cookie_val = matched
                .iter()
                .map(|(n, v)| format!("{n}={v}"))
                .collect::<Vec<_>>()
                .join("; ");
            let redacted = matched
                .iter()
                .map(|(n, _)| format!("{n}=[REDACTED]"))
                .collect::<Vec<_>>()
                .join("; ");
            sent_headers.push(("Cookie".to_string(), redacted));
            req_builder = req_builder.header("Cookie", cookie_val);
        }
    }

    let mut request_body_bytes = 0usize;
    let mut request_body_preview: Option<String> = None;
    let mut sigv4_payload: Vec<u8> = Vec::new();
    if is_gql {
        let query = resolve_template(node.body_str(), &vars);
        let vars_raw = node
            .plugin_payload
            .as_ref()
            .and_then(|m| m.get("graphql_variables"))
            .and_then(|v| v.as_str())
            .unwrap_or("{}");
        let vars_resolved = resolve_template(vars_raw, &vars);
        let payload = crate::realtime::build_graphql_payload(&query, &vars_resolved);
        if !has_ct {
            sent_headers.push(("Content-Type".to_string(), "application/json".to_string()));
            req_builder = req_builder.header("Content-Type", "application/json");
        }
        request_body_bytes = payload.len();
        request_body_preview = Some(payload.chars().take(4096).collect());
        sigv4_payload = payload.as_bytes().to_vec();
        req_builder = req_builder.body(payload);
    } else if body_type != "none" {
        if body_type == "urlencoded" {
            let encoded: Vec<String> = node
                .form_params
                .iter()
                .filter(|p| p.enabled && !p.key.trim().is_empty())
                .map(|p| {
                    let k = resolve_template(&p.key, &vars);
                    let v = resolve_template(&p.value, &vars);
                    format!("{}={}", url_encode_component(&k), url_encode_component(&v))
                })
                .collect();
            if !has_ct {
                sent_headers.push((
                    "Content-Type".to_string(),
                    "application/x-www-form-urlencoded".to_string(),
                ));
                req_builder =
                    req_builder.header("Content-Type", "application/x-www-form-urlencoded");
            }
            let joined = encoded.join("&");
            request_body_bytes = joined.len();
            request_body_preview = Some(joined.chars().take(4096).collect());
            sigv4_payload = joined.as_bytes().to_vec();
            req_builder = req_builder.body(joined);
        } else if body_type == "form-data" {
            let boundary = format!(
                "----WePostBoundary{}",
                crate::model::new_id().replace('-', "")
            );
            let mut multipart_bytes: Vec<u8> = Vec::new();
            for p in &node.form_params {
                if !p.enabled || p.key.trim().is_empty() {
                    continue;
                }
                let k = sanitize_multipart_param(&resolve_template(&p.key, &vars));
                let v = resolve_template(&p.value, &vars);
                multipart_bytes.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
                if let Some(file_path) = v.strip_prefix('@') {
                    let path = std::path::PathBuf::from(file_path.trim());
                    let fname = sanitize_multipart_param(
                        path.file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("file.bin"),
                    );
                    let content = read_upload_file_async(path).await?;
                    multipart_bytes.extend_from_slice(
                        format!(
                            "Content-Disposition: form-data; name=\"{k}\"; filename=\"{fname}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
                        )
                        .as_bytes(),
                    );
                    multipart_bytes.extend_from_slice(&content);
                    multipart_bytes.extend_from_slice(b"\r\n");
                } else {
                    multipart_bytes.extend_from_slice(
                        format!("Content-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                            .as_bytes(),
                    );
                }
            }
            multipart_bytes.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
            let ct_val = format!("multipart/form-data; boundary={boundary}");
            sent_headers.push(("Content-Type".to_string(), ct_val.clone()));
            req_builder = req_builder.header("Content-Type", ct_val);
            request_body_bytes = multipart_bytes.len();
            request_body_preview = Some(format!(
                "[multipart/form-data · {} 字节]",
                multipart_bytes.len()
            ));
            sigv4_payload = multipart_bytes.clone();
            req_builder = req_builder.body(multipart_bytes);
        } else {
            let raw_body = resolve_template(node.body_str(), &vars);
            let body = if body_type == "json" {
                crate::toolbox::strip_json_comments(&raw_body)
            } else {
                raw_body
            };
            if !has_ct && body_type == "json" {
                sent_headers.push(("Content-Type".to_string(), "application/json".to_string()));
                req_builder = req_builder.header("Content-Type", "application/json");
            }
            request_body_bytes = body.len();
            if !body.is_empty() {
                request_body_preview = Some(body.chars().take(4096).collect());
            }
            sigv4_payload = body.as_bytes().to_vec();
            req_builder = req_builder.body(body);
        }
    }

    // Apply AWS SigV4 after body bytes are finalized so payload SHA-256 matches the wire payload.
    if let Some(auth) = &node.auth
        && auth.auth_type == "awsv4"
        && !has_auth_hdr
    {
        let access_key = resolve_template(auth.aws_access_key.as_deref().unwrap_or(""), &vars);
        let secret_key = resolve_template(auth.aws_secret_key.as_deref().unwrap_or(""), &vars);
        let session_tok = resolve_template(auth.aws_session_token.as_deref().unwrap_or(""), &vars);
        let region_raw = resolve_template(auth.aws_region.as_deref().unwrap_or(""), &vars);
        let service_raw = resolve_template(auth.aws_service.as_deref().unwrap_or(""), &vars);
        let region = if region_raw.trim().is_empty() {
            "us-east-1"
        } else {
            region_raw.trim()
        };
        let service = if service_raw.trim().is_empty() {
            "execute-api"
        } else {
            service_raw.trim()
        };
        if !access_key.trim().is_empty() && !secret_key.trim().is_empty() {
            let amz_date = utc_now_amz_date();
            let sig_headers = compute_aws_sigv4_headers(
                method.as_str(),
                &url_with_params,
                access_key.trim(),
                secret_key.trim(),
                region,
                service,
                &sigv4_payload,
                &amz_date,
            )?;
            for (hk, hv) in sig_headers {
                let display_val = if hk.eq_ignore_ascii_case("authorization") {
                    redact_secret(&hv)
                } else {
                    hv.clone()
                };
                sent_headers.push((hk.clone(), display_val));
                req_builder = req_builder.header(hk, hv);
            }
            if !session_tok.trim().is_empty() {
                sent_headers.push((
                    "x-amz-security-token".to_string(),
                    redact_secret(session_tok.trim()),
                ));
                req_builder = req_builder.header("x-amz-security-token", session_tok.trim());
            }
        }
    }

    let prepare_ms = total_start.elapsed().as_millis() as u64;
    let dns_ms: Option<u64> = None;

    let send_start = Instant::now();
    let mut resp = req_builder.send().await.map_err(|e| {
        let mut chain = vec![e.to_string()];
        let mut cur: Option<&dyn std::error::Error> = std::error::Error::source(&e);
        while let Some(src) = cur {
            let s = src.to_string();
            if chain.last().is_none_or(|prev| prev != &s) {
                chain.push(s);
            }
            cur = src.source();
        }
        format!("请求失败: {}", chain.join(" → "))
    })?;
    let ttfb_ms = send_start.elapsed().as_millis() as u64;

    let status = resp.status().as_u16();
    let status_text = resp.status().canonical_reason().unwrap_or("").to_string();
    let http_version = format!("{:?}", resp.version());
    let remote_addr = resp.remote_addr().map(|a| a.to_string());
    let final_url = resp.url().to_string();
    let mut headers = Vec::new();
    let mut content_type = String::new();
    let mut response_headers_bytes = 0usize;
    for (k, v) in resp.headers() {
        let val = String::from_utf8_lossy(v.as_bytes()).into_owned();
        response_headers_bytes += k.as_str().len() + val.len() + 4;
        if k.as_str().eq_ignore_ascii_case("content-type") {
            content_type = val.clone();
        }
        headers.push((k.as_str().to_string(), val));
    }

    const MAX_RESP_BYTES: usize = 32 * 1024 * 1024;
    const MAX_PRETTY_BYTES: usize = 5 * 1024 * 1024;

    let download_start = Instant::now();
    let requested_model =
        crate::ai_stream::extract_requested_model(request_body_preview.as_deref());
    let ct_lower = content_type.to_lowercase();
    let is_streaming_ct = ct_lower.contains("event-stream")
        || ct_lower.contains("x-ndjson")
        || ct_lower.contains("ndjson")
        || ct_lower.contains("jsonl");
    let mut ai_metrics: Option<crate::model::AiStreamMetrics> = None;
    let (body, raw_size_bytes) = if let Some(tx) = stream_tx.filter(|_| is_streaming_ct) {
        let mut buf: Vec<u8> = Vec::new();
        let mut acc = crate::ai_stream::AiStreamAccumulator::with_requested_model(
            ttfb_ms,
            requested_model.clone(),
        );
        let mut last_emit = Instant::now() - Duration::from_millis(100);
        let mut has_unemitted = false;
        let mut receiver_alive = true;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("读取流式响应失败: {e}"))?
        {
            if buf.len() + chunk.len() > MAX_RESP_BYTES {
                let remain = MAX_RESP_BYTES.saturating_sub(buf.len());
                let slice = &chunk[..remain];
                let elapsed_now = send_start.elapsed().as_millis() as u64;
                acc.feed_bytes(slice, elapsed_now);
                buf.extend_from_slice(slice);
                has_unemitted = true;
                break;
            }
            let elapsed_now = send_start.elapsed().as_millis() as u64;
            let just_got_ttft = acc.feed_bytes(&chunk, elapsed_now);
            buf.extend_from_slice(&chunk);
            has_unemitted = true;
            if just_got_ttft || last_emit.elapsed() >= Duration::from_millis(50) {
                let partial = String::from_utf8_lossy(&buf).to_string();
                let formatted = format_sse_stream(&partial);
                let live_ai = acc.snapshot(elapsed_now);
                if tx
                    .send(HttpResponseData {
                        status,
                        status_text: "Streaming...".to_string(),
                        duration_ms: total_start.elapsed().as_millis() as u64,
                        size_bytes: buf.len(),
                        headers: headers.clone(),
                        body: partial,
                        formatted_body: formatted,
                        content_type: content_type.clone(),
                        final_url: final_url.clone(),
                        timeline: None,
                        ai_metrics: live_ai,
                        cached_pretty_lines: std::sync::Arc::new(Vec::new()),
                        cached_raw_lines: std::sync::Arc::new(Vec::new()),
                        cached_json: None,
                        leak_warnings: Vec::new(),
                    })
                    .is_err()
                {
                    receiver_alive = false;
                    break;
                }
                last_emit = Instant::now();
                has_unemitted = false;
            }
        }
        let end_elapsed = send_start.elapsed().as_millis() as u64;
        acc.finish(end_elapsed);
        ai_metrics = acc.snapshot(end_elapsed);
        let len = buf.len();
        let decoded = String::from_utf8_lossy(&buf).to_string();
        if receiver_alive && has_unemitted {
            let formatted = format_sse_stream(&decoded);
            let _ = tx.send(HttpResponseData {
                status,
                status_text: "Streaming...".to_string(),
                duration_ms: total_start.elapsed().as_millis() as u64,
                size_bytes: len,
                headers: headers.clone(),
                body: decoded.clone(),
                formatted_body: formatted,
                content_type: content_type.clone(),
                final_url: final_url.clone(),
                timeline: None,
                ai_metrics: ai_metrics.clone(),
                cached_pretty_lines: std::sync::Arc::new(Vec::new()),
                cached_raw_lines: std::sync::Arc::new(Vec::new()),
                cached_json: None,
                leak_warnings: Vec::new(),
            });
        }
        (decoded, len)
    } else {
        let mut buf: Vec<u8> = Vec::new();
        let mut truncated = false;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("读取响应体失败: {e}"))?
        {
            if buf.len() + chunk.len() > MAX_RESP_BYTES {
                let remain = MAX_RESP_BYTES.saturating_sub(buf.len());
                buf.extend_from_slice(&chunk[..remain]);
                truncated = true;
                break;
            }
            buf.extend_from_slice(&chunk);
        }
        let len = buf.len();
        let mut decoded = decode_response_bytes(&buf, &content_type);
        if truncated {
            decoded.push_str("\n\n/* [WePost] 响应体超过 32 MB，已自动截断以保护内存 */");
        }
        (decoded, len)
    };

    let download_ms = download_start.elapsed().as_millis() as u64;
    let duration_ms = total_start.elapsed().as_millis() as u64;
    let size_bytes = raw_size_bytes;
    if ai_metrics.is_none() {
        if is_streaming_ct || body.trim_start().starts_with("data:") {
            let mut acc = crate::ai_stream::AiStreamAccumulator::with_requested_model(
                ttfb_ms,
                requested_model.clone(),
            );
            acc.feed_bytes(body.as_bytes(), duration_ms);
            acc.finish(duration_ms);
            if acc.is_recognized_ai() {
                ai_metrics = acc.snapshot(duration_ms);
            }
        } else {
            ai_metrics = crate::ai_stream::parse_non_streaming_ai_json(
                &body,
                ttfb_ms,
                duration_ms,
                requested_model.clone(),
            );
        }
    }
    let formatted_body = if body.len() > MAX_PRETTY_BYTES {
        body.clone()
    } else {
        format_body_pretty(&body, &content_type)
    };
    let timeline = crate::model::RequestTimeline {
        prepare_ms,
        dns_ms,
        ttfb_ms,
        ttft_ms: ai_metrics.as_ref().and_then(|m| m.ttft_ms),
        generation_ms: ai_metrics
            .as_ref()
            .filter(|m| m.ttft_ms.is_some())
            .map(|m| m.generation_ms),
        download_ms,
        total_ms: duration_ms,
        http_version,
        remote_addr,
        proxy_used: proxy_used_label,
        tls: final_url.starts_with("https://"),
        redirected: final_url != url_with_params,
        final_url: final_url.clone(),
        request_method: method.as_str().to_string(),
        request_url: url_with_params,
        request_headers: sent_headers,
        request_body_preview,
        request_body_bytes,
        response_headers_bytes,
    };

    Ok(HttpResponseData {
        status,
        status_text,
        duration_ms,
        size_bytes,
        headers,
        body,
        formatted_body,
        content_type,
        final_url,
        timeline: Some(timeline),
        ai_metrics,
        cached_pretty_lines: std::sync::Arc::new(Vec::new()),
        cached_raw_lines: std::sync::Arc::new(Vec::new()),
        cached_json: None,
        leak_warnings: Vec::new(),
    }
    .with_caches())
}

/// Decode HTTP response bytes using the charset declared in `Content-Type` (supporting GBK/GB18030/Shift-JIS/Latin1).
pub fn decode_response_bytes(bytes: &[u8], content_type: &str) -> String {
    let ct_lower = content_type.to_lowercase();
    if let Some(pos) = ct_lower.find("charset=") {
        let charset = ct_lower[pos + 8..]
            .trim_start_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'')
            .split(|c: char| c == ';' || c.is_whitespace() || c == '"' || c == '\'')
            .next()
            .unwrap_or("")
            .trim();
        if !charset.is_empty()
            && charset != "utf-8"
            && charset != "utf8"
            && let Some(enc) = encoding_rs::Encoding::for_label(charset.as_bytes())
        {
            let (decoded, _, _) = enc.decode(bytes);
            return decoded.into_owned();
        }
    }
    String::from_utf8_lossy(bytes).to_string()
}

pub fn build_curl_command(node: &TreeNode, env: Option<&EnvConfig>) -> String {
    let vars = env.map(|e| e.vars.clone()).unwrap_or_default();
    let resolve = |s: &str| resolve_template(s, &vars);
    let esc_sq = |s: &str| s.replace('\'', "'\\''");
    let final_url = build_final_url(node, &vars).unwrap_or_else(|_| resolve(node.url_str()));
    let method_upper = sanitize_http_method(&node.method_str().to_uppercase());
    let body_type = node.body_type_str();
    let is_form_data = body_type == "form-data";

    let mut parts = vec![format!("curl -X '{}'", esc_sq(&method_upper))];
    parts.push(format!("'{}'", esc_sq(&final_url)));

    let mut has_auth = false;
    let mut has_ct = false;
    for h in &node.headers {
        if h.enabled && !h.key.trim().is_empty() {
            let k = resolve(&h.key);
            if is_form_data && k.eq_ignore_ascii_case("content-type") {
                continue;
            }
            if k.eq_ignore_ascii_case("authorization") {
                has_auth = true;
            }
            if k.eq_ignore_ascii_case("content-type") {
                has_ct = true;
            }
            parts.push(format!(
                "-H '{}: {}'",
                esc_sq(&k),
                esc_sq(&resolve(&h.value))
            ));
        }
    }

    if let Some(auth) = &node.auth {
        match auth.auth_type.as_str() {
            "bearer" if !has_auth => {
                let tok = resolve(auth.token.as_deref().unwrap_or(""));
                if !tok.trim().is_empty() {
                    parts.push(format!("-H 'Authorization: Bearer {}'", esc_sq(tok.trim())));
                }
            }
            "basic" if !has_auth => {
                let u = resolve(auth.username.as_deref().unwrap_or(""));
                let p = resolve(auth.password.as_deref().unwrap_or(""));
                parts.push(format!("-u '{}:{}'", esc_sq(&u), esc_sq(&p)));
            }
            "apikey" if auth.api_key_in.as_deref().unwrap_or("header") != "query" => {
                let k = resolve(auth.api_key_name.as_deref().unwrap_or("X-API-Key"));
                let v = resolve(auth.api_key_value.as_deref().unwrap_or(""));
                if !k.trim().is_empty() {
                    parts.push(format!("-H '{}: {}'", esc_sq(k.trim()), esc_sq(&v)));
                }
            }
            _ => {}
        }
    }

    if !matches!(method_upper.as_str(), "GET" | "HEAD") && body_type != "none" {
        if body_type == "form-data" {
            for p in &node.form_params {
                if p.enabled && !p.key.trim().is_empty() {
                    let k = resolve(&p.key);
                    let v = resolve(&p.value);
                    parts.push(format!("-F '{}={}'", esc_sq(k.trim()), esc_sq(&v)));
                }
            }
        } else if body_type == "urlencoded" {
            if !has_ct {
                parts.push("-H 'Content-Type: application/x-www-form-urlencoded'".to_string());
            }
            let encoded: Vec<String> = node
                .form_params
                .iter()
                .filter(|p| p.enabled && !p.key.trim().is_empty())
                .map(|p| {
                    let k = resolve(&p.key);
                    let v = resolve(&p.value);
                    format!("{}={}", url_encode_component(&k), url_encode_component(&v))
                })
                .collect();
            if !encoded.is_empty() {
                parts.push(format!("-d '{}'", esc_sq(&encoded.join("&"))));
            }
        } else if !node.body_str().is_empty() {
            parts.push(format!("-d '{}'", esc_sq(&resolve(node.body_str()))));
        }
    }
    parts.join(" \\\n  ")
}

pub fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Test whether a manual proxy configuration can connect and authenticate.
pub async fn test_proxy_connection(proxy_config: ProxyConfig) -> Result<String, String> {
    let host = proxy_config.host.trim();
    if host.is_empty() {
        return Err("请先填写代理服务器地址".to_string());
    }
    let scheme = if proxy_config.scheme.trim().is_empty() {
        "http"
    } else {
        proxy_config.scheme.trim()
    };
    let port = proxy_config.port.trim();
    let proxy_url = if port.is_empty() {
        format!("{scheme}://{host}")
    } else {
        format!("{scheme}://{host}:{port}")
    };
    let mut proxy = reqwest::Proxy::all(&proxy_url).map_err(|e| format!("代理地址无效: {e}"))?;
    if !proxy_config.username.is_empty() {
        proxy = proxy.basic_auth(&proxy_config.username, &proxy_config.password);
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .proxy(proxy)
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("初始化代理客户端失败: {e}"))?;

    let started = Instant::now();
    let resp = client
        .get("https://httpbin.org/ip")
        .send()
        .await
        .map_err(|e| format!("代理连接失败: {e}"))?;
    let ms = started.elapsed().as_millis();
    let status = resp.status();
    if status.as_u16() == 407 {
        return Err(
            "代理认证失败 (407 Proxy Authentication Required)，请检查用户名/密码".to_string(),
        );
    }
    Ok(format!(
        "代理连通正常 (HTTP {} · {} ms)",
        status.as_u16(),
        ms
    ))
}

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag: String,
    pub name: String,
    pub body: String,
    pub published_at: String,
    pub html_url: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
}

fn match_platform_asset_for(
    assets: &[serde_json::Value],
    target_os: &str,
    target_arch: &str,
) -> Option<(String, String)> {
    let patterns: &[&str] = match (target_os, target_arch) {
        ("macos", "aarch64") => &["macos-arm64.dmg", "aarch64.dmg", "arm64.dmg"],
        ("macos", "x86_64") => &["macos-x64.dmg", "x86_64.dmg", "x64.dmg", "intel.dmg"],
        ("windows", _) => &["windows-x64-setup.exe", "-setup.exe", ".exe"],
        _ => &["linux-amd64.deb", ".deb", ".appimage"],
    };
    for pat in patterns {
        for a in assets {
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let url = a
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !name.is_empty() && !url.is_empty() && name.to_lowercase().ends_with(pat) {
                return Some((name.to_string(), url.to_string()));
            }
        }
    }
    // Secondary macOS check: require explicit matching arch keyword in `.dmg` filename (never opposite arch)
    if target_os == "macos" {
        for a in assets {
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let url = a
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let lc = name.to_lowercase();
            if name.is_empty() || url.is_empty() || !lc.ends_with(".dmg") {
                continue;
            }
            let arch_ok = if target_arch == "aarch64" {
                (lc.contains("arm64") || lc.contains("aarch64"))
                    && !lc.contains("x86_64")
                    && !lc.contains("x64")
                    && !lc.contains("intel")
            } else if target_arch == "x86_64" {
                (lc.contains("x64") || lc.contains("x86_64") || lc.contains("intel"))
                    && !lc.contains("arm64")
                    && !lc.contains("aarch64")
            } else {
                false
            };
            if arch_ok {
                return Some((name.to_string(), url.to_string()));
            }
        }
    }
    None
}

fn match_platform_asset(assets: &[serde_json::Value]) -> Option<(String, String)> {
    match_platform_asset_for(assets, std::env::consts::OS, std::env::consts::ARCH)
}

fn is_trusted_release_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

fn sanitize_http_method(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    if cleaned.is_empty() {
        "GET".to_string()
    } else {
        cleaned.to_ascii_uppercase()
    }
}

fn sanitize_release_filename(filename: &str) -> Result<String, String> {
    let safe = std::path::Path::new(filename)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .ok_or_else(|| "无效的安装包文件名".to_string())?;
    if !safe
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err("安全拦截：安装包文件名包含非法字符".to_string());
    }
    let lc = safe.to_ascii_lowercase();
    let allowed_ext = lc.ends_with(".dmg")
        || lc.ends_with(".exe")
        || lc.ends_with(".msi")
        || lc.ends_with(".deb")
        || lc.ends_with(".appimage")
        || lc.ends_with(".tar.gz")
        || lc.ends_with(".zip");
    if !allowed_ext {
        return Err("安全拦截：不支持的安装包扩展名".to_string());
    }
    Ok(safe.to_string())
}

/// Query GitHub Releases for the latest WePost version and matching installer asset.
pub async fn check_latest_release() -> Result<ReleaseInfo, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(format!("WePost/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("初始化客户端失败: {e}"))?;
    let resp = client
        .get("https://api.github.com/repos/MikoYeah/WePost/releases/latest")
        .send()
        .await
        .map_err(|e| format!("检查更新失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub API 返回 HTTP {}", resp.status().as_u16()));
    }
    let body_text = resp
        .text()
        .await
        .map_err(|e| format!("读取版本信息失败: {e}"))?;
    let val: serde_json::Value =
        serde_json::from_str(&body_text).map_err(|e| format!("解析版本信息失败: {e}"))?;
    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let name = val
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&tag)
        .to_string();
    let body = val
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let published_at = val
        .get("published_at")
        .and_then(|v| v.as_str())
        .map(|s| s.split('T').next().unwrap_or(s).to_string())
        .unwrap_or_default();
    let html_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/MikoYeah/WePost/releases")
        .to_string();
    let assets = val
        .get("assets")
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    let (asset_name, asset_url) = match match_platform_asset(assets) {
        Some((n, u)) => (Some(n), Some(u)),
        None => (None, None),
    };
    Ok(ReleaseInfo {
        tag,
        name,
        body,
        published_at,
        html_url,
        asset_name,
        asset_url,
    })
}

/// Installs the downloaded release artifact and triggers automatic relaunch when supported.
/// Returns `Ok(true)` if the caller should quit immediately so the updater can replace & relaunch.
pub fn install_and_relaunch_update(path: &std::path::Path) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "dmg" {
            // Determine target .app bundle: current running .app bundle if installed in one, else /Applications/WePost.app
            let target_app = std::env::current_exe()
                .ok()
                .and_then(|exe| {
                    exe.ancestors()
                        .find(|p| p.extension().and_then(|e| e.to_str()) == Some("app"))
                        .map(|p| p.to_path_buf())
                })
                .unwrap_or_else(|| std::path::PathBuf::from("/Applications/WePost.app"));
            let pid = std::process::id();
            let script = r#"
set -e
DMG="$1"
TARGET="$2"
PARENT_PID="$3"
MNT="$(mktemp -d "${TMPDIR:-/tmp}/wepost_upd_XXXXXX")"
cleanup() {
  hdiutil detach "$MNT" -quiet >/dev/null 2>&1 || true
  rmdir "$MNT" >/dev/null 2>&1 || true
}
trap cleanup EXIT
for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
  kill -0 "$PARENT_PID" 2>/dev/null || break
  sleep 0.2
done
if ! hdiutil attach "$DMG" -nobrowse -quiet -mountpoint "$MNT"; then
  open "$DMG"
  exit 0
fi
SRC_APP="$(find "$MNT" -maxdepth 2 -name '*.app' -print -quit)"
if [ -z "$SRC_APP" ]; then
  open "$DMG"
  exit 0
fi
DEST_DIR="$(dirname "$TARGET")"
if [ -w "$DEST_DIR" ] || ([ -e "$TARGET" ] && [ -w "$TARGET" ]); then
  rm -rf "$TARGET.new" "$TARGET.bak"
  ditto "$SRC_APP" "$TARGET.new"
  if [ -e "$TARGET" ]; then
    mv "$TARGET" "$TARGET.bak"
  fi
  if mv "$TARGET.new" "$TARGET"; then
    rm -rf "$TARGET.bak"
  else
    [ -e "$TARGET.bak" ] && mv "$TARGET.bak" "$TARGET"
    cleanup
    open "$DMG"
    exit 1
  fi
  cleanup
  open -n "$TARGET"
else
  cleanup
  open "$DMG"
fi
"#;
            std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(script)
                .arg("wepost-updater")
                .arg(path)
                .arg(&target_app)
                .arg(pid.to_string())
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("启动自动更新脚本失败: {e}"))?;
            return Ok(true);
        }
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map_err(|e| format!("打开安装包失败: {e}"))?;
        Ok(false)
    }
    #[cfg(target_os = "windows")]
    {
        // Invoke installer directly (no cmd.exe shell parsing); pass /S for silent update & auto-relaunch.
        let mut cmd = std::process::Command::new(path);
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            cmd.arg("/S");
        }
        cmd.spawn().map_err(|e| format!("启动安装程序失败: {e}"))?;
        return Ok(true);
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|e| format!("打开安装包失败: {e}"))?;
        Ok(false)
    }
}

/// Stream-download a GitHub Release installer into Downloads, updating progress atomics in real time.
pub async fn download_release_asset(
    url: &str,
    filename: &str,
    downloaded: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
) -> Result<std::path::PathBuf, String> {
    if !is_trusted_release_url(url) {
        return Err("安全拦截：更新包下载地址不受信任".to_string());
    }
    let safe_filename = sanitize_release_filename(filename)?;

    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            attempt.error("更新下载重定向次数过多")
        } else if is_trusted_release_url(attempt.url().as_str()) {
            attempt.follow()
        } else {
            attempt.error("安全拦截：更新包重定向到非信任域名")
        }
    });
    let client = reqwest::Client::builder()
        .redirect(redirect_policy)
        .timeout(Duration::from_secs(300))
        .user_agent(format!("WePost/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("初始化下载客户端失败: {e}"))?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("下载更新包失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载失败 (HTTP {})", resp.status().as_u16()));
    }
    if let Some(len) = resp.content_length() {
        total.store(len, Ordering::Relaxed);
    }

    // Attempt to fetch sibling SHA256SUMS.txt from the same release for cryptographic integrity verification
    let expected_sha256: Option<String> = if let Some(slash) = url.rfind('/') {
        let sums_url = format!("{}/SHA256SUMS.txt", &url[..slash]);
        if is_trusted_release_url(&sums_url)
            && let Ok(sresp) = client
                .get(&sums_url)
                .timeout(Duration::from_secs(10))
                .send()
                .await
            && sresp.status().is_success()
            && let Ok(text) = sresp.text().await
        {
            text.lines().find_map(|line| {
                let mut it = line.split_whitespace();
                let hash = it.next()?;
                let fname = it.next()?.trim_start_matches('*');
                if fname == safe_filename && hash.len() == 64 {
                    Some(hash.to_ascii_lowercase())
                } else {
                    None
                }
            })
        } else {
            None
        }
    } else {
        None
    };

    let dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
    let path = dir.join(&safe_filename);
    let part_path = dir.join(format!("{safe_filename}.part"));

    let (chunk_tx, mut chunk_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(16);
    let dir_bg = dir.clone();
    let part_bg = part_path.clone();
    let writer_handle = tokio::task::spawn_blocking(move || -> Result<String, String> {
        use sha2::{Digest, Sha256};
        let _ = std::fs::create_dir_all(&dir_bg);
        let mut file =
            std::fs::File::create(&part_bg).map_err(|e| format!("创建临时安装包失败: {e}"))?;
        let mut hasher = Sha256::new();
        while let Some(buf) = chunk_rx.blocking_recv() {
            hasher.update(&buf);
            file.write_all(&buf)
                .map_err(|e| format!("写入安装包失败: {e}"))?;
        }
        file.flush().map_err(|e| format!("写入安装包失败: {e}"))?;
        Ok(hex::encode(hasher.finalize()))
    });

    let mut stream = resp.bytes_stream();
    let mut stream_err: Option<String> = None;
    while let Some(chunk_res) = stream.next().await {
        match chunk_res {
            Ok(chunk) => {
                let len = chunk.len() as u64;
                if chunk_tx.send(chunk.to_vec()).await.is_err() {
                    break;
                }
                downloaded.fetch_add(len, Ordering::Relaxed);
            }
            Err(e) => {
                stream_err = Some(format!("读取更新包数据失败: {e}"));
                break;
            }
        }
    }
    drop(chunk_tx);

    let write_res = writer_handle
        .await
        .map_err(|e| format!("写入任务异常: {e}"))
        .and_then(|r| r);

    if let Some(err) = stream_err {
        let part_rm = part_path.clone();
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(part_rm)).await;
        return Err(err);
    }
    let actual_sha256 = match write_res {
        Ok(h) => h,
        Err(err) => {
            let part_rm = part_path.clone();
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(part_rm)).await;
            return Err(err);
        }
    };
    if let Some(expected) = expected_sha256
        && actual_sha256 != expected
    {
        let part_rm = part_path.clone();
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(part_rm)).await;
        return Err(format!(
            "安全拦截：安装包 SHA-256 校验失败（期望 {expected}，实际 {actual_sha256}）"
        ));
    }

    let part_mv = part_path.clone();
    let path_mv = path.clone();
    let rename_res = tokio::task::spawn_blocking(move || {
        if let Err(e) = std::fs::rename(&part_mv, &path_mv) {
            let _ = std::fs::remove_file(&part_mv);
            return Err(format!("保存安装包失败: {e}"));
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("保存安装包任务异常: {e}"))?;
    rename_res?;

    Ok(path)
}

fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct BenchReport {
    pub total: usize,
    pub ok: usize,
    pub fail: usize,
    pub total_ms: u64,
    pub qps: f64,
    pub min_ms: u64,
    pub avg_ms: u64,
    pub p50_ms: u64,
    pub p95_ms: u64,
    pub p99_ms: u64,
    pub max_ms: u64,
}

/// High-concurrency Pure Rust + Tokio load benchmark for the active HTTP request.
/// Builds a single shared `reqwest::Client` before the benchmark loop and avoids
/// per-request ClientBuilder construction, manual DNS probing, or response cache building.
pub async fn run_load_benchmark(
    node: TreeNode,
    env: Option<EnvConfig>,
    proxy_mode: String,
    proxy_config: ProxyConfig,
    cookies: Vec<CookieRecord>,
    concurrency: usize,
    total_requests: usize,
) -> BenchReport {
    let conc = concurrency.clamp(1, 200);
    let total = total_requests.clamp(1, 2000);
    let started = Instant::now();

    let empty_fail = || BenchReport {
        total,
        ok: 0,
        fail: total,
        total_ms: started.elapsed().as_millis().max(1) as u64,
        qps: 0.0,
        min_ms: 0,
        avg_ms: 0,
        p50_ms: 0,
        p95_ms: 0,
        p99_ms: 0,
        max_ms: 0,
    };

    let vars = env.map(|e| e.vars).unwrap_or_default();
    let Ok(url_with_params) = build_final_url(&node, &vars) else {
        return empty_fail();
    };
    let raw_method = node.method_str().to_uppercase();
    let is_gql = raw_method == "GQL";
    let Ok(method) = (if is_gql {
        Ok(Method::POST)
    } else {
        Method::from_bytes(raw_method.as_bytes())
    }) else {
        return empty_fail();
    };
    let Ok((_, proxy_url_opt)) = proxy_label_and_url(&proxy_mode, &proxy_config) else {
        return empty_fail();
    };
    let Ok(client) = build_reqwest_client(
        &proxy_mode,
        &proxy_config,
        proxy_url_opt.as_deref(),
        true,
        conc,
    ) else {
        return empty_fail();
    };

    // Pre-resolve headers, auth, cookies, and body once before spawning concurrent tasks
    let body_type = node.body_type_str();
    let is_form_data = !is_gql && body_type == "form-data";
    let mut base_headers: Vec<(String, String)> = Vec::new();
    let mut has_ct = false;
    let mut has_auth_hdr = false;
    let mut has_cookie_hdr = false;
    for h in &node.headers {
        if !h.enabled || h.key.trim().is_empty() {
            continue;
        }
        let k = resolve_template(&h.key, &vars);
        let v = resolve_template(&h.value, &vars);
        if is_form_data && k.eq_ignore_ascii_case("content-type") {
            continue;
        }
        if k.eq_ignore_ascii_case("content-type") {
            has_ct = true;
        }
        if k.eq_ignore_ascii_case("authorization") {
            has_auth_hdr = true;
        }
        if k.eq_ignore_ascii_case("cookie") {
            has_cookie_hdr = true;
        }
        base_headers.push((k, v));
    }

    if let Some(auth) = &node.auth {
        match auth.auth_type.as_str() {
            "bearer" if !has_auth_hdr => {
                let tok = resolve_template(auth.token.as_deref().unwrap_or(""), &vars);
                if !tok.trim().is_empty() {
                    base_headers.push((
                        "Authorization".to_string(),
                        format!("Bearer {}", tok.trim()),
                    ));
                }
            }
            "basic" if !has_auth_hdr => {
                let user = resolve_template(auth.username.as_deref().unwrap_or(""), &vars);
                let pass = resolve_template(auth.password.as_deref().unwrap_or(""), &vars);
                let enc = crate::toolbox::base64_encode(format!("{user}:{pass}").as_bytes());
                base_headers.push(("Authorization".to_string(), format!("Basic {enc}")));
            }
            "apikey" if auth.api_key_in.as_deref() != Some("query") => {
                let k =
                    resolve_template(auth.api_key_name.as_deref().unwrap_or("X-API-Key"), &vars);
                let v = resolve_template(auth.api_key_value.as_deref().unwrap_or(""), &vars);
                if !k.trim().is_empty()
                    && !base_headers
                        .iter()
                        .any(|(hk, _)| hk.eq_ignore_ascii_case(k.trim()))
                {
                    base_headers.push((k, v));
                }
            }
            "oauth2" if !has_auth_hdr => {
                let token_url =
                    resolve_template(auth.oauth2_token_url.as_deref().unwrap_or(""), &vars);
                let client_id =
                    resolve_template(auth.oauth2_client_id.as_deref().unwrap_or(""), &vars);
                let client_secret =
                    resolve_template(auth.oauth2_client_secret.as_deref().unwrap_or(""), &vars);
                let scope = resolve_template(auth.oauth2_scope.as_deref().unwrap_or(""), &vars);
                if !token_url.trim().is_empty() && !client_id.trim().is_empty() {
                    if let Ok(tok) = fetch_oauth2_token(
                        &client,
                        token_url.trim(),
                        &client_id,
                        &client_secret,
                        &scope,
                    )
                    .await
                    {
                        base_headers.push(("Authorization".to_string(), format!("Bearer {tok}")));
                    } else {
                        return empty_fail();
                    }
                }
            }
            _ => {}
        }
    }

    if !has_cookie_hdr
        && !cookies.is_empty()
        && let Ok(parsed_url) = reqwest::Url::parse(&url_with_params)
        && let Some(host) = parsed_url.host_str()
    {
        let req_path = parsed_url.path();
        let is_https = parsed_url.scheme().eq_ignore_ascii_case("https");
        let now_secs = now_unix_secs();
        let matched: Vec<String> = cookies
            .iter()
            .filter(|c| cookie_matches(c, host, req_path, is_https, now_secs))
            .map(|c| format!("{}={}", c.name, c.value))
            .collect();
        if !matched.is_empty() {
            base_headers.push(("Cookie".to_string(), matched.join("; ")));
        }
    }

    let body_bytes: Option<Vec<u8>> = if is_gql {
        let query = resolve_template(node.body_str(), &vars);
        let vars_raw = node
            .plugin_payload
            .as_ref()
            .and_then(|m| m.get("graphql_variables"))
            .and_then(|v| v.as_str())
            .unwrap_or("{}");
        let vars_resolved = resolve_template(vars_raw, &vars);
        let payload = crate::realtime::build_graphql_payload(&query, &vars_resolved);
        if !has_ct {
            base_headers.push(("Content-Type".to_string(), "application/json".to_string()));
        }
        Some(payload.into_bytes())
    } else if body_type == "none" {
        None
    } else if body_type == "urlencoded" {
        let encoded: Vec<String> = node
            .form_params
            .iter()
            .filter(|p| p.enabled && !p.key.trim().is_empty())
            .map(|p| {
                let k = resolve_template(&p.key, &vars);
                let v = resolve_template(&p.value, &vars);
                format!("{}={}", url_encode_component(&k), url_encode_component(&v))
            })
            .collect();
        if !has_ct {
            base_headers.push((
                "Content-Type".to_string(),
                "application/x-www-form-urlencoded".to_string(),
            ));
        }
        Some(encoded.join("&").into_bytes())
    } else if body_type == "form-data" {
        let boundary = format!(
            "----WePostBoundary{}",
            crate::model::new_id().replace('-', "")
        );
        let mut multipart_bytes: Vec<u8> = Vec::new();
        for p in &node.form_params {
            if !p.enabled || p.key.trim().is_empty() {
                continue;
            }
            let k = sanitize_multipart_param(&resolve_template(&p.key, &vars));
            let v = resolve_template(&p.value, &vars);
            multipart_bytes.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
            if let Some(file_path) = v.strip_prefix('@') {
                let path = std::path::PathBuf::from(file_path.trim());
                let fname = sanitize_multipart_param(
                    path.file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("file.bin"),
                );
                let Ok(content) = read_upload_file_async(path).await else {
                    return empty_fail();
                };
                multipart_bytes.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{k}\"; filename=\"{fname}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
                    )
                    .as_bytes(),
                );
                multipart_bytes.extend_from_slice(&content);
                multipart_bytes.extend_from_slice(b"\r\n");
            } else {
                multipart_bytes.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                        .as_bytes(),
                );
            }
        }
        multipart_bytes.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        base_headers.push((
            "Content-Type".to_string(),
            format!("multipart/form-data; boundary={boundary}"),
        ));
        Some(multipart_bytes)
    } else {
        let raw_body = resolve_template(node.body_str(), &vars);
        let body = if body_type == "json" {
            crate::toolbox::strip_json_comments(&raw_body)
        } else {
            raw_body
        };
        if !has_ct && body_type == "json" {
            base_headers.push(("Content-Type".to_string(), "application/json".to_string()));
        }
        Some(body.into_bytes())
    };

    let shared_url = Arc::new(url_with_params);
    let shared_headers = Arc::new(base_headers);
    let shared_body = body_bytes.map(Arc::new);
    let sem = Arc::new(tokio::sync::Semaphore::new(conc));
    let mut handles = Vec::with_capacity(total);

    for _ in 0..total {
        let permit = sem.clone().acquire_owned().await.unwrap();
        let cli = client.clone();
        let m = method.clone();
        let u = Arc::clone(&shared_url);
        let hdrs = Arc::clone(&shared_headers);
        let b = shared_body.as_ref().map(Arc::clone);
        handles.push(tokio::spawn(async move {
            let _p = permit;
            let t0 = Instant::now();
            let mut rb = cli.request(m, u.as_str());
            for (k, v) in hdrs.iter() {
                rb = rb.header(k.as_str(), v.as_str());
            }
            if let Some(bytes) = b {
                rb = rb.body(bytes.as_ref().clone());
            }
            let is_ok = match rb.send().await {
                Ok(resp) => {
                    let st = resp.status().as_u16();
                    let _ = resp.bytes().await;
                    (200..400).contains(&st)
                }
                Err(_) => false,
            };
            let ms = t0.elapsed().as_millis() as u64;
            (is_ok, ms)
        }));
    }

    let mut ok_latencies = Vec::with_capacity(total);
    let mut all_latencies = Vec::with_capacity(total);
    let mut ok = 0usize;
    let mut fail = 0usize;
    for h in handles {
        if let Ok((is_ok, ms)) = h.await {
            if is_ok {
                ok += 1;
                ok_latencies.push(ms);
            } else {
                fail += 1;
            }
            all_latencies.push(ms);
        } else {
            fail += 1;
        }
    }
    // Use successful request latencies when available so fast error rejects don't distort p50/p95/p99
    let mut latencies = if ok_latencies.is_empty() {
        all_latencies
    } else {
        ok_latencies
    };
    let total_ms = started.elapsed().as_millis().max(1) as u64;
    latencies.sort_unstable();
    let min_ms = *latencies.first().unwrap_or(&0);
    let max_ms = *latencies.last().unwrap_or(&0);
    let avg_ms = if latencies.is_empty() {
        0
    } else {
        latencies.iter().sum::<u64>() / latencies.len() as u64
    };
    let pct = |p: f64| -> u64 {
        if latencies.is_empty() {
            return 0;
        }
        let idx = (((latencies.len() as f64) * p).ceil() as usize)
            .saturating_sub(1)
            .min(latencies.len() - 1);
        latencies[idx]
    };
    let qps = (total as f64) / (total_ms as f64 / 1000.0);

    BenchReport {
        total,
        ok,
        fail,
        total_ms,
        qps,
        min_ms,
        avg_ms,
        p50_ms: pct(0.50),
        p95_ms: pct(0.95),
        p99_ms: pct(0.99),
        max_ms,
    }
}

/// Per-type JSON empty-value filter switches (always preserves `false` and `0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonFilterOptions {
    #[serde(default)]
    pub hide_null: bool,
    #[serde(default)]
    pub hide_empty_string: bool,
    #[serde(default)]
    pub hide_empty_array: bool,
    #[serde(default)]
    pub hide_empty_object: bool,
}

impl JsonFilterOptions {
    pub fn all() -> Self {
        Self {
            hide_null: true,
            hide_empty_string: true,
            hide_empty_array: true,
            hide_empty_object: true,
        }
    }

    pub fn any_enabled(self) -> bool {
        self.hide_null || self.hide_empty_string || self.hide_empty_array || self.hide_empty_object
    }

    pub fn all_enabled(self) -> bool {
        self.hide_null && self.hide_empty_string && self.hide_empty_array && self.hide_empty_object
    }
}

/// Recursively prune JSON object fields matching `opts`
/// (strictly preserving `false` and `0` as meaningful values).
/// Returns `Some((pretty_json, hidden_field_count))` if `raw` is valid JSON and at least one option is enabled.
pub fn filter_json_with_options(raw: &str, opts: JsonFilterOptions) -> Option<(String, usize)> {
    if !opts.any_enabled() {
        return None;
    }

    fn should_hide(v: &serde_json::Value, opts: JsonFilterOptions) -> bool {
        match v {
            serde_json::Value::Null => opts.hide_null,
            serde_json::Value::String(s) => opts.hide_empty_string && s.is_empty(),
            serde_json::Value::Array(a) => opts.hide_empty_array && a.is_empty(),
            serde_json::Value::Object(m) => opts.hide_empty_object && m.is_empty(),
            serde_json::Value::Bool(_) | serde_json::Value::Number(_) => false,
        }
    }

    fn prune(
        v: serde_json::Value,
        opts: JsonFilterOptions,
        hidden: &mut usize,
    ) -> serde_json::Value {
        match v {
            serde_json::Value::Object(map) => {
                let mut out = serde_json::Map::with_capacity(map.len());
                for (k, val) in map {
                    let cleaned = prune(val, opts, hidden);
                    if should_hide(&cleaned, opts) {
                        *hidden += 1;
                    } else {
                        out.insert(k, cleaned);
                    }
                }
                serde_json::Value::Object(out)
            }
            serde_json::Value::Array(arr) => serde_json::Value::Array(
                arr.into_iter()
                    .map(|item| prune(item, opts, hidden))
                    .collect(),
            ),
            other => other,
        }
    }

    let parsed: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    let mut hidden = 0usize;
    let pruned = prune(parsed, opts, &mut hidden);
    let pretty = serde_json::to_string_pretty(&pruned).ok()?;
    Some((pretty, hidden))
}

/// Recursively prune `null`, empty strings `""`, empty arrays `[]`, and empty objects `{}`
/// from JSON objects (strictly preserving `false` and `0` as meaningful values).
/// Returns `Some((pretty_json, hidden_field_count))` if `raw` is valid JSON.
pub fn filter_json_empty_values(raw: &str) -> Option<(String, usize)> {
    filter_json_with_options(raw, JsonFilterOptions::all())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AuthConfig, KVItem};

    fn base_node(method: &str, url: &str) -> TreeNode {
        TreeNode {
            id: "r1".into(),
            name: "Test".into(),
            node_type: "request".into(),
            parent_id: None,
            method: Some(method.into()),
            url: Some(url.into()),
            headers: vec![],
            params: vec![],
            body: None,
            body_type: Some("none".into()),
            form_params: vec![],
            auth: None,
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: None,
            post_script: None,
            docs: None,
            saved_example: None,
            response_notes: HashMap::new(),
            is_draft: None,
        }
    }

    #[test]
    fn resolves_template_vars() {
        let mut vars = HashMap::new();
        vars.insert("baseUrl".into(), "https://api.example.com".into());
        vars.insert("id".into(), "42".into());
        assert_eq!(
            resolve_template("{{baseUrl}}/users/{{ id }}?x={{missing}}", &vars),
            "https://api.example.com/users/42?x={{missing}}"
        );
        // Triple braces & unclosed outer braces
        assert_eq!(resolve_template("{{{id}}}", &vars), "{42}");
        assert_eq!(resolve_template("{{foo {{id}}", &vars), "{{foo 42");
    }

    #[test]
    fn pretty_formats_json_body() {
        let formatted = format_body_pretty(r#"{"a":1,"b":"ok"}"#, "application/json");
        assert!(formatted.contains("\n  \"a\": 1"));
    }

    #[test]
    fn build_final_url_never_duplicates_synced_params() {
        let mut node = base_node("GET", "https://api.example.com/items?page=1&size=20");
        node.params = vec![
            KVItem {
                id: "p1".into(),
                key: "page".into(),
                value: "1".into(),
                enabled: true,
                description: None,
            },
            KVItem {
                id: "p2".into(),
                key: "size".into(),
                value: "20".into(),
                enabled: true,
                description: None,
            },
        ];
        let url = build_final_url(&node, &HashMap::new()).unwrap();
        assert_eq!(url, "https://api.example.com/items?page=1&size=20");
    }

    #[test]
    fn build_final_url_strict_scheme_and_empty_param_rows() {
        // Contains `://` in query param, NOT at start of URL -> must prepend `http://`
        let mut node = base_node("GET", "localhost:8080/redir?next=https://example.com");
        // Empty placeholder row must NOT clear existing URL query params
        node.params = vec![KVItem {
            id: "empty".into(),
            key: "   ".into(),
            value: "".into(),
            enabled: true,
            description: None,
        }];
        let url = build_final_url(&node, &HashMap::new()).unwrap();
        assert_eq!(url, "http://localhost:8080/redir?next=https://example.com");
    }

    #[test]
    fn cookie_parsing_and_rfc6265_matching() {
        let headers = vec![
            (
                "Set-Cookie".to_string(),
                "sid=abc; Domain=.Example.COM; Path=/api; Max-Age=3600; Secure; HttpOnly; SameSite=Lax".to_string(),
            ),
            (
                "Set-Cookie".to_string(),
                "expired=1; Max-Age=0".to_string(),
            ),
            (
                "Set-Cookie".to_string(),
                "old=2; Expires=Wed, 21 Oct 2015 07:28:00 GMT".to_string(),
            ),
        ];
        let cookies = extract_set_cookies("https://sub.example.com/api/v1", &headers);
        assert_eq!(cookies.len(), 3);
        let sid = &cookies[0];
        assert_eq!(sid.domain, "example.com");
        assert_eq!(sid.path, "/api");
        assert!(sid.secure);
        assert!(sid.http_only);
        assert_eq!(sid.same_site.as_deref(), Some("Lax"));
        assert!(sid.expires_at.unwrap() > 0);
        assert_eq!(cookies[1].expires_at, Some(0));
        assert_eq!(cookies[2].expires_at, Some(1445412480));

        let now = now_unix_secs();
        // Domain + path boundary + Secure checks
        assert!(cookie_matches(sid, "sub.example.com", "/api", true, now));
        assert!(cookie_matches(
            sid,
            "SUB.EXAMPLE.COM",
            "/api/users",
            true,
            now
        ));
        assert!(!cookie_matches(sid, "sub.example.com", "/apiv2", true, now));
        assert!(!cookie_matches(
            sid,
            "sub.example.com",
            "/api/users",
            false,
            now
        ));
        assert!(!cookie_matches(sid, "evil-example.com", "/api", true, now));
        assert!(!cookie_matches(
            &cookies[1],
            "sub.example.com",
            "/",
            true,
            now
        ));
        assert!(!cookie_matches(
            &cookies[2],
            "sub.example.com",
            "/",
            true,
            now
        ));
    }

    #[test]
    fn decode_response_bytes_handles_quoted_gbk_charset() {
        let (gbk_bytes, _, _) = encoding_rs::GBK.encode("你好世界");
        let decoded = decode_response_bytes(&gbk_bytes, "text/html; charset=\"gbk\"");
        assert_eq!(decoded, "你好世界");
        let decoded_sq = decode_response_bytes(&gbk_bytes, "text/plain; charset='gbk'");
        assert_eq!(decoded_sq, "你好世界");
    }

    #[test]
    fn updater_validation_and_macos_arch_matching() {
        assert!(is_trusted_release_url(
            "https://github.com/MikoYeah/WePost/releases/download/v1/a.dmg"
        ));
        assert!(is_trusted_release_url(
            "https://objects.githubusercontent.com/file"
        ));
        assert!(is_trusted_release_url(
            "https://release-assets.githubusercontent.com/file"
        ));
        assert!(!is_trusted_release_url(
            "https://evil.example.com/WePost.dmg"
        ));

        assert_eq!(
            sanitize_release_filename("../../WePost-3.0.8-macos-arm64.dmg").unwrap(),
            "WePost-3.0.8-macos-arm64.dmg"
        );
        assert!(sanitize_release_filename("../../etc/passwd").is_err());
        assert!(sanitize_release_filename("evil&cmd.exe").is_err());
        assert!(sanitize_release_filename("..").is_err());

        let x64_only = vec![serde_json::json!({
            "name": "WePost-0.3.5-macos-x64.dmg",
            "browser_download_url": "https://github.com/MikoYeah/WePost/releases/download/v0.3.5/WePost-0.3.5-macos-x64.dmg"
        })];
        // Must NOT fall back to x64 dmg on aarch64
        assert!(match_platform_asset_for(&x64_only, "macos", "aarch64").is_none());
        assert!(match_platform_asset_for(&x64_only, "macos", "x86_64").is_some());
    }

    #[test]
    fn build_curl_command_includes_auth_and_form_bodies() {
        let mut node = base_node("post", "https://api.example.com/upload");
        node.auth = Some(AuthConfig {
            auth_type: "bearer".into(),
            token: Some("tok123".into()),
            ..Default::default()
        });
        node.body_type = Some("form-data".into());
        node.form_params = vec![KVItem {
            id: "f1".into(),
            key: "name".into(),
            value: "alice".into(),
            enabled: true,
            description: None,
        }];
        let curl = build_curl_command(&node, None);
        assert!(curl.contains("Authorization: Bearer tok123"));
        assert!(curl.contains("-F 'name=alice'"));
    }

    #[test]
    fn resolves_dynamic_builtin_vars() {
        let out = resolve_template("ts={{$timestamp}}&id={{$uuid}}", &HashMap::new());
        assert!(!out.contains("{{$timestamp}}"));
        assert!(!out.contains("{{$uuid}}"));
    }

    #[tokio::test]
    async fn local_http_roundtrip_and_headers() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let body = r#"{"ok":true,"msg":"hello"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        });

        let node = base_node("GET", &format!("http://{addr}/ping"));
        let res = execute_request(
            node,
            None,
            "direct".to_string(),
            ProxyConfig::default(),
            &[],
        )
        .await
        .unwrap();
        assert_eq!(res.status, 200);
        assert!(res.body.contains("\"ok\":true"));
        let _ = srv.await;
    }

    #[test]
    fn format_xml_pretty_handles_soap_void_tags_and_doctype_dtd() {
        let raw = r#"<soapenv:Envelope xmlns:soapenv="http://schemas.xmlsoap.org/soap/envelope/"
   xmlns:blu="http://bluesky.travelsky.com"><soapenv:Header><wsse:Username>{{bdeUsername}}</wsse:Username></soapenv:Header><soapenv:Body><Ping/></soapenv:Body></soapenv:Envelope>"#;
        let out = format_xml_pretty(raw).unwrap();
        assert!(out.contains("  <soapenv:Header>\n    <wsse:Username>{{bdeUsername}}</wsse:Username>\n  </soapenv:Header>"));
        assert!(out.contains("  <soapenv:Body>\n    <Ping/>\n  </soapenv:Body>"));

        let html = "<!DOCTYPE html [<!ENTITY x \"y\">]><html><head><meta charset=\"utf-8\"><link rel=\"stylesheet\"></head><body><br><img src=\"a.png\"><p>hi</p></body></html>";
        let formatted_html = format_xml_pretty(html).unwrap();
        assert!(formatted_html.contains("<!DOCTYPE html [<!ENTITY x \"y\">]>"));
        assert!(
            formatted_html
                .contains("    <meta charset=\"utf-8\">\n    <link rel=\"stylesheet\">\n  </head>")
        );
    }

    #[test]
    fn format_json_pretty_tolerates_unquoted_template_vars() {
        let raw = r#"{"agentId":{{agentId}},"name":"{{user}}"}"#;
        let out = format_json_pretty(raw).unwrap();
        assert!(out.contains("\"agentId\": {{agentId}}"));
        assert!(out.contains("\"name\": \"{{user}}\""));
    }

    #[test]
    fn format_graphql_pretty_indents_blocks_and_preserves_block_strings_and_vars() {
        let raw = "query GetUser($id: ID!) { user(id: {{userId}}, note: \"\"\"line 1\n  line 2 { raw }\"\"\") { id name } }";
        let out = format_graphql_pretty(raw);
        assert!(out.contains("{{userId}}"));
        assert!(out.contains("\"\"\"line 1\n  line 2 { raw }\"\"\""));
        assert!(out.contains("    id name\n  }\n}"));
    }

    #[test]
    fn filter_json_empty_values_prunes_empty_and_null_while_keeping_false_and_zero() {
        let raw = r#"{
            "id": 0,
            "firstLogin": false,
            "name": "alice",
            "birthday": "",
            "email": null,
            "tags": [],
            "nestedEmpty": { "a": "", "b": null },
            "nestedKeep": { "x": 1, "y": "" }
        }"#;
        let (filtered, hidden) = filter_json_empty_values(raw).unwrap();
        assert!(filtered.contains("\"id\": 0"));
        assert!(filtered.contains("\"firstLogin\": false"));
        assert!(filtered.contains("\"name\": \"alice\""));
        assert!(filtered.contains("\"x\": 1"));
        assert!(!filtered.contains("birthday"));
        assert!(!filtered.contains("email"));
        assert!(!filtered.contains("tags"));
        assert!(!filtered.contains("nestedEmpty"));
        assert!(!filtered.contains("\"y\""));
        assert_eq!(hidden, 7);
    }

    #[test]
    fn filter_json_with_options_respects_individual_toggles() {
        let raw = r#"{"a": null, "b": "", "c": [], "d": {}, "e": 0, "f": false}"#;
        assert!(filter_json_with_options(raw, JsonFilterOptions::default()).is_none());

        let only_null = JsonFilterOptions {
            hide_null: true,
            ..Default::default()
        };
        let (out, hidden) = filter_json_with_options(raw, only_null).unwrap();
        assert!(!out.contains("\"a\""));
        assert!(out.contains("\"b\""));
        assert!(out.contains("\"c\""));
        assert!(out.contains("\"d\""));
        assert_eq!(hidden, 1);

        let str_and_arr = JsonFilterOptions {
            hide_empty_string: true,
            hide_empty_array: true,
            ..Default::default()
        };
        let (out2, hidden2) = filter_json_with_options(raw, str_and_arr).unwrap();
        assert!(out2.contains("\"a\""));
        assert!(!out2.contains("\"b\""));
        assert!(!out2.contains("\"c\""));
        assert!(out2.contains("\"d\""));
        assert_eq!(hidden2, 2);
    }
}

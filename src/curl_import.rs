use crate::model::{AuthConfig, KVItem, TreeNode, new_id};
use std::collections::HashMap;

/// Unified detector for cURL commands (case-insensitive, supports `$ curl`, `curl.exe`, multiline).
pub fn looks_like_curl(raw: &str) -> bool {
    let mut s = raw.trim_start();
    if let Some(rest) = s.strip_prefix('$') {
        s = rest.trim_start();
    }
    let lower = s.to_ascii_lowercase();
    for prefix in ["curl.exe", "curl"] {
        if let Some(after) = lower.strip_prefix(prefix) {
            return after.is_empty() || after.starts_with(|c: char| c.is_whitespace());
        }
    }
    false
}

/// Normalize Windows cmd (`^\n`, `^"`) and PowerShell (`` `\n ``) Copy-as-cURL syntax before POSIX tokenization.
fn preprocess_windows_curl(input: &str) -> String {
    let mut s = input.trim_start().to_string();
    if let Some(rest) = s.strip_prefix('$') {
        s = rest.trim_start().to_string();
    }
    // Strip PowerShell backtick line continuations
    let s = s.replace("`\r\n", " ").replace("`\n", " ");
    // Detect Windows cmd Copy-as-cURL (`^\r\n`, `^\n`, or `^"` escaping)
    let is_cmd_curl = s.contains("^\r\n") || s.contains("^\n") || s.contains("^\"");
    if !is_cmd_curl {
        return s;
    }
    let normalized = s.replace("^\r\n", " ").replace("^\n", " ");
    let chars: Vec<char> = normalized.chars().collect();
    let mut out = String::with_capacity(normalized.len());
    let mut i = 0;
    while i < chars.len() {
        // Chrome DevTools "Copy as cURL (cmd)" escapes inner quotes as `^\^"` or `\^"`
        if i + 3 < chars.len()
            && chars[i] == '^'
            && chars[i + 1] == '\\'
            && chars[i + 2] == '^'
            && chars[i + 3] == '"'
        {
            out.push('\\');
            out.push('"');
            i += 4;
        } else if i + 2 < chars.len()
            && chars[i] == '\\'
            && chars[i + 1] == '^'
            && chars[i + 2] == '"'
        {
            out.push('\\');
            out.push('"');
            i += 3;
        } else if chars[i] == '^' && i + 1 < chars.len() {
            let next = chars[i + 1];
            if next == '"' {
                out.push('"');
            } else if next == '^' {
                out.push('^');
            } else {
                out.push(next);
            }
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Tokenize a shell command line supporting POSIX quotes, `$'...'` ANSI-C strings (UTF-8 safe),
/// backslash escapes, and Windows cmd (`^`) / PowerShell (`` ` ``) line continuations.
fn shell_split(input: &str) -> Vec<String> {
    let normalized = preprocess_windows_curl(input);
    let chars: Vec<char> = normalized.chars().collect();
    let len = chars.len();
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut has_token = false;
    let mut i = 0usize;

    let flush_raw_bytes = |raw_bytes: &mut Vec<u8>, dst: &mut String| {
        if !raw_bytes.is_empty() {
            dst.push_str(&String::from_utf8_lossy(raw_bytes));
            raw_bytes.clear();
        }
    };

    while i < len {
        let ch = chars[i];
        // POSIX ANSI-C quoting `$'...'` with UTF-8 multi-byte preservation for `\xHH` & octal sequences
        if ch == '$' && i + 1 < len && chars[i + 1] == '\'' {
            has_token = true;
            i += 2;
            let mut pending_bytes: Vec<u8> = Vec::new();
            while i < len {
                let c = chars[i];
                if c == '\'' {
                    i += 1;
                    break;
                }
                if c == '\\' && i + 1 < len {
                    i += 1;
                    match chars[i] {
                        'n' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('\n');
                            i += 1;
                        }
                        'r' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('\r');
                            i += 1;
                        }
                        't' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('\t');
                            i += 1;
                        }
                        '\'' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('\'');
                            i += 1;
                        }
                        '"' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('"');
                            i += 1;
                        }
                        '\\' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('\\');
                            i += 1;
                        }
                        'a' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('\x07');
                            i += 1;
                        }
                        'b' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('\x08');
                            i += 1;
                        }
                        'f' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('\x0C');
                            i += 1;
                        }
                        'v' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('\x0B');
                            i += 1;
                        }
                        'e' | 'E' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('\x1B');
                            i += 1;
                        }
                        'x' => {
                            i += 1;
                            let mut hex_str = String::new();
                            for _ in 0..2 {
                                if i < len && chars[i].is_ascii_hexdigit() {
                                    hex_str.push(chars[i]);
                                    i += 1;
                                } else {
                                    break;
                                }
                            }
                            if let Ok(byte) = u8::from_str_radix(&hex_str, 16) {
                                pending_bytes.push(byte);
                            }
                        }
                        'u' | 'U' => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            let max_digits = if chars[i] == 'u' { 4 } else { 8 };
                            i += 1;
                            let mut hex_str = String::new();
                            for _ in 0..max_digits {
                                if i < len && chars[i].is_ascii_hexdigit() {
                                    hex_str.push(chars[i]);
                                    i += 1;
                                } else {
                                    break;
                                }
                            }
                            if let Ok(cp) = u32::from_str_radix(&hex_str, 16)
                                && let Some(uc) = char::from_u32(cp)
                            {
                                cur.push(uc);
                            }
                        }
                        d if ('0'..='7').contains(&d) => {
                            let mut oct = String::new();
                            for _ in 0..3 {
                                if i < len && ('0'..='7').contains(&chars[i]) {
                                    oct.push(chars[i]);
                                    i += 1;
                                } else {
                                    break;
                                }
                            }
                            if let Ok(byte) = u8::from_str_radix(&oct, 8) {
                                pending_bytes.push(byte);
                            }
                        }
                        other => {
                            flush_raw_bytes(&mut pending_bytes, &mut cur);
                            cur.push('\\');
                            cur.push(other);
                            i += 1;
                        }
                    }
                } else {
                    flush_raw_bytes(&mut pending_bytes, &mut cur);
                    cur.push(c);
                    i += 1;
                }
            }
            flush_raw_bytes(&mut pending_bytes, &mut cur);
            continue;
        }

        if ch == '\'' {
            has_token = true;
            i += 1;
            while i < len {
                if chars[i] == '\'' {
                    i += 1;
                    break;
                }
                cur.push(chars[i]);
                i += 1;
            }
            continue;
        }

        if ch == '"' {
            has_token = true;
            i += 1;
            while i < len {
                let c = chars[i];
                if c == '"' {
                    i += 1;
                    break;
                }
                if c == '\\' && i + 1 < len {
                    let next = chars[i + 1];
                    match next {
                        '"' | '\\' | '$' | '`' => {
                            cur.push(next);
                            i += 2;
                        }
                        '\n' => {
                            i += 2;
                        }
                        '\r' if i + 2 < len && chars[i + 2] == '\n' => {
                            i += 3;
                        }
                        _ => {
                            // POSIX double-quote rule: keep backslash for `\n`, `\t`, etc.
                            cur.push('\\');
                            cur.push(next);
                            i += 2;
                        }
                    }
                } else {
                    cur.push(c);
                    i += 1;
                }
            }
            continue;
        }

        if ch == '\\' {
            if i + 1 < len && chars[i + 1] == '\n' {
                i += 2;
                continue;
            }
            if i + 2 < len && chars[i + 1] == '\r' && chars[i + 2] == '\n' {
                i += 3;
                continue;
            }
            if i + 1 < len {
                cur.push(chars[i + 1]);
                has_token = true;
                i += 2;
                continue;
            }
        }

        if ch.is_whitespace() {
            if has_token {
                tokens.push(std::mem::take(&mut cur));
                has_token = false;
            }
            i += 1;
            continue;
        }

        cur.push(ch);
        has_token = true;
        i += 1;
    }

    if has_token {
        tokens.push(cur);
    }
    tokens
}

const VALUE_LONG_FLAGS: &[&str] = &[
    "--header",
    "--request",
    "--data",
    "--data-raw",
    "--data-binary",
    "--data-urlencode",
    "--form",
    "--form-string",
    "--json",
    "--user",
    "--url",
    "--user-agent",
    "--cookie",
    "--output",
    "--connect-timeout",
    "--max-time",
    "--proxy",
];

/// Parse a `curl ...` command string into a ready-to-use `TreeNode`.
pub fn parse_curl_to_node(raw: &str, parent_id: Option<String>) -> Result<TreeNode, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("剪贴板为空".to_string());
    }
    let raw_tokens = shell_split(trimmed);
    // Normalize `--flag=value` and tight `-HValue` forms into separate tokens
    let mut tokens: Vec<String> = Vec::with_capacity(raw_tokens.len());
    for t in raw_tokens {
        let mut split_long = false;
        if let Some((flag, val)) = t.split_once('=')
            && VALUE_LONG_FLAGS.contains(&flag)
        {
            tokens.push(flag.to_string());
            tokens.push(val.to_string());
            split_long = true;
        }
        if split_long {
            continue;
        }
        if t.len() > 2 && t.starts_with("-H") && t.contains(':') {
            tokens.push("-H".to_string());
            tokens.push(t[2..].to_string());
        } else if t.len() > 2
            && t.starts_with("-X")
            && t[2..].chars().all(|c| c.is_ascii_alphabetic())
        {
            tokens.push("-X".to_string());
            tokens.push(t[2..].to_string());
        } else if t.len() > 2 && t.starts_with("-u") && t.contains(':') {
            tokens.push("-u".to_string());
            tokens.push(t[2..].to_string());
        } else {
            tokens.push(t);
        }
    }
    if tokens.is_empty() {
        return Err("无法解析 cURL 命令".to_string());
    }

    let mut start = 0;
    if tokens[0].eq_ignore_ascii_case("curl") || tokens[0].eq_ignore_ascii_case("curl.exe") {
        start = 1;
    } else if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("剪贴板内容不是有效的 cURL 命令或 URL".to_string());
    }

    let mut method: Option<String> = None;
    let mut url = String::new();
    let mut headers: Vec<KVItem> = Vec::new();
    let mut body_parts: Vec<String> = Vec::new();
    let mut form_params: Vec<KVItem> = Vec::new();
    let mut auth: Option<AuthConfig> = None;
    let mut force_get = false;
    let mut used_json_flag = false;

    let mut i = start;
    while i < tokens.len() {
        let tok = tokens[i].as_str();
        match tok {
            "-X" | "--request" => {
                if let Some(m) = tokens.get(i + 1) {
                    method = Some(m.to_uppercase());
                    i += 2;
                    continue;
                }
            }
            "-H" | "--header" => {
                if let Some(h) = tokens.get(i + 1) {
                    if let Some((k, v)) = h.split_once(':') {
                        let key = k.trim().to_string();
                        let val = v.trim().to_string();
                        if key.eq_ignore_ascii_case("authorization")
                            && val.to_lowercase().starts_with("bearer ")
                        {
                            auth = Some(AuthConfig {
                                auth_type: "bearer".to_string(),
                                token: Some(val[7..].trim().to_string()),
                                ..Default::default()
                            });
                        } else if !key.is_empty() {
                            headers.push(KVItem {
                                id: new_id(),
                                key,
                                value: val,
                                enabled: true,
                                description: None,
                            });
                        }
                    }
                    i += 2;
                    continue;
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-urlencode" => {
                if let Some(d) = tokens.get(i + 1) {
                    body_parts.push(d.clone());
                    i += 2;
                    continue;
                }
            }
            "--json" => {
                if let Some(d) = tokens.get(i + 1) {
                    body_parts.push(d.clone());
                    used_json_flag = true;
                    i += 2;
                    continue;
                }
            }
            "-F" | "--form" | "--form-string" => {
                if let Some(f) = tokens.get(i + 1) {
                    let (k, v) = f.split_once('=').unwrap_or((f, ""));
                    let key = k.trim().to_string();
                    if !key.is_empty() {
                        form_params.push(KVItem {
                            id: new_id(),
                            key,
                            value: v.to_string(),
                            enabled: true,
                            description: None,
                        });
                    }
                    i += 2;
                    continue;
                }
            }
            "-u" | "--user" => {
                if let Some(u) = tokens.get(i + 1) {
                    let (user, pass) = u.split_once(':').unwrap_or((u, ""));
                    auth = Some(AuthConfig {
                        auth_type: "basic".to_string(),
                        username: Some(user.to_string()),
                        password: Some(pass.to_string()),
                        ..Default::default()
                    });
                    i += 2;
                    continue;
                }
            }
            "-G" | "--get" => {
                force_get = true;
            }
            "--url" => {
                if let Some(u) = tokens.get(i + 1) {
                    url = u.clone();
                    i += 2;
                    continue;
                }
            }
            "-A" | "--user-agent" => {
                if let Some(ua) = tokens.get(i + 1) {
                    headers.push(KVItem {
                        id: new_id(),
                        key: "User-Agent".to_string(),
                        value: ua.clone(),
                        enabled: true,
                        description: None,
                    });
                    i += 2;
                    continue;
                }
            }
            "-b" | "--cookie" => {
                if let Some(ck) = tokens.get(i + 1) {
                    headers.push(KVItem {
                        id: new_id(),
                        key: "Cookie".to_string(),
                        value: ck.clone(),
                        enabled: true,
                        description: None,
                    });
                    i += 2;
                    continue;
                }
            }
            "-e" | "--referer" => {
                if let Some(rf) = tokens.get(i + 1) {
                    headers.push(KVItem {
                        id: new_id(),
                        key: "Referer".to_string(),
                        value: rf.clone(),
                        enabled: true,
                        description: None,
                    });
                    i += 2;
                    continue;
                }
            }
            "--oauth2-bearer" => {
                if let Some(tok) = tokens.get(i + 1) {
                    auth = Some(AuthConfig {
                        auth_type: "bearer".to_string(),
                        token: Some(tok.clone()),
                        ..Default::default()
                    });
                    i += 2;
                    continue;
                }
            }
            // Skip known flags that take one value
            "-o" | "--output" | "--connect-timeout" | "-m" | "--max-time" | "-x" | "--proxy" => {
                i += 2;
                continue;
            }
            s if s.starts_with('-') => {
                // Ignore boolean flags like -s, -k, -i, --compressed, --location
            }
            other => {
                if url.is_empty()
                    && (other.starts_with("http://")
                        || other.starts_with("https://")
                        || other.contains("://")
                        || other.starts_with("{{"))
                {
                    url = other.to_string();
                }
            }
        }
        i += 1;
    }

    if url.is_empty() {
        return Err("未在 cURL 命令中找到有效的 URL".to_string());
    }

    if used_json_flag {
        if !headers
            .iter()
            .any(|h| h.key.eq_ignore_ascii_case("content-type"))
        {
            headers.push(KVItem {
                id: new_id(),
                key: "Content-Type".to_string(),
                value: "application/json".to_string(),
                enabled: true,
                description: None,
            });
        }
        if !headers.iter().any(|h| h.key.eq_ignore_ascii_case("accept")) {
            headers.push(KVItem {
                id: new_id(),
                key: "Accept".to_string(),
                value: "application/json".to_string(),
                enabled: true,
                description: None,
            });
        }
    }

    // Split URL query string into params
    let (base_url, mut params) = split_url_query(&url);

    // `-G` / `--get`: move `-d` data into URL query params
    let body_joined = if force_get {
        for part in &body_parts {
            for pair in part.split('&') {
                if pair.is_empty() {
                    continue;
                }
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                params.push(KVItem {
                    id: new_id(),
                    key: percent_decode_query(k),
                    value: percent_decode_query(v),
                    enabled: true,
                    description: None,
                });
            }
        }
        if !body_parts.is_empty() {
            url = rebuild_url_with_params(&url, &params);
        }
        String::new()
    } else {
        body_parts.join("&")
    };

    let final_method = if force_get {
        "GET".to_string()
    } else if let Some(m) = method {
        m
    } else if !body_joined.is_empty() || !form_params.is_empty() {
        "POST".to_string()
    } else {
        "GET".to_string()
    };

    let body_type = if !form_params.is_empty() && body_joined.is_empty() {
        "form-data".to_string()
    } else if body_joined.is_empty() {
        "none".to_string()
    } else if used_json_flag {
        "json".to_string()
    } else {
        let bt = body_joined.trim_start();
        if bt.starts_with('{') || bt.starts_with('[') {
            "json".to_string()
        } else if bt.starts_with('<') {
            "xml".to_string()
        } else {
            "text".to_string()
        }
    };

    let formatted_body = if body_type == "json" {
        serde_json::from_str::<serde_json::Value>(&body_joined)
            .ok()
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
            .unwrap_or(body_joined)
    } else {
        body_joined
    };

    // Derive a friendly request name from the URL path
    let name = base_url
        .split('?')
        .next()
        .unwrap_or(&base_url)
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty() && !s.contains("://"))
        .map(|s| format!("cURL · {s}"))
        .unwrap_or_else(|| "Imported cURL".to_string());

    Ok(TreeNode {
        id: new_id(),
        name,
        node_type: "request".to_string(),
        parent_id,
        method: Some(final_method),
        url: Some(url),
        headers,
        params,
        body: if formatted_body.is_empty() {
            None
        } else {
            Some(formatted_body)
        },
        body_type: Some(body_type),
        form_params,
        auth,
        plugin_protocol: None,
        plugin_payload: None,
        pre_script: None,
        post_script: None,
        docs: None,
        saved_example: None,
        response_notes: HashMap::new(),
        is_draft: None,
    })
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-decode a URL query component (`+` -> space, `%XX` -> UTF-8 bytes).
pub fn percent_decode_query(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((h << 4) | l);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Percent-encode a URL query component while keeping `{{var}}` template placeholders intact.
fn percent_encode_query(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len()
            && bytes[i] == b'{'
            && bytes[i + 1] == b'{'
            && let Some(end_rel) = s[i + 2..].find("}}")
        {
            out.push_str(&s[i..i + 4 + end_rel]);
            i += 4 + end_rel;
            continue;
        }
        let b = bytes[i];
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        i += 1;
    }
    out
}

/// Extract query key-value pairs from a URL string without breaking `{{var}}` prefixes,
/// percent-decoding keys and values so `build_final_url` does not double-encode them.
pub fn split_url_query(url: &str) -> (String, Vec<KVItem>) {
    let before_frag = url.split('#').next().unwrap_or(url);
    let Some((base, query)) = before_frag.split_once('?') else {
        return (before_frag.to_string(), Vec::new());
    };
    let mut params = Vec::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        params.push(KVItem {
            id: new_id(),
            key: percent_decode_query(k),
            value: percent_decode_query(v),
            enabled: true,
            description: None,
        });
    }
    (base.to_string(), params)
}

/// Rebuild a URL string's query part from enabled KVItem params, percent-encoding keys/values
/// while preserving `{{var}}` base URL and any `#fragment`.
pub fn rebuild_url_with_params(url: &str, params: &[KVItem]) -> String {
    let (before_frag, frag) = match url.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (url, None),
    };
    let base = before_frag.split('?').next().unwrap_or(before_frag);
    let active: Vec<String> = params
        .iter()
        .filter(|p| p.enabled && !p.key.trim().is_empty())
        .map(|p| {
            let ek = percent_encode_query(p.key.trim());
            if p.value.is_empty() {
                ek
            } else {
                format!("{}={}", ek, percent_encode_query(&p.value))
            }
        })
        .collect();
    let mut result = if active.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", active.join("&"))
    };
    if let Some(f) = frag {
        result.push('#');
        result.push_str(f);
    }
    result
}

/// Helper to check if a map of env vars has any entry; kept for future extensions.
#[allow(dead_code)]
pub fn extract_var_names(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    let mut seen: HashMap<String, ()> = HashMap::new();
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        if let Some(end) = after.find("}}") {
            let name = after[..end].trim().to_string();
            if !name.is_empty() && !seen.contains_key(&name) {
                seen.insert(name.clone(), ());
                out.push(name);
            }
            rest = &after[end + 2..];
        } else {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiline_curl_with_headers_and_json() {
        let cmd = r#"curl 'https://api.example.com/v1/orders?page=2&size=20' \
          -H 'Authorization: Bearer secret_tok_123' \
          -H 'Content-Type: application/json' \
          --data-raw '{"orderNo":"ORD-01","ok":true}'"#;
        let node = parse_curl_to_node(cmd, None).expect("should parse curl");
        assert_eq!(node.method_str(), "POST");
        assert_eq!(node.params.len(), 2);
        assert_eq!(node.params[0].key, "page");
        assert_eq!(node.params[0].value, "2");
        assert_eq!(node.auth.as_ref().unwrap().auth_type, "bearer");
        assert_eq!(
            node.auth.as_ref().unwrap().token.as_deref(),
            Some("secret_tok_123")
        );
        assert_eq!(node.body_type_str(), "json");
        assert!(node.body_str().contains("ORD-01"));
    }

    #[test]
    fn shell_split_preserves_json_escapes_in_double_quotes_and_decodes_ansi_c() {
        let cmd = r#"curl -d "{\"msg\":\"line1\nline2\tok\"}" $'https://example.com/\x61\x62'"#;
        let tokens = shell_split(cmd);
        assert_eq!(tokens[2], r#"{"msg":"line1\nline2\tok"}"#);
        assert_eq!(tokens[3], "https://example.com/ab");
    }

    #[test]
    fn parses_get_with_data_form_and_json_flags() {
        let get_node = parse_curl_to_node(
            "curl -G --url=https://api.example.com/search --data='q=hello+world&page=2'",
            None,
        )
        .unwrap();
        assert_eq!(get_node.method_str(), "GET");
        assert_eq!(get_node.body_type_str(), "none");
        assert!(get_node.body.is_none());
        assert_eq!(get_node.params.len(), 2);
        assert_eq!(get_node.params[0].value, "hello world");

        let form_node = parse_curl_to_node(
            "curl https://api.example.com/upload -F 'name=alice' --form='file=@/tmp/a.png'",
            None,
        )
        .unwrap();
        assert_eq!(form_node.method_str(), "POST");
        assert_eq!(form_node.body_type_str(), "form-data");
        assert_eq!(form_node.form_params.len(), 2);
        assert_eq!(form_node.form_params[1].value, "@/tmp/a.png");

        let json_node = parse_curl_to_node(
            r#"curl https://api.example.com/items --json='{"x":1}'"#,
            None,
        )
        .unwrap();
        assert_eq!(json_node.method_str(), "POST");
        assert_eq!(json_node.body_type_str(), "json");
        assert!(
            json_node
                .headers
                .iter()
                .any(|h| h.key == "Content-Type" && h.value == "application/json")
        );
        assert!(
            json_node
                .headers
                .iter()
                .any(|h| h.key == "Accept" && h.value == "application/json")
        );
    }

    #[test]
    fn url_params_roundtrip_preserves_template_vars_encoding_and_fragment() {
        let (base, params) =
            split_url_query("{{baseUrl}}/users?role=admin&q=hello+world%26more#sec1");
        assert_eq!(base, "{{baseUrl}}/users");
        assert_eq!(params.len(), 2);
        assert_eq!(params[1].value, "hello world&more");
        let rebuilt = rebuild_url_with_params("{{baseUrl}}/users?old=1#sec1", &params);
        assert_eq!(
            rebuilt,
            "{{baseUrl}}/users?role=admin&q=hello%20world%26more#sec1"
        );
    }
}

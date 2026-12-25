//! Pure Rust developer crypto/encoding utilities (JWT decode, Base64, URL encode/decode, JSON unescape, JSON5 comment strip).

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(B64_TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let clean: String = input
        .trim()
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            other => other,
        })
        .collect();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    if clean.len() % 4 == 1 {
        return Err("无效 Base64 长度".to_string());
    }
    let pad = (4 - (clean.len() % 4)) % 4;
    let padded = format!("{clean}{}", "=".repeat(pad));
    let bytes = padded.as_bytes();

    if let Some(first_eq) = bytes.iter().position(|&b| b == b'=') {
        if first_eq < bytes.len() - 2 || !bytes[first_eq..].iter().all(|&b| b == b'=') {
            return Err("无效 Base64 填充位置".to_string());
        }
    }

    let mut out = Vec::with_capacity(padded.len() * 3 / 4);
    let val = |b: u8| -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };

    for chunk in bytes.as_chunks::<4>().0 {
        let a = val(chunk[0]).ok_or_else(|| "无效 Base64 字符".to_string())?;
        let b = val(chunk[1]).ok_or_else(|| "无效 Base64 字符".to_string())?;
        let c = if chunk[2] == b'=' {
            0
        } else {
            val(chunk[2]).ok_or_else(|| "无效 Base64 字符".to_string())?
        };
        let d = if chunk[3] == b'=' {
            0
        } else {
            val(chunk[3]).ok_or_else(|| "无效 Base64 字符".to_string())?
        };
        let triple = (a << 18) | (b << 12) | (c << 6) | d;
        out.push(((triple >> 16) & 0xFF) as u8);
        if chunk[2] != b'=' {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if chunk[3] != b'=' {
            out.push((triple & 0xFF) as u8);
        }
    }
    Ok(out)
}

/// Percent-encode a string per RFC 3986 (leaving unreserved `A-Z a-z 0-9 - _ . ~` intact).
pub fn url_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

/// Decode a percent-encoded (and `+`-for-space) URL component into UTF-8.
pub fn url_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;

    let hex_val = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };

    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err("无效 URL 编码: `%` 后缺少两位十六进制字符".to_string());
                }
                let hi = hex_val(bytes[i + 1])
                    .ok_or_else(|| "无效 URL 编码: 非法十六进制字符".to_string())?;
                let lo = hex_val(bytes[i + 2])
                    .ok_or_else(|| "无效 URL 编码: 非法十六进制字符".to_string())?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "URL 解码结果不是有效 UTF-8".to_string())
}

/// Decode a JWT token (with or without `Bearer ` prefix) into pretty Header + Payload JSON.
pub fn decode_jwt(raw: &str) -> Result<(String, String), String> {
    let token = raw
        .trim()
        .strip_prefix("Bearer ")
        .or_else(|| raw.trim().strip_prefix("bearer "))
        .unwrap_or(raw.trim())
        .trim();
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() < 2 {
        return Err("不是有效的 JWT（需要至少两段以 `.` 分隔的 Base64Url）".to_string());
    }
    let h_bytes = base64_decode(parts[0])?;
    let p_bytes = base64_decode(parts[1])?;
    let h_str = String::from_utf8(h_bytes).map_err(|_| "JWT Header 不是有效 UTF-8".to_string())?;
    let p_str = String::from_utf8(p_bytes).map_err(|_| "JWT Payload 不是有效 UTF-8".to_string())?;
    let h_pretty = serde_json::from_str::<serde_json::Value>(&h_str)
        .ok()
        .and_then(|v| serde_json::to_string_pretty(&v).ok())
        .unwrap_or(h_str);
    let p_pretty = serde_json::from_str::<serde_json::Value>(&p_str)
        .ok()
        .and_then(|v| serde_json::to_string_pretty(&v).ok())
        .unwrap_or(p_str);
    Ok((h_pretty, p_pretty))
}

/// Strip `//` line comments and `/* ... */` block comments from JSON5/JSONC while preserving strings.
pub fn strip_json_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut in_str = false;
    let mut escaped = false;

    while i < chars.len() {
        let ch = chars[i];
        if in_str {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_str = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// Unescape nested JSON strings (e.g. `"{\"a\":1}"` or `{\"a\":\"hi\\n\\u4e2d\"}` -> pretty JSON).
pub fn unescape_json_string(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("输入为空".to_string());
    }
    if let Ok(inner) = serde_json::from_str::<String>(trimmed) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&inner)
            && let Ok(pretty) = serde_json::to_string_pretty(&val)
        {
            return Ok(pretty);
        }
        return Ok(inner);
    }
    if let Ok(inner) = serde_json::from_str::<String>(&format!("\"{trimmed}\"")) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&inner)
            && let Ok(pretty) = serde_json::to_string_pretty(&val)
        {
            return Ok(pretty);
        }
        if inner != trimmed {
            return Ok(inner);
        }
    }
    Err("未检测到可反转义的 JSON 字符串".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_json5_comments_safely() {
        let src = "{\n  // url comment\n  \"url\": \"https://a.com//keep\", /* block */\n  \"ok\": true\n}";
        let clean = strip_json_comments(src);
        let parsed: serde_json::Value = serde_json::from_str(&clean).expect("valid json");
        assert_eq!(parsed["url"], "https://a.com//keep");
        assert_eq!(parsed["ok"], true);
    }

    #[test]
    fn decodes_jwt_payload() {
        let header = base64_encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let payload = base64_encode(br#"{"sub":"12345","name":"WePost"}"#);
        let jwt = format!("Bearer {header}.{payload}.sig");
        let (h, p) = decode_jwt(&jwt).expect("decode jwt");
        assert!(h.contains("HS256"));
        assert!(p.contains("WePost"));
    }

    #[test]
    fn base64_decode_rejects_invalid_length_and_misplaced_padding() {
        assert_eq!(base64_decode("YWJj").unwrap(), b"abc");
        assert_eq!(base64_decode("YQ").unwrap(), b"a");
        assert!(base64_decode("a").is_err());
        assert!(base64_decode("abcde").is_err());
        assert!(base64_decode("ab=c").is_err());
        assert!(base64_decode("a=bc").is_err());
        assert!(base64_decode("YW==YWJj").is_err());
        assert!(base64_decode("a=").is_err());
    }

    #[test]
    fn url_encode_and_decode_roundtrip() {
        let orig = "hello world & 中文=100% + a/b";
        let enc = url_encode(orig);
        assert_eq!(
            enc,
            "hello%20world%20%26%20%E4%B8%AD%E6%96%87%3D100%25%20%2B%20a%2Fb"
        );
        assert_eq!(url_decode(&enc).unwrap(), orig);
        assert_eq!(url_decode("foo+bar").unwrap(), "foo bar");
        assert!(url_decode("%ZZ").is_err());
        assert!(url_decode("abc%2").is_err());
    }

    #[test]
    fn unescape_json_string_handles_unquoted_escapes_and_unicode() {
        let unquoted = r#"{\"msg\":\"hi\\n\\t\\u4e2d\",\"quoted\":\"\\\"ok\\\"\"}"#;
        let out = unescape_json_string(unquoted).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["msg"], "hi\n\t中");
        assert_eq!(parsed["quoted"], "\"ok\"");

        let quoted = r#""{\"a\":1,\"b\":\"x\\ty\"}""#;
        let out2 = unescape_json_string(quoted).unwrap();
        let parsed2: serde_json::Value = serde_json::from_str(&out2).unwrap();
        assert_eq!(parsed2["a"], 1);
        assert_eq!(parsed2["b"], "x\ty");
    }
}

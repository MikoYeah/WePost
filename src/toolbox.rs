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

    if let Some(first_eq) = bytes.iter().position(|&b| b == b'=')
        && (first_eq < bytes.len() - 2 || !bytes[first_eq..].iter().all(|&b| b == b'='))
    {
        return Err("无效 Base64 填充位置".to_string());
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

/// Decode a JWT token (case-insensitive `Bearer ` prefix) into pretty Header + Payload JSON
/// with automatic human-readable `exp` expiry status annotation.
pub fn decode_jwt(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim();
    let token = if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
        trimmed[7..].trim()
    } else {
        trimmed
    };
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 && parts.len() != 2 {
        return Err(
            "不是有效的 JWT（应为 3 段 Header.Payload.Signature Base64Url 格式）".to_string(),
        );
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

/// Verify an HS256 JWT signature in constant time.
pub fn verify_jwt_hs256(raw: &str, secret: &str) -> Result<bool, String> {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    let trimmed = raw.trim();
    let token = if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
        trimmed[7..].trim()
    } else {
        trimmed
    };
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return Err("不是完整的 3 段式 JWT".to_string());
    }
    let sig = base64_decode(parts[2])?;
    let signing_input = format!("{}.{}", parts[0], parts[1]);
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret.as_bytes())
        .map_err(|e| format!("初始化 HMAC 失败: {e}"))?;
    mac.update(signing_input.as_bytes());
    Ok(mac.verify_slice(&sig).is_ok())
}

/// Compute MD5 / SHA-256 / HMAC-SHA256 / Hex / UUID / Timestamp conversions for the Developer Toolbox.
pub fn hash_md5_hex(input: &str) -> String {
    use md5::{Digest, Md5};
    hex::encode(Md5::digest(input.as_bytes()))
}

pub fn hash_sha256_hex(input: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(input.as_bytes()))
}

pub fn hmac_sha256_hex(secret: &str, msg: &str) -> String {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    let Ok(mut mac) = <Hmac<Sha256> as Mac>::new_from_slice(secret.as_bytes()) else {
        return String::new();
    };
    mac.update(msg.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

pub fn hex_encode_str(input: &str) -> String {
    hex::encode(input.as_bytes())
}

pub fn hex_decode_str(input: &str) -> Result<String, String> {
    let clean: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = hex::decode(&clean).map_err(|e| format!("无效 Hex 字符串: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "Hex 解码结果不是有效 UTF-8".to_string())
}

pub fn generate_uuid_v4() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Convert Unix seconds/milliseconds to UTC ISO-8601 string (pure Rust civil calendar).
pub fn unix_timestamp_to_iso8601(ts: i64) -> String {
    let (secs, ms) = if ts.abs() >= 100_000_000_000 {
        (ts.div_euclid(1000), ts.rem_euclid(1000))
    } else {
        (ts, 0)
    };
    let days = secs.div_euclid(86_400);
    let day_secs = secs.rem_euclid(86_400);
    let h = day_secs / 3600;
    let m = (day_secs % 3600) / 60;
    let s = day_secs % 60;
    // Howard Hinnant's civil_from_days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if mo <= 2 { 1 } else { 0 };
    if ms > 0 {
        format!("{year:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}.{ms:03}Z")
    } else {
        format!("{year:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
    }
}

/// Strip `//` line comments and `/* ... */` block comments from JSON5/JSONC while preserving both `"` and `'` strings.
pub fn strip_json_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut in_quote: Option<char> = None;
    let mut escaped = false;

    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = in_quote {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            in_quote = Some(ch);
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
    strip_json_trailing_commas(&out)
}

/// Strip trailing commas before `}` or `]` outside JSON string literals (JSON5 compatibility).
pub fn strip_json_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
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
        if ch == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && matches!(chars[j], '}' | ']') {
                i += 1;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// Compute SHA-512 hex digest.
pub fn sha512_hex(input: &str) -> String {
    use sha2::{Digest, Sha512};
    hex::encode(Sha512::digest(input.as_bytes()))
}

/// Compute HMAC-SHA512 hex digest.
pub fn hmac_sha512_hex(key: &str, msg: &str) -> String {
    use hmac::{Hmac, Mac};
    use sha2::Sha512;
    type HmacSha512 = Hmac<Sha512>;
    let mut mac = <HmacSha512 as Mac>::new_from_slice(key.as_bytes()).expect("HMAC key");
    mac.update(msg.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Encrypt bytes using GM/T 0002-2012 SM4-ECB with PKCS#7 padding.
pub fn sm4_encrypt_ecb_pkcs7(plaintext: &[u8], key: &[u8; 16]) -> Vec<u8> {
    use sm4::Sm4;
    use sm4::cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray};

    let cipher = Sm4::new(GenericArray::from_slice(key));
    let pad_len = 16 - (plaintext.len() % 16);
    let mut buf = Vec::with_capacity(plaintext.len() + pad_len);
    buf.extend_from_slice(plaintext);
    buf.resize(plaintext.len() + pad_len, pad_len as u8);

    for chunk in buf.chunks_exact_mut(16) {
        cipher.encrypt_block(GenericArray::from_mut_slice(chunk));
    }
    buf
}

/// Encrypt a UTF-8 string using SM4-ECB-PKCS7 with a 32-char hex key, returning lowercase hex.
pub fn sm4_encrypt_ecb_hex(plaintext: &str, key_hex: &str) -> String {
    let trimmed = key_hex.trim();
    let Ok(key_bytes) = hex::decode(trimmed) else {
        return String::new();
    };
    let Ok(key_arr): Result<[u8; 16], _> = key_bytes.try_into() else {
        return String::new();
    };
    hex::encode(sm4_encrypt_ecb_pkcs7(plaintext.as_bytes(), &key_arr))
}

/// Encrypt plaintext in OTT + EvpKDF + SM4-ECB OpenSSL format with a caller-supplied 8-byte salt.
pub fn oa_sm4_encrypt_with_salt(
    plaintext: &str,
    ott_id: &str,
    ott_token: &str,
    salt: [u8; 8],
) -> String {
    use md5::{Digest, Md5};

    if ott_id.trim().is_empty() || ott_token.is_empty() {
        return String::new();
    }
    let key_hex = hash_md5_hex(ott_token);
    let mut hasher = Md5::new();
    hasher.update(key_hex.as_bytes());
    hasher.update(salt);
    let derived: [u8; 16] = hasher.finalize().into();

    let pwd_md5 = hash_md5_hex(plaintext);
    let ciphertext = sm4_encrypt_ecb_pkcs7(pwd_md5.as_bytes(), &derived);

    let mut openssl_blob = Vec::with_capacity(16 + ciphertext.len());
    openssl_blob.extend_from_slice(b"Salted__");
    openssl_blob.extend_from_slice(&salt);
    openssl_blob.extend_from_slice(&ciphertext);

    format!("{}*{}", base64_encode(&openssl_blob), ott_id.trim())
}

/// Encrypt plaintext in OTT + EvpKDF + SM4-ECB OpenSSL format with a random 8-byte salt.
pub fn oa_sm4_encrypt(plaintext: &str, ott_id: &str, ott_token: &str) -> String {
    let raw = uuid::Uuid::new_v4();
    let mut salt = [0u8; 8];
    salt.copy_from_slice(&raw.as_bytes()[..8]);
    oa_sm4_encrypt_with_salt(plaintext, ott_id, ott_token, salt)
}

/// Decode a JWT and also return a human-readable `exp` expiry status line if present.
pub fn decode_jwt_with_status(raw: &str) -> Result<(String, String, Option<String>), String> {
    let (h, p) = decode_jwt(raw)?;
    let status = crate::security::check_jwt_expiry(raw).map(|st| match st {
        crate::security::JwtExpiryStatus::ValidMinutes(m) => {
            if m >= 60 {
                format!("有效 · 剩余约 {} 小时 {} 分钟", m / 60, m % 60)
            } else {
                format!("有效 · 剩余约 {m} 分钟")
            }
        }
        crate::security::JwtExpiryStatus::ExpiredMinutes(m) => {
            if m >= 60 {
                format!("已过期 · 过期约 {} 小时 {} 分钟", m / 60, m % 60)
            } else {
                format!("已过期 · 过期约 {m} 分钟")
            }
        }
    });
    Ok((h, p, status))
}

/// Compute IEEE 802.3 CRC32 hex digest (8 lowercase hex chars).
pub fn crc32_hex(input: &[u8]) -> String {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in input {
        crc ^= b as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    format!("{:08x}", !crc)
}

/// Generate a time-ordered UUID v7 string (RFC 9562) using current Unix millisecond timestamp + CSPRNG.
pub fn generate_uuid_v7() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut bytes = *uuid::Uuid::new_v4().as_bytes();
    bytes[0] = ((ms >> 40) & 0xFF) as u8;
    bytes[1] = ((ms >> 32) & 0xFF) as u8;
    bytes[2] = ((ms >> 24) & 0xFF) as u8;
    bytes[3] = ((ms >> 16) & 0xFF) as u8;
    bytes[4] = ((ms >> 8) & 0xFF) as u8;
    bytes[5] = (ms & 0xFF) as u8;
    bytes[6] = (bytes[6] & 0x0F) | 0x70; // version 7
    bytes[8] = (bytes[8] & 0x3F) | 0x80; // variant 10xx
    uuid::Uuid::from_bytes(bytes).to_string()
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

/// Quick numeric array statistics for JSONPath results (`count`, `sum`, `avg`, `min`, `max`, `p50`, `p95`) (#297).
#[derive(Debug, Clone, PartialEq)]
pub struct NumericStats {
    pub count: usize,
    pub sum: f64,
    pub avg: f64,
    pub min: f64,
    pub max: f64,
    pub p50: f64,
    pub p95: f64,
}

pub fn compute_numeric_stats(values: &[f64]) -> Option<NumericStats> {
    if values.is_empty() {
        return None;
    }
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(|a, b| a.total_cmp(b));
    let count = sorted.len();
    let sum: f64 = sorted.iter().sum();
    let avg = sum / (count as f64);
    let p50 = sorted[(count - 1) / 2];
    let p95 = sorted[(((count as f64) * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(count - 1)];
    Some(NumericStats {
        count,
        sum,
        avg,
        min: sorted[0],
        max: sorted[count - 1],
        p50,
        p95,
    })
}

/// Explain a 5-field or 6-field Cron expression in concise Chinese (#296).
pub fn explain_cron_expression(expr: &str) -> Result<String, String> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 && parts.len() != 6 {
        return Err(
            "Cron 表达式必须包含 5 段（分 时 日 月 周）或 6 段（秒 分 时 日 月 周）".to_string(),
        );
    }
    let (sec, min, hour, dom, mon, dow) = if parts.len() == 6 {
        (
            Some(parts[0]),
            parts[1],
            parts[2],
            parts[3],
            parts[4],
            parts[5],
        )
    } else {
        (None, parts[0], parts[1], parts[2], parts[3], parts[4])
    };
    let mut desc = Vec::new();
    if let Some(s) = sec {
        desc.push(format!("秒={s}"));
    }
    desc.push(format!("分={min}"));
    desc.push(format!("时={hour}"));
    desc.push(format!("日={dom}"));
    desc.push(format!("月={mon}"));
    desc.push(format!("周={dow}"));
    Ok(format!("定时规则：{}", desc.join(" · ")))
}

/// Unified fuzzy matcher returning `(score, matched_char_indices)` for Command Palette & Sidebar (#300).
pub fn fuzzy_score_and_positions(haystack: &str, needle: &str) -> Option<(i32, Vec<usize>)> {
    let n_chars: Vec<char> = needle.trim().to_lowercase().chars().collect();
    if n_chars.is_empty() {
        return Some((0, Vec::new()));
    }
    let h_chars: Vec<char> = haystack.to_lowercase().chars().collect();
    let mut positions = Vec::with_capacity(n_chars.len());
    let mut score = 0i32;
    let mut hi = 0usize;
    let mut prev_pos: Option<usize> = None;
    for nc in n_chars {
        let mut found = None;
        while hi < h_chars.len() {
            if h_chars[hi] == nc {
                found = Some(hi);
                hi += 1;
                break;
            }
            hi += 1;
        }
        let pos = found?;
        if pos == 0 {
            score += 10;
        } else if prev_pos == Some(pos - 1) {
            score += 8;
        } else {
            score += 2;
        }
        positions.push(pos);
        prev_pos = Some(pos);
    }
    Some((score, positions))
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

use crate::model::WorkspaceRecord;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct SecretFinding {
    pub req_name: String,
    #[allow(dead_code)]
    pub location: String,
    pub kind: &'static str,
    #[allow(dead_code)]
    pub preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JwtExpiryStatus {
    ValidMinutes(i64),
    ExpiredMinutes(i64),
}

/// Inspect a JWT (with or without leading `Bearer `) and check its `exp` claim against current time.
pub fn check_jwt_expiry(raw: &str) -> Option<JwtExpiryStatus> {
    let tok = raw.trim().strip_prefix("Bearer ").unwrap_or(raw.trim());
    let parts: Vec<&str> = tok.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let payload_bytes = base64url_decode(parts[1])?;
    let val: serde_json::Value = serde_json::from_slice(&payload_bytes).ok()?;
    let exp = val.get("exp")?.as_i64()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    let diff_mins = (exp - now) / 60;
    if exp >= now {
        Some(JwtExpiryStatus::ValidMinutes(diff_mins.max(1)))
    } else {
        Some(JwtExpiryStatus::ExpiredMinutes((-diff_mins).max(1)))
    }
}

fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let mut s = input.replace('-', "+").replace('_', "/");
    while !s.len().is_multiple_of(4) {
        s.push('=');
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in s.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

/// Scan a workspace for hardcoded secrets (Bearer JWTs, API keys `sk-...`, passwords) before sharing/exporting.
pub fn scan_workspace_secrets(ws: &WorkspaceRecord) -> Vec<SecretFinding> {
    let mut findings = Vec::new();
    for node in &ws.nodes {
        if !node.is_request() {
            continue;
        }
        if let Some(auth) = &node.auth {
            if let Some(tok) = &auth.token {
                let t = tok.trim();
                if !t.is_empty() && !t.contains("{{") && t.len() >= 16 {
                    findings.push(SecretFinding {
                        req_name: node.name.clone(),
                        location: "Auth · Bearer Token".to_string(),
                        kind: "硬编码 Bearer Token",
                        preview: mask_secret(t),
                    });
                }
            }
            if let Some(pw) = &auth.password {
                let p = pw.trim();
                if !p.is_empty() && !p.contains("{{") {
                    findings.push(SecretFinding {
                        req_name: node.name.clone(),
                        location: "Auth · Basic Password".to_string(),
                        kind: "硬编码密码",
                        preview: mask_secret(p),
                    });
                }
            }
        }
        for h in &node.headers {
            let v = h.value.trim();
            if v.is_empty() || v.contains("{{") {
                continue;
            }
            if h.key.eq_ignore_ascii_case("authorization") && v.len() >= 16 {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: format!("Header · {}", h.key),
                    kind: "硬编码 Authorization 头",
                    preview: mask_secret(v),
                });
            } else if v.starts_with("sk-") && v.len() >= 20 {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: format!("Header · {}", h.key),
                    kind: "疑似 OpenAI/API Key",
                    preview: mask_secret(v),
                });
            }
        }
        let body = node.body_str();
        if body.contains("sk-") && !body.contains("{{") {
            findings.push(SecretFinding {
                req_name: node.name.clone(),
                location: "Request Body".to_string(),
                kind: "Body 中包含疑似 API Key (sk-...)",
                preview: "sk-****".to_string(),
            });
        }
    }
    findings
}

fn mask_secret(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= 8 {
        "••••••".to_string()
    } else {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}••••{tail}")
    }
}

/// Generate a W3C `traceparent` header value (`00-<32hex>-<16hex>-01`).
pub fn generate_traceparent() -> String {
    let u1 = uuid::Uuid::new_v4().simple().to_string();
    let u2 = uuid::Uuid::new_v4().simple().to_string();
    format!("00-{}-{}-01", u1, &u2[..16])
}

/// Audit an HTTP response for accidental sensitive data leaks (stack traces, plaintext passwords).
pub fn audit_response_leaks(body: &str) -> Vec<&'static str> {
    let mut warnings = Vec::new();
    let sample = if body.len() > 32_768 {
        &body[..32_768]
    } else {
        body
    };
    if sample.contains("java.lang.") && sample.contains("Exception")
        || sample.contains("Traceback (most recent call last)")
        || sample.contains("at com.") && sample.contains(".java:")
    {
        warnings.push("疑似泄露服务端内部异常堆栈");
    }
    if sample.contains("\"password\"") || sample.contains("\"passwd\"") {
        warnings.push("响应体包含 password 字段，请确认已脱敏");
    }
    warnings
}

/// Run a quick local environment health check (Java, grpcurl, data dir).
pub fn run_doctor_check(data_dir: &std::path::Path, plugin_count: usize) -> String {
    let java_ok = std::process::Command::new("java")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    let grpcurl_ok = std::process::Command::new("grpcurl")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    format!(
        "Java: {} · grpcurl: {} · 插件: {} 个 · 数据目录: {}",
        if java_ok { "✓" } else { "未安装" },
        if grpcurl_ok { "✓" } else { "未安装" },
        plugin_count,
        data_dir.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audits_stack_traces_and_password_leaks() {
        let w1 = audit_response_leaks("java.lang.NullPointerException\n\tat com.demo.Foo.bar(Foo.java:12)");
        assert!(!w1.is_empty());
        let w2 = audit_response_leaks("{\"user\":\"a\",\"password\":\"123456\"}");
        assert!(!w2.is_empty());
        assert!(audit_response_leaks("{\"code\":0,\"msg\":\"ok\"}").is_empty());
    }

    #[test]
    fn generates_valid_w3c_traceparent() {
        let tp = generate_traceparent();
        let parts: Vec<&str> = tp.split('-').collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], "00");
        assert_eq!(parts[1].len(), 32);
        assert_eq!(parts[2].len(), 16);
        assert_eq!(parts[3], "01");
    }

    #[test]
    fn detects_expired_jwt() {
        // header: {"alg":"HS256","typ":"JWT"}, payload: {"sub":"123","exp":1000000000}
        let tok = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjMiLCJleHAiOjEwMDAwMDAwMDB9.sig";
        assert!(matches!(
            check_jwt_expiry(tok),
            Some(JwtExpiryStatus::ExpiredMinutes(_))
        ));
    }
}

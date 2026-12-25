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

/// Inspect a JWT (with or without leading `Bearer `, case-insensitive) and check its `exp` claim against current time.
pub fn check_jwt_expiry(raw: &str) -> Option<JwtExpiryStatus> {
    let trimmed = raw.trim();
    let tok = if trimmed.to_ascii_lowercase().starts_with("bearer ") {
        trimmed[7..].trim()
    } else {
        trimmed
    };
    let parts: Vec<&str> = tok.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let payload_bytes = base64url_decode(parts[1])?;
    let val: serde_json::Value = serde_json::from_slice(&payload_bytes).ok()?;
    let exp_val = val.get("exp")?;
    let exp = exp_val
        .as_i64()
        .or_else(|| exp_val.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))?;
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
    let clean = input.trim().trim_end_matches('=');
    if clean.is_empty() || clean.len() % 4 == 1 {
        return None;
    }
    let mut s = clean.replace('-', "+").replace('_', "/");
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

/// Returns true only when the entire value is a single `{{...}}` template placeholder.
fn is_pure_placeholder(value: &str) -> bool {
    let t = value.trim();
    if let Some(inner) = t.strip_prefix("{{").and_then(|s| s.strip_suffix("}}")) {
        !inner.is_empty() && !inner.contains("{{") && !inner.contains("}}")
    } else {
        false
    }
}

/// Returns true for pure placeholders or `Bearer {{...}}` / `Basic {{...}}`.
fn is_auth_placeholder(value: &str) -> bool {
    let t = value.trim();
    if is_pure_placeholder(t) {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("bearer ") {
        return is_pure_placeholder(&t[7..]);
    }
    if lower.starts_with("basic ") {
        return is_pure_placeholder(&t[6..]);
    }
    false
}

fn is_token_boundary_before(text: &str, idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    text[..idx]
        .chars()
        .next_back()
        .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_')
}

fn take_token_chars(s: &str, pred: impl Fn(char) -> bool) -> &str {
    let end = s
        .char_indices()
        .find(|(_, c)| !pred(*c))
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    &s[..end]
}

fn find_pattern_matches(text: &str) -> Vec<(&'static str, String)> {
    let mut hits = Vec::new();
    if is_pure_placeholder(text) {
        return hits;
    }

    // 1. OpenAI / Stripe style `sk-...`
    for (idx, _) in text.match_indices("sk-") {
        if !is_token_boundary_before(text, idx) {
            continue;
        }
        let tok = take_token_chars(&text[idx..], |c| {
            c.is_ascii_alphanumeric() || c == '-' || c == '_'
        });
        if tok.len() >= 12 {
            hits.push(("疑似 OpenAI/API Key (sk-...)", mask_secret(tok)));
            break;
        }
    }

    // 2. GitHub personal access token `ghp_...`
    for (idx, _) in text.match_indices("ghp_") {
        if !is_token_boundary_before(text, idx) {
            continue;
        }
        let tok = take_token_chars(&text[idx..], |c| c.is_ascii_alphanumeric() || c == '_');
        if tok.len() >= 14 {
            hits.push(("疑似 GitHub Token (ghp_...)", mask_secret(tok)));
            break;
        }
    }

    // 3. AWS Access Key ID `AKIA...`
    for (idx, _) in text.match_indices("AKIA") {
        if !is_token_boundary_before(text, idx) {
            continue;
        }
        let tok = take_token_chars(&text[idx..], |c| c.is_ascii_uppercase() || c.is_ascii_digit());
        if tok.len() >= 16 {
            hits.push(("疑似 AWS Access Key (AKIA...)", mask_secret(tok)));
            break;
        }
    }

    // 4. JWT (`eyJ...` with 3 base64url segments)
    for (idx, _) in text.match_indices("eyJ") {
        if !is_token_boundary_before(text, idx) {
            continue;
        }
        let tok = take_token_chars(&text[idx..], |c| {
            c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'
        });
        let segs: Vec<&str> = tok.split('.').collect();
        if segs.len() == 3
            && segs[0].len() >= 6
            && segs[1].len() >= 6
            && !segs[2].is_empty()
        {
            hits.push(("疑似硬编码 JWT (eyJ...)", mask_secret(tok)));
            break;
        }
    }

    // 5. PEM private key / certificate block
    if text.contains("-----BEGIN ") {
        hits.push(("疑似硬编码 PEM 密钥/证书", "-----BEGIN ••••".to_string()));
    }

    hits
}

/// Scan a workspace for hardcoded secrets (Bearer JWTs, API keys, passwords, PEM keys, envs, scripts) before sharing/exporting.
pub fn scan_workspace_secrets(ws: &WorkspaceRecord) -> Vec<SecretFinding> {
    let mut findings = Vec::new();

    // Scan workspace environment variables
    for env in &ws.envs {
        for (k, v) in &env.vars {
            let trimmed = v.trim();
            if trimmed.is_empty() || is_pure_placeholder(trimmed) {
                continue;
            }
            if crate::vault::is_sensitive_env_key(k) {
                findings.push(SecretFinding {
                    req_name: format!("Env · {}", env.name),
                    location: format!("Environment · {k}"),
                    kind: "环境变量中的明文敏感凭据",
                    preview: mask_secret(trimmed),
                });
            } else {
                for (kind, preview) in find_pattern_matches(trimmed) {
                    findings.push(SecretFinding {
                        req_name: format!("Env · {}", env.name),
                        location: format!("Environment · {k}"),
                        kind,
                        preview,
                    });
                }
            }
        }
    }

    for node in &ws.nodes {
        if !node.is_request() {
            continue;
        }
        if let Some(auth) = &node.auth {
            if let Some(tok) = &auth.token {
                let t = tok.trim();
                if !t.is_empty() && !is_auth_placeholder(t) && t.len() >= 16 {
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
                if !p.is_empty() && !is_pure_placeholder(p) {
                    findings.push(SecretFinding {
                        req_name: node.name.clone(),
                        location: "Auth · Basic Password".to_string(),
                        kind: "硬编码密码",
                        preview: mask_secret(p),
                    });
                }
            }
            if let Some(api_val) = &auth.api_key_value {
                let v = api_val.trim();
                if !v.is_empty() && !is_pure_placeholder(v) {
                    findings.push(SecretFinding {
                        req_name: node.name.clone(),
                        location: "Auth · API Key".to_string(),
                        kind: "硬编码 API Key",
                        preview: mask_secret(v),
                    });
                }
            }
            if let Some(secret) = &auth.oauth2_client_secret {
                let s = secret.trim();
                if !s.is_empty() && !is_pure_placeholder(s) {
                    findings.push(SecretFinding {
                        req_name: node.name.clone(),
                        location: "Auth · OAuth2 Client Secret".to_string(),
                        kind: "硬编码 OAuth2 Client Secret",
                        preview: mask_secret(s),
                    });
                }
            }
        }

        for h in &node.headers {
            let v = h.value.trim();
            if v.is_empty() || is_auth_placeholder(v) {
                continue;
            }
            if h.key.eq_ignore_ascii_case("authorization") && v.len() >= 16 {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: format!("Header · {}", h.key),
                    kind: "硬编码 Authorization 头",
                    preview: mask_secret(v),
                });
            } else if crate::vault::is_sensitive_header_name(&h.key) && v.len() >= 8 {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: format!("Header · {}", h.key),
                    kind: "硬编码敏感请求头",
                    preview: mask_secret(v),
                });
            } else {
                for (kind, preview) in find_pattern_matches(v) {
                    findings.push(SecretFinding {
                        req_name: node.name.clone(),
                        location: format!("Header · {}", h.key),
                        kind,
                        preview,
                    });
                }
            }
        }

        for p in &node.params {
            let v = p.value.trim();
            if v.is_empty() || is_pure_placeholder(v) {
                continue;
            }
            if crate::vault::is_sensitive_env_key(&p.key) {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: format!("Query Param · {}", p.key),
                    kind: "Query 参数包含敏感凭据",
                    preview: mask_secret(v),
                });
            } else {
                for (kind, preview) in find_pattern_matches(v) {
                    findings.push(SecretFinding {
                        req_name: node.name.clone(),
                        location: format!("Query Param · {}", p.key),
                        kind,
                        preview,
                    });
                }
            }
        }

        for fp in &node.form_params {
            let v = fp.value.trim();
            if v.is_empty() || is_pure_placeholder(v) {
                continue;
            }
            if crate::vault::is_sensitive_env_key(&fp.key) {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: format!("Form Param · {}", fp.key),
                    kind: "Form 参数包含敏感凭据",
                    preview: mask_secret(v),
                });
            } else {
                for (kind, preview) in find_pattern_matches(v) {
                    findings.push(SecretFinding {
                        req_name: node.name.clone(),
                        location: format!("Form Param · {}", fp.key),
                        kind,
                        preview,
                    });
                }
            }
        }

        let body = node.body_str();
        if !body.trim().is_empty() {
            for (kind, preview) in find_pattern_matches(body) {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: "Request Body".to_string(),
                    kind,
                    preview,
                });
            }
        }

        if let Some(pre) = node.pre_script.as_deref() {
            for (kind, preview) in find_pattern_matches(pre) {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: "Pre-request Script".to_string(),
                    kind,
                    preview,
                });
            }
        }

        if let Some(post) = node.post_script.as_deref() {
            for (kind, preview) in find_pattern_matches(post) {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: "Post-response Script".to_string(),
                    kind,
                    preview,
                });
            }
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
    let mut end = body.len().min(32_768);
    while end > 0 && !body.is_char_boundary(end) {
        end -= 1;
    }
    let sample = &body[..end];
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
    use crate::model::{AuthConfig, EnvConfig, KVItem, TreeNode};
    use std::collections::HashMap;

    #[test]
    fn audits_stack_traces_and_password_leaks() {
        let w1 = audit_response_leaks(
            "java.lang.NullPointerException\n\tat com.demo.Foo.bar(Foo.java:12)",
        );
        assert!(!w1.is_empty());
        let w2 = audit_response_leaks("{\"user\":\"a\",\"password\":\"123456\"}");
        assert!(!w2.is_empty());
        assert!(audit_response_leaks("{\"code\":0,\"msg\":\"ok\"}").is_empty());
    }

    #[test]
    fn audits_over_32kb_chinese_utf8_without_panic() {
        // Each '中' is 3 bytes; 12_000 chars = 36_000 bytes, and 32_768 % 3 == 2 (not a char boundary)
        let chinese = "中".repeat(12_000);
        assert!(!chinese.is_char_boundary(32_768));
        assert!(audit_response_leaks(&chinese).is_empty());

        let with_leak = format!("{{\"password\":\"abc\"}}{chinese}");
        assert!(!audit_response_leaks(&with_leak).is_empty());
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
    fn detects_expired_jwt_case_insensitive_bearer_and_float_exp() {
        // header: {"alg":"HS256","typ":"JWT"}, payload: {"sub":"123","exp":1000000000}
        let tok = "bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjMiLCJleHAiOjEwMDAwMDAwMDB9.sig";
        assert!(matches!(
            check_jwt_expiry(tok),
            Some(JwtExpiryStatus::ExpiredMinutes(_))
        ));

        // payload: {"exp":1000000000.5} -> base64url: eyJleHAiOjEwMDAwMDAwMDAuNX0
        let float_tok = "BEARER eyJhbGciOiJIUzI1NiJ9.eyJleHAiOjEwMDAwMDAwMDAuNX0.sig";
        assert!(matches!(
            check_jwt_expiry(float_tok),
            Some(JwtExpiryStatus::ExpiredMinutes(_))
        ));

        // Invalid base64url length % 4 == 1 must be rejected
        assert!(base64url_decode("abcde").is_none());
    }

    #[test]
    fn scans_expanded_workspace_secret_locations_and_patterns() {
        let mut env_vars = HashMap::new();
        env_vars.insert("api_token".into(), "real-secret-token-123".into());
        env_vars.insert("placeholder_token".into(), "{{otherVar}}".into());

        let req = TreeNode {
            id: "r1".into(),
            name: "Secret Test".into(),
            node_type: "request".into(),
            parent_id: None,
            method: Some("POST".into()),
            url: Some("https://api.example.com".into()),
            headers: vec![KVItem {
                id: "h1".into(),
                key: "Authorization".into(),
                value: "Bearer {{envToken}}".into(),
                enabled: true,
                description: None,
            }],
            params: vec![KVItem {
                id: "p1".into(),
                key: "access_key".into(),
                value: "AKIAIOSFODNN7EXAMPLE".into(),
                enabled: true,
                description: None,
            }],
            body: Some(r#"{"url":"{{baseUrl}}","key":"sk-live1234567890abcdef"}"#.into()),
            body_type: Some("json".into()),
            form_params: vec![KVItem {
                id: "f1".into(),
                key: "client_secret".into(),
                value: "my-form-secret".into(),
                enabled: true,
                description: None,
            }],
            auth: Some(AuthConfig {
                auth_type: "apikey".into(),
                api_key_value: Some("hardcoded-api-key-val".into()),
                oauth2_client_secret: Some("hardcoded-oauth-secret".into()),
                ..Default::default()
            }),
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: Some("let t = \"ghp_1234567890abcdefghij\";".into()),
            post_script: Some(
                "let k = \"-----BEGIN PRIVATE KEY-----\\nABC\";".into(),
            ),
            docs: None,
            saved_example: None,
            response_notes: HashMap::new(),
            is_draft: None,
        };

        let ws = WorkspaceRecord {
            id: "ws1".into(),
            name: "Test".into(),
            disk_path: None,
            nodes: vec![req],
            envs: vec![EnvConfig {
                id: "e1".into(),
                name: "Prod".into(),
                vars: env_vars,
            }],
            active_env_id: "e1".into(),
            shared_field_notes: HashMap::new(),
        };

        let findings = scan_workspace_secrets(&ws);
        let locs: Vec<&str> = findings.iter().map(|f| f.location.as_str()).collect();
        assert!(locs.contains(&"Environment · api_token"));
        assert!(!locs.contains(&"Environment · placeholder_token"));
        assert!(!locs.contains(&"Header · Authorization"));
        assert!(locs.contains(&"Auth · API Key"));
        assert!(locs.contains(&"Auth · OAuth2 Client Secret"));
        assert!(locs.contains(&"Query Param · access_key"));
        assert!(locs.contains(&"Form Param · client_secret"));
        assert!(locs.contains(&"Request Body"));
        assert!(locs.contains(&"Pre-request Script"));
        assert!(locs.contains(&"Post-response Script"));
    }
}

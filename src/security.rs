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
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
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
        }
    }

    // 2. GitHub personal access token `ghp_...` / GitLab `glpat-...`
    for (idx, _) in text.match_indices("ghp_") {
        if !is_token_boundary_before(text, idx) {
            continue;
        }
        let tok = take_token_chars(&text[idx..], |c| c.is_ascii_alphanumeric() || c == '_');
        if tok.len() >= 14 {
            hits.push(("疑似 GitHub Token (ghp_...)", mask_secret(tok)));
        }
    }
    for (idx, _) in text.match_indices("glpat-") {
        if !is_token_boundary_before(text, idx) {
            continue;
        }
        let tok = take_token_chars(&text[idx..], |c| {
            c.is_ascii_alphanumeric() || c == '-' || c == '_'
        });
        if tok.len() >= 16 {
            hits.push(("疑似 GitLab Token (glpat-...)", mask_secret(tok)));
        }
    }

    // 3. AWS (`AKIA...`), Aliyun (`LTAI...`), Tencent (`AKID...`), Google (`AIza...`), Slack (`xoxb-`)
    for (prefix, label, min_len) in [
        ("AKIA", "疑似 AWS Access Key (AKIA...)", 16usize),
        ("LTAI", "疑似阿里云 AccessKey (LTAI...)", 16usize),
        ("AKID", "疑似腾讯云 SecretId (AKID...)", 16usize),
        ("AIza", "疑似 Google API Key (AIza...)", 24usize),
        ("xoxb-", "疑似 Slack Bot Token (xoxb-...)", 20usize),
    ] {
        for (idx, _) in text.match_indices(prefix) {
            if !is_token_boundary_before(text, idx) {
                continue;
            }
            let tok = take_token_chars(&text[idx..], |c| {
                c.is_ascii_alphanumeric() || c == '-' || c == '_'
            });
            if tok.len() >= min_len {
                hits.push((label, mask_secret(tok)));
            }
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
        if segs.len() == 3 && segs[0].len() >= 6 && segs[1].len() >= 6 && !segs[2].is_empty() {
            hits.push(("疑似硬编码 JWT (eyJ...)", mask_secret(tok)));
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
            if let Some(secret) = &auth.aws_secret_key {
                let s = secret.trim();
                if !s.is_empty() && !is_pure_placeholder(s) {
                    findings.push(SecretFinding {
                        req_name: node.name.clone(),
                        location: "Auth · AWS Secret Key".to_string(),
                        kind: "硬编码 AWS Secret Key",
                        preview: mask_secret(s),
                    });
                }
            }
            if let Some(tok) = &auth.aws_session_token {
                let s = tok.trim();
                if !s.is_empty() && !is_pure_placeholder(s) {
                    findings.push(SecretFinding {
                        req_name: node.name.clone(),
                        location: "Auth · AWS Session Token".to_string(),
                        kind: "硬编码 AWS Session Token",
                        preview: mask_secret(s),
                    });
                }
            }
            if let Some(verifier) = &auth.oauth2_pkce_verifier {
                let s = verifier.trim();
                if !s.is_empty() && !is_pure_placeholder(s) {
                    findings.push(SecretFinding {
                        req_name: node.name.clone(),
                        location: "Auth · OAuth2 PKCE Verifier".to_string(),
                        kind: "硬编码 PKCE Verifier",
                        preview: mask_secret(s),
                    });
                }
            }
        }

        if let Some(url) = node.url.as_deref() {
            for (kind, preview) in find_pattern_matches(url) {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: "Request URL".to_string(),
                    kind,
                    preview,
                });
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

        if let Some(docs) = node.docs.as_deref() {
            for (kind, preview) in find_pattern_matches(docs) {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: "Docs".to_string(),
                    kind,
                    preview,
                });
            }
        }

        if let Some(example) = node.saved_example.as_deref() {
            for (kind, preview) in find_pattern_matches(example) {
                findings.push(SecretFinding {
                    req_name: node.name.clone(),
                    location: "Saved Example".to_string(),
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
        || (sample.contains("at com.") && sample.contains(".java:"))
        || sample.contains("goroutine ") && sample.contains("[running]:")
        || sample.contains("panicked at ")
        || sample.contains("System.NullReferenceException")
    {
        warnings.push("疑似泄露服务端内部异常堆栈");
    }
    if sample.contains("SQLSTATE[")
        || sample.contains("You have an error in your SQL syntax")
        || sample.contains("ORA-0")
    {
        warnings.push("疑似泄露数据库 SQL 内部报错信息");
    }
    if sample.contains("\"password\"") || sample.contains("\"passwd\"") {
        warnings.push("响应体包含 password 字段，请确认已脱敏");
    }
    warnings
}

/// Run a local environment & compliance health check (Java, grpcurl, Vault, offline mode, CA cert, data dir).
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
    let vault_ok = crate::vault::vault_health_error().is_none();
    let offline = std::env::var("WEPOST_OFFLINE_MODE")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
    let has_ca = std::env::var("WEPOST_CA_CERT_PEM")
        .ok()
        .is_some_and(|v| !v.trim().is_empty() && std::path::Path::new(v.trim()).exists());
    format!(
        "Java: {} · grpcurl: {} · Vault: {} · 离线模式: {} · 自定义CA: {} · 插件: {} 个 · 数据目录: {}",
        if java_ok { "✓" } else { "未安装" },
        if grpcurl_ok { "✓" } else { "未安装" },
        if vault_ok { "✓" } else { "异常" },
        if offline { "开" } else { "关" },
        if has_ca { "✓" } else { "未配置" },
        plugin_count,
        data_dir.display()
    )
}

/// Append a tamper-evident SHA-256 hash-chained audit record to `<data_dir>/audit.jsonl`.
pub fn append_compliance_audit_event(
    data_dir: &std::path::Path,
    action: &str,
    target: &str,
    detail: &str,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let audit_path = data_dir.join("audit.jsonl");
    let prev_hash = std::fs::read_to_string(&audit_path)
        .ok()
        .and_then(|raw| {
            raw.lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .and_then(|last| serde_json::from_str::<serde_json::Value>(last).ok())
                .and_then(|v| v.get("hash").and_then(|h| h.as_str()).map(str::to_string))
        })
        .unwrap_or_else(|| "0".repeat(64));
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut hasher = Sha256::new();
    hasher.update(prev_hash.as_bytes());
    hasher.update(b"|");
    hasher.update(ts_ms.to_string().as_bytes());
    hasher.update(b"|");
    hasher.update(action.as_bytes());
    hasher.update(b"|");
    hasher.update(target.as_bytes());
    hasher.update(b"|");
    hasher.update(detail.as_bytes());
    let hash = hex::encode(hasher.finalize());
    let rec = serde_json::json!({
        "ts_ms": ts_ms,
        "action": action,
        "target": target,
        "detail": detail,
        "prev_hash": prev_hash,
        "hash": hash,
    });
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&audit_path).map_err(|e| e.to_string())?;
    writeln!(file, "{}", rec).map_err(|e| e.to_string())?;
    Ok(())
}

/// Enterprise read-only security policy lock loaded from `WEPOST_POLICY_FILE` or system policy directory.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnterprisePolicy {
    #[serde(default)]
    pub forbid_disable_ssl: bool,
    #[serde(default)]
    pub forbid_unredacted_export: bool,
    #[serde(default)]
    pub disable_mcp_server: bool,
    #[serde(default)]
    pub disable_external_plugins: bool,
    #[serde(default)]
    pub enforce_watermark: bool,
    #[serde(default)]
    pub offline_mode: bool,
    #[serde(default)]
    pub allowed_domains: Vec<String>,
}

/// Load enterprise policy if present (`WEPOST_POLICY_FILE` -> `/etc/wepost/policy.json` or `%ProgramData%\WePost\policy.json`).
pub fn load_enterprise_policy() -> Option<EnterprisePolicy> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("WEPOST_POLICY_FILE")
        && !p.trim().is_empty()
    {
        candidates.push(std::path::PathBuf::from(p.trim()));
    }
    #[cfg(unix)]
    candidates.push(std::path::PathBuf::from("/etc/wepost/policy.json"));
    #[cfg(windows)]
    if let Ok(pd) = std::env::var("ProgramData") {
        candidates.push(
            std::path::PathBuf::from(pd)
                .join("WePost")
                .join("policy.json"),
        );
    }
    for path in candidates {
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(policy) = serde_json::from_str::<EnterprisePolicy>(&raw)
        {
            return Some(policy);
        }
    }
    None
}

impl EnterprisePolicy {
    /// Returns true if `host` is permitted under `allowed_domains` (empty list allows all).
    pub fn is_host_allowed(&self, host: &str) -> bool {
        if self.allowed_domains.is_empty() {
            return true;
        }
        let h = host.trim().to_ascii_lowercase();
        self.allowed_domains.iter().any(|rule| {
            let r = rule.trim().to_ascii_lowercase();
            if let Some(suffix) = r.strip_prefix("*.") {
                h == suffix || h.ends_with(&format!(".{suffix}"))
            } else {
                h == r
            }
        })
    }
}

/// Mask Chinese PII (18-digit ID numbers, 11-digit mobile phones, 16-19 digit bank cards) in text (#398).
pub fn mask_cn_pii(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            // Also check trailing 'X'/'x' for 18-digit ID card
            if i - start == 17 && i < bytes.len() && matches!(bytes[i], b'X' | b'x') {
                i += 1;
            }
            let token = &text[start..i];
            let prev_alnum = start > 0 && bytes[start - 1].is_ascii_alphanumeric();
            let next_alnum = i < bytes.len() && bytes[i].is_ascii_alphanumeric();
            if !prev_alnum && !next_alnum {
                if token.len() == 11
                    && token.starts_with('1')
                    && matches!(token.as_bytes()[1], b'3'..=b'9')
                {
                    out.push_str(&token[..3]);
                    out.push_str("****");
                    out.push_str(&token[7..]);
                    continue;
                }
                if token.len() == 18 {
                    out.push_str(&token[..6]);
                    out.push_str("********");
                    out.push_str(&token[14..]);
                    continue;
                }
                if (16..=19).contains(&token.len()) {
                    out.push_str(&token[..4]);
                    out.push_str("********");
                    out.push_str(&token[token.len() - 4..]);
                    continue;
                }
            }
            out.push_str(token);
        } else {
            let ch = text[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Verify an external plugin artifact against an enterprise SHA-256 allowlist (#394).
pub fn verify_plugin_sha256_allowlist(bytes: &[u8], allowlist: &[String]) -> bool {
    if allowlist.is_empty() {
        return true;
    }
    allowlist
        .iter()
        .any(|h| crate::http_engine::verify_sha256_checksum(bytes, h))
}

/// Guard against mutating HTTP requests in read-only / protected production environments (#392).
pub fn check_env_write_guard(
    env_name: &str,
    method: &str,
    read_only_envs: &[String],
) -> Result<(), String> {
    let m = method.trim().to_ascii_uppercase();
    if matches!(m.as_str(), "GET" | "HEAD" | "OPTIONS") {
        return Ok(());
    }
    if read_only_envs
        .iter()
        .any(|e| e.eq_ignore_ascii_case(env_name.trim()))
    {
        return Err(format!(
            "环境 `{env_name}` 已开启只读防误操作护栏，已拦截 `{m}` 写操作请求"
        ));
    }
    Ok(())
}

/// Encode an invisible zero-width forensic fingerprint into text for enterprise leak tracing (#382).
pub fn encode_zero_width_watermark(tag: &str) -> String {
    let mut out = String::new();
    for b in tag.as_bytes() {
        for bit in (0..8).rev() {
            out.push(if (b >> bit) & 1 == 1 {
                '\u{200B}'
            } else {
                '\u{200C}'
            });
        }
    }
    out
}

/// Decode a zero-width forensic fingerprint back to its UTF-8 tag (#382).
pub fn decode_zero_width_watermark(s: &str) -> String {
    let mut bits = Vec::new();
    for ch in s.chars() {
        if ch == '\u{200B}' {
            bits.push(1u8);
        } else if ch == '\u{200C}' {
            bits.push(0u8);
        }
    }
    let mut bytes = Vec::new();
    for chunk in bits.chunks_exact(8) {
        let mut b = 0u8;
        for &bit in chunk {
            b = (b << 1) | bit;
        }
        bytes.push(b);
    }
    String::from_utf8_lossy(&bytes).to_string()
}

/// Record a mandatory compliance audit event whenever unredacted plaintext export is requested (#388).
pub fn record_export_audit(redact_secrets: bool, format: &str) {
    let action = if redact_secrets {
        "export_redacted"
    } else {
        "export_plaintext_unredacted"
    };
    let dir = crate::storage::app_data_dir();
    let _ = append_compliance_audit_event(&dir, action, format, "local");
}

/// Export workspace secret audit findings as SARIF 2.1.0 JSON (#389).
pub fn export_audit_sarif_21(findings: &[SecretFinding]) -> String {
    let results: Vec<serde_json::Value> = findings
        .iter()
        .map(|f| {
            serde_json::json!({
                "ruleId": "WEPOST-SECRET-001",
                "level": "error",
                "message": {
                    "text": format!("[{}] {} ({}): {}", f.location, f.req_name, f.kind, f.preview)
                }
            })
        })
        .collect();
    let sarif = serde_json::json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "WePost Security Audit",
                    "version": env!("CARGO_PKG_VERSION"),
                    "rules": [{
                        "id": "WEPOST-SECRET-001",
                        "shortDescription": { "text": "Hardcoded credential or secret detected in workspace" }
                    }]
                }
            },
            "results": results
        }]
    });
    serde_json::to_string_pretty(&sarif).unwrap_or_else(|_| "{}".to_string())
}

/// Export workspace secret audit findings as a standalone HTML compliance report (#389).
pub fn export_audit_html(findings: &[SecretFinding]) -> String {
    let mut rows = String::new();
    for f in findings {
        let esc = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td><code>{}</code></td></tr>\n",
            esc(&f.kind),
            esc(&f.req_name),
            esc(&f.location),
            esc(&f.preview),
        ));
    }
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>WePost Security Audit</title>\
         <style>body{{font-family:system-ui,sans-serif;padding:24px}}table{{border-collapse:collapse;width:100%}}\
         th,td{{border:1px solid #ddd;padding:8px;text-align:left}}th{{background:#f5f5f5}}</style></head>\
         <body><h1>WePost Security Audit Report</h1><p>Total findings: {}</p>\
         <table><thead><tr><th>Kind</th><th>Request</th><th>Location</th><th>Preview</th></tr></thead>\
         <tbody>{}</tbody></table></body></html>",
        findings.len(),
        rows
    )
}

/// Generate a one-click enterprise Security Baseline Compliance Report (Markdown) (#400).
pub fn export_security_baseline_report(ws: &WorkspaceRecord) -> String {
    let findings = scan_workspace_secrets(ws);
    let doctor = run_doctor_check(&crate::storage::app_data_dir(), 0);
    let policy = load_enterprise_policy();
    format!(
        "# WePost 安全基线合规自检报告\n\n\
         - **工作区**：`{}`（节点数：{}，环境数：{}）\n\
         - **Vault 加密状态**：{}\n\
         - **企业只读策略锁**：{}\n\
         - **离线零遥测模式**：{}\n\
         - **硬编码密钥检出数**：{}\n\n\
         ## 环境诊断明细\n{}\n",
        ws.name,
        ws.nodes.len(),
        ws.envs.len(),
        if crate::vault::vault_health_error().is_none() {
            "正常（v2 AAD 绑定）"
        } else {
            "异常"
        },
        if policy.is_some() {
            "已启用"
        } else {
            "未启用"
        },
        if std::env::var("WEPOST_OFFLINE_MODE").ok().as_deref() == Some("1") {
            "已强制开启"
        } else {
            "默认离线优先"
        },
        findings.len(),
        doctor,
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
            post_script: Some("let k = \"-----BEGIN PRIVATE KEY-----\\nABC\";".into()),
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

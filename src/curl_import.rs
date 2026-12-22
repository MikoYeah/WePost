use crate::model::{new_id, AuthConfig, KVItem, TreeNode};
use std::collections::HashMap;

/// Tokenize a shell-like command line supporting single quotes, double quotes,
/// backslash escapes, and `\` line continuations.
fn shell_split(input: &str) -> Vec<String> {
    let cleaned = input.replace("\\\r\n", " ").replace("\\\n", " ");
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut has_token = false;

    for ch in cleaned.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                cur.push(ch);
            }
            has_token = true;
            continue;
        }
        if in_double {
            match ch {
                '\\' => escaped = true,
                '"' => in_double = false,
                _ => cur.push(ch),
            }
            has_token = true;
            continue;
        }
        match ch {
            '\\' => {
                escaped = true;
                has_token = true;
            }
            '\'' => {
                in_single = true;
                has_token = true;
            }
            '"' => {
                in_double = true;
                has_token = true;
            }
            c if c.is_whitespace() => {
                if has_token {
                    tokens.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            _ => {
                cur.push(ch);
                has_token = true;
            }
        }
    }
    if has_token {
        tokens.push(cur);
    }
    tokens
}

/// Parse a `curl ...` command string into a ready-to-use `TreeNode`.
pub fn parse_curl_to_node(raw: &str, parent_id: Option<String>) -> Result<TreeNode, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("剪贴板为空".to_string());
    }
    let raw_tokens = shell_split(trimmed);
    // Normalize `--flag=value` and `-HValue` tight forms into separate tokens
    let mut tokens: Vec<String> = Vec::with_capacity(raw_tokens.len());
    for t in raw_tokens {
        if let Some(rest) = t.strip_prefix("--header=") {
            tokens.push("--header".to_string());
            tokens.push(rest.to_string());
        } else if let Some(rest) = t.strip_prefix("--request=") {
            tokens.push("--request".to_string());
            tokens.push(rest.to_string());
        } else if let Some(rest) = t.strip_prefix("--data=") {
            tokens.push("--data".to_string());
            tokens.push(rest.to_string());
        } else if let Some(rest) = t.strip_prefix("--data-raw=") {
            tokens.push("--data-raw".to_string());
            tokens.push(rest.to_string());
        } else if t.len() > 2 && t.starts_with("-H") && t.contains(':') {
            tokens.push("-H".to_string());
            tokens.push(t[2..].to_string());
        } else {
            tokens.push(t);
        }
    }
    if tokens.is_empty() {
        return Err("无法解析 cURL 命令".to_string());
    }

    let mut start = 0;
    if tokens[0].eq_ignore_ascii_case("curl") {
        start = 1;
    } else if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("剪贴板内容不是有效的 cURL 命令或 URL".to_string());
    }

    let mut method: Option<String> = None;
    let mut url = String::new();
    let mut headers: Vec<KVItem> = Vec::new();
    let mut body_parts: Vec<String> = Vec::new();
    let mut auth: Option<AuthConfig> = None;
    let mut force_get = false;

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

    // Split URL query string into params
    let (base_url, params) = split_url_query(&url);

    let body_joined = body_parts.join("&");
    let final_method = if force_get {
        "GET".to_string()
    } else if let Some(m) = method {
        m
    } else if !body_joined.is_empty() {
        "POST".to_string()
    } else {
        "GET".to_string()
    };

    let body_type = if body_joined.is_empty() {
        "none".to_string()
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
        form_params: vec![],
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

/// Extract query key-value pairs from a URL string without breaking `{{var}}` prefixes.
pub fn split_url_query(url: &str) -> (String, Vec<KVItem>) {
    let Some((base, query)) = url.split_once('?') else {
        return (url.to_string(), Vec::new());
    };
    let query_no_frag = query.split('#').next().unwrap_or(query);
    let mut params = Vec::new();
    for pair in query_no_frag.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        params.push(KVItem {
            id: new_id(),
            key: k.to_string(),
            value: v.to_string(),
            enabled: true,
            description: None,
        });
    }
    (base.to_string(), params)
}

/// Rebuild a URL string's query part from enabled KVItem params, preserving `{{var}}` base URL.
pub fn rebuild_url_with_params(url: &str, params: &[KVItem]) -> String {
    let base = url.split('?').next().unwrap_or(url);
    let active: Vec<String> = params
        .iter()
        .filter(|p| p.enabled && !p.key.trim().is_empty())
        .map(|p| {
            if p.value.is_empty() {
                p.key.trim().to_string()
            } else {
                format!("{}={}", p.key.trim(), p.value)
            }
        })
        .collect();
    if active.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", active.join("&"))
    }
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
    fn url_params_roundtrip_preserves_template_vars() {
        let (base, params) = split_url_query("{{baseUrl}}/users?role=admin&active=1");
        assert_eq!(base, "{{baseUrl}}/users");
        assert_eq!(params.len(), 2);
        let rebuilt = rebuild_url_with_params("{{baseUrl}}/users?old=1", &params);
        assert_eq!(rebuilt, "{{baseUrl}}/users?role=admin&active=1");
    }
}

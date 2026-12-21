use crate::model::{EnvConfig, HttpResponseData, TreeNode};
use reqwest::Method;
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub fn resolve_template(input: &str, vars: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'{' && bytes[i + 1] == b'{' {
            if let Some(end_rel) = input[i + 2..].find("}}") {
                let key = input[i + 2..i + 2 + end_rel].trim();
                if let Some(val) = vars.get(key) {
                    out.push_str(val);
                } else {
                    out.push_str(&input[i..i + 2 + end_rel + 2]);
                }
                i += 2 + end_rel + 2;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn format_body_pretty(raw: &str, content_type: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if content_type.contains("json") || trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Ok(pretty) = serde_json::to_string_pretty(&val) {
                return pretty;
            }
        }
    }
    raw.to_string()
}

pub async fn execute_request(
    node: TreeNode,
    env: Option<EnvConfig>,
    proxy_mode: String,
) -> Result<HttpResponseData, String> {
    let vars = env.map(|e| e.vars).unwrap_or_default();
    let raw_url = resolve_template(node.url_str(), &vars).trim().to_string();
    if raw_url.is_empty() {
        return Err("请求 URL 不能为空".to_string());
    }
    let normalized_url = if raw_url.contains("://") {
        raw_url
    } else {
        format!("http://{raw_url}")
    };

    let mut url_with_params = normalized_url.clone();
    let enabled_params: Vec<(String, String)> = node
        .params
        .iter()
        .filter(|p| p.enabled && !p.key.trim().is_empty())
        .map(|p| (resolve_template(&p.key, &vars), resolve_template(&p.value, &vars)))
        .collect();

    if !enabled_params.is_empty() {
        let qs: String = enabled_params
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join("&");
        if url_with_params.contains('?') {
            url_with_params.push('&');
        } else {
            url_with_params.push('?');
        }
        url_with_params.push_str(&qs);
    }

    let method = Method::from_bytes(node.method_str().to_uppercase().as_bytes())
        .map_err(|e| format!("无效 HTTP 方法: {e}"))?;

    let mut client_builder = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30));

    if proxy_mode == "direct" {
        client_builder = client_builder.no_proxy();
    }

    let client = client_builder
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))?;

    let mut req_builder = client.request(method.clone(), &url_with_params);
    let mut has_ct = false;
    for h in &node.headers {
        if !h.enabled || h.key.trim().is_empty() {
            continue;
        }
        let k = resolve_template(&h.key, &vars);
        let v = resolve_template(&h.value, &vars);
        if k.eq_ignore_ascii_case("content-type") {
            has_ct = true;
        }
        req_builder = req_builder.header(k, v);
    }

    let body_type = node.body_type_str();
    if method != Method::GET && body_type != "none" {
        let body = resolve_template(node.body_str(), &vars);
        if !has_ct && body_type == "json" {
            req_builder = req_builder.header("Content-Type", "application/json");
        }
        req_builder = req_builder.body(body);
    }

    let started = Instant::now();
    let resp = req_builder
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;

    let status = resp.status().as_u16();
    let status_text = resp
        .status()
        .canonical_reason()
        .unwrap_or("")
        .to_string();
    let final_url = resp.url().to_string();
    let mut headers = Vec::new();
    let mut content_type = String::new();
    for (k, v) in resp.headers() {
        let val = v.to_str().unwrap_or("").to_string();
        if k.as_str().eq_ignore_ascii_case("content-type") {
            content_type = val.clone();
        }
        headers.push((k.as_str().to_string(), val));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取响应体失败: {e}"))?;
    let duration_ms = started.elapsed().as_millis() as u64;
    let size_bytes = bytes.len();
    let body = String::from_utf8_lossy(&bytes).to_string();
    let formatted_body = format_body_pretty(&body, &content_type);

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
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_template_vars() {
        let mut vars = HashMap::new();
        vars.insert("baseUrl".into(), "https://api.example.com".into());
        vars.insert("id".into(), "42".into());
        assert_eq!(
            resolve_template("{{baseUrl}}/users/{{ id }}?x={{missing}}", &vars),
            "https://api.example.com/users/42?x={{missing}}"
        );
    }

    #[test]
    fn pretty_formats_json_body() {
        let formatted = format_body_pretty(r#"{"a":1,"b":"ok"}"#, "application/json");
        assert!(formatted.contains("\n  \"a\": 1"));
    }
}

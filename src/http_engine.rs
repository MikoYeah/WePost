use crate::model::{EnvConfig, HttpResponseData, ProxyConfig, TreeNode};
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
    proxy_config: ProxyConfig,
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
        let mut req_url = reqwest::Url::parse(&url_with_params)
            .map_err(|e| format!("无效请求 URL: {e}"))?;
        {
            let mut pairs = req_url.query_pairs_mut();
            for (k, v) in &enabled_params {
                pairs.append_pair(k, v);
            }
        }
        url_with_params = req_url.to_string();
    }

    // Apply API Key in query if configured
    if let Some(auth) = &node.auth {
        if auth.auth_type == "apikey" && auth.api_key_in.as_deref() == Some("query") {
            let k = resolve_template(auth.api_key_name.as_deref().unwrap_or("api_key"), &vars);
            let v = resolve_template(auth.api_key_value.as_deref().unwrap_or(""), &vars);
            if !k.trim().is_empty() {
                if let Ok(mut req_url) = reqwest::Url::parse(&url_with_params) {
                    req_url.query_pairs_mut().append_pair(&k, &v);
                    url_with_params = req_url.to_string();
                }
            }
        }
    }

    let method = Method::from_bytes(node.method_str().to_uppercase().as_bytes())
        .map_err(|e| format!("无效 HTTP 方法: {e}"))?;

    let mut client_builder = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30));

    if proxy_mode == "direct" {
        client_builder = client_builder.no_proxy();
    } else if proxy_mode == "manual" {
        let host = proxy_config.host.trim();
        if host.is_empty() {
            return Err("已启用手动代理，但未填写代理服务器地址（请前往「设置 → 网络」配置）".to_string());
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
        let mut proxy = reqwest::Proxy::all(&proxy_url)
            .map_err(|e| format!("无效的手动代理地址 `{proxy_url}`: {e}"))?;
        if !proxy_config.username.is_empty() {
            proxy = proxy.basic_auth(&proxy_config.username, &proxy_config.password);
        }
        if !proxy_config.no_proxy.trim().is_empty() {
            proxy = proxy.no_proxy(reqwest::NoProxy::from_string(proxy_config.no_proxy.trim()));
        }
        client_builder = client_builder.no_proxy().proxy(proxy);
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

    // Apply Auth header (Bearer / Basic / API Key in header)
    if let Some(auth) = &node.auth {
        match auth.auth_type.as_str() {
            "bearer" => {
                let tok = resolve_template(auth.token.as_deref().unwrap_or(""), &vars);
                if !tok.trim().is_empty() {
                    req_builder = req_builder.bearer_auth(tok);
                }
            }
            "basic" => {
                let user = resolve_template(auth.username.as_deref().unwrap_or(""), &vars);
                let pass = resolve_template(auth.password.as_deref().unwrap_or(""), &vars);
                req_builder = req_builder.basic_auth(user, Some(pass));
            }
            "apikey" if auth.api_key_in.as_deref() != Some("query") => {
                let k = resolve_template(auth.api_key_name.as_deref().unwrap_or("X-API-Key"), &vars);
                let v = resolve_template(auth.api_key_value.as_deref().unwrap_or(""), &vars);
                if !k.trim().is_empty() {
                    req_builder = req_builder.header(k, v);
                }
            }
            _ => {}
        }
    }

    let body_type = node.body_type_str();
    if method != Method::GET && body_type != "none" {
        let raw_body = resolve_template(node.body_str(), &vars);
        let body = if body_type == "json" {
            crate::toolbox::strip_json_comments(&raw_body)
        } else {
            raw_body
        };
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

pub fn build_curl_command(node: &TreeNode, env: Option<&EnvConfig>) -> String {
    let vars = env.map(|e| &e.vars);
    let resolve = |s: &str| match vars {
        Some(v) => resolve_template(s, v),
        None => s.to_string(),
    };
    let mut parts = vec![format!("curl -X {}", node.method_str().to_uppercase())];
    parts.push(format!("'{}'", resolve(node.url_str()).replace('\'', "'\\''")));
    for h in &node.headers {
        if h.enabled && !h.key.trim().is_empty() {
            parts.push(format!(
                "-H '{}: {}'",
                resolve(&h.key).replace('\'', "'\\''"),
                resolve(&h.value).replace('\'', "'\\''")
            ));
        }
    }
    if node.method_str() != "GET" && node.body_type_str() != "none" && !node.body_str().is_empty() {
        parts.push(format!(
            "-d '{}'",
            resolve(node.body_str()).replace('\'', "'\\''")
        ));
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
    let mut proxy = reqwest::Proxy::all(&proxy_url)
        .map_err(|e| format!("代理地址无效: {e}"))?;
    if !proxy_config.username.is_empty() {
        proxy = proxy.basic_auth(&proxy_config.username, &proxy_config.password);
    }
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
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
        return Err("代理认证失败 (407 Proxy Authentication Required)，请检查用户名/密码".to_string());
    }
    Ok(format!("代理连通正常 (HTTP {} · {} ms)", status.as_u16(), ms))
}

/// Query GitHub Releases for the latest WePost version.
pub async fn check_latest_release() -> Result<(String, String), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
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
    let val: serde_json::Value = serde_json::from_str(&body_text)
        .map_err(|e| format!("解析版本信息失败: {e}"))?;
    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/MikoYeah/WePost/releases")
        .to_string();
    Ok((tag, url))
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

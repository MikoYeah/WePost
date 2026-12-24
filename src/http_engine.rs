use crate::model::{CookieRecord, EnvConfig, HttpResponseData, ProxyConfig, TreeNode};
use futures_util::StreamExt;
use reqwest::Method;
use std::collections::HashMap;
use std::io::Write;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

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
                let key = current[i + 2..i + 2 + end_rel].trim();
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

pub fn format_body_pretty(raw: &str, content_type: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if content_type.contains("event-stream") || trimmed.starts_with("data:") {
        return format_sse_stream(trimmed);
    }
    if (content_type.contains("json") || trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
            && let Ok(pretty) = serde_json::to_string_pretty(&val) {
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

/// Extract `Set-Cookie` headers from a response into `CookieRecord` items.
pub fn extract_set_cookies(final_url: &str, headers: &[(String, String)]) -> Vec<CookieRecord> {
    let domain = reqwest::Url::parse(final_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    if domain.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("set-cookie") {
            continue;
        }
        let first = v.split(';').next().unwrap_or("").trim();
        if let Some((name, val)) = first.split_once('=') {
            let n = name.trim().to_string();
            if !n.is_empty() {
                out.push(CookieRecord {
                    id: crate::model::new_id(),
                    domain: domain.clone(),
                    name: n,
                    value: val.trim().to_string(),
                    path: "/".to_string(),
                });
            }
        }
    }
    out
}

/// Build the final resolved URL without duplicating query parameters that are already synced into `node.params`.
pub fn build_final_url(node: &TreeNode, vars: &HashMap<String, String>) -> Result<String, String> {
    let raw_url = resolve_template(node.url_str(), vars).trim().to_string();
    if raw_url.is_empty() {
        return Err("请求 URL 不能为空".to_string());
    }
    let normalized_url = if raw_url.contains("://") {
        raw_url
    } else {
        format!("http://{raw_url}")
    };

    let enabled_params: Vec<(String, String)> = node
        .params
        .iter()
        .filter(|p| p.enabled && !p.key.trim().is_empty())
        .map(|p| (resolve_template(&p.key, vars), resolve_template(&p.value, vars)))
        .collect();

    let mut req_url = reqwest::Url::parse(&normalized_url)
        .map_err(|e| format!("无效请求 URL: {e}"))?;

    if !node.params.is_empty() {
        req_url.set_query(None);
        if !enabled_params.is_empty() {
            let mut pairs = req_url.query_pairs_mut();
            for (k, v) in &enabled_params {
                pairs.append_pair(k, v);
            }
        }
    }

    if let Some(auth) = &node.auth
        && auth.auth_type == "apikey" && auth.api_key_in.as_deref() == Some("query") {
            let k = resolve_template(auth.api_key_name.as_deref().unwrap_or("api_key"), vars);
            let v = resolve_template(auth.api_key_value.as_deref().unwrap_or(""), vars);
            if !k.trim().is_empty() {
                req_url.query_pairs_mut().append_pair(&k, &v);
            }
        }

    Ok(req_url.to_string())
}

pub async fn execute_request(
    node: TreeNode,
    env: Option<EnvConfig>,
    proxy_mode: String,
    proxy_config: ProxyConfig,
    cookies: &[CookieRecord],
) -> Result<HttpResponseData, String> {
    execute_request_with_options(node, env, proxy_mode, proxy_config, cookies, 30, false, None)
        .await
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
        Method::from_bytes(raw_method.as_bytes())
            .map_err(|e| format!("无效 HTTP 方法: {e}"))?
    };

    let mut client_builder = reqwest::Client::builder()
        .danger_accept_invalid_certs(!verify_ssl)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout_secs.clamp(5, 300)));

    let proxy_used_label = if proxy_mode == "direct" {
        client_builder = client_builder.no_proxy();
        "直连 (Direct)".to_string()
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
        format!("手动代理 ({proxy_url})")
    } else {
        "系统代理 (Auto)".to_string()
    };

    let pool_key = format!(
        "{proxy_mode}|{}|{}|{}|{}|{}|{}|{verify_ssl}|{timeout_secs}",
        proxy_config.scheme,
        proxy_config.host,
        proxy_config.port,
        proxy_config.username,
        proxy_config.password,
        proxy_config.no_proxy
    );
    static CLIENT_POOL: std::sync::OnceLock<std::sync::Mutex<HashMap<String, reqwest::Client>>> =
        std::sync::OnceLock::new();
    let pool = CLIENT_POOL.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    let client = if let Some(cached) = pool.lock().ok().and_then(|m| m.get(&pool_key).cloned()) {
        cached
    } else {
        let built = client_builder
            .pool_max_idle_per_host(16)
            .build()
            .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))?;
        if let Ok(mut m) = pool.lock() {
            if m.len() > 24 {
                m.clear();
            }
            m.insert(pool_key, built.clone());
        }
        built
    };

    let mut req_builder = client.request(method.clone(), &url_with_params);
    let mut sent_headers: Vec<(String, String)> = Vec::new();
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
        sent_headers.push((k.clone(), v.clone()));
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
            "oauth2" => {
                let token_url = resolve_template(auth.oauth2_token_url.as_deref().unwrap_or(""), &vars);
                let client_id = resolve_template(auth.oauth2_client_id.as_deref().unwrap_or(""), &vars);
                let client_secret = resolve_template(auth.oauth2_client_secret.as_deref().unwrap_or(""), &vars);
                let scope = resolve_template(auth.oauth2_scope.as_deref().unwrap_or(""), &vars);
                if !token_url.trim().is_empty() && !client_id.trim().is_empty() {
                    let mut dummy = reqwest::Url::parse("http://localhost/").unwrap();
                    {
                        let mut qp = dummy.query_pairs_mut();
                        qp.append_pair("grant_type", "client_credentials");
                        qp.append_pair("client_id", &client_id);
                        qp.append_pair("client_secret", &client_secret);
                        if !scope.trim().is_empty() {
                            qp.append_pair("scope", &scope);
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
                    let token_text = token_resp
                        .text()
                        .await
                        .map_err(|e| format!("读取 OAuth 2.0 响应失败: {e}"))?;
                    let tok_json: serde_json::Value = serde_json::from_str(&token_text)
                        .map_err(|e| format!("解析 OAuth 2.0 Token JSON 失败: {e}"))?;
                    if let Some(access_tok) = tok_json.get("access_token").and_then(|v| v.as_str()) {
                        req_builder = req_builder.bearer_auth(access_tok);
                    } else {
                        return Err(format!("OAuth 2.0 响应缺少 access_token: {token_text}"));
                    }
                }
            }
            _ => {}
        }
    }

    // Auto-attach matching Cookie Jar entries if user didn't set an explicit Cookie header
    let has_cookie_hdr = node
        .headers
        .iter()
        .any(|h| h.enabled && h.key.eq_ignore_ascii_case("cookie"));
    if !has_cookie_hdr && !cookies.is_empty()
        && let Ok(parsed_url) = reqwest::Url::parse(&url_with_params)
            && let Some(host) = parsed_url.host_str() {
                let req_path = parsed_url.path();
                let matched: Vec<String> = cookies
                    .iter()
                    .filter(|c| {
                        (host == c.domain || host.ends_with(&format!(".{}", c.domain)))
                            && (c.path.is_empty() || req_path.starts_with(&c.path))
                    })
                    .map(|c| format!("{}={}", c.name, c.value))
                    .collect();
                if !matched.is_empty() {
                    req_builder = req_builder.header("Cookie", matched.join("; "));
                }
            }

    let body_type = node.body_type_str();
    let mut request_body_bytes = 0usize;
    let mut request_body_preview: Option<String> = None;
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
            req_builder = req_builder.body(joined);
        } else if body_type == "form-data" {
            let boundary = format!("----WePostBoundary{}", crate::model::new_id().replace('-', ""));
            let mut multipart_bytes: Vec<u8> = Vec::new();
            for p in &node.form_params {
                if !p.enabled || p.key.trim().is_empty() {
                    continue;
                }
                let k = resolve_template(&p.key, &vars);
                let v = resolve_template(&p.value, &vars);
                multipart_bytes.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
                if let Some(file_path) = v.strip_prefix('@') {
                    let path = std::path::Path::new(file_path.trim());
                    let fname = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("file.bin");
                    let content = std::fs::read(path)
                        .map_err(|e| format!("读取上传文件 `{file_path}` 失败: {e}"))?;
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
            if !has_ct {
                let ct_val = format!("multipart/form-data; boundary={boundary}");
                sent_headers.push(("Content-Type".to_string(), ct_val.clone()));
                req_builder = req_builder.header("Content-Type", ct_val);
            }
            request_body_bytes = multipart_bytes.len();
            request_body_preview = Some(format!("[multipart/form-data · {} 字节]", multipart_bytes.len()));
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
            req_builder = req_builder.body(body);
        }
    }

    let prepare_ms = total_start.elapsed().as_millis() as u64;
    let mut dns_ms: Option<u64> = None;
    if proxy_mode != "manual"
        && let Ok(parsed) = reqwest::Url::parse(&url_with_params)
            && let Some(host) = parsed.host_str()
                && host.parse::<std::net::IpAddr>().is_err() {
                    let port = parsed.port_or_known_default().unwrap_or(80);
                    let dns_start = Instant::now();
                    if let Ok(Ok(_)) = tokio::time::timeout(
                        Duration::from_millis(1200),
                        tokio::net::lookup_host((host, port)),
                    )
                    .await
                    {
                        dns_ms = Some(dns_start.elapsed().as_millis() as u64);
                    }
                }

    let send_start = Instant::now();
    let mut resp = req_builder
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let ttfb_ms = send_start.elapsed().as_millis() as u64;

    let status = resp.status().as_u16();
    let status_text = resp
        .status()
        .canonical_reason()
        .unwrap_or("")
        .to_string();
    let http_version = format!("{:?}", resp.version());
    let remote_addr = resp.remote_addr().map(|a| a.to_string());
    let final_url = resp.url().to_string();
    let mut headers = Vec::new();
    let mut content_type = String::new();
    let mut response_headers_bytes = 0usize;
    for (k, v) in resp.headers() {
        let val = v.to_str().unwrap_or("").to_string();
        response_headers_bytes += k.as_str().len() + val.len() + 4;
        if k.as_str().eq_ignore_ascii_case("content-type") {
            content_type = val.clone();
        }
        headers.push((k.as_str().to_string(), val));
    }

    const MAX_RESP_BYTES: usize = 32 * 1024 * 1024;
    const MAX_PRETTY_BYTES: usize = 5 * 1024 * 1024;

    let download_start = Instant::now();
    let is_sse = content_type.to_lowercase().contains("event-stream");
    let (body, raw_size_bytes) = if let Some(tx) = stream_tx.filter(|_| is_sse) {
        let mut buf: Vec<u8> = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("读取 SSE 流失败: {e}"))?
        {
            if buf.len() + chunk.len() > MAX_RESP_BYTES {
                let remain = MAX_RESP_BYTES.saturating_sub(buf.len());
                buf.extend_from_slice(&chunk[..remain]);
                break;
            }
            buf.extend_from_slice(&chunk);
            let partial = String::from_utf8_lossy(&buf).to_string();
            let formatted = format_sse_stream(&partial);
            let _ = tx.send(
                HttpResponseData {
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
                    cached_pretty_lines: std::sync::Arc::new(Vec::new()),
                    cached_raw_lines: std::sync::Arc::new(Vec::new()),
                    cached_json: None,
                    leak_warnings: Vec::new(),
                }
                .with_caches(),
            );
        }
        let len = buf.len();
        (String::from_utf8_lossy(&buf).to_string(), len)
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
    let size_bytes = raw_size_bytes.max(body.len());
    let formatted_body = if body.len() > MAX_PRETTY_BYTES {
        body.clone()
    } else {
        format_body_pretty(&body, &content_type)
    };
    let timeline = crate::model::RequestTimeline {
        prepare_ms,
        dns_ms,
        ttfb_ms,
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
            .split(|c: char| c == ';' || c.is_whitespace() || c == '"' || c == '\'')
            .next()
            .unwrap_or("")
            .trim();
        if !charset.is_empty() && charset != "utf-8" && charset != "utf8"
            && let Some(enc) = encoding_rs::Encoding::for_label(charset.as_bytes()) {
                let (decoded, _, _) = enc.decode(bytes);
                return decoded.into_owned();
            }
    }
    String::from_utf8_lossy(bytes).to_string()
}

pub fn build_curl_command(node: &TreeNode, env: Option<&EnvConfig>) -> String {
    let vars = env.map(|e| e.vars.clone()).unwrap_or_default();
    let resolve = |s: &str| resolve_template(s, &vars);
    let final_url = build_final_url(node, &vars).unwrap_or_else(|_| resolve(node.url_str()));
    let mut parts = vec![format!("curl -X {}", node.method_str().to_uppercase())];
    parts.push(format!("'{}'", final_url.replace('\'', "'\\''")));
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

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag: String,
    pub html_url: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
}

fn match_platform_asset(assets: &[serde_json::Value]) -> Option<(String, String)> {
    let patterns: &[&str] = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        &["macos-arm64.dmg", "aarch64.dmg", ".dmg"]
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        &["macos-x64.dmg", "x86_64.dmg", ".dmg"]
    } else if cfg!(target_os = "windows") {
        &["windows-x64-setup.exe", "-setup.exe", ".exe"]
    } else {
        &["linux-amd64.deb", ".deb", ".appimage"]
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
    None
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
    let val: serde_json::Value = serde_json::from_str(&body_text)
        .map_err(|e| format!("解析版本信息失败: {e}"))?;
    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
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
        html_url,
        asset_name,
        asset_url,
    })
}

/// Stream-download a GitHub Release installer into Downloads, updating progress atomics in real time.
pub async fn download_release_asset(
    url: &str,
    filename: &str,
    downloaded: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
) -> Result<std::path::PathBuf, String> {
    let client = reqwest::Client::builder()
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
    let dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(filename);
    let part_path = dir.join(format!("{filename}.part"));
    let mut file = std::fs::File::create(&part_path)
        .map_err(|e| format!("创建临时安装包失败: {e}"))?;
    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("读取更新包数据失败: {e}"))?;
        file.write_all(&chunk)
            .map_err(|e| format!("写入安装包失败: {e}"))?;
        downloaded.fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }
    file.flush().map_err(|e| format!("写入安装包失败: {e}"))?;
    drop(file);
    std::fs::rename(&part_path, &path).map_err(|e| format!("保存安装包失败: {e}"))?;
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
    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(conc));
    let started = Instant::now();
    let mut handles = Vec::with_capacity(total);

    for _ in 0..total {
        let permit = sem.clone().acquire_owned().await.unwrap();
        let n = node.clone();
        let e = env.clone();
        let pm = proxy_mode.clone();
        let pc = proxy_config.clone();
        let ck = cookies.clone();
        handles.push(tokio::spawn(async move {
            let _p = permit;
            let t0 = Instant::now();
            let res = execute_request(n, e, pm, pc, &ck).await;
            let ms = t0.elapsed().as_millis() as u64;
            let is_ok = res.is_ok_and(|r| (200..400).contains(&r.status));
            (is_ok, ms)
        }));
    }

    let mut latencies = Vec::with_capacity(total);
    let mut ok = 0usize;
    let mut fail = 0usize;
    for h in handles {
        if let Ok((is_ok, ms)) = h.await {
            if is_ok {
                ok += 1;
            } else {
                fail += 1;
            }
            latencies.push(ms);
        } else {
            fail += 1;
        }
    }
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

    #[test]
    fn build_final_url_never_duplicates_synced_params() {
        let node = TreeNode {
            id: "r1".into(),
            name: "Test".into(),
            node_type: "request".into(),
            parent_id: None,
            method: Some("GET".into()),
            url: Some("https://api.example.com/items?page=1&size=20".into()),
            headers: vec![],
            params: vec![
                crate::model::KVItem {
                    id: "p1".into(),
                    key: "page".into(),
                    value: "1".into(),
                    enabled: true,
                    description: None,
                },
                crate::model::KVItem {
                    id: "p2".into(),
                    key: "size".into(),
                    value: "20".into(),
                    enabled: true,
                    description: None,
                },
            ],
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
        };
        let url = build_final_url(&node, &HashMap::new()).unwrap();
        assert_eq!(url, "https://api.example.com/items?page=1&size=20");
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

        let node = TreeNode {
            id: "test-req".into(),
            name: "Local Test".into(),
            node_type: "request".into(),
            parent_id: None,
            method: Some("GET".into()),
            url: Some(format!("http://{addr}/ping")),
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
        };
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
}

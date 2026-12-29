use crate::model::{AuthConfig, KVItem, TreeNode, WorkspaceRecord, new_id};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Auto-detect and import Postman v2.1, Apifox, Bruno (JSON / .bru), Insomnia v4,
/// HAR 1.2, WePost JSON, or OpenAPI 3.x / Swagger 2.0 (both JSON & YAML).
pub fn import_postman_or_openapi(raw_input: &str) -> Result<(Vec<TreeNode>, &'static str), String> {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return Err("导入内容为空".to_string());
    }

    // Non-JSON text: check Bruno `.bru` first, then OpenAPI / Swagger YAML
    if !trimmed.starts_with('{') && !trimmed.starts_with('[') {
        if trimmed.contains("meta {")
            || trimmed.contains("get {")
            || trimmed.contains("post {")
            || trimmed.contains("put {")
            || trimmed.contains("delete {")
            || trimmed.contains("patch {")
        {
            let node = parse_bru_content(trimmed, "Imported Request", None)?;
            return Ok((vec![node], "Bruno (.bru)"));
        }
        if (trimmed.contains("openapi:")
            || trimmed.contains("swagger:")
            || trimmed.contains("paths:"))
            && let Ok(yaml_val) = parse_yaml_to_json(trimmed)
            && (yaml_val.get("openapi").is_some()
                || yaml_val.get("swagger").is_some()
                || yaml_val.get("paths").is_some())
        {
            let nodes = import_openapi(&yaml_val)?;
            return Ok((nodes, "OpenAPI / Swagger (YAML)"));
        }
        return Err(
            "未识别的格式：请导入 Postman / Apifox / Bruno / OpenAPI (JSON/YAML) / Swagger / HAR / Insomnia / WePost JSON 或 .bru 文件"
                .to_string(),
        );
    }

    let val: Value = serde_json::from_str(trimmed).map_err(|e| format!("不是有效的 JSON: {e}"))?;

    // 0. HAR 1.2 HTTP Archive (Chrome / Firefox / Charles DevTools export)
    if val
        .pointer("/log/entries")
        .and_then(|v| v.as_array())
        .is_some()
    {
        let nodes = import_har_12(&val)?;
        return Ok((nodes, "HAR 1.2"));
    }

    // 1. WePost Native Export / Backup JSON
    if val.get("wepost_export").is_some()
        || (val.get("nodes").and_then(|v| v.as_array()).is_some()
            && val.get("openapi").is_none()
            && val.get("info").is_none())
        || val.get("workspaces").and_then(|v| v.as_array()).is_some()
    {
        let nodes = import_wepost_json(&val)?;
        return Ok((nodes, "WePost JSON"));
    }

    // 2. Apifox Project JSON
    if val.get("apifoxProject").is_some()
        || val
            .get("apiCollection")
            .and_then(|v| v.as_array())
            .is_some()
    {
        let nodes = import_apifox_json(&val)?;
        return Ok((nodes, "Apifox"));
    }

    // 3. Bruno Collection JSON
    if val.get("items").and_then(|v| v.as_array()).is_some()
        && (val.get("brunoConfig").is_some()
            || val.get("version").is_some()
            || val
                .get("items")
                .and_then(|v| v.as_array())
                .is_some_and(|arr| {
                    arr.iter().any(|it| {
                        matches!(
                            it.get("type").and_then(|t| t.as_str()),
                            Some("http" | "http-request" | "graphql" | "folder")
                        )
                    })
                }))
    {
        let nodes = import_bruno_json(&val)?;
        return Ok((nodes, "Bruno JSON"));
    }

    // 4. Insomnia v4 Export JSON
    if val.get("_type").and_then(|v| v.as_str()) == Some("export")
        && val.get("resources").and_then(|v| v.as_array()).is_some()
    {
        let nodes = import_insomnia_v4(&val)?;
        return Ok((nodes, "Insomnia v4"));
    }

    // 5. Postman Collection v2.1
    if val.get("info").is_some() && val.get("item").is_some() {
        let nodes = import_postman_v21(&val)?;
        return Ok((nodes, "Postman v2.1"));
    }

    // 6. OpenAPI 3.x / Swagger 2.0
    if val.get("openapi").is_some() || val.get("swagger").is_some() || val.get("paths").is_some() {
        let nodes = import_openapi(&val)?;
        return Ok((nodes, "OpenAPI / Swagger"));
    }

    Err(
        "未识别的格式：支持 Postman v2.1、Apifox、Bruno (JSON / .bru)、OpenAPI 3.x、Swagger 2.0、Insomnia v4 与 WePost JSON"
            .to_string(),
    )
}

/// Import from a filesystem path: supports single JSON/`.bru` file OR a Bruno collection directory.
pub fn import_from_path(path: &Path) -> Result<(Vec<TreeNode>, &'static str), String> {
    if path.is_dir() {
        return import_bruno_dir(path);
    }
    let raw = std::fs::read_to_string(path).map_err(|e| format!("读取文件失败: {e}"))?;
    if path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bru"))
    {
        let fallback_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Bruno Request");
        let node = parse_bru_content(&raw, fallback_name, None)?;
        return Ok((vec![node], "Bruno (.bru)"));
    }
    import_postman_or_openapi(&raw)
}

fn extract_postman_description(val: Option<&Value>) -> Option<String> {
    let v = val?;
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Object(o) => o
            .get("content")
            .and_then(|c| c.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        _ => None,
    }
}

fn postman_auth_field(section: &Value, key: &str) -> Option<String> {
    if let Some(arr) = section.as_array() {
        return arr
            .iter()
            .find(|x| x.get("key").and_then(|k| k.as_str()) == Some(key))
            .and_then(|x| x.get("value"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
    }
    if let Some(obj) = section.as_object() {
        return obj.get(key).and_then(|v| v.as_str()).map(str::to_string);
    }
    None
}

enum PostmanAuthDirective {
    Inherit,
    NoAuth,
    Configured(AuthConfig),
}

fn parse_postman_auth(val: Option<&Value>) -> PostmanAuthDirective {
    let Some(a) = val else {
        return PostmanAuthDirective::Inherit;
    };
    let Some(t) = a.get("type").and_then(|v| v.as_str()) else {
        return PostmanAuthDirective::Inherit;
    };
    match t {
        "noauth" => PostmanAuthDirective::NoAuth,
        "bearer" => {
            let tok = a.get("bearer").and_then(|b| postman_auth_field(b, "token"));
            PostmanAuthDirective::Configured(AuthConfig {
                auth_type: "bearer".to_string(),
                token: tok,
                ..Default::default()
            })
        }
        "basic" => {
            let username = a
                .get("basic")
                .and_then(|b| postman_auth_field(b, "username"));
            let password = a
                .get("basic")
                .and_then(|b| postman_auth_field(b, "password"));
            PostmanAuthDirective::Configured(AuthConfig {
                auth_type: "basic".to_string(),
                username,
                password,
                ..Default::default()
            })
        }
        "apikey" => {
            let key_name = a.get("apikey").and_then(|b| postman_auth_field(b, "key"));
            let key_val = a.get("apikey").and_then(|b| postman_auth_field(b, "value"));
            let key_in = a
                .get("apikey")
                .and_then(|b| postman_auth_field(b, "in"))
                .or_else(|| Some("header".to_string()));
            PostmanAuthDirective::Configured(AuthConfig {
                auth_type: "apikey".to_string(),
                api_key_name: key_name,
                api_key_value: key_val,
                api_key_in: key_in,
                ..Default::default()
            })
        }
        "oauth2" => {
            let sec = a.get("oauth2");
            let token_url = sec.and_then(|b| postman_auth_field(b, "accessTokenUrl"));
            let client_id = sec.and_then(|b| postman_auth_field(b, "clientId"));
            let client_secret = sec.and_then(|b| postman_auth_field(b, "clientSecret"));
            let scope = sec.and_then(|b| postman_auth_field(b, "scope"));
            PostmanAuthDirective::Configured(AuthConfig {
                auth_type: "oauth2".to_string(),
                oauth2_token_url: token_url,
                oauth2_client_id: client_id,
                oauth2_client_secret: client_secret,
                oauth2_scope: scope,
                ..Default::default()
            })
        }
        _ => PostmanAuthDirective::NoAuth,
    }
}

fn resolve_inherited_auth(
    own: PostmanAuthDirective,
    inherited: &Option<AuthConfig>,
) -> Option<AuthConfig> {
    match own {
        PostmanAuthDirective::Inherit => inherited.clone(),
        PostmanAuthDirective::NoAuth => None,
        PostmanAuthDirective::Configured(cfg) => Some(cfg),
    }
}

fn extract_postman_events(val: &Value) -> (Option<String>, Option<String>) {
    let Some(events) = val.get("event").and_then(|v| v.as_array()) else {
        return (None, None);
    };
    let mut pre_parts: Vec<String> = Vec::new();
    let mut post_parts: Vec<String> = Vec::new();

    for ev in events {
        let listen = ev.get("listen").and_then(|v| v.as_str()).unwrap_or("");
        let code = ev
            .get("script")
            .and_then(|s| s.get("exec"))
            .and_then(|e| match e {
                Value::Array(lines) => {
                    let joined: Vec<&str> = lines.iter().filter_map(|l| l.as_str()).collect();
                    Some(joined.join("\n"))
                }
                Value::String(s) => Some(s.clone()),
                _ => None,
            });
        let Some(code) = code else {
            continue;
        };
        if code.trim().is_empty() {
            continue;
        }
        match listen {
            "prerequest" => pre_parts.push(code),
            "test" => post_parts.push(code),
            _ => {}
        }
    }

    let pre = if pre_parts.is_empty() {
        None
    } else {
        Some(pre_parts.join("\n"))
    };
    let post = if post_parts.is_empty() {
        None
    } else {
        Some(post_parts.join("\n"))
    };
    (pre, post)
}

fn parse_postman_url(url_val: Option<&Value>) -> (String, Vec<KVItem>) {
    match url_val {
        Some(Value::String(s)) => {
            let (_, params) = crate::curl_import::split_url_query(s);
            (s.clone(), params)
        }
        Some(Value::Object(o)) => {
            // Parse url.query array directly if present, preserving disabled & description
            let mut explicit_params: Option<Vec<KVItem>> = None;
            if let Some(qarr) = o.get("query").and_then(|v| v.as_array()) {
                let mut items = Vec::new();
                for q in qarr {
                    if let Some(k) = q.get("key").and_then(|v| v.as_str()) {
                        items.push(KVItem {
                            id: new_id(),
                            key: k.to_string(),
                            value: q
                                .get("value")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            enabled: !q.get("disabled").and_then(|v| v.as_bool()).unwrap_or(false),
                            description: extract_postman_description(q.get("description")),
                        });
                    }
                }
                explicit_params = Some(items);
            }

            let raw_str = o
                .get("raw")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);

            let url = if let Some(raw) = raw_str {
                raw
            } else {
                // Reconstruct URL from protocol, host, port, path
                let protocol = o
                    .get("protocol")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());

                let host = match o.get("host") {
                    Some(Value::Array(parts)) => parts
                        .iter()
                        .filter_map(|p| p.as_str())
                        .collect::<Vec<_>>()
                        .join("."),
                    Some(Value::String(s)) => s.clone(),
                    _ => String::new(),
                };

                let port = match o.get("port") {
                    Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
                    Some(Value::Number(n)) => Some(n.to_string()),
                    _ => None,
                };

                let path_str = match o.get("path") {
                    Some(Value::Array(parts)) => {
                        let segs: Vec<&str> = parts
                            .iter()
                            .filter_map(|p| p.as_str())
                            .map(|s| s.trim_matches('/'))
                            .filter(|s| !s.is_empty())
                            .collect();
                        if segs.is_empty() {
                            String::new()
                        } else {
                            format!("/{}", segs.join("/"))
                        }
                    }
                    Some(Value::String(s)) if !s.is_empty() => {
                        if s.starts_with('/') {
                            s.clone()
                        } else {
                            format!("/{s}")
                        }
                    }
                    _ => String::new(),
                };

                let mut built = String::new();
                if let Some(proto) = protocol {
                    built.push_str(proto.trim_end_matches(':'));
                    built.push_str("://");
                } else if !host.is_empty() && !host.starts_with("{{") && !host.contains("://") {
                    if port.as_deref() == Some("443") {
                        built.push_str("https://");
                    } else {
                        built.push_str("http://");
                    }
                }
                built.push_str(host.trim_end_matches('/'));
                if let Some(p) = &port {
                    built.push(':');
                    built.push_str(p);
                }
                built.push_str(&path_str);

                // Append enabled query parameters if present
                if let Some(ref qp) = explicit_params {
                    let active: Vec<String> = qp
                        .iter()
                        .filter(|p| p.enabled && !p.key.is_empty())
                        .map(|p| {
                            if p.value.is_empty() {
                                p.key.clone()
                            } else {
                                format!("{}={}", p.key, p.value)
                            }
                        })
                        .collect();
                    if !active.is_empty() {
                        built.push('?');
                        built.push_str(&active.join("&"));
                    }
                }
                built
            };

            let params = match explicit_params {
                Some(items) if !items.is_empty() => items,
                Some(_) if !url.contains('?') => vec![],
                _ => crate::curl_import::split_url_query(&url).1,
            };

            (url, params)
        }
        _ => (String::new(), Vec::new()),
    }
}

fn import_postman_v21(root: &Value) -> Result<Vec<TreeNode>, String> {
    let col_name = root
        .get("info")
        .and_then(|i| i.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("Postman Collection")
        .to_string();
    let col_auth = resolve_inherited_auth(parse_postman_auth(root.get("auth")), &None);
    let (col_pre, col_post) = extract_postman_events(root);
    let col_docs = extract_postman_description(root.get("info").and_then(|i| i.get("description")));
    let col_id = new_id();
    let mut nodes = vec![TreeNode {
        id: col_id.clone(),
        name: col_name,
        node_type: "collection".to_string(),
        parent_id: None,
        method: None,
        url: None,
        headers: vec![],
        params: vec![],
        body: None,
        body_type: None,
        form_params: vec![],
        auth: col_auth.clone(),
        plugin_protocol: None,
        plugin_payload: None,
        pre_script: col_pre,
        post_script: col_post,
        docs: col_docs,
        saved_example: None,
        response_notes: HashMap::new(),
        is_draft: None,
    }];

    fn walk_items(
        items: &[Value],
        parent_id: &str,
        inherited_auth: &Option<AuthConfig>,
        out: &mut Vec<TreeNode>,
    ) {
        for item in items {
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Untitled")
                .to_string();
            if let Some(children) = item.get("item").and_then(|v| v.as_array()) {
                let fid = new_id();
                let folder_auth =
                    resolve_inherited_auth(parse_postman_auth(item.get("auth")), inherited_auth);
                let (f_pre, f_post) = extract_postman_events(item);
                out.push(TreeNode {
                    id: fid.clone(),
                    name,
                    node_type: "folder".to_string(),
                    parent_id: Some(parent_id.to_string()),
                    method: None,
                    url: None,
                    headers: vec![],
                    params: vec![],
                    body: None,
                    body_type: None,
                    form_params: vec![],
                    auth: folder_auth.clone(),
                    plugin_protocol: None,
                    plugin_payload: None,
                    pre_script: f_pre,
                    post_script: f_post,
                    docs: extract_postman_description(item.get("description")),
                    is_draft: None,
                    saved_example: None,
                    response_notes: HashMap::new(),
                });
                walk_items(children, &fid, &folder_auth, out);
            } else if let Some(req) = item.get("request") {
                let mut method = req
                    .get("method")
                    .and_then(|v| v.as_str())
                    .unwrap_or("GET")
                    .to_uppercase();
                let (url, params) = parse_postman_url(req.get("url"));

                let mut headers = Vec::new();
                if let Some(harr) = req.get("header").and_then(|v| v.as_array()) {
                    for h in harr {
                        if let Some(k) = h.get("key").and_then(|v| v.as_str()) {
                            headers.push(KVItem {
                                id: new_id(),
                                key: k.to_string(),
                                value: h
                                    .get("value")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                enabled: !h
                                    .get("disabled")
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(false),
                                description: extract_postman_description(h.get("description")),
                            });
                        }
                    }
                }

                let mut body: Option<String> = None;
                let mut body_type = "none".to_string();
                let mut form_params: Vec<KVItem> = Vec::new();
                let mut plugin_payload: Option<HashMap<String, Value>> = None;

                if let Some(b) = req.get("body") {
                    let mode = b.get("mode").and_then(|v| v.as_str()).unwrap_or("");
                    match mode {
                        "urlencoded" => {
                            body_type = "urlencoded".to_string();
                            if let Some(arr) = b.get("urlencoded").and_then(|v| v.as_array()) {
                                for entry in arr {
                                    if let Some(k) = entry.get("key").and_then(|v| v.as_str()) {
                                        form_params.push(KVItem {
                                            id: new_id(),
                                            key: k.to_string(),
                                            value: entry
                                                .get("value")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("")
                                                .to_string(),
                                            enabled: !entry
                                                .get("disabled")
                                                .and_then(|v| v.as_bool())
                                                .unwrap_or(false),
                                            description: extract_postman_description(
                                                entry.get("description"),
                                            ),
                                        });
                                    }
                                }
                            }
                        }
                        "formdata" => {
                            body_type = "form-data".to_string();
                            if let Some(arr) = b.get("formdata").and_then(|v| v.as_array()) {
                                for entry in arr {
                                    if let Some(k) = entry.get("key").and_then(|v| v.as_str()) {
                                        let is_file = entry.get("type").and_then(|v| v.as_str())
                                            == Some("file");
                                        let val_str = if is_file {
                                            let src = match entry.get("src") {
                                                Some(Value::String(s)) => s.clone(),
                                                Some(Value::Array(a)) => a
                                                    .first()
                                                    .and_then(|v| v.as_str())
                                                    .unwrap_or("")
                                                    .to_string(),
                                                _ => String::new(),
                                            };
                                            if src.is_empty() {
                                                String::new()
                                            } else {
                                                format!("@{src}")
                                            }
                                        } else {
                                            entry
                                                .get("value")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("")
                                                .to_string()
                                        };
                                        form_params.push(KVItem {
                                            id: new_id(),
                                            key: k.to_string(),
                                            value: val_str,
                                            enabled: !entry
                                                .get("disabled")
                                                .and_then(|v| v.as_bool())
                                                .unwrap_or(false),
                                            description: extract_postman_description(
                                                entry.get("description"),
                                            ),
                                        });
                                    }
                                }
                            }
                        }
                        "graphql" => {
                            method = "GQL".to_string();
                            body_type = "graphql".to_string();
                            if let Some(gql) = b.get("graphql") {
                                body = gql
                                    .get("query")
                                    .and_then(|v| v.as_str())
                                    .map(str::to_string);
                                let vars_str = match gql.get("variables") {
                                    Some(Value::String(s)) if !s.trim().is_empty() => {
                                        Some(s.clone())
                                    }
                                    Some(v) if !v.is_null() && !v.is_string() => {
                                        serde_json::to_string_pretty(v).ok()
                                    }
                                    _ => None,
                                };
                                if let Some(vs) = vars_str {
                                    let mut payload = HashMap::new();
                                    payload
                                        .insert("graphql_variables".to_string(), Value::String(vs));
                                    plugin_payload = Some(payload);
                                }
                            }
                        }
                        "raw" | "" => {
                            let raw = b.get("raw").and_then(|v| v.as_str()).map(str::to_string);
                            if let Some(ref r) = raw
                                && !r.trim().is_empty()
                            {
                                let lang = b
                                    .pointer("/options/raw/language")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_ascii_lowercase());
                                body_type = match lang.as_deref() {
                                    Some("json") => "json".to_string(),
                                    Some("xml") => "xml".to_string(),
                                    Some("text") | Some("html") | Some("javascript") => {
                                        "text".to_string()
                                    }
                                    _ => "json".to_string(),
                                };
                            }
                            body = raw;
                        }
                        _ => {}
                    }
                }

                let auth =
                    resolve_inherited_auth(parse_postman_auth(req.get("auth")), inherited_auth);

                let (pre_script, post_script) = {
                    let (p1, t1) = extract_postman_events(item);
                    let (p2, t2) = extract_postman_events(req);
                    (p1.or(p2), t1.or(t2))
                };

                out.push(TreeNode {
                    id: new_id(),
                    name,
                    node_type: "request".to_string(),
                    parent_id: Some(parent_id.to_string()),
                    method: Some(method),
                    url: Some(url),
                    headers,
                    params,
                    body,
                    body_type: Some(body_type),
                    form_params,
                    auth,
                    plugin_protocol: None,
                    plugin_payload,
                    pre_script,
                    post_script,
                    docs: extract_postman_description(
                        req.get("description").or_else(|| item.get("description")),
                    ),
                    saved_example: None,
                    response_notes: HashMap::new(),
                    is_draft: Some(false),
                });
            }
        }
    }

    if let Some(items) = root.get("item").and_then(|v| v.as_array()) {
        walk_items(items, &col_id, &col_auth, &mut nodes);
    }
    Ok(nodes)
}

/// Resolve a local RFC 6901 JSON Pointer (`#/...`) against `root`.
fn resolve_json_pointer<'a>(root: &'a Value, pointer: &str) -> Option<&'a Value> {
    if pointer == "#" {
        return Some(root);
    }
    let rest = pointer.strip_prefix("#/")?;
    let mut cur = root;
    for raw_seg in rest.split('/') {
        let seg = raw_seg.replace("~1", "/").replace("~0", "~");
        match cur {
            Value::Object(map) => cur = map.get(&seg)?,
            Value::Array(arr) => {
                let idx: usize = seg.parse().ok()?;
                cur = arr.get(idx)?;
            }
            _ => return None,
        }
    }
    Some(cur)
}

/// Recursively resolve local `$ref` and merge `allOf` schemas with cycle protection.
fn resolve_openapi_value(
    root: &Value,
    val: &Value,
    visited: &mut HashSet<String>,
    depth: usize,
) -> Value {
    if depth > 16 {
        return val.clone();
    }
    let Some(obj) = val.as_object() else {
        return val.clone();
    };

    // 1. Resolve local `$ref`
    let mut resolved_obj = if let Some(ref_str) = obj.get("$ref").and_then(|v| v.as_str()) {
        if ref_str.starts_with('#') {
            if visited.contains(ref_str) {
                return Value::Object(Map::new());
            }
            visited.insert(ref_str.to_string());
            let target = resolve_json_pointer(root, ref_str)
                .map(|t| resolve_openapi_value(root, t, visited, depth + 1))
                .unwrap_or_else(|| Value::Object(Map::new()));
            visited.remove(ref_str);
            let mut merged = match target {
                Value::Object(m) => m,
                other => return other,
            };
            // Preserve sibling overrides (description, example, etc.)
            for (k, v) in obj {
                if k != "$ref" {
                    merged.insert(k.clone(), v.clone());
                }
            }
            merged
        } else {
            obj.clone()
        }
    } else {
        obj.clone()
    };

    // 2. Merge `allOf` subschemas
    if let Some(all_of) = resolved_obj.remove("allOf").and_then(|v| match v {
        Value::Array(a) => Some(a),
        _ => None,
    }) {
        let mut merged_props = Map::new();
        let mut merged_required: Vec<Value> = Vec::new();
        let mut merged_schema = Map::new();

        for sub in all_of {
            let sub_resolved = resolve_openapi_value(root, &sub, visited, depth + 1);
            if let Some(sm) = sub_resolved.as_object() {
                for (k, v) in sm {
                    match k.as_str() {
                        "properties" => {
                            if let Some(pm) = v.as_object() {
                                for (pk, pv) in pm {
                                    merged_props.insert(pk.clone(), pv.clone());
                                }
                            }
                        }
                        "required" => {
                            if let Some(req_arr) = v.as_array() {
                                for r in req_arr {
                                    if !merged_required.contains(r) {
                                        merged_required.push(r.clone());
                                    }
                                }
                            }
                        }
                        _ => {
                            merged_schema.entry(k.clone()).or_insert_with(|| v.clone());
                        }
                    }
                }
            }
        }

        // Overlay outer object properties on top
        if let Some(outer_props) = resolved_obj.remove("properties")
            && let Some(pm) = outer_props.as_object()
        {
            for (pk, pv) in pm {
                merged_props.insert(pk.clone(), pv.clone());
            }
        }
        if let Some(outer_req) = resolved_obj.remove("required")
            && let Some(req_arr) = outer_req.as_array()
        {
            for r in req_arr {
                if !merged_required.contains(r) {
                    merged_required.push(r.clone());
                }
            }
        }
        for (k, v) in resolved_obj {
            merged_schema.insert(k, v);
        }
        if !merged_props.is_empty() {
            merged_schema.insert("properties".to_string(), Value::Object(merged_props));
            merged_schema
                .entry("type".to_string())
                .or_insert_with(|| json!("object"));
        }
        if !merged_required.is_empty() {
            merged_schema.insert("required".to_string(), Value::Array(merged_required));
        }
        resolved_obj = merged_schema;
    }

    Value::Object(resolved_obj)
}

/// Synthesize a realistic example JSON value from an OpenAPI/Swagger schema.
fn synthesize_example_from_schema(
    root: &Value,
    schema: &Value,
    visited: &mut HashSet<String>,
    depth: usize,
) -> Value {
    if depth > 10 {
        return json!({});
    }
    // Track `$ref` at this level to avoid infinite recursion on self-referencing types
    let ref_key = schema
        .get("$ref")
        .and_then(|v| v.as_str())
        .filter(|s| s.starts_with('#'))
        .map(str::to_string);

    if let Some(ref rk) = ref_key
        && visited.contains(rk)
    {
        return json!({});
    }

    let resolved = resolve_openapi_value(root, schema, visited, depth);
    if let Some(ref rk) = ref_key {
        visited.insert(rk.clone());
    }

    let result = synthesize_resolved_schema(root, &resolved, visited, depth);

    if let Some(ref rk) = ref_key {
        visited.remove(rk);
    }
    result
}

fn synthesize_resolved_schema(
    root: &Value,
    schema: &Value,
    visited: &mut HashSet<String>,
    depth: usize,
) -> Value {
    let Some(obj) = schema.as_object() else {
        return json!({});
    };

    if let Some(ex) = obj.get("example") {
        return ex.clone();
    }
    if let Some(def) = obj.get("default") {
        return def.clone();
    }
    if let Some(first_enum) = obj
        .get("enum")
        .and_then(|e| e.as_array())
        .and_then(|a| a.first())
    {
        return first_enum.clone();
    }
    if let Some(sub) = obj
        .get("oneOf")
        .or_else(|| obj.get("anyOf"))
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
    {
        return synthesize_example_from_schema(root, sub, visited, depth + 1);
    }

    let explicit_type = obj.get("type").and_then(|v| {
        v.as_str().or_else(|| {
            // OpenAPI 3.1 / JSON Schema 2020-12: `type: ["string", "null"]`
            v.as_array().and_then(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str())
                    .find(|t| *t != "null")
                    .or_else(|| arr.first().and_then(|x| x.as_str()))
            })
        })
    });
    let inferred_type = explicit_type.unwrap_or_else(|| {
        if obj.contains_key("properties") {
            "object"
        } else if obj.contains_key("items") {
            "array"
        } else {
            "object"
        }
    });

    match inferred_type {
        "object" => {
            let mut out = Map::new();
            if let Some(props) = obj.get("properties").and_then(|p| p.as_object()) {
                for (pk, pv) in props {
                    out.insert(
                        pk.clone(),
                        synthesize_example_from_schema(root, pv, visited, depth + 1),
                    );
                }
            } else if let Some(addl) = obj.get("additionalProperties")
                && addl.is_object()
            {
                out.insert(
                    "key".to_string(),
                    synthesize_example_from_schema(root, addl, visited, depth + 1),
                );
            }
            Value::Object(out)
        }
        "array" => {
            if let Some(items) = obj.get("items") {
                Value::Array(vec![synthesize_example_from_schema(
                    root,
                    items,
                    visited,
                    depth + 1,
                )])
            } else {
                Value::Array(vec![])
            }
        }
        "string" => match obj.get("format").and_then(|v| v.as_str()) {
            Some("email") => json!("user@example.com"),
            Some("uuid") => json!("00000000-0000-0000-0000-000000000000"),
            Some("date") => json!("2025-01-01"),
            Some("date-time") => json!("2025-01-01T00:00:00Z"),
            Some("uri") | Some("url") => json!("https://example.com"),
            Some("ipv4") => json!("127.0.0.1"),
            _ => json!("string"),
        },
        "integer" => json!(0),
        "number" => json!(0.0),
        "boolean" => json!(true),
        "null" => Value::Null,
        _ => json!({}),
    }
}

fn scalar_value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn extract_openapi_base_url(root: &Value) -> String {
    // OpenAPI 3.x `servers`
    if let Some(server) = root
        .get("servers")
        .and_then(|s| s.as_array())
        .and_then(|a| a.first())
        && let Some(raw_url) = server.get("url").and_then(|v| v.as_str())
        && !raw_url.trim().is_empty()
    {
        let mut resolved = raw_url.trim().to_string();
        if let Some(vars) = server.get("variables").and_then(|v| v.as_object()) {
            for (k, v) in vars {
                if let Some(def) = v.get("default").and_then(|d| d.as_str()) {
                    resolved = resolved.replace(&format!("{{{k}}}"), def);
                }
            }
        }
        return resolved.trim_end_matches('/').to_string();
    }

    // Swagger 2.0 `schemes` / `host` / `basePath`
    let host = root
        .get("host")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let base_path = root
        .get("basePath")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");

    if !host.is_empty() {
        let scheme = root
            .get("schemes")
            .and_then(|s| s.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .unwrap_or("https");
        let bp = base_path.trim_end_matches('/');
        let normalized_bp = if bp.is_empty() || bp == "/" {
            String::new()
        } else if bp.starts_with('/') {
            bp.to_string()
        } else {
            format!("/{bp}")
        };
        return format!("{scheme}://{host}{normalized_bp}");
    }

    if !base_path.is_empty() && base_path != "/" {
        let bp = base_path.trim_end_matches('/');
        let normalized_bp = if bp.starts_with('/') {
            bp.to_string()
        } else {
            format!("/{bp}")
        };
        return format!("{{{{baseUrl}}}}{normalized_bp}");
    }

    "{{baseUrl}}".to_string()
}

fn import_openapi(root: &Value) -> Result<Vec<TreeNode>, String> {
    let title = root
        .get("info")
        .and_then(|i| i.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("OpenAPI Collection")
        .to_string();
    let base_url = extract_openapi_base_url(root);

    let col_id = new_id();
    let mut nodes = vec![TreeNode {
        id: col_id.clone(),
        name: title,
        node_type: "collection".to_string(),
        parent_id: None,
        method: None,
        url: None,
        headers: vec![],
        params: vec![],
        body: None,
        body_type: None,
        form_params: vec![],
        auth: None,
        plugin_protocol: None,
        plugin_payload: None,
        pre_script: None,
        post_script: None,
        docs: root
            .get("info")
            .and_then(|i| i.get("description"))
            .and_then(|v| v.as_str())
            .map(str::to_string),
        saved_example: None,
        response_notes: HashMap::new(),
        is_draft: None,
    }];

    let Some(paths) = root.get("paths").and_then(|p| p.as_object()) else {
        return Err("OpenAPI 文档中未找到 `paths` 字段".to_string());
    };

    let mut tag_folders: HashMap<String, String> = HashMap::new();

    for (path_str, methods_val_raw) in paths {
        let mut visited = HashSet::new();
        let methods_val = resolve_openapi_value(root, methods_val_raw, &mut visited, 0);
        let Some(methods_obj) = methods_val.as_object() else {
            continue;
        };

        // Path-item-level parameters (inherited by all operations under this path)
        let path_params: Vec<Value> = methods_obj
            .get("parameters")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|p| {
                        let mut vis = HashSet::new();
                        resolve_openapi_value(root, p, &mut vis, 0)
                    })
                    .collect()
            })
            .unwrap_or_default();

        for (m_key, op_val) in methods_obj {
            let m_upper = m_key.to_uppercase();
            if !matches!(
                m_upper.as_str(),
                "GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "HEAD" | "OPTIONS"
            ) {
                continue;
            }
            let summary = op_val
                .get("summary")
                .or_else(|| op_val.get("operationId"))
                .and_then(|v| v.as_str())
                .unwrap_or(path_str)
                .to_string();
            let desc = op_val
                .get("description")
                .and_then(|v| v.as_str())
                .map(str::to_string);

            let parent_id = if let Some(tag) = op_val
                .get("tags")
                .and_then(|t| t.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_str())
            {
                if let Some(fid) = tag_folders.get(tag) {
                    fid.clone()
                } else {
                    let fid = new_id();
                    tag_folders.insert(tag.to_string(), fid.clone());
                    nodes.push(TreeNode {
                        id: fid.clone(),
                        name: tag.to_string(),
                        node_type: "folder".to_string(),
                        parent_id: Some(col_id.clone()),
                        method: None,
                        url: None,
                        headers: vec![],
                        params: vec![],
                        body: None,
                        body_type: None,
                        form_params: vec![],
                        auth: None,
                        plugin_protocol: None,
                        plugin_payload: None,
                        pre_script: None,
                        post_script: None,
                        docs: None,
                        is_draft: None,
                        saved_example: None,
                        response_notes: HashMap::new(),
                    });
                    fid
                }
            } else {
                col_id.clone()
            };

            // Merge path-item-level parameters with operation-level parameters (op overrides path)
            let mut merged_params: Vec<Value> = path_params.clone();
            if let Some(op_parr) = op_val.get("parameters").and_then(|v| v.as_array()) {
                for raw_p in op_parr {
                    let mut vis = HashSet::new();
                    let p = resolve_openapi_value(root, raw_p, &mut vis, 0);
                    let pname = p.get("name").and_then(|v| v.as_str());
                    let pin = p.get("in").and_then(|v| v.as_str());
                    if let (Some(n), Some(i)) = (pname, pin) {
                        if let Some(pos) = merged_params.iter().position(|ep| {
                            ep.get("name").and_then(|v| v.as_str()) == Some(n)
                                && ep.get("in").and_then(|v| v.as_str()) == Some(i)
                        }) {
                            merged_params[pos] = p;
                        } else {
                            merged_params.push(p);
                        }
                    } else {
                        merged_params.push(p);
                    }
                }
            }

            let mut params: Vec<KVItem> = Vec::new();
            let mut headers: Vec<KVItem> = Vec::new();
            let mut form_params: Vec<KVItem> = Vec::new();
            let mut swagger_body_schema: Option<Value> = None;

            for p in &merged_params {
                let loc = p.get("in").and_then(|v| v.as_str()).unwrap_or("");
                let example_val = p
                    .get("example")
                    .or_else(|| p.get("default"))
                    .or_else(|| p.get("schema").and_then(|s| s.get("example")))
                    .or_else(|| p.get("schema").and_then(|s| s.get("default")))
                    .map(scalar_value_to_string)
                    .unwrap_or_default();
                let pdesc = p
                    .get("description")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);

                match loc {
                    "query" => {
                        if let Some(pname) = p.get("name").and_then(|v| v.as_str()) {
                            params.push(KVItem {
                                id: new_id(),
                                key: pname.to_string(),
                                value: example_val,
                                enabled: true,
                                description: pdesc,
                            });
                        }
                    }
                    "header" => {
                        if let Some(hname) = p.get("name").and_then(|v| v.as_str()) {
                            headers.push(KVItem {
                                id: new_id(),
                                key: hname.to_string(),
                                value: example_val,
                                enabled: true,
                                description: pdesc,
                            });
                        }
                    }
                    "formData" => {
                        if let Some(fname) = p.get("name").and_then(|v| v.as_str()) {
                            form_params.push(KVItem {
                                id: new_id(),
                                key: fname.to_string(),
                                value: example_val,
                                enabled: true,
                                description: pdesc,
                            });
                        }
                    }
                    "body" => {
                        if let Some(sch) = p.get("schema") {
                            swagger_body_schema = Some(sch.clone());
                        }
                    }
                    _ => {}
                }
            }

            // Synthesize request body from OpenAPI 3 `requestBody` or Swagger 2 `in: "body"`
            let mut body: Option<String> = None;
            let mut body_type = "none".to_string();

            if let Some(rb_raw) = op_val.get("requestBody") {
                let mut vis = HashSet::new();
                let rb = resolve_openapi_value(root, rb_raw, &mut vis, 0);
                if let Some(content) = rb.get("content").and_then(|c| c.as_object()) {
                    let json_media = content.get("application/json").or_else(|| {
                        content
                            .iter()
                            .find(|(ct, _)| ct.to_ascii_lowercase().contains("json"))
                            .map(|(_, v)| v)
                    });
                    if let Some(media) = json_media {
                        body_type = "json".to_string();
                        let example_json = if let Some(ex) = media.get("example") {
                            ex.clone()
                        } else if let Some(ex_val) = media
                            .get("examples")
                            .and_then(|e| e.as_object())
                            .and_then(|m| m.values().next())
                            .and_then(|first| {
                                let mut v2 = HashSet::new();
                                let resolved_ex = resolve_openapi_value(root, first, &mut v2, 0);
                                resolved_ex.get("value").cloned()
                            })
                        {
                            ex_val
                        } else if let Some(schema) = media.get("schema") {
                            let mut v2 = HashSet::new();
                            synthesize_example_from_schema(root, schema, &mut v2, 0)
                        } else {
                            json!({})
                        };
                        body = Some(
                            serde_json::to_string_pretty(&example_json)
                                .unwrap_or_else(|_| "{\n  \n}".to_string()),
                        );
                    } else if let Some(media) = content
                        .get("application/x-www-form-urlencoded")
                        .or_else(|| content.get("multipart/form-data"))
                    {
                        let is_multipart = content.contains_key("multipart/form-data")
                            && !content.contains_key("application/x-www-form-urlencoded");
                        body_type = if is_multipart {
                            "form-data".to_string()
                        } else {
                            "urlencoded".to_string()
                        };
                        if let Some(schema) = media.get("schema") {
                            let mut v2 = HashSet::new();
                            let resolved_sch = resolve_openapi_value(root, schema, &mut v2, 0);
                            if let Some(props) =
                                resolved_sch.get("properties").and_then(|p| p.as_object())
                            {
                                for (pk, pv) in props {
                                    let mut v3 = HashSet::new();
                                    let ex = synthesize_example_from_schema(root, pv, &mut v3, 0);
                                    form_params.push(KVItem {
                                        id: new_id(),
                                        key: pk.clone(),
                                        value: scalar_value_to_string(&ex),
                                        enabled: true,
                                        description: pv
                                            .get("description")
                                            .and_then(|d| d.as_str())
                                            .map(str::to_string),
                                    });
                                }
                            }
                        }
                    } else {
                        body_type = "json".to_string();
                        body = Some("{\n  \n}".to_string());
                    }
                } else {
                    body_type = "json".to_string();
                    body = Some("{\n  \n}".to_string());
                }
            } else if let Some(schema) = swagger_body_schema {
                let mut vis = HashSet::new();
                let example_json = synthesize_example_from_schema(root, &schema, &mut vis, 0);
                body_type = "json".to_string();
                body = Some(
                    serde_json::to_string_pretty(&example_json)
                        .unwrap_or_else(|_| "{\n  \n}".to_string()),
                );
            } else if !form_params.is_empty() {
                let consumes_multipart = op_val
                    .get("consumes")
                    .or_else(|| root.get("consumes"))
                    .and_then(|c| c.as_array())
                    .is_some_and(|arr| {
                        arr.iter()
                            .any(|v| v.as_str() == Some("multipart/form-data"))
                    });
                body_type = if consumes_multipart {
                    "form-data".to_string()
                } else {
                    "urlencoded".to_string()
                };
            }

            if body_type == "json"
                && !headers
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

            nodes.push(TreeNode {
                id: new_id(),
                name: summary,
                node_type: "request".to_string(),
                parent_id: Some(parent_id),
                method: Some(m_upper),
                url: Some(format!("{base_url}{path_str}")),
                headers,
                params,
                body,
                body_type: Some(body_type),
                form_params,
                auth: None,
                plugin_protocol: None,
                plugin_payload: None,
                pre_script: None,
                post_script: None,
                docs: desc,
                saved_example: None,
                response_notes: HashMap::new(),
                is_draft: Some(false),
            });
        }
    }

    Ok(nodes)
}

fn import_wepost_json(val: &Value) -> Result<Vec<TreeNode>, String> {
    let mut raw_nodes: Vec<TreeNode> = Vec::new();
    if let Some(arr) = val.get("nodes").and_then(|v| v.as_array()) {
        for item in arr {
            if let Ok(n) = serde_json::from_value::<TreeNode>(item.clone()) {
                raw_nodes.push(n);
            }
        }
    } else if let Some(ws_arr) = val.get("workspaces").and_then(|v| v.as_array()) {
        for ws_v in ws_arr {
            if let Ok(ws) = serde_json::from_value::<WorkspaceRecord>(ws_v.clone()) {
                raw_nodes.extend(ws.nodes);
            }
        }
    }
    if raw_nodes.is_empty() {
        return Err("WePost JSON 中未找到有效接口节点".to_string());
    }
    // Remap all IDs to prevent collisions with existing workspace nodes.
    let mut id_map: HashMap<String, String> = HashMap::new();
    for n in &raw_nodes {
        id_map.insert(n.id.clone(), new_id());
    }
    let out: Vec<TreeNode> = raw_nodes
        .into_iter()
        .map(|mut n| {
            if let Some(mapped) = id_map.get(&n.id) {
                n.id = mapped.clone();
            }
            n.parent_id = n.parent_id.and_then(|pid| id_map.get(&pid).cloned());
            n.is_draft = None;
            n
        })
        .collect();
    Ok(out)
}

fn import_apifox_json(val: &Value) -> Result<Vec<TreeNode>, String> {
    let project_name = val
        .get("info")
        .and_then(|i| i.get("name"))
        .and_then(|n| n.as_str())
        .or_else(|| val.get("name").and_then(|n| n.as_str()))
        .unwrap_or("Apifox Imported");

    let mut out = Vec::new();
    let root_id = new_id();
    out.push(TreeNode::new_collection(root_id.clone(), project_name));

    let Some(collections) = val.get("apiCollection").and_then(|v| v.as_array()) else {
        return Err("Apifox JSON 缺少 apiCollection 字段".to_string());
    };

    fn parse_apifox_auth(auth: Option<&Value>) -> Option<AuthConfig> {
        let a = auth?;
        let t = a.get("type").and_then(|v| v.as_str()).unwrap_or("noauth");
        match t {
            "bearer" => Some(AuthConfig {
                auth_type: "bearer".to_string(),
                token: a
                    .get("bearer")
                    .and_then(|b| b.get("token"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                ..Default::default()
            }),
            "basic" => Some(AuthConfig {
                auth_type: "basic".to_string(),
                username: a
                    .get("basic")
                    .and_then(|b| b.get("username"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                password: a
                    .get("basic")
                    .and_then(|b| b.get("password"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                ..Default::default()
            }),
            "apikey" => Some(AuthConfig {
                auth_type: "apikey".to_string(),
                api_key_name: a
                    .get("apikey")
                    .and_then(|b| b.get("key"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                api_key_value: a
                    .get("apikey")
                    .and_then(|b| b.get("value"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                api_key_in: a
                    .get("apikey")
                    .and_then(|b| b.get("in"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or_else(|| Some("header".to_string())),
                ..Default::default()
            }),
            _ => None,
        }
    }

    fn walk_apifox_items(items: &[Value], parent_id: &str, out: &mut Vec<TreeNode>) {
        for item in items {
            if let Some(api) = item.get("api") {
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .or_else(|| api.get("name").and_then(|v| v.as_str()))
                    .unwrap_or("Untitled API");
                let method = api
                    .get("method")
                    .and_then(|v| v.as_str())
                    .unwrap_or("GET")
                    .to_uppercase();
                let path = api.get("path").and_then(|v| v.as_str()).unwrap_or("");
                let url = if path.starts_with("http://") || path.starts_with("https://") {
                    path.to_string()
                } else {
                    format!("{{{{baseUrl}}}}{path}")
                };

                let mut params = Vec::new();
                let mut headers = Vec::new();
                if let Some(p_obj) = api.get("parameters") {
                    if let Some(q_arr) = p_obj.get("query").and_then(|v| v.as_array()) {
                        for q in q_arr {
                            let k = q.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                            if k.is_empty() {
                                continue;
                            }
                            let v = q
                                .get("example")
                                .or_else(|| q.get("value"))
                                .and_then(|x| x.as_str())
                                .unwrap_or("");
                            let desc = q
                                .get("description")
                                .and_then(|x| x.as_str())
                                .filter(|s| !s.is_empty())
                                .map(str::to_string);
                            let enabled = q.get("enable").and_then(|x| x.as_bool()).unwrap_or(true);
                            params.push(KVItem {
                                id: new_id(),
                                key: k.to_string(),
                                value: v.to_string(),
                                enabled,
                                description: desc,
                            });
                        }
                    }
                    if let Some(h_arr) = p_obj.get("header").and_then(|v| v.as_array()) {
                        for h in h_arr {
                            let k = h.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                            if k.is_empty() {
                                continue;
                            }
                            let v = h
                                .get("example")
                                .or_else(|| h.get("value"))
                                .and_then(|x| x.as_str())
                                .unwrap_or("");
                            let desc = h
                                .get("description")
                                .and_then(|x| x.as_str())
                                .filter(|s| !s.is_empty())
                                .map(str::to_string);
                            let enabled = h.get("enable").and_then(|x| x.as_bool()).unwrap_or(true);
                            headers.push(KVItem {
                                id: new_id(),
                                key: k.to_string(),
                                value: v.to_string(),
                                enabled,
                                description: desc,
                            });
                        }
                    }
                }

                let mut body: Option<String> = None;
                let mut body_type = "none".to_string();
                let mut form_params = Vec::new();
                if let Some(rb) = api.get("requestBody") {
                    let rb_type = rb.get("type").and_then(|v| v.as_str()).unwrap_or("none");
                    match rb_type {
                        "application/json" | "json" => {
                            body_type = "json".to_string();
                            body = rb
                                .get("example")
                                .and_then(|v| v.as_str())
                                .map(str::to_string);
                        }
                        "application/xml" | "text/xml" | "xml" => {
                            body_type = "xml".to_string();
                            body = rb
                                .get("example")
                                .and_then(|v| v.as_str())
                                .map(str::to_string);
                        }
                        "multipart/form-data" | "application/x-www-form-urlencoded" => {
                            body_type = if rb_type.contains("multipart") {
                                "form-data".to_string()
                            } else {
                                "urlencoded".to_string()
                            };
                            if let Some(fp) = rb.get("parameters").and_then(|v| v.as_array()) {
                                for f in fp {
                                    let k =
                                        f.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                                    if k.is_empty() {
                                        continue;
                                    }
                                    let v = f
                                        .get("example")
                                        .or_else(|| f.get("value"))
                                        .and_then(|x| x.as_str())
                                        .unwrap_or("");
                                    let enabled =
                                        f.get("enable").and_then(|x| x.as_bool()).unwrap_or(true);
                                    form_params.push(KVItem {
                                        id: new_id(),
                                        key: k.to_string(),
                                        value: v.to_string(),
                                        enabled,
                                        description: f
                                            .get("description")
                                            .and_then(|x| x.as_str())
                                            .filter(|s| !s.is_empty())
                                            .map(str::to_string),
                                    });
                                }
                            }
                        }
                        "text/plain" | "raw" => {
                            body_type = "text".to_string();
                            body = rb
                                .get("example")
                                .and_then(|v| v.as_str())
                                .map(str::to_string);
                        }
                        _ => {}
                    }
                }

                let docs = api
                    .get("description")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string);

                let mut req = TreeNode::new_request(new_id(), name, Some(parent_id.to_string()));
                req.method = Some(method);
                req.url = Some(url);
                req.params = params;
                req.headers = headers;
                req.body = body;
                req.body_type = Some(body_type);
                req.form_params = form_params;
                req.auth = parse_apifox_auth(api.get("auth"));
                req.docs = docs;
                out.push(req);
            } else if let Some(children) = item.get("items").and_then(|v| v.as_array()) {
                let folder_name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Folder");
                if folder_name == "根目录" || folder_name.eq_ignore_ascii_case("root") {
                    walk_apifox_items(children, parent_id, out);
                } else {
                    let fid = new_id();
                    out.push(TreeNode::new_folder(
                        fid.clone(),
                        folder_name,
                        Some(parent_id.to_string()),
                    ));
                    walk_apifox_items(children, &fid, out);
                }
            }
        }
    }

    walk_apifox_items(collections, &root_id, &mut out);
    Ok(out)
}

fn import_bruno_json(val: &Value) -> Result<Vec<TreeNode>, String> {
    let col_name = val
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Bruno Collection");
    let mut out = Vec::new();
    let root_id = new_id();
    out.push(TreeNode::new_collection(root_id.clone(), col_name));

    fn walk_bruno_items(items: &[Value], parent_id: &str, out: &mut Vec<TreeNode>) {
        for item in items {
            let it_type = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Untitled");
            if it_type == "folder" || item.get("items").and_then(|v| v.as_array()).is_some() {
                let fid = new_id();
                out.push(TreeNode::new_folder(
                    fid.clone(),
                    name,
                    Some(parent_id.to_string()),
                ));
                if let Some(sub) = item.get("items").and_then(|v| v.as_array()) {
                    walk_bruno_items(sub, &fid, out);
                }
                continue;
            }
            let Some(req_v) = item.get("request") else {
                continue;
            };
            let method = if it_type == "graphql" {
                "GQL".to_string()
            } else {
                req_v
                    .get("method")
                    .and_then(|v| v.as_str())
                    .unwrap_or("GET")
                    .to_uppercase()
            };
            let url = req_v
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            let mut headers = Vec::new();
            if let Some(arr) = req_v.get("headers").and_then(|v| v.as_array()) {
                for h in arr {
                    let k = h.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if k.is_empty() {
                        continue;
                    }
                    headers.push(KVItem {
                        id: new_id(),
                        key: k.to_string(),
                        value: h
                            .get("value")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        enabled: h.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                        description: None,
                    });
                }
            }

            let mut params = Vec::new();
            if let Some(arr) = req_v.get("params").and_then(|v| v.as_array()) {
                for p in arr {
                    let pt = p.get("type").and_then(|v| v.as_str()).unwrap_or("query");
                    if pt != "query" {
                        continue;
                    }
                    let k = p.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if k.is_empty() {
                        continue;
                    }
                    params.push(KVItem {
                        id: new_id(),
                        key: k.to_string(),
                        value: p
                            .get("value")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        enabled: p.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                        description: None,
                    });
                }
            }

            let mut body: Option<String> = None;
            let mut body_type = "none".to_string();
            let mut form_params = Vec::new();
            if let Some(b) = req_v.get("body") {
                let mode = b.get("mode").and_then(|v| v.as_str()).unwrap_or("none");
                match mode {
                    "json" => {
                        body_type = "json".to_string();
                        body = b.get("json").and_then(|v| v.as_str()).map(str::to_string);
                    }
                    "xml" => {
                        body_type = "xml".to_string();
                        body = b.get("xml").and_then(|v| v.as_str()).map(str::to_string);
                    }
                    "text" => {
                        body_type = "text".to_string();
                        body = b.get("text").and_then(|v| v.as_str()).map(str::to_string);
                    }
                    "formUrlEncoded" => {
                        body_type = "urlencoded".to_string();
                        if let Some(arr) = b.get("formUrlEncoded").and_then(|v| v.as_array()) {
                            for f in arr {
                                let k = f.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                                if k.is_empty() {
                                    continue;
                                }
                                form_params.push(KVItem {
                                    id: new_id(),
                                    key: k.to_string(),
                                    value: f
                                        .get("value")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                    enabled: f
                                        .get("enabled")
                                        .and_then(|v| v.as_bool())
                                        .unwrap_or(true),
                                    description: None,
                                });
                            }
                        }
                    }
                    "multipartForm" => {
                        body_type = "form-data".to_string();
                        if let Some(arr) = b.get("multipartForm").and_then(|v| v.as_array()) {
                            for f in arr {
                                let k = f.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                                if k.is_empty() {
                                    continue;
                                }
                                form_params.push(KVItem {
                                    id: new_id(),
                                    key: k.to_string(),
                                    value: f
                                        .get("value")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                    enabled: f
                                        .get("enabled")
                                        .and_then(|v| v.as_bool())
                                        .unwrap_or(true),
                                    description: None,
                                });
                            }
                        }
                    }
                    "graphql" => {
                        body_type = "json".to_string();
                        body = b
                            .get("graphql")
                            .and_then(|g| g.get("query"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                    }
                    _ => {}
                }
            }

            let auth = req_v.get("auth").and_then(|a| {
                let mode = a.get("mode").and_then(|v| v.as_str()).unwrap_or("none");
                match mode {
                    "bearer" => Some(AuthConfig {
                        auth_type: "bearer".to_string(),
                        token: a
                            .get("bearer")
                            .and_then(|x| x.get("token"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        ..Default::default()
                    }),
                    "basic" => Some(AuthConfig {
                        auth_type: "basic".to_string(),
                        username: a
                            .get("basic")
                            .and_then(|x| x.get("username"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        password: a
                            .get("basic")
                            .and_then(|x| x.get("password"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        ..Default::default()
                    }),
                    "apikey" => Some(AuthConfig {
                        auth_type: "apikey".to_string(),
                        api_key_name: a
                            .get("apikey")
                            .and_then(|x| x.get("key"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        api_key_value: a
                            .get("apikey")
                            .and_then(|x| x.get("value"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        api_key_in: a
                            .get("apikey")
                            .and_then(|x| x.get("placement"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                            .or_else(|| Some("header".to_string())),
                        ..Default::default()
                    }),
                    _ => None,
                }
            });

            let pre_script = req_v
                .get("script")
                .and_then(|s| s.get("req"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string);
            let post_script = req_v
                .get("script")
                .and_then(|s| s.get("res"))
                .or_else(|| req_v.get("tests"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string);
            let docs = req_v
                .get("docs")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string);

            let mut node = TreeNode::new_request(new_id(), name, Some(parent_id.to_string()));
            node.method = Some(method);
            node.url = Some(url);
            node.headers = headers;
            node.params = params;
            node.body = body;
            node.body_type = Some(body_type);
            node.form_params = form_params;
            node.auth = auth;
            node.pre_script = pre_script;
            node.post_script = post_script;
            node.docs = docs;
            out.push(node);
        }
    }

    if let Some(items) = val.get("items").and_then(|v| v.as_array()) {
        walk_bruno_items(items, &root_id, &mut out);
    }
    Ok(out)
}

fn parse_bru_blocks(content: &str) -> Vec<(String, String)> {
    let mut blocks = Vec::new();
    let lines: Vec<&str> = content.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if let Some(header) = trimmed.strip_suffix('{') {
            let block_name = header.trim().to_string();
            if !block_name.is_empty() && !block_name.starts_with("//") {
                let mut depth = 1_i32;
                let mut body_lines = Vec::new();
                i += 1;
                while i < lines.len() && depth > 0 {
                    let l = lines[i];
                    let lt = l.trim();
                    if lt == "}" && depth == 1 {
                        i += 1;
                        break;
                    }
                    // Track brace balance on lines for nested JSON/scripts
                    for ch in l.chars() {
                        if ch == '{' {
                            depth += 1;
                        } else if ch == '}' {
                            depth -= 1;
                        }
                    }
                    if depth <= 0 {
                        i += 1;
                        break;
                    }
                    body_lines.push(l);
                    i += 1;
                }
                blocks.push((block_name, body_lines.join("\n")));
                continue;
            }
        }
        i += 1;
    }
    blocks
}

fn parse_bru_kv(body: &str) -> Vec<KVItem> {
    let mut out = Vec::new();
    for line in body.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") {
            continue;
        }
        let (enabled, rest) = if let Some(stripped) = t.strip_prefix('~') {
            (false, stripped.trim())
        } else {
            (true, t)
        };
        if let Some((k, v)) = rest.split_once(':') {
            let key = k.trim().trim_matches('"');
            if !key.is_empty() {
                out.push(KVItem {
                    id: new_id(),
                    key: key.to_string(),
                    value: v.trim().to_string(),
                    enabled,
                    description: None,
                });
            }
        }
    }
    out
}

fn parse_bru_content(
    content: &str,
    fallback_name: &str,
    parent_id: Option<String>,
) -> Result<TreeNode, String> {
    let blocks = parse_bru_blocks(content);
    let mut name = fallback_name.to_string();
    let mut method = "GET".to_string();
    let mut url = String::new();
    let mut headers = Vec::new();
    let mut params = Vec::new();
    let mut body: Option<String> = None;
    let mut body_type = "none".to_string();
    let mut form_params = Vec::new();
    let mut auth: Option<AuthConfig> = None;
    let mut pre_script: Option<String> = None;
    let mut post_script: Option<String> = None;
    let mut docs: Option<String> = None;

    for (bname, bcontent) in blocks {
        match bname.as_str() {
            "meta" => {
                for kv in parse_bru_kv(&bcontent) {
                    if kv.key == "name" && !kv.value.is_empty() {
                        name = kv.value;
                    }
                }
            }
            "get" | "post" | "put" | "delete" | "patch" | "head" | "options" => {
                method = bname.to_uppercase();
                for kv in parse_bru_kv(&bcontent) {
                    if kv.key == "url" {
                        url = kv.value;
                    }
                }
            }
            "headers" => headers.extend(parse_bru_kv(&bcontent)),
            "query" | "params:query" => params.extend(parse_bru_kv(&bcontent)),
            "body:json" => {
                body_type = "json".to_string();
                body = Some(bcontent.trim().to_string());
            }
            "body:xml" => {
                body_type = "xml".to_string();
                body = Some(bcontent.trim().to_string());
            }
            "body:text" => {
                body_type = "text".to_string();
                body = Some(bcontent.trim().to_string());
            }
            "body:graphql" => {
                method = "GQL".to_string();
                body_type = "json".to_string();
                body = Some(bcontent.trim().to_string());
            }
            "body:form-urlencoded" => {
                body_type = "urlencoded".to_string();
                form_params.extend(parse_bru_kv(&bcontent));
            }
            "body:multipart-form" => {
                body_type = "form-data".to_string();
                form_params.extend(parse_bru_kv(&bcontent));
            }
            "auth:bearer" => {
                let tok = parse_bru_kv(&bcontent)
                    .into_iter()
                    .find(|kv| kv.key == "token")
                    .map(|kv| kv.value);
                auth = Some(AuthConfig {
                    auth_type: "bearer".to_string(),
                    token: tok,
                    ..Default::default()
                });
            }
            "auth:basic" => {
                let kvs = parse_bru_kv(&bcontent);
                auth = Some(AuthConfig {
                    auth_type: "basic".to_string(),
                    username: kvs
                        .iter()
                        .find(|k| k.key == "username")
                        .map(|k| k.value.clone()),
                    password: kvs
                        .iter()
                        .find(|k| k.key == "password")
                        .map(|k| k.value.clone()),
                    ..Default::default()
                });
            }
            "auth:apikey" => {
                let kvs = parse_bru_kv(&bcontent);
                auth = Some(AuthConfig {
                    auth_type: "apikey".to_string(),
                    api_key_name: kvs.iter().find(|k| k.key == "key").map(|k| k.value.clone()),
                    api_key_value: kvs
                        .iter()
                        .find(|k| k.key == "value")
                        .map(|k| k.value.clone()),
                    api_key_in: kvs
                        .iter()
                        .find(|k| k.key == "placement")
                        .map(|k| k.value.clone())
                        .or_else(|| Some("header".to_string())),
                    ..Default::default()
                });
            }
            "script:pre-request" => {
                let s = bcontent.trim();
                if !s.is_empty() {
                    pre_script = Some(s.to_string());
                }
            }
            "script:post-response" | "tests" => {
                let s = bcontent.trim();
                if !s.is_empty() {
                    post_script = Some(match post_script {
                        Some(prev) => format!("{prev}\n{s}"),
                        None => s.to_string(),
                    });
                }
            }
            "docs" => {
                let s = bcontent.trim();
                if !s.is_empty() {
                    docs = Some(s.to_string());
                }
            }
            _ => {}
        }
    }

    let mut node = TreeNode::new_request(new_id(), name, parent_id);
    node.method = Some(method);
    node.url = Some(url);
    node.headers = headers;
    node.params = params;
    node.body = body;
    node.body_type = Some(body_type);
    node.form_params = form_params;
    node.auth = auth;
    node.pre_script = pre_script;
    node.post_script = post_script;
    node.docs = docs;
    Ok(node)
}

/// Recursively import a Bruno collection directory containing `.bru` files (and optional `bruno.json`).
pub fn import_bruno_dir(dir: &Path) -> Result<(Vec<TreeNode>, &'static str), String> {
    if !dir.is_dir() {
        return Err("所选路径不是有效目录".to_string());
    }
    let col_name = std::fs::read_to_string(dir.join("bruno.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string))
        .unwrap_or_else(|| {
            dir.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Bruno Collection")
                .to_string()
        });

    let mut out = Vec::new();
    let root_id = new_id();
    out.push(TreeNode::new_collection(root_id.clone(), col_name));

    fn walk_dir(cur: &Path, parent_id: &str, out: &mut Vec<TreeNode>) {
        let Ok(entries) = std::fs::read_dir(cur) else {
            return;
        };
        let mut paths: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if fname.starts_with('.') || fname == "node_modules" || fname == "environments" {
                continue;
            }
            if p.is_dir() {
                let fid = new_id();
                let before = out.len();
                out.push(TreeNode::new_folder(
                    fid.clone(),
                    fname,
                    Some(parent_id.to_string()),
                ));
                walk_dir(&p, &fid, out);
                if out.len() == before + 1 {
                    out.pop();
                }
            } else if p
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("bru"))
                && !fname.eq_ignore_ascii_case("collection.bru")
                && !fname.eq_ignore_ascii_case("folder.bru")
                && let Ok(content) = std::fs::read_to_string(&p)
            {
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("Request");
                if let Ok(node) = parse_bru_content(&content, stem, Some(parent_id.to_string())) {
                    out.push(node);
                }
            }
        }
    }

    walk_dir(dir, &root_id, &mut out);
    if out.len() <= 1 {
        return Err("目录中未找到任何 Bruno `.bru` 接口文件".to_string());
    }
    Ok((out, "Bruno 目录"))
}

fn import_insomnia_v4(val: &Value) -> Result<Vec<TreeNode>, String> {
    let Some(resources) = val.get("resources").and_then(|v| v.as_array()) else {
        return Err("Insomnia JSON 缺少 resources 字段".to_string());
    };
    let mut id_map: HashMap<String, String> = HashMap::new();
    let mut root_id = new_id();
    let mut ws_name = "Insomnia Imported".to_string();
    for r in resources {
        let rtype = r.get("_type").and_then(|v| v.as_str()).unwrap_or("");
        let rid = r.get("_id").and_then(|v| v.as_str()).unwrap_or("");
        if rtype == "workspace" {
            if let Some(n) = r.get("name").and_then(|v| v.as_str()) {
                ws_name = n.to_string();
            }
            if !rid.is_empty() {
                id_map.insert(rid.to_string(), root_id.clone());
            }
        } else if (rtype == "request_group" || rtype == "request") && !rid.is_empty() {
            id_map.insert(rid.to_string(), new_id());
        }
    }

    let mut out = vec![TreeNode::new_collection(root_id.clone(), ws_name)];
    // First pass: folders
    for r in resources {
        if r.get("_type").and_then(|v| v.as_str()) != Some("request_group") {
            continue;
        }
        let rid = r.get("_id").and_then(|v| v.as_str()).unwrap_or("");
        let Some(new_fid) = id_map.get(rid).cloned() else {
            continue;
        };
        let pid = r
            .get("parentId")
            .and_then(|v| v.as_str())
            .and_then(|p| id_map.get(p))
            .cloned()
            .unwrap_or_else(|| root_id.clone());
        let name = r.get("name").and_then(|v| v.as_str()).unwrap_or("Folder");
        out.push(TreeNode::new_folder(new_fid, name, Some(pid)));
    }
    // Second pass: requests
    for r in resources {
        if r.get("_type").and_then(|v| v.as_str()) != Some("request") {
            continue;
        }
        let rid = r.get("_id").and_then(|v| v.as_str()).unwrap_or("");
        let new_rid = id_map.get(rid).cloned().unwrap_or_else(new_id);
        let pid = r
            .get("parentId")
            .and_then(|v| v.as_str())
            .and_then(|p| id_map.get(p))
            .cloned()
            .unwrap_or_else(|| root_id.clone());
        let name = r.get("name").and_then(|v| v.as_str()).unwrap_or("Request");
        let method = r
            .get("method")
            .and_then(|v| v.as_str())
            .unwrap_or("GET")
            .to_uppercase();
        let url = r
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let headers = r
            .get("headers")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|h| {
                        let k = h.get("name").and_then(|v| v.as_str())?.trim();
                        if k.is_empty() {
                            return None;
                        }
                        Some(KVItem {
                            id: new_id(),
                            key: k.to_string(),
                            value: h
                                .get("value")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            enabled: !h.get("disabled").and_then(|v| v.as_bool()).unwrap_or(false),
                            description: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let params = r
            .get("parameters")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| {
                        let k = p.get("name").and_then(|v| v.as_str())?.trim();
                        if k.is_empty() {
                            return None;
                        }
                        Some(KVItem {
                            id: new_id(),
                            key: k.to_string(),
                            value: p
                                .get("value")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            enabled: !p.get("disabled").and_then(|v| v.as_bool()).unwrap_or(false),
                            description: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut body = None;
        let mut body_type = "none".to_string();
        if let Some(b) = r.get("body") {
            let mime = b.get("mimeType").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(txt) = b.get("text").and_then(|v| v.as_str())
                && !txt.is_empty()
            {
                body = Some(txt.to_string());
                body_type = if mime.contains("json") {
                    "json".to_string()
                } else if mime.contains("xml") {
                    "xml".to_string()
                } else {
                    "text".to_string()
                };
            }
        }

        let auth = r.get("authentication").and_then(|a| {
            match a.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "bearer" => Some(AuthConfig {
                    auth_type: "bearer".to_string(),
                    token: a.get("token").and_then(|v| v.as_str()).map(str::to_string),
                    ..Default::default()
                }),
                "basic" => Some(AuthConfig {
                    auth_type: "basic".to_string(),
                    username: a
                        .get("username")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    password: a
                        .get("password")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    ..Default::default()
                }),
                _ => None,
            }
        });

        let mut node = TreeNode::new_request(new_rid, name, Some(pid));
        node.method = Some(method);
        node.url = Some(url);
        node.headers = headers;
        node.params = params;
        node.body = body;
        node.body_type = Some(body_type);
        node.auth = auth;
        node.docs = r
            .get("description")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);
        out.push(node);
    }
    let _ = &mut root_id;
    Ok(out)
}

/// Import a HAR 1.2 (HTTP Archive) capture from browser DevTools or Charles/Proxyman.
fn import_har_12(val: &Value) -> Result<Vec<TreeNode>, String> {
    let entries = val
        .pointer("/log/entries")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "HAR 缺少 log.entries".to_string())?;
    let col_id = new_id();
    let title = val
        .pointer("/log/creator/name")
        .and_then(|v| v.as_str())
        .map(|s| format!("HAR Import ({s})"))
        .unwrap_or_else(|| "HAR Import".to_string());
    let mut out = vec![TreeNode::new_collection(col_id.clone(), title)];
    for (idx, entry) in entries.iter().enumerate() {
        let Some(req) = entry.get("request") else {
            continue;
        };
        let method = req
            .get("method")
            .and_then(|v| v.as_str())
            .unwrap_or("GET")
            .to_uppercase();
        let raw_url = req.get("url").and_then(|v| v.as_str()).unwrap_or("");
        if raw_url.is_empty() {
            continue;
        }
        let path_part = raw_url
            .split('?')
            .next()
            .unwrap_or(raw_url)
            .split("://")
            .nth(1)
            .and_then(|r| r.find('/').map(|p| &r[p..]))
            .unwrap_or(raw_url);
        let short_path: String = path_part.chars().take(48).collect();
        let name = format!("{method} {short_path}");

        let headers: Vec<KVItem> = req
            .get("headers")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|h| {
                        let k = h.get("name").and_then(|v| v.as_str())?.trim();
                        if k.is_empty() || k.starts_with(':') {
                            return None;
                        }
                        Some(KVItem {
                            id: new_id(),
                            key: k.to_string(),
                            value: h
                                .get("value")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            enabled: true,
                            description: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let params: Vec<KVItem> = req
            .get("queryString")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|q| {
                        let k = q.get("name").and_then(|v| v.as_str())?.trim();
                        if k.is_empty() {
                            return None;
                        }
                        Some(KVItem {
                            id: new_id(),
                            key: k.to_string(),
                            value: q
                                .get("value")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            enabled: true,
                            description: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut body = None;
        let mut body_type = "none".to_string();
        let mut form_params = Vec::new();
        if let Some(pd) = req.get("postData") {
            let mime = pd.get("mimeType").and_then(|v| v.as_str()).unwrap_or("");
            if mime.contains("x-www-form-urlencoded")
                && let Some(arr) = pd.get("params").and_then(|v| v.as_array())
            {
                body_type = "urlencoded".to_string();
                for p in arr {
                    if let Some(k) = p.get("name").and_then(|v| v.as_str()) {
                        form_params.push(KVItem {
                            id: new_id(),
                            key: k.to_string(),
                            value: p
                                .get("value")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            enabled: true,
                            description: None,
                        });
                    }
                }
            } else if let Some(txt) = pd.get("text").and_then(|v| v.as_str())
                && !txt.is_empty()
            {
                body = Some(txt.to_string());
                body_type = if mime.contains("json") {
                    "json".to_string()
                } else if mime.contains("xml") {
                    "xml".to_string()
                } else {
                    "text".to_string()
                };
            }
        }

        let saved_example = entry
            .pointer("/response/content/text")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty() && s.len() <= 256 * 1024)
            .map(str::to_string);

        let mut node = TreeNode::new_request(new_id(), name, Some(col_id.clone()));
        node.method = Some(method);
        node.url = Some(raw_url.to_string());
        node.headers = headers;
        node.params = params;
        node.body = body;
        node.body_type = Some(body_type);
        node.form_params = form_params;
        node.saved_example = saved_example;
        let _ = idx;
        out.push(node);
    }
    if out.len() <= 1 {
        return Err("HAR 文件中没有可导入的 HTTP 请求条目".to_string());
    }
    Ok(out)
}

/// Pure-Rust indentation-based YAML subset parser covering OpenAPI 3.x / Swagger 2.0 YAML documents:
/// nested mappings, block sequences (`- item` / `- key: val`), inline flow `[...]` / `{...}`,
/// multi-line block scalars (`|`, `>`, `|-`, `>-`, `|+`, `>+`), anchors/aliases (`&ref`, `*ref`),
/// and merge keys (`<<: *ref` / `<<: [*a, *b]`).
pub fn parse_yaml_to_json(input: &str) -> Result<Value, String> {
    let raw_lines: Vec<String> = input
        .lines()
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect();
    let mut lines: Vec<(usize, String, usize)> = Vec::new();
    for (idx, raw) in raw_lines.iter().enumerate() {
        let stripped = strip_yaml_comment(raw);
        let trimmed = stripped.trim();
        if trimmed.is_empty() || trimmed == "---" || trimmed == "..." {
            continue;
        }
        let indent = stripped.bytes().take_while(|&b| b == b' ').count();
        lines.push((indent, trimmed.to_string(), idx));
    }
    if lines.is_empty() {
        return Err("YAML 内容为空".to_string());
    }
    let mut pos = 0usize;
    let mut anchors: HashMap<String, Value> = HashMap::new();
    parse_yaml_block(&lines, &raw_lines, &mut pos, lines[0].0, &mut anchors)
}

fn strip_yaml_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_q: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_q {
            if b == b'\\' && q == b'"' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                in_q = None;
            }
        } else if b == b'"' || b == b'\'' {
            in_q = Some(b);
        } else if b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn split_yaml_kv(text: &str) -> Option<(&str, &str)> {
    let bytes = text.as_bytes();
    let mut in_q: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_q {
            if b == b'\\' && q == b'"' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                in_q = None;
            }
        } else if b == b'"' || b == b'\'' {
            in_q = Some(b);
        } else if b == b':' && (i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace()) {
            return Some((text[..i].trim(), text[i + 1..].trim()));
        }
        i += 1;
    }
    None
}

fn unquote_yaml_key(k: &str) -> String {
    let t = k.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn parse_yaml_scalar(raw: &str) -> Value {
    let t = raw.trim();
    if t.is_empty() || t == "null" || t == "~" {
        return Value::Null;
    }
    if t == "true" || t == "True" || t == "TRUE" {
        return Value::Bool(true);
    }
    if t == "false" || t == "False" || t == "FALSE" {
        return Value::Bool(false);
    }
    if (t.starts_with('{') && t.ends_with('}')) || (t.starts_with('[') && t.ends_with(']')) {
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            return v;
        }
        if t.starts_with('[') && t.ends_with(']') {
            let inner = &t[1..t.len() - 1];
            let arr: Vec<Value> = inner
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(parse_yaml_scalar)
                .collect();
            return Value::Array(arr);
        }
    }
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        if let Ok(s) = serde_json::from_str::<String>(t) {
            return Value::String(s);
        }
        return Value::String(t[1..t.len() - 1].to_string());
    }
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        return Value::String(t[1..t.len() - 1].replace("''", "'"));
    }
    if let Ok(i) = t.parse::<i64>() {
        return json!(i);
    }
    if let Ok(f) = t.parse::<f64>() {
        return json!(f);
    }
    Value::String(t.to_string())
}

fn extract_yaml_anchor(val: &str) -> (Option<String>, &str) {
    let t = val.trim();
    if let Some(rest) = t.strip_prefix('&') {
        let mut end = 0usize;
        for (i, ch) in rest.char_indices() {
            if ch.is_whitespace() {
                break;
            }
            end = i + ch.len_utf8();
        }
        if end > 0 {
            let name = rest[..end].to_string();
            return (Some(name), rest[end..].trim());
        }
    }
    (None, t)
}

fn is_yaml_block_scalar_header(s: &str) -> bool {
    matches!(s, "|" | ">" | "|-" | ">-" | "|+" | ">+")
}

fn parse_yaml_block_scalar(
    header: &str,
    lines: &[(usize, String, usize)],
    raw_lines: &[String],
    pos: &mut usize,
    base_indent: usize,
    header_raw_idx: usize,
) -> String {
    let folded = header.starts_with('>');
    let chomp = if header.ends_with('-') {
        '-'
    } else if header.ends_with('+') {
        '+'
    } else {
        ' '
    };

    // Determine end raw line index by scanning logical lines belonging to this block scalar.
    let mut block_indent: Option<usize> = None;
    let start_pos = *pos;
    while *pos < lines.len() && lines[*pos].0 > base_indent {
        if block_indent.is_none() {
            block_indent = Some(lines[*pos].0);
        }
        *pos += 1;
    }
    let Some(content_indent) = block_indent else {
        return String::new();
    };
    let end_raw_idx = if *pos < lines.len() {
        lines[*pos].2
    } else {
        raw_lines.len()
    };
    let first_raw_idx = (header_raw_idx + 1).min(lines[start_pos].2);
    let mut collected: Vec<String> = Vec::new();
    for raw in &raw_lines[first_raw_idx..end_raw_idx] {
        if raw.trim().is_empty() {
            collected.push(String::new());
        } else {
            let ind = raw.bytes().take_while(|&b| b == b' ').count();
            let strip = ind.min(content_indent);
            collected.push(raw[strip..].to_string());
        }
    }

    // Trim trailing empty lines unless `+` (keep) chomping
    let mut trailing_blanks = 0usize;
    while collected.last().is_some_and(|l| l.is_empty()) {
        collected.pop();
        trailing_blanks += 1;
    }

    let mut out = if folded {
        let mut s = String::new();
        for (i, line) in collected.iter().enumerate() {
            if i == 0 {
                s.push_str(line);
            } else if line.is_empty() {
                s.push('\n');
            } else if collected[i - 1].is_empty()
                || line.starts_with(' ')
                || collected[i - 1].starts_with(' ')
            {
                s.push('\n');
                s.push_str(line);
            } else {
                s.push(' ');
                s.push_str(line);
            }
        }
        s
    } else {
        collected.join("\n")
    };

    match chomp {
        '-' => {}
        '+' => {
            out.push('\n');
            for _ in 0..trailing_blanks {
                out.push('\n');
            }
        }
        _ => {
            if !out.is_empty() {
                out.push('\n');
            }
        }
    }
    out
}

fn parse_yaml_scalar_with_anchors(raw: &str, anchors: &HashMap<String, Value>) -> Value {
    let t = raw.trim();
    if let Some(alias) = t.strip_prefix('*')
        && !alias.is_empty()
        && !alias.contains(char::is_whitespace)
        && let Some(v) = anchors.get(alias)
    {
        return v.clone();
    }
    if t.starts_with('[') && t.ends_with(']') && t.contains('*') {
        let inner = &t[1..t.len() - 1];
        let arr: Vec<Value> = inner
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| parse_yaml_scalar_with_anchors(s, anchors))
            .collect();
        return Value::Array(arr);
    }
    parse_yaml_scalar(t)
}

fn parse_yaml_block(
    lines: &[(usize, String, usize)],
    raw_lines: &[String],
    pos: &mut usize,
    base_indent: usize,
    anchors: &mut HashMap<String, Value>,
) -> Result<Value, String> {
    if *pos >= lines.len() {
        return Ok(Value::Null);
    }
    if lines[*pos].1.starts_with("- ") || lines[*pos].1 == "-" {
        let mut arr = Vec::new();
        while *pos < lines.len() {
            let (ind, ref text, raw_idx) = lines[*pos];
            if ind < base_indent {
                break;
            }
            if ind > base_indent || !(text.starts_with("- ") || text == "-") {
                break;
            }
            let rest = text.strip_prefix('-').unwrap_or("").trim().to_string();
            *pos += 1;
            if rest.is_empty() {
                if *pos < lines.len() && lines[*pos].0 > base_indent {
                    let next_ind = lines[*pos].0;
                    arr.push(parse_yaml_block(lines, raw_lines, pos, next_ind, anchors)?);
                } else {
                    arr.push(Value::Null);
                }
            } else if is_yaml_block_scalar_header(&rest) {
                let s = parse_yaml_block_scalar(&rest, lines, raw_lines, pos, base_indent, raw_idx);
                arr.push(Value::String(s));
            } else if let Some((k, v)) = split_yaml_kv(&rest) {
                let mut obj = Map::new();
                let key = unquote_yaml_key(k);
                let (anchor_name, v_clean) = extract_yaml_anchor(v);
                let val = if v_clean.is_empty() {
                    if *pos < lines.len() && lines[*pos].0 > base_indent + 2 {
                        let child_ind = lines[*pos].0;
                        parse_yaml_block(lines, raw_lines, pos, child_ind, anchors)?
                    } else {
                        Value::Null
                    }
                } else if is_yaml_block_scalar_header(v_clean) {
                    Value::String(parse_yaml_block_scalar(
                        v_clean,
                        lines,
                        raw_lines,
                        pos,
                        base_indent,
                        raw_idx,
                    ))
                } else {
                    parse_yaml_scalar_with_anchors(v_clean, anchors)
                };
                if let Some(aname) = anchor_name {
                    anchors.insert(aname, val.clone());
                }
                obj.insert(key, val);
                if *pos < lines.len() && lines[*pos].0 > base_indent {
                    let sub_ind = lines[*pos].0;
                    if let Value::Object(extra) =
                        parse_yaml_block(lines, raw_lines, pos, sub_ind, anchors)?
                    {
                        for (ek, ev) in extra {
                            obj.insert(ek, ev);
                        }
                    }
                }
                arr.push(Value::Object(obj));
            } else {
                let (anchor_name, clean) = extract_yaml_anchor(&rest);
                let val = parse_yaml_scalar_with_anchors(clean, anchors);
                if let Some(aname) = anchor_name {
                    anchors.insert(aname, val.clone());
                }
                arr.push(val);
            }
        }
        return Ok(Value::Array(arr));
    }

    let mut obj = Map::new();
    while *pos < lines.len() {
        let (ind, ref text, raw_idx) = lines[*pos];
        if ind < base_indent {
            break;
        }
        if ind > base_indent {
            *pos += 1;
            continue;
        }
        if text.starts_with("- ") || text == "-" {
            break;
        }
        let Some((k, v)) = split_yaml_kv(text) else {
            *pos += 1;
            continue;
        };
        let key = unquote_yaml_key(k);
        let (anchor_name, v_clean) = extract_yaml_anchor(v);
        let val_str = v_clean.to_string();
        *pos += 1;
        let val = if is_yaml_block_scalar_header(&val_str) {
            Value::String(parse_yaml_block_scalar(
                &val_str,
                lines,
                raw_lines,
                pos,
                base_indent,
                raw_idx,
            ))
        } else if val_str.is_empty() {
            if *pos < lines.len() && lines[*pos].0 > base_indent {
                let child_ind = lines[*pos].0;
                parse_yaml_block(lines, raw_lines, pos, child_ind, anchors)?
            } else {
                Value::Object(Map::new())
            }
        } else {
            parse_yaml_scalar_with_anchors(&val_str, anchors)
        };
        if let Some(aname) = anchor_name {
            anchors.insert(aname, val.clone());
        }
        // YAML merge key `<<: *anchor` or `<<: [*a, *b]`
        if key == "<<" {
            match val {
                Value::Object(merged) => {
                    for (mk, mv) in merged {
                        obj.entry(mk).or_insert(mv);
                    }
                }
                Value::Array(items) => {
                    for item in items {
                        if let Value::Object(merged) = item {
                            for (mk, mv) in merged {
                                obj.entry(mk).or_insert(mv);
                            }
                        }
                    }
                }
                _ => {}
            }
        } else {
            obj.insert(key, val);
        }
    }
    Ok(Value::Object(obj))
}

/// Transpile common Postman JavaScript `pm.*` pre-request / test snippets into WePost Rhai syntax (#258).
pub fn transpile_postman_js_to_rhai(js: &str) -> String {
    let mut out_lines = Vec::new();
    for raw in js.lines() {
        let mut line = raw.trim().to_string();
        if line.is_empty() || line.starts_with("//") {
            out_lines.push(raw.to_string());
            continue;
        }
        line = line
            .replace("pm.environment.set(", "setVar(")
            .replace("pm.collectionVariables.set(", "setVar(")
            .replace("pm.variables.set(", "setVar(")
            .replace("pm.environment.get(", "getVar(")
            .replace("pm.collectionVariables.get(", "getVar(")
            .replace("pm.variables.get(", "getVar(")
            .replace("console.log(", "log(")
            .replace("pm.response.to.have.status(", "assertStatus(");
        out_lines.push(line);
    }
    out_lines.join("\n")
}

/// Incremental OpenAPI / Postman sync: merges incoming requests into `existing` by `(method, path)`
/// while preserving user-authored `pre_script`, `post_script`, `response_notes`, and `auth` (#255, #256, #259).
pub fn merge_imported_requests_incremental(
    existing: &mut Vec<TreeNode>,
    incoming: Vec<TreeNode>,
) -> (usize, usize) {
    let mut updated = 0usize;
    let mut added = 0usize;
    for inc in incoming {
        if !inc.is_request() {
            if !existing
                .iter()
                .any(|e| !e.is_request() && e.name == inc.name)
            {
                existing.push(inc);
            }
            continue;
        }
        let inc_m = inc.method_str().to_uppercase();
        let inc_path = crate::mock_server::extract_route_path(inc.url_str());
        if let Some(ex) = existing.iter_mut().find(|e| {
            e.is_request()
                && e.method_str().to_uppercase() == inc_m
                && crate::mock_server::extract_route_path(e.url_str()) == inc_path
        }) {
            ex.url = inc.url;
            if ex.docs.as_deref().unwrap_or("").is_empty() {
                ex.docs = inc.docs;
            }
            if ex.saved_example.as_deref().unwrap_or("").is_empty() {
                ex.saved_example = inc.saved_example;
            }
            if ex.auth.is_none() {
                ex.auth = inc.auth;
            }
            updated += 1;
        } else {
            existing.push(inc);
            added += 1;
        }
    }
    (updated, added)
}

/// Runtime OpenAPI Response Contract Validator (#260):
/// checks missing required fields and basic JSON type drift against an OpenAPI/JSON Schema object.
pub fn validate_response_against_schema(response_json: &Value, schema: &Value) -> Vec<String> {
    let mut violations = Vec::new();
    validate_schema_node(response_json, schema, "$", &mut violations, 0);
    violations
}

fn validate_schema_node(
    val: &Value,
    schema: &Value,
    path: &str,
    violations: &mut Vec<String>,
    depth: usize,
) {
    if depth > 16 {
        return;
    }
    let Some(sobj) = schema.as_object() else {
        return;
    };
    if let Some(t) = sobj.get("type").and_then(|v| v.as_str()) {
        let ok = match t {
            "object" => val.is_object(),
            "array" => val.is_array(),
            "string" => val.is_string(),
            "integer" => val.is_i64() || val.is_u64(),
            "number" => val.is_number(),
            "boolean" => val.is_boolean(),
            "null" => val.is_null(),
            _ => true,
        };
        if !ok {
            violations.push(format!("{path}: 期望类型 `{t}`，实际值不匹配"));
            return;
        }
    }
    if let Some(obj) = val.as_object() {
        if let Some(req) = sobj.get("required").and_then(|v| v.as_array()) {
            for r in req.iter().filter_map(|x| x.as_str()) {
                if !obj.contains_key(r) {
                    violations.push(format!("{path}.{r}: 缺少必选字段"));
                }
            }
        }
        if let Some(props) = sobj.get("properties").and_then(|v| v.as_object()) {
            for (k, sub_schema) in props {
                if let Some(sub_val) = obj.get(k) {
                    validate_schema_node(
                        sub_val,
                        sub_schema,
                        &format!("{path}.{k}"),
                        violations,
                        depth + 1,
                    );
                }
            }
        }
    } else if let Some(arr) = val.as_array()
        && let Some(item_schema) = sobj.get("items")
    {
        for (idx, item) in arr.iter().take(16).enumerate() {
            validate_schema_node(
                item,
                item_schema,
                &format!("{path}[{idx}]"),
                violations,
                depth + 1,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_openapi_3_collection() {
        let spec = r#"{
          "openapi": "3.0.0",
          "info": { "title": "PetStore" },
          "servers": [{ "url": "https://pet.example.com" }],
          "paths": {
            "/pets": {
              "get": { "tags": ["Pets"], "summary": "List Pets" },
              "post": { "tags": ["Pets"], "summary": "Create Pet", "requestBody": {} }
            }
          }
        }"#;
        let (nodes, kind) = import_postman_or_openapi(spec).unwrap();
        assert_eq!(kind, "OpenAPI / Swagger");
        assert_eq!(nodes.iter().filter(|n| n.is_request()).count(), 2);
    }

    #[test]
    fn imports_postman_v21_collection() {
        let pm = r#"{
          "info": { "name": "Demo PM" },
          "item": [
            { "name": "Ping", "request": { "method": "GET", "url": "https://httpbin.org/get?a=1" } }
          ]
        }"#;
        let (nodes, kind) = import_postman_or_openapi(pm).unwrap();
        assert_eq!(kind, "Postman v2.1");
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[1].params.len(), 1);
    }

    #[test]
    fn postman_structured_url_without_raw_preserves_query_disabled_and_desc() {
        let pm = r#"{
          "info": { "name": "Structured URL" },
          "item": [
            {
              "name": "Search",
              "request": {
                "method": "GET",
                "url": {
                  "protocol": "https",
                  "host": ["api", "example", "com"],
                  "port": "8443",
                  "path": ["v1", "items"],
                  "query": [
                    { "key": "q", "value": "rust", "description": "search term" },
                    { "key": "debug", "value": "1", "disabled": true, "description": "toggle debug" }
                  ]
                }
              }
            }
          ]
        }"#;
        let (nodes, _) = import_postman_or_openapi(pm).unwrap();
        let req = &nodes[1];
        assert_eq!(
            req.url_str(),
            "https://api.example.com:8443/v1/items?q=rust"
        );
        assert_eq!(req.params.len(), 2);
        assert!(req.params[0].enabled);
        assert_eq!(req.params[0].description.as_deref(), Some("search term"));
        assert!(!req.params[1].enabled);
        assert_eq!(req.params[1].description.as_deref(), Some("toggle debug"));
    }

    #[test]
    fn postman_body_modes_auth_inheritance_and_events() {
        let pm = r#"{
          "info": { "name": "Full PM" },
          "auth": {
            "type": "apikey",
            "apikey": [
              { "key": "key", "value": "X-API-Key" },
              { "key": "value", "value": "secret-key" },
              { "key": "in", "value": "header" }
            ]
          },
          "item": [
            {
              "name": "Auth Folder",
              "auth": {
                "type": "basic",
                "basic": [
                  { "key": "username", "value": "alice" },
                  { "key": "password", "value": "pw" }
                ]
              },
              "item": [
                {
                  "name": "Form URL Encoded",
                  "event": [
                    { "listen": "prerequest", "script": { "exec": ["setEnv('a', '1');"] } },
                    { "listen": "test", "script": { "exec": ["assertStatus(200);"] } }
                  ],
                  "request": {
                    "method": "POST",
                    "url": "https://api.example.com/login",
                    "body": {
                      "mode": "urlencoded",
                      "urlencoded": [
                        { "key": "user", "value": "alice" },
                        { "key": "unused", "value": "x", "disabled": true }
                      ]
                    }
                  }
                },
                {
                  "name": "FormData Upload",
                  "request": {
                    "method": "POST",
                    "url": "https://api.example.com/upload",
                    "body": {
                      "mode": "formdata",
                      "formdata": [
                        { "key": "file", "type": "file", "src": "/tmp/a.png" },
                        { "key": "note", "value": "avatar" }
                      ]
                    }
                  }
                },
                {
                  "name": "GraphQL Query",
                  "request": {
                    "method": "POST",
                    "url": "https://api.example.com/graphql",
                    "body": {
                      "mode": "graphql",
                      "graphql": {
                        "query": "query { user { id } }",
                        "variables": "{\"id\": 1}"
                      }
                    }
                  }
                },
                {
                  "name": "Raw XML",
                  "request": {
                    "method": "POST",
                    "url": "https://api.example.com/xml",
                    "auth": { "type": "noauth" },
                    "body": {
                      "mode": "raw",
                      "raw": "<ping/>",
                      "options": { "raw": { "language": "xml" } }
                    }
                  }
                }
              ]
            },
            {
              "name": "Root Inherited API Key",
              "request": {
                "method": "GET",
                "url": "https://api.example.com/me"
              }
            }
          ]
        }"#;
        let (nodes, _) = import_postman_or_openapi(pm).unwrap();
        let reqs: Vec<&TreeNode> = nodes.iter().filter(|n| n.is_request()).collect();
        assert_eq!(reqs.len(), 5);

        // 1. urlencoded + inherited basic auth + events
        assert_eq!(reqs[0].body_type_str(), "urlencoded");
        assert_eq!(reqs[0].form_params.len(), 2);
        assert!(reqs[0].form_params[0].enabled);
        assert!(!reqs[0].form_params[1].enabled);
        assert_eq!(reqs[0].auth.as_ref().unwrap().auth_type, "basic");
        assert_eq!(
            reqs[0].auth.as_ref().unwrap().username.as_deref(),
            Some("alice")
        );
        assert_eq!(reqs[0].pre_script.as_deref(), Some("setEnv('a', '1');"));
        assert_eq!(reqs[0].post_script.as_deref(), Some("assertStatus(200);"));

        // 2. form-data
        assert_eq!(reqs[1].body_type_str(), "form-data");
        assert_eq!(reqs[1].form_params[0].value, "@/tmp/a.png");
        assert_eq!(reqs[1].form_params[1].value, "avatar");

        // 3. graphql
        assert_eq!(reqs[2].method_str(), "GQL");
        assert_eq!(reqs[2].body_str(), "query { user { id } }");
        assert_eq!(
            reqs[2]
                .plugin_payload
                .as_ref()
                .and_then(|m| m.get("graphql_variables"))
                .and_then(|v| v.as_str()),
            Some("{\"id\": 1}")
        );

        // 4. raw xml + explicit noauth override
        assert_eq!(reqs[3].body_type_str(), "xml");
        assert!(reqs[3].auth.is_none());

        // 5. inherited collection apikey
        assert_eq!(reqs[4].auth.as_ref().unwrap().auth_type, "apikey");
        assert_eq!(
            reqs[4].auth.as_ref().unwrap().api_key_name.as_deref(),
            Some("X-API-Key")
        );
    }

    #[test]
    fn openapi_resolves_refs_allof_cycles_params_and_synthesizes_body() {
        let spec = r##"{
          "openapi": "3.0.3",
          "info": { "title": "Orders API" },
          "servers": [{ "url": "https://api.shop.io" }],
          "components": {
            "parameters": {
              "TraceHeader": {
                "name": "X-Trace-Id",
                "in": "header",
                "schema": { "type": "string", "default": "trace-0" }
              }
            },
            "schemas": {
              "BaseEntity": {
                "type": "object",
                "properties": {
                  "id": { "type": "integer", "example": 42 }
                }
              },
              "Node": {
                "type": "object",
                "properties": {
                  "name": { "type": "string", "default": "root" },
                  "child": { "$ref": "#/components/schemas/Node" }
                }
              },
              "CreateOrder": {
                "allOf": [
                  { "$ref": "#/components/schemas/BaseEntity" },
                  {
                    "type": "object",
                    "properties": {
                      "email": { "type": "string", "format": "email" },
                      "items": {
                        "type": "array",
                        "items": { "$ref": "#/components/schemas/Node" }
                      }
                    }
                  }
                ]
              }
            }
          },
          "paths": {
            "/orders": {
              "parameters": [
                { "$ref": "#/components/parameters/TraceHeader" },
                { "name": "tenant", "in": "query", "schema": { "type": "string", "example": "acme" } }
              ],
              "post": {
                "summary": "Create Order",
                "parameters": [
                  { "name": "tenant", "in": "query", "schema": { "type": "string", "example": "override" } }
                ],
                "requestBody": {
                  "content": {
                    "application/json": {
                      "schema": { "$ref": "#/components/schemas/CreateOrder" }
                    }
                  }
                }
              }
            }
          }
        }"##;
        let (nodes, _) = import_postman_or_openapi(spec).unwrap();
        let req = nodes.iter().find(|n| n.is_request()).unwrap();
        assert_eq!(req.url_str(), "https://api.shop.io/orders");
        assert!(
            req.headers
                .iter()
                .any(|h| h.key == "X-Trace-Id" && h.value == "trace-0")
        );
        assert_eq!(req.params.len(), 1);
        assert_eq!(req.params[0].key, "tenant");
        assert_eq!(req.params[0].value, "override");
        let parsed: Value = serde_json::from_str(req.body_str()).unwrap();
        assert_eq!(parsed["id"], 42);
        assert_eq!(parsed["email"], "user@example.com");
        assert_eq!(parsed["items"][0]["name"], "root");
    }

    #[test]
    fn swagger_2_imports_host_basepath_and_body_param() {
        let spec = r##"{
          "swagger": "2.0",
          "info": { "title": "Legacy API" },
          "schemes": ["https"],
          "host": "legacy.example.com",
          "basePath": "/api/v2",
          "paths": {
            "/users": {
              "post": {
                "summary": "Create User",
                "parameters": [
                  {
                    "name": "payload",
                    "in": "body",
                    "schema": {
                      "type": "object",
                      "properties": {
                        "username": { "type": "string", "example": "jdoe" },
                        "active": { "type": "boolean" }
                      }
                    }
                  }
                ]
              }
            }
          }
        }"##;
        let (nodes, _) = import_postman_or_openapi(spec).unwrap();
        let req = nodes.iter().find(|n| n.is_request()).unwrap();
        assert_eq!(req.url_str(), "https://legacy.example.com/api/v2/users");
        let parsed: Value = serde_json::from_str(req.body_str()).unwrap();
        assert_eq!(parsed["username"], "jdoe");
        assert_eq!(parsed["active"], true);
    }

    #[test]
    fn imports_apifox_bruno_json_bru_and_insomnia() {
        let apifox = r##"{
          "apifoxProject": "1.0.0",
          "info": { "name": "Mall API" },
          "apiCollection": [
            {
              "name": "Users",
              "items": [
                {
                  "name": "Create User",
                  "api": {
                    "method": "post",
                    "path": "/v1/users",
                    "parameters": {
                      "query": [{ "name": "lang", "example": "zh", "enable": true }],
                      "header": [{ "name": "X-App", "example": "wepost", "enable": true }]
                    },
                    "requestBody": {
                      "type": "application/json",
                      "example": "{\"name\":\"alice\"}"
                    },
                    "auth": { "type": "bearer", "bearer": { "token": "tok1" } }
                  }
                }
              ]
            }
          ]
        }"##;
        let (af_nodes, af_fmt) = import_postman_or_openapi(apifox).unwrap();
        assert_eq!(af_fmt, "Apifox");
        let af_req = af_nodes.iter().find(|n| n.is_request()).unwrap();
        assert_eq!(af_req.method_str(), "POST");
        assert_eq!(af_req.url_str(), "{{baseUrl}}/v1/users");
        assert_eq!(af_req.params[0].key, "lang");
        assert_eq!(af_req.auth.as_ref().unwrap().token.as_deref(), Some("tok1"));

        let bruno_json = r##"{
          "name": "Bruno Demo",
          "version": "1",
          "items": [
            {
              "type": "http-request",
              "name": "Ping",
              "request": {
                "url": "https://api.bruno.dev/ping",
                "method": "GET",
                "headers": [{ "name": "Accept", "value": "application/json", "enabled": true }],
                "params": [{ "name": "v", "value": "1", "type": "query", "enabled": true }]
              }
            }
          ]
        }"##;
        let (br_nodes, br_fmt) = import_postman_or_openapi(bruno_json).unwrap();
        assert_eq!(br_fmt, "Bruno JSON");
        let br_req = br_nodes.iter().find(|n| n.is_request()).unwrap();
        assert_eq!(br_req.url_str(), "https://api.bruno.dev/ping");
        assert_eq!(br_req.params[0].key, "v");

        let bru_raw = "meta {\n  name: Login\n  type: http\n}\n\npost {\n  url: https://api.example.com/login\n}\n\nheaders {\n  X-Client: wepost\n  ~X-Off: 0\n}\n\nbody:json {\n  {\"user\": \"bob\"}\n}\n\nauth:bearer {\n  token: secret\n}\n";
        let (bru_nodes, bru_fmt) = import_postman_or_openapi(bru_raw).unwrap();
        assert_eq!(bru_fmt, "Bruno (.bru)");
        assert_eq!(bru_nodes[0].name, "Login");
        assert_eq!(bru_nodes[0].method_str(), "POST");
        assert_eq!(bru_nodes[0].headers.len(), 2);
        assert!(bru_nodes[0].headers[0].enabled);
        assert!(!bru_nodes[0].headers[1].enabled);
        assert_eq!(
            bru_nodes[0].auth.as_ref().unwrap().token.as_deref(),
            Some("secret")
        );
    }
}

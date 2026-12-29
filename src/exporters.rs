use crate::model::{AuthConfig, TreeNode, WorkspaceRecord, new_id};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;

fn build_postman_auth(auth: &AuthConfig, redact: bool) -> Option<Value> {
    let secret = |s: Option<&str>| -> String {
        let raw = s.unwrap_or("");
        if redact {
            crate::storage::redact_value_for_export(raw)
        } else {
            raw.to_string()
        }
    };
    match auth.auth_type.as_str() {
        "none" => Some(json!({ "type": "noauth" })),
        "bearer" => Some(json!({
            "type": "bearer",
            "bearer": [
                {
                    "key": "token",
                    "value": secret(auth.token.as_deref()),
                    "type": "string"
                }
            ]
        })),
        "basic" => Some(json!({
            "type": "basic",
            "basic": [
                {
                    "key": "username",
                    "value": auth.username.as_deref().unwrap_or(""),
                    "type": "string"
                },
                {
                    "key": "password",
                    "value": secret(auth.password.as_deref()),
                    "type": "string"
                }
            ]
        })),
        "apikey" => Some(json!({
            "type": "apikey",
            "apikey": [
                {
                    "key": "key",
                    "value": auth.api_key_name.as_deref().unwrap_or(""),
                    "type": "string"
                },
                {
                    "key": "value",
                    "value": secret(auth.api_key_value.as_deref()),
                    "type": "string"
                },
                {
                    "key": "in",
                    "value": auth.api_key_in.as_deref().unwrap_or("header"),
                    "type": "string"
                }
            ]
        })),
        "oauth2" => Some(json!({
            "type": "oauth2",
            "oauth2": [
                { "key": "grant_type", "value": "client_credentials", "type": "string" },
                { "key": "accessTokenUrl", "value": auth.oauth2_token_url.as_deref().unwrap_or(""), "type": "string" },
                { "key": "clientId", "value": auth.oauth2_client_id.as_deref().unwrap_or(""), "type": "string" },
                { "key": "clientSecret", "value": secret(auth.oauth2_client_secret.as_deref()), "type": "string" },
                { "key": "scope", "value": auth.oauth2_scope.as_deref().unwrap_or(""), "type": "string" }
            ]
        })),
        _ => None,
    }
}

fn infer_openapi_schema_from_json(
    val: &Value,
    notes: &HashMap<String, String>,
    shared: &HashMap<String, String>,
    path: &str,
) -> Value {
    match val {
        Value::Null => json!({ "type": "string", "nullable": true }),
        Value::Bool(_) => json!({ "type": "boolean" }),
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                json!({ "type": "integer", "example": n })
            } else {
                json!({ "type": "number", "example": n })
            }
        }
        Value::String(s) => json!({ "type": "string", "example": s }),
        Value::Array(arr) => {
            let item_schema = arr
                .first()
                .map(|first| {
                    infer_openapi_schema_from_json(first, notes, shared, &format!("{path}[]"))
                })
                .unwrap_or_else(|| json!({ "type": "string" }));
            json!({ "type": "array", "items": item_schema })
        }
        Value::Object(obj) => {
            let mut props = Map::new();
            let mut keys: Vec<&String> = obj.keys().collect();
            keys.sort();
            for k in keys {
                let child_path = if path.is_empty() {
                    format!("$.{k}")
                } else {
                    format!("{path}.{k}")
                };
                let mut child = infer_openapi_schema_from_json(&obj[k], notes, shared, &child_path);
                if let Some(desc) = notes
                    .get(&child_path)
                    .or_else(|| notes.get(k))
                    .or_else(|| shared.get(&child_path))
                    .or_else(|| shared.get(k))
                    && let Some(cobj) = child.as_object_mut()
                {
                    cobj.insert("description".into(), json!(desc));
                }
                props.insert(k.clone(), child);
            }
            json!({ "type": "object", "properties": Value::Object(props) })
        }
    }
}

fn markdown_code_fence(lang: &str, content: &str) -> String {
    let mut max_ticks = 2usize;
    let mut cur = 0usize;
    for b in content.bytes() {
        if b == b'`' {
            cur += 1;
            max_ticks = max_ticks.max(cur);
        } else {
            cur = 0;
        }
    }
    let fence = "`".repeat((max_ticks + 1).max(3));
    let mapped_lang = match lang {
        "json" => "json",
        "xml" => "xml",
        "text" => "text",
        "graphql" => "graphql",
        _ => "",
    };
    format!("{fence}{mapped_lang}\n{content}\n{fence}")
}

fn build_postman_events(pre: Option<&str>, post: Option<&str>) -> Vec<Value> {
    let mut events = Vec::new();
    if let Some(script) = pre
        && !script.trim().is_empty()
    {
        let lines: Vec<&str> = script.lines().collect();
        events.push(json!({
            "listen": "prerequest",
            "script": {
                "type": "text/javascript",
                "exec": lines
            }
        }));
    }
    if let Some(script) = post
        && !script.trim().is_empty()
    {
        let lines: Vec<&str> = script.lines().collect();
        events.push(json!({
            "listen": "test",
            "script": {
                "type": "text/javascript",
                "exec": lines
            }
        }));
    }
    events
}

/// Export a workspace as a Postman Collection v2.1 JSON document.
pub fn export_postman_v21(ws: &WorkspaceRecord) -> String {
    let mut children_map: HashMap<Option<String>, Vec<&TreeNode>> = HashMap::new();
    for n in &ws.nodes {
        if n.is_draft == Some(true) {
            continue;
        }
        children_map.entry(n.parent_id.clone()).or_default().push(n);
    }

    fn build_items(
        parent: Option<String>,
        map: &HashMap<Option<String>, Vec<&TreeNode>>,
    ) -> Vec<Value> {
        let Some(list) = map.get(&parent) else {
            return vec![];
        };
        list.iter()
            .map(|n| {
                let events =
                    build_postman_events(n.pre_script.as_deref(), n.post_script.as_deref());
                if n.is_request() {
                    let headers: Vec<Value> = n
                        .headers
                        .iter()
                        .filter(|h| !h.key.trim().is_empty())
                        .map(|h| {
                            let val = if crate::vault::is_sensitive_header_name(&h.key) {
                                crate::storage::redact_value_for_export(&h.value)
                            } else {
                                h.value.clone()
                            };
                            json!({
                                "key": h.key,
                                "value": val,
                                "disabled": !h.enabled,
                                "description": h.description.clone().unwrap_or_default()
                            })
                        })
                        .collect();
                    let query: Vec<Value> = n
                        .params
                        .iter()
                        .filter(|p| !p.key.trim().is_empty())
                        .map(|p| {
                            let val = if crate::vault::is_sensitive_env_key(&p.key) {
                                crate::storage::redact_value_for_export(&p.value)
                            } else {
                                p.value.clone()
                            };
                            json!({
                                "key": p.key,
                                "value": val,
                                "disabled": !p.enabled,
                                "description": p.description.clone().unwrap_or_default()
                            })
                        })
                        .collect();
                    let mut req_obj = Map::new();
                    let is_gql = n.method_str().eq_ignore_ascii_case("GQL");
                    req_obj.insert(
                        "method".into(),
                        json!(if is_gql { "POST" } else { n.method_str() }),
                    );
                    req_obj.insert("header".into(), json!(headers));
                    req_obj.insert(
                        "url".into(),
                        json!({
                            "raw": n.url_str(),
                            "query": query
                        }),
                    );
                    if let Some(auth) = n.auth.as_ref().and_then(|a| build_postman_auth(a, true)) {
                        req_obj.insert("auth".into(), auth);
                    }
                    let bt = n.body_type_str();
                    if is_gql {
                        let vars = n
                            .plugin_payload
                            .as_ref()
                            .and_then(|m| m.get("graphql_variables"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        req_obj.insert(
                            "body".into(),
                            json!({
                                "mode": "graphql",
                                "graphql": {
                                    "query": n.body_str(),
                                    "variables": vars
                                }
                            }),
                        );
                    } else if bt == "urlencoded" {
                        let items: Vec<Value> = n
                            .form_params
                            .iter()
                            .filter(|p| !p.key.trim().is_empty())
                            .map(|p| {
                                json!({
                                    "key": p.key,
                                    "value": p.value,
                                    "disabled": !p.enabled,
                                    "description": p.description.clone().unwrap_or_default(),
                                    "type": "text"
                                })
                            })
                            .collect();
                        req_obj.insert(
                            "body".into(),
                            json!({
                                "mode": "urlencoded",
                                "urlencoded": items
                            }),
                        );
                    } else if bt == "form-data" {
                        let items: Vec<Value> = n
                            .form_params
                            .iter()
                            .filter(|p| !p.key.trim().is_empty())
                            .map(|p| {
                                if let Some(file_src) = p.value.strip_prefix('@') {
                                    json!({
                                        "key": p.key,
                                        "src": file_src,
                                        "disabled": !p.enabled,
                                        "description": p.description.clone().unwrap_or_default(),
                                        "type": "file"
                                    })
                                } else {
                                    json!({
                                        "key": p.key,
                                        "value": p.value,
                                        "disabled": !p.enabled,
                                        "description": p.description.clone().unwrap_or_default(),
                                        "type": "text"
                                    })
                                }
                            })
                            .collect();
                        req_obj.insert(
                            "body".into(),
                            json!({
                                "mode": "formdata",
                                "formdata": items
                            }),
                        );
                    } else if bt != "none" && !n.body_str().is_empty() {
                        req_obj.insert(
                            "body".into(),
                            json!({
                                "mode": "raw",
                                "raw": n.body_str(),
                                "options": { "raw": { "language": bt } }
                            }),
                        );
                    }
                    if let Some(docs) = &n.docs {
                        req_obj.insert("description".into(), json!(docs));
                    }
                    let mut item_obj = Map::new();
                    item_obj.insert("name".into(), json!(n.name));
                    if !events.is_empty() {
                        item_obj.insert("event".into(), json!(events));
                    }
                    item_obj.insert("request".into(), Value::Object(req_obj));
                    Value::Object(item_obj)
                } else {
                    let mut folder_obj = Map::new();
                    folder_obj.insert("name".into(), json!(n.name));
                    if let Some(docs) = &n.docs
                        && !docs.trim().is_empty()
                    {
                        folder_obj.insert("description".into(), json!(docs));
                    }
                    if let Some(auth) = n.auth.as_ref().and_then(|a| build_postman_auth(a, true)) {
                        folder_obj.insert("auth".into(), auth);
                    }
                    if !events.is_empty() {
                        folder_obj.insert("event".into(), json!(events));
                    }
                    folder_obj.insert("item".into(), json!(build_items(Some(n.id.clone()), map)));
                    Value::Object(folder_obj)
                }
            })
            .collect()
    }

    let doc = json!({
        "info": {
            "name": ws.name,
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
        },
        "item": build_items(None, &children_map)
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_string())
}

fn extract_url_origin(url: &str) -> Option<String> {
    let without_query = url.split('?').next().unwrap_or(url).trim();
    if let Some(pos) = without_query.find("://") {
        let rest = &without_query[pos + 3..];
        let origin = if let Some(slash) = rest.find('/') {
            &without_query[..pos + 3 + slash]
        } else {
            without_query
        };
        if !origin.is_empty() {
            return Some(origin.to_string());
        }
    }
    None
}

/// Convert `{{var}}` segments inside a URL path into OpenAPI `{var}` path parameters
/// and return `(normalized_path, path_param_names)`.
fn normalize_openapi_path(raw_path: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(raw_path.len());
    let mut vars: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let bytes = raw_path.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'{' && bytes[i + 1] == b'{' {
            if let Some(end_rel) = raw_path[i + 2..].find("}}") {
                let name = raw_path[i + 2..i + 2 + end_rel].trim();
                if !name.is_empty() {
                    out.push('{');
                    out.push_str(name);
                    out.push('}');
                    if seen.insert(name.to_string()) {
                        vars.push(name.to_string());
                    }
                    i += 4 + end_rel;
                    continue;
                }
            }
        } else if bytes[i] == b'{'
            && let Some(end_rel) = raw_path[i + 1..].find('}')
        {
            let name = raw_path[i + 1..i + 1 + end_rel].trim();
            if !name.is_empty() && !name.contains('/') && !name.contains('{') {
                out.push('{');
                out.push_str(name);
                out.push('}');
                if seen.insert(name.to_string()) {
                    vars.push(name.to_string());
                }
                i += 2 + end_rel;
                continue;
            }
        }
        let ch = raw_path[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    if !out.starts_with('/') {
        out.insert(0, '/');
    }
    (out, vars)
}

/// Export a workspace as an OpenAPI 3.0.3 JSON specification.
pub fn export_openapi_3(ws: &WorkspaceRecord) -> String {
    let mut paths: Map<String, Value> = Map::new();
    let mut servers_seen: HashSet<String> = HashSet::new();
    let mut servers: Vec<Value> = Vec::new();
    let mut security_schemes: Map<String, Value> = Map::new();
    let mut tags_seen: HashSet<String> = HashSet::new();
    let mut tags: Vec<Value> = Vec::new();

    let node_map: HashMap<&str, &TreeNode> = ws.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

    // Seed servers from active environment baseUrl if it is a concrete HTTP(S) URL
    if let Some(env) = ws.envs.iter().find(|e| e.id == ws.active_env_id) {
        for key in ["baseUrl", "base_url", "BASE_URL"] {
            if let Some(val) = env.vars.get(key) {
                let trimmed = val.trim().trim_end_matches('/');
                if (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
                    && servers_seen.insert(trimmed.to_string())
                {
                    servers.push(json!({ "url": trimmed }));
                }
            }
        }
    }

    for n in &ws.nodes {
        if !n.is_request() || n.is_draft == Some(true) {
            continue;
        }
        let method = n.method_str().to_lowercase();
        if !matches!(
            method.as_str(),
            "get" | "post" | "put" | "delete" | "patch" | "head" | "options"
        ) {
            continue;
        }
        let raw_url = n.url_str();
        if let Some(origin) = extract_url_origin(raw_url)
            && servers_seen.insert(origin.clone())
        {
            servers.push(json!({ "url": origin }));
        }

        let raw_path = extract_url_path(raw_url);
        let (base_path, path_var_names) = normalize_openapi_path(&raw_path);

        let mut parameters: Vec<Value> = Vec::new();
        for pv in path_var_names {
            parameters.push(json!({
                "name": pv,
                "in": "path",
                "required": true,
                "schema": { "type": "string" }
            }));
        }
        for p in &n.params {
            if !p.enabled || p.key.trim().is_empty() {
                continue;
            }
            parameters.push(json!({
                "name": p.key,
                "in": "query",
                "description": p.description.clone().unwrap_or_default(),
                "schema": { "type": "string", "example": p.value }
            }));
        }
        for h in &n.headers {
            if !h.enabled || h.key.trim().is_empty() {
                continue;
            }
            parameters.push(json!({
                "name": h.key,
                "in": "header",
                "description": h.description.clone().unwrap_or_default(),
                "schema": { "type": "string", "example": h.value }
            }));
        }

        let mut op = Map::new();
        op.insert("summary".into(), json!(n.name));

        // Emit folder/collection tag
        if let Some(pid) = n.parent_id.as_deref()
            && let Some(parent_node) = node_map.get(pid)
            && !parent_node.name.trim().is_empty()
        {
            let tag_name = parent_node.name.clone();
            op.insert("tags".into(), json!([tag_name]));
            if tags_seen.insert(tag_name.clone()) {
                tags.push(json!({ "name": tag_name }));
            }
        }

        if let Some(docs) = &n.docs {
            op.insert("description".into(), json!(docs));
        }
        if !parameters.is_empty() {
            op.insert("parameters".into(), json!(parameters));
        }

        // Security scheme
        if let Some(auth) = &n.auth {
            match auth.auth_type.as_str() {
                "bearer" => {
                    security_schemes
                        .entry("bearerAuth".to_string())
                        .or_insert_with(|| {
                            json!({
                                "type": "http",
                                "scheme": "bearer"
                            })
                        });
                    op.insert("security".into(), json!([{ "bearerAuth": [] }]));
                }
                "basic" => {
                    security_schemes
                        .entry("basicAuth".to_string())
                        .or_insert_with(|| {
                            json!({
                                "type": "http",
                                "scheme": "basic"
                            })
                        });
                    op.insert("security".into(), json!([{ "basicAuth": [] }]));
                }
                "apikey" => {
                    let key_name = auth
                        .api_key_name
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("X-API-Key");
                    let key_in = auth.api_key_in.as_deref().unwrap_or("header");
                    security_schemes
                        .entry("apiKeyAuth".to_string())
                        .or_insert_with(|| {
                            json!({
                                "type": "apiKey",
                                "name": key_name,
                                "in": key_in
                            })
                        });
                    op.insert("security".into(), json!([{ "apiKeyAuth": [] }]));
                }
                _ => {}
            }
        }

        let bt = n.body_type_str();
        if matches!(method.as_str(), "post" | "put" | "patch") {
            if matches!(bt, "urlencoded" | "form-data") && !n.form_params.is_empty() {
                let mut props = Map::new();
                for fp in &n.form_params {
                    if fp.enabled && !fp.key.trim().is_empty() {
                        props.insert(
                            fp.key.clone(),
                            json!({ "type": "string", "example": fp.value }),
                        );
                    }
                }
                let mime = if bt == "form-data" {
                    "multipart/form-data"
                } else {
                    "application/x-www-form-urlencoded"
                };
                op.insert(
                    "requestBody".into(),
                    json!({
                        "content": {
                            mime: {
                                "schema": {
                                    "type": "object",
                                    "properties": Value::Object(props)
                                }
                            }
                        }
                    }),
                );
            } else if !n.body_str().is_empty() {
                let mime = match bt {
                    "xml" => "application/xml",
                    "text" => "text/plain",
                    _ => "application/json",
                };
                if let Ok(parsed) = serde_json::from_str::<Value>(n.body_str()) {
                    let schema = infer_openapi_schema_from_json(
                        &parsed,
                        &n.response_notes,
                        &ws.shared_field_notes,
                        "",
                    );
                    op.insert(
                        "requestBody".into(),
                        json!({
                            "content": {
                                mime: { "schema": schema, "example": parsed }
                            }
                        }),
                    );
                } else {
                    op.insert(
                        "requestBody".into(),
                        json!({
                            "content": {
                                mime: { "example": n.body_str() }
                            }
                        }),
                    );
                }
            }
        }
        let resp_200 = if let Some(ex) = n.saved_example.as_deref().filter(|s| !s.trim().is_empty())
            && let Ok(parsed) = serde_json::from_str::<Value>(ex)
        {
            let schema = infer_openapi_schema_from_json(
                &parsed,
                &n.response_notes,
                &ws.shared_field_notes,
                "",
            );
            json!({
                "description": "OK",
                "content": {
                    "application/json": { "schema": schema, "example": parsed }
                }
            })
        } else {
            json!({ "description": "OK" })
        };
        op.insert("responses".into(), json!({ "200": resp_200 }));

        // Disambiguate duplicate `(path, method)` cleanly without clobbering
        let mut target_path = base_path.clone();
        let mut dup_idx = 2usize;
        while paths
            .get(&target_path)
            .and_then(|v| v.as_object())
            .is_some_and(|obj| obj.contains_key(&method))
        {
            target_path = if base_path == "/" {
                format!("/_dup{dup_idx}")
            } else {
                format!("{base_path}_dup{dup_idx}")
            };
            dup_idx += 1;
        }

        let entry = paths
            .entry(target_path)
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(obj) = entry.as_object_mut() {
            obj.insert(method, Value::Object(op));
        }
    }

    let mut doc = Map::new();
    doc.insert("openapi".into(), json!("3.0.3"));
    doc.insert(
        "info".into(),
        json!({
            "title": ws.name,
            "version": "1.0.0"
        }),
    );
    if !servers.is_empty() {
        doc.insert("servers".into(), Value::Array(servers));
    }
    if !tags.is_empty() {
        doc.insert("tags".into(), Value::Array(tags));
    }
    doc.insert("paths".into(), Value::Object(paths));
    if !security_schemes.is_empty() {
        doc.insert(
            "components".into(),
            json!({ "securitySchemes": Value::Object(security_schemes) }),
        );
    }

    serde_json::to_string_pretty(&Value::Object(doc)).unwrap_or_else(|_| "{}".to_string())
}

fn extract_url_path(url: &str) -> String {
    let without_query = url.split('?').next().unwrap_or(url);
    if let Some(pos) = without_query.find("://") {
        let rest = &without_query[pos + 3..];
        if let Some(slash) = rest.find('/') {
            return rest[slash..].to_string();
        }
        return "/".to_string();
    }
    if without_query.starts_with('/') {
        without_query.to_string()
    } else if let Some(slash) = without_query.find('/') {
        without_query[slash..].to_string()
    } else if without_query.trim().starts_with("{{") && without_query.trim().ends_with("}}") {
        "/".to_string()
    } else {
        format!("/{}", without_query.trim())
    }
}

fn escape_md_table_cell(s: &str) -> String {
    s.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('|', "\\|")
        .replace('\n', "<br>")
}

/// Export a workspace as a clean Markdown API documentation file (secrets redacted by default).
pub fn export_markdown_docs(ws: &WorkspaceRecord) -> String {
    let mut out = format!("# {} API 文档\n\n", ws.name);
    let mut children_map: HashMap<Option<String>, Vec<&TreeNode>> = HashMap::new();
    let mut toc_rows: Vec<(String, String, String)> = Vec::new();
    for n in &ws.nodes {
        if n.is_draft == Some(true) {
            continue;
        }
        if n.is_request() {
            toc_rows.push((
                n.method_str().to_string(),
                n.name.clone(),
                n.url_str().to_string(),
            ));
        }
        children_map.entry(n.parent_id.clone()).or_default().push(n);
    }

    if !toc_rows.is_empty() {
        out.push_str("## 接口总览\n\n| 方法 | 名称 | URL |\n| --- | --- | --- |\n");
        for (m, name, url) in &toc_rows {
            out.push_str(&format!(
                "| `{}` | {} | `{}` |\n",
                escape_md_table_cell(m),
                escape_md_table_cell(name),
                escape_md_table_cell(url)
            ));
        }
        out.push('\n');
    }

    fn walk_md(
        parent: Option<String>,
        depth: usize,
        map: &HashMap<Option<String>, Vec<&TreeNode>>,
        shared_notes: &HashMap<String, String>,
        out: &mut String,
    ) {
        let Some(list) = map.get(&parent) else {
            return;
        };
        for n in list {
            let hashes = "#".repeat((depth + 2).min(6));
            if n.is_request() {
                out.push_str(&format!("{hashes} `[{}]` {}\n\n", n.method_str(), n.name));
                out.push_str(&format!("- **URL**: `{}`\n\n", n.url_str()));
                if let Some(docs) = &n.docs
                    && !docs.trim().is_empty()
                {
                    out.push_str(docs.trim());
                    out.push_str("\n\n");
                }
                if let Some(auth) = &n.auth
                    && !auth.auth_type.is_empty()
                    && auth.auth_type != "none"
                {
                    out.push_str("**认证 (Auth)**\n\n");
                    match auth.auth_type.as_str() {
                        "bearer" => {
                            let tok = crate::storage::redact_value_for_export(
                                auth.token.as_deref().unwrap_or(""),
                            );
                            out.push_str(&format!(
                                "- **Type**: `bearer`\n- **Token**: `{tok}`\n\n"
                            ));
                        }
                        "basic" => {
                            out.push_str(&format!(
                                "- **Type**: `basic`\n- **Username**: `{}`\n- **Password**: `{{{{REDACTED}}}}`\n\n",
                                auth.username.as_deref().unwrap_or("")
                            ));
                        }
                        "apikey" => {
                            out.push_str(&format!(
                                "- **Type**: `apikey`\n- **Key**: `{}`\n- **In**: `{}`\n\n",
                                auth.api_key_name.as_deref().unwrap_or(""),
                                auth.api_key_in.as_deref().unwrap_or("header")
                            ));
                        }
                        other => {
                            out.push_str(&format!("- **Type**: `{other}`\n\n"));
                        }
                    }
                }
                let active_params: Vec<_> = n
                    .params
                    .iter()
                    .filter(|p| p.enabled && !p.key.trim().is_empty())
                    .collect();
                if !active_params.is_empty() {
                    out.push_str(
                        "**Query 参数**\n\n| 参数名 | 示例值 | 备注 |\n| --- | --- | --- |\n",
                    );
                    for p in active_params {
                        let val = if crate::vault::is_sensitive_env_key(&p.key) {
                            crate::storage::redact_value_for_export(&p.value)
                        } else {
                            p.value.clone()
                        };
                        out.push_str(&format!(
                            "| `{}` | `{}` | {} |\n",
                            escape_md_table_cell(&p.key),
                            escape_md_table_cell(&val),
                            escape_md_table_cell(p.description.as_deref().unwrap_or(""))
                        ));
                    }
                    out.push('\n');
                }
                let active_headers: Vec<_> = n
                    .headers
                    .iter()
                    .filter(|h| h.enabled && !h.key.trim().is_empty())
                    .collect();
                if !active_headers.is_empty() {
                    out.push_str("**请求头**\n\n| Header | 值 | 备注 |\n| --- | --- | --- |\n");
                    for h in active_headers {
                        let val = if crate::vault::is_sensitive_header_name(&h.key) {
                            crate::storage::redact_value_for_export(&h.value)
                        } else {
                            h.value.clone()
                        };
                        out.push_str(&format!(
                            "| `{}` | `{}` | {} |\n",
                            escape_md_table_cell(&h.key),
                            escape_md_table_cell(&val),
                            escape_md_table_cell(h.description.as_deref().unwrap_or(""))
                        ));
                    }
                    out.push('\n');
                }
                let active_form: Vec<_> = n
                    .form_params
                    .iter()
                    .filter(|p| p.enabled && !p.key.trim().is_empty())
                    .collect();
                if matches!(n.body_type_str(), "urlencoded" | "form-data")
                    && !active_form.is_empty()
                {
                    out.push_str(&format!(
                        "**表单请求体 (Form Body · {})**\n\n| 字段名 | 示例值 | 备注 |\n| --- | --- | --- |\n",
                        n.body_type_str()
                    ));
                    for fp in active_form {
                        let val = if crate::vault::is_sensitive_env_key(&fp.key) {
                            crate::storage::redact_value_for_export(&fp.value)
                        } else {
                            fp.value.clone()
                        };
                        out.push_str(&format!(
                            "| `{}` | `{}` | {} |\n",
                            escape_md_table_cell(&fp.key),
                            escape_md_table_cell(&val),
                            escape_md_table_cell(fp.description.as_deref().unwrap_or(""))
                        ));
                    }
                    out.push('\n');
                } else if !n.body_str().trim().is_empty() {
                    let lang = if n.method_str().eq_ignore_ascii_case("GQL") {
                        "graphql"
                    } else {
                        n.body_type_str()
                    };
                    out.push_str(&format!(
                        "**请求体**\n\n{}\n\n",
                        markdown_code_fence(lang, n.body_str().trim())
                    ));
                }
                if let Some(ex) = &n.saved_example
                    && !ex.trim().is_empty()
                {
                    out.push_str(&format!(
                        "**响应示例**\n\n{}\n\n",
                        markdown_code_fence("json", ex.trim())
                    ));
                }
                let mut merged_notes: HashMap<&str, &str> = HashMap::new();
                for (k, v) in shared_notes {
                    if n.saved_example
                        .as_deref()
                        .is_some_and(|ex| ex.contains(k.as_str()))
                    {
                        merged_notes.insert(k.as_str(), v.as_str());
                    }
                }
                for (k, v) in &n.response_notes {
                    merged_notes.insert(k.as_str(), v.as_str());
                }
                if !merged_notes.is_empty() {
                    out.push_str("**响应字段说明**\n\n| 字段路径 | 说明 |\n| --- | --- |\n");
                    let mut keys: Vec<_> = merged_notes.keys().copied().collect();
                    keys.sort();
                    for k in keys {
                        out.push_str(&format!(
                            "| `{}` | {} |\n",
                            escape_md_table_cell(k),
                            escape_md_table_cell(merged_notes[k])
                        ));
                    }
                    out.push('\n');
                }
            } else {
                out.push_str(&format!("{hashes} {}\n\n", n.name));
                if let Some(docs) = &n.docs
                    && !docs.trim().is_empty()
                {
                    out.push_str(docs.trim());
                    out.push_str("\n\n");
                }
                walk_md(Some(n.id.clone()), depth + 1, map, shared_notes, out);
            }
        }
    }

    walk_md(None, 0, &children_map, &ws.shared_field_notes, &mut out);
    out
}

/// Import a Git-friendly directory (exported by `storage::export_workspace_git_dir`) back into TreeNodes.
#[allow(dead_code)]
pub fn import_workspace_git_dir(dir: &Path) -> Result<(String, Vec<TreeNode>), String> {
    if !dir.is_dir() {
        return Err(format!("目录不存在: {}", dir.display()));
    }
    let root_name = dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Git 集合")
        .to_string();
    let mut nodes: Vec<TreeNode> = Vec::new();

    fn walk_dir(
        cur: &Path,
        parent_id: Option<String>,
        is_root: bool,
        nodes: &mut Vec<TreeNode>,
    ) -> Result<(), String> {
        let mut entries: Vec<_> = std::fs::read_dir(cur)
            .map_err(|e| format!("读取目录失败: {e}"))?
            .filter_map(|e| e.ok())
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "environments.json" {
                continue;
            }
            if path.is_dir() {
                let fid = new_id();
                nodes.push(TreeNode {
                    id: fid.clone(),
                    name,
                    node_type: if is_root {
                        "collection".to_string()
                    } else {
                        "folder".to_string()
                    },
                    parent_id: parent_id.clone(),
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
                    saved_example: None,
                    response_notes: HashMap::new(),
                    is_draft: None,
                });
                walk_dir(&path, Some(fid), false, nodes)?;
            } else if path.extension().and_then(|s| s.to_str()) == Some("json")
                && let Ok(raw) = std::fs::read_to_string(&path)
                && let Ok(mut node) = serde_json::from_str::<TreeNode>(&raw)
            {
                node.id = new_id();
                node.parent_id = parent_id.clone();
                node.is_draft = None;
                nodes.push(node);
            }
        }
        Ok(())
    }

    walk_dir(dir, None, true, &mut nodes)?;
    Ok((root_name, nodes))
}

/// Build a scoped `WorkspaceRecord` containing only `root_node_id` and its descendants,
/// suitable for exporting a single collection, folder, or request in any supported format.
pub fn build_scoped_workspace(ws: &WorkspaceRecord, root_node_id: &str) -> Option<WorkspaceRecord> {
    let root = ws.nodes.iter().find(|n| n.id == root_node_id)?;
    let mut keep: HashSet<String> = HashSet::new();
    keep.insert(root.id.clone());
    loop {
        let before = keep.len();
        for n in &ws.nodes {
            if n.is_draft == Some(true) {
                continue;
            }
            if let Some(ref pid) = n.parent_id
                && keep.contains(pid)
            {
                keep.insert(n.id.clone());
            }
        }
        if keep.len() == before {
            break;
        }
    }
    let nodes: Vec<TreeNode> = ws
        .nodes
        .iter()
        .filter(|n| keep.contains(&n.id) && n.is_draft != Some(true))
        .cloned()
        .map(|mut n| {
            if n.id == root.id {
                n.parent_id = None;
            }
            n
        })
        .collect();
    Some(WorkspaceRecord {
        id: ws.id.clone(),
        name: root.name.clone(),
        nodes,
        envs: ws.envs.clone(),
        active_env_id: ws.active_env_id.clone(),
        disk_path: ws.disk_path.clone(),
        shared_field_notes: ws.shared_field_notes.clone(),
    })
}

/// Export a workspace (or scoped subtree) in WePost Native JSON format (secrets redacted by default).
pub fn export_wepost_json(ws: &WorkspaceRecord) -> String {
    export_wepost_json_with_redaction(ws, true)
}

pub fn export_wepost_json_with_redaction(ws: &WorkspaceRecord, redact: bool) -> String {
    let nodes: Vec<TreeNode> = ws
        .nodes
        .iter()
        .filter(|n| n.is_draft != Some(true))
        .map(|n| {
            if redact {
                crate::storage::redact_node_for_export(n)
            } else {
                n.clone()
            }
        })
        .collect();
    let doc = json!({
        "wepost_export": "1.0",
        "redacted": redact,
        "name": ws.name,
        "nodes": nodes,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_string())
}

/// Export an OpenAPI 3.0 specification in clean YAML format (#257).
pub fn export_openapi_3_yaml(ws: &WorkspaceRecord) -> String {
    let json_str = export_openapi_3(ws);
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&json_str) else {
        return json_str;
    };
    let mut out = String::new();
    write_json_as_yaml(&val, 0, &mut out);
    out
}

fn write_json_as_yaml(val: &serde_json::Value, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    match val {
        serde_json::Value::Null => out.push_str("null\n"),
        serde_json::Value::Bool(b) => out.push_str(&format!("{b}\n")),
        serde_json::Value::Number(n) => out.push_str(&format!("{n}\n")),
        serde_json::Value::String(s) => {
            if s.contains('\n') || s.contains(':') || s.contains('#') || s.is_empty() {
                out.push_str(&format!(
                    "{}\n",
                    serde_json::to_string(s).unwrap_or_default()
                ));
            } else {
                out.push_str(&format!("{s}\n"));
            }
        }
        serde_json::Value::Array(arr) => {
            if arr.is_empty() {
                out.push_str("[]\n");
                return;
            }
            for item in arr {
                out.push_str(&format!("{pad}- "));
                if item.is_object() || item.is_array() {
                    out.push('\n');
                    write_json_as_yaml(item, indent + 2, out);
                } else {
                    write_json_as_yaml(item, indent + 2, out);
                }
            }
        }
        serde_json::Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}\n");
                return;
            }
            for (k, v) in map {
                let key_str = if k.contains(':') || k.contains('/') || k.contains(' ') {
                    serde_json::to_string(k).unwrap_or_else(|_| k.clone())
                } else {
                    k.clone()
                };
                if v.is_object() || v.is_array() {
                    out.push_str(&format!("{pad}{key_str}:\n"));
                    write_json_as_yaml(v, indent + 2, out);
                } else {
                    out.push_str(&format!("{pad}{key_str}: "));
                    write_json_as_yaml(v, indent + 2, out);
                }
            }
        }
    }
}

/// Export a single request + response pair as a Chrome DevTools / Charles compatible HAR 1.2 JSON file (#022).
pub fn export_response_as_har_12(node: &TreeNode, resp: &crate::model::HttpResponseData) -> String {
    let req_headers: Vec<serde_json::Value> = node
        .headers
        .iter()
        .filter(|h| h.enabled && !h.key.trim().is_empty())
        .map(|h| serde_json::json!({"name": h.key, "value": h.value}))
        .collect();
    let resp_headers: Vec<serde_json::Value> = resp
        .headers
        .iter()
        .map(|(k, v)| serde_json::json!({"name": k, "value": v}))
        .collect();
    let har = serde_json::json!({
        "log": {
            "version": "1.2",
            "creator": { "name": "WePost", "version": env!("CARGO_PKG_VERSION") },
            "entries": [{
                "startedDateTime": "2026-01-01T00:00:00.000Z",
                "time": resp.duration_ms,
                "request": {
                    "method": node.method_str().to_uppercase(),
                    "url": resp.final_url,
                    "httpVersion": "HTTP/1.1",
                    "headers": req_headers,
                    "queryString": [],
                    "headersSize": -1,
                    "bodySize": node.body.as_ref().map(|b| b.len() as i64).unwrap_or(0)
                },
                "response": {
                    "status": resp.status,
                    "statusText": resp.status_text,
                    "httpVersion": "HTTP/1.1",
                    "headers": resp_headers,
                    "content": {
                        "size": resp.size_bytes,
                        "mimeType": resp.content_type,
                        "text": resp.body
                    },
                    "headersSize": -1,
                    "bodySize": resp.size_bytes
                },
                "cache": {},
                "timings": {
                    "send": 0,
                    "wait": resp.timeline.as_ref().map(|t| t.ttfb_ms).unwrap_or(resp.duration_ms),
                    "receive": resp.timeline.as_ref().map(|t| t.download_ms).unwrap_or(0)
                }
            }]
        }
    });
    serde_json::to_string_pretty(&har).unwrap_or_else(|_| "{}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{EnvConfig, KVItem};

    fn sample_ws() -> WorkspaceRecord {
        let col_id = "col-1".to_string();
        WorkspaceRecord {
            id: "ws-1".to_string(),
            name: "Demo WS".to_string(),
            disk_path: None,
            nodes: vec![
                TreeNode {
                    id: col_id.clone(),
                    name: "Orders".to_string(),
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
                    docs: None,
                    saved_example: None,
                    response_notes: HashMap::new(),
                    is_draft: None,
                },
                TreeNode {
                    id: "req-1".to_string(),
                    name: "Get Order".to_string(),
                    node_type: "request".to_string(),
                    parent_id: Some(col_id),
                    method: Some("GET".to_string()),
                    url: Some("https://api.example.com/v1/orders?id=1".to_string()),
                    headers: vec![],
                    params: vec![KVItem {
                        id: "p1".to_string(),
                        key: "id".to_string(),
                        value: "1".to_string(),
                        enabled: true,
                        description: Some("订单号".to_string()),
                    }],
                    body: None,
                    body_type: Some("none".to_string()),
                    form_params: vec![],
                    auth: None,
                    plugin_protocol: None,
                    plugin_payload: None,
                    pre_script: None,
                    post_script: None,
                    docs: None,
                    saved_example: Some("{\"code\":0}".to_string()),
                    response_notes: HashMap::new(),
                    is_draft: None,
                },
            ],
            envs: vec![EnvConfig {
                id: "e1".to_string(),
                name: "Dev".to_string(),
                vars: HashMap::new(),
            }],
            active_env_id: "e1".to_string(),
            shared_field_notes: HashMap::new(),
        }
    }

    #[test]
    fn exports_postman_openapi_and_markdown() {
        let ws = sample_ws();
        let pm = export_postman_v21(&ws);
        assert!(pm.contains("schema.getpostman.com"));
        assert!(pm.contains("Get Order"));

        let oa = export_openapi_3(&ws);
        assert!(oa.contains("\"openapi\": \"3.0.3\""));
        assert!(oa.contains("/v1/orders"));

        let md = export_markdown_docs(&ws);
        assert!(md.contains("# Demo WS API 文档"));
        assert!(md.contains("订单号"));
    }

    #[test]
    fn postman_exporter_serializes_auth_form_params_and_events() {
        let mut ws = sample_ws();
        ws.nodes.push(TreeNode {
            id: "req-2".to_string(),
            name: "Login Form".to_string(),
            node_type: "request".to_string(),
            parent_id: Some("col-1".to_string()),
            method: Some("POST".to_string()),
            url: Some("https://api.example.com/login".to_string()),
            headers: vec![],
            params: vec![],
            body: None,
            body_type: Some("urlencoded".to_string()),
            form_params: vec![KVItem {
                id: "f1".to_string(),
                key: "user".to_string(),
                value: "alice".to_string(),
                enabled: true,
                description: None,
            }],
            auth: Some(AuthConfig {
                auth_type: "bearer".to_string(),
                token: Some("tok123".to_string()),
                ..Default::default()
            }),
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: Some("log('pre');".to_string()),
            post_script: Some("assertStatus(200);".to_string()),
            docs: None,
            saved_example: None,
            response_notes: HashMap::new(),
            is_draft: None,
        });

        let pm_val: Value = serde_json::from_str(&export_postman_v21(&ws)).unwrap();
        let login = &pm_val["item"][0]["item"][1];
        assert_eq!(login["request"]["auth"]["type"], "bearer");
        assert_eq!(login["request"]["body"]["mode"], "urlencoded");
        assert_eq!(login["request"]["body"]["urlencoded"][0]["key"], "user");
        assert_eq!(login["event"][0]["listen"], "prerequest");
        assert_eq!(login["event"][1]["listen"], "test");
    }

    #[test]
    fn openapi_exporter_normalizes_vars_tags_servers_security_and_duplicates() {
        let mut ws = sample_ws();
        ws.nodes.push(TreeNode {
            id: "req-dup".to_string(),
            name: "Get Order Detail".to_string(),
            node_type: "request".to_string(),
            parent_id: Some("col-1".to_string()),
            method: Some("GET".to_string()),
            url: Some("https://api.example.com/v1/orders/{{orderId}}".to_string()),
            headers: vec![],
            params: vec![],
            body: None,
            body_type: Some("none".to_string()),
            form_params: vec![],
            auth: Some(AuthConfig {
                auth_type: "bearer".to_string(),
                token: Some("t".to_string()),
                ..Default::default()
            }),
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: None,
            post_script: None,
            docs: None,
            saved_example: None,
            response_notes: HashMap::new(),
            is_draft: None,
        });
        // Duplicate GET /v1/orders
        ws.nodes.push(TreeNode {
            id: "req-dup2".to_string(),
            name: "List Orders Alt".to_string(),
            node_type: "request".to_string(),
            parent_id: Some("col-1".to_string()),
            method: Some("GET".to_string()),
            url: Some("https://api.example.com/v1/orders".to_string()),
            headers: vec![],
            params: vec![],
            body: None,
            body_type: Some("none".to_string()),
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
        });

        let oa: Value = serde_json::from_str(&export_openapi_3(&ws)).unwrap();
        assert_eq!(oa["servers"][0]["url"], "https://api.example.com");
        assert!(oa["paths"]["/v1/orders/{orderId}"]["get"].is_object());
        assert_eq!(
            oa["paths"]["/v1/orders/{orderId}"]["get"]["parameters"][0]["in"],
            "path"
        );
        assert_eq!(
            oa["paths"]["/v1/orders/{orderId}"]["get"]["parameters"][0]["name"],
            "orderId"
        );
        assert_eq!(
            oa["paths"]["/v1/orders/{orderId}"]["get"]["tags"][0],
            "Orders"
        );
        assert_eq!(
            oa["components"]["securitySchemes"]["bearerAuth"]["scheme"],
            "bearer"
        );
        // Duplicate GET /v1/orders preserved under disambiguated path
        assert_eq!(oa["paths"]["/v1/orders"]["get"]["summary"], "Get Order");
        assert_eq!(
            oa["paths"]["/v1/orders_dup2"]["get"]["summary"],
            "List Orders Alt"
        );
    }

    #[test]
    fn markdown_exporter_escapes_table_cells_and_emits_auth_and_form() {
        let mut ws = sample_ws();
        ws.nodes[1].params[0].description = Some("a|b\nc".to_string());
        ws.nodes[1].auth = Some(AuthConfig {
            auth_type: "apikey".to_string(),
            api_key_name: Some("X-API-Key".to_string()),
            api_key_in: Some("header".to_string()),
            ..Default::default()
        });
        ws.nodes[1].body_type = Some("urlencoded".to_string());
        ws.nodes[1].form_params = vec![KVItem {
            id: "f1".to_string(),
            key: "k|1".to_string(),
            value: "v1\nv2".to_string(),
            enabled: true,
            description: Some("line1\nline2".to_string()),
        }];

        let md = export_markdown_docs(&ws);
        assert!(md.contains("a\\|b<br>c"));
        assert!(md.contains("X-API-Key"));
        assert!(md.contains("Form Body"));
        assert!(md.contains("k\\|1"));
        assert!(md.contains("v1<br>v2"));
    }
}

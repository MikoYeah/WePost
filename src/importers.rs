use crate::model::{new_id, AuthConfig, KVItem, TreeNode};
use serde_json::Value;

/// Auto-detect and import either a Postman Collection v2.1 JSON or OpenAPI 3.x / Swagger 2.0 JSON.
pub fn import_postman_or_openapi(raw_json: &str) -> Result<(Vec<TreeNode>, &'static str), String> {
    let val: Value =
        serde_json::from_str(raw_json.trim()).map_err(|e| format!("不是有效的 JSON: {e}"))?;

    if val.get("info").is_some() && val.get("item").is_some() {
        let nodes = import_postman_v21(&val)?;
        return Ok((nodes, "Postman v2.1"));
    }
    if val.get("openapi").is_some() || val.get("swagger").is_some() || val.get("paths").is_some() {
        let nodes = import_openapi(&val)?;
        return Ok((nodes, "OpenAPI / Swagger"));
    }

    Err("未识别的格式：请粘贴 Postman Collection v2.1 或 OpenAPI 3.x / Swagger 2.0 JSON".to_string())
}

fn import_postman_v21(root: &Value) -> Result<Vec<TreeNode>, String> {
    let col_name = root
        .get("info")
        .and_then(|i| i.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("Postman Collection")
        .to_string();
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
        auth: None,
        plugin_protocol: None,
        plugin_payload: None,
        pre_script: None,
        post_script: None,
        docs: None,
        saved_example: None,
        response_notes: std::collections::HashMap::new(),
        is_draft: None,
    }];

    fn walk_items(items: &[Value], parent_id: &str, out: &mut Vec<TreeNode>) {
        for item in items {
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Untitled")
                .to_string();
            if let Some(children) = item.get("item").and_then(|v| v.as_array()) {
                let fid = new_id();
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
                    auth: None,
                    plugin_protocol: None,
                    plugin_payload: None,
                    pre_script: None,
                    post_script: None,
                    docs: None,
                    is_draft: None,
                    saved_example: None,
                    response_notes: std::collections::HashMap::new(),
                });
                walk_items(children, &fid, out);
            } else if let Some(req) = item.get("request") {
                let method = req
                    .get("method")
                    .and_then(|v| v.as_str())
                    .unwrap_or("GET")
                    .to_uppercase();
                let url = match req.get("url") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Object(o)) => o
                        .get("raw")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    _ => String::new(),
                };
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
                                description: None,
                            });
                        }
                    }
                }
                let (_, params) = crate::curl_import::split_url_query(&url);
                let body_raw = req
                    .get("body")
                    .and_then(|b| b.get("raw"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let body_type = if body_raw.as_ref().is_some_and(|s| !s.trim().is_empty()) {
                    "json".to_string()
                } else {
                    "none".to_string()
                };
                let auth = req.get("auth").and_then(|a| {
                    let t = a.get("type")?.as_str()?;
                    if t == "bearer" {
                        let tok = a
                            .get("bearer")
                            .and_then(|b| b.as_array())
                            .and_then(|arr| arr.iter().find(|x| x.get("key").and_then(|k| k.as_str()) == Some("token")))
                            .and_then(|x| x.get("value"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        Some(AuthConfig {
                            auth_type: "bearer".to_string(),
                            token: tok,
                            ..Default::default()
                        })
                    } else {
                        None
                    }
                });

                out.push(TreeNode {
                    id: new_id(),
                    name,
                    node_type: "request".to_string(),
                    parent_id: Some(parent_id.to_string()),
                    method: Some(method),
                    url: Some(url),
                    headers,
                    params,
                    body: body_raw,
                    body_type: Some(body_type),
                    form_params: vec![],
                    auth,
                    plugin_protocol: None,
                    plugin_payload: None,
                    pre_script: None,
                    post_script: None,
                    docs: req
                        .get("description")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    saved_example: None,
                    response_notes: std::collections::HashMap::new(),
                    is_draft: Some(false),
                });
            }
        }
    }

    if let Some(items) = root.get("item").and_then(|v| v.as_array()) {
        walk_items(items, &col_id, &mut nodes);
    }
    Ok(nodes)
}

fn import_openapi(root: &Value) -> Result<Vec<TreeNode>, String> {
    let title = root
        .get("info")
        .and_then(|i| i.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("OpenAPI Collection")
        .to_string();
    let base_url = root
        .get("servers")
        .and_then(|s| s.as_array())
        .and_then(|a| a.first())
        .and_then(|s| s.get("url"))
        .and_then(|v| v.as_str())
        .unwrap_or("{{baseUrl}}")
        .trim_end_matches('/')
        .to_string();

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
        docs: None,
        saved_example: None,
        response_notes: std::collections::HashMap::new(),
        is_draft: None,
    }];

    let Some(paths) = root.get("paths").and_then(|p| p.as_object()) else {
        return Err("OpenAPI 文档中未找到 `paths` 字段".to_string());
    };

    let mut tag_folders: std::collections::HashMap<String, String> = std::collections::HashMap::new();

    for (path_str, methods_val) in paths {
        let Some(methods_obj) = methods_val.as_object() else {
            continue;
        };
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
                        response_notes: std::collections::HashMap::new(),
                    });
                    fid
                }
            } else {
                col_id.clone()
            };

            let mut params = Vec::new();
            if let Some(parr) = op_val.get("parameters").and_then(|v| v.as_array()) {
                for p in parr {
                    if p.get("in").and_then(|v| v.as_str()) == Some("query") {
                        if let Some(pname) = p.get("name").and_then(|v| v.as_str()) {
                            params.push(KVItem {
                                id: new_id(),
                                key: pname.to_string(),
                                value: String::new(),
                                enabled: true,
                                description: p
                                    .get("description")
                                    .and_then(|v| v.as_str())
                                    .map(str::to_string),
                            });
                        }
                    }
                }
            }

            let has_body = op_val.get("requestBody").is_some();
            nodes.push(TreeNode {
                id: new_id(),
                name: summary,
                node_type: "request".to_string(),
                parent_id: Some(parent_id),
                method: Some(m_upper),
                url: Some(format!("{base_url}{path_str}")),
                headers: if has_body {
                    vec![KVItem {
                        id: new_id(),
                        key: "Content-Type".to_string(),
                        value: "application/json".to_string(),
                        enabled: true,
                        description: None,
                    }]
                } else {
                    vec![]
                },
                params,
                body: if has_body {
                    Some("{\n  \n}".to_string())
                } else {
                    None
                },
                body_type: Some(if has_body { "json" } else { "none" }.to_string()),
                form_params: vec![],
                auth: None,
                plugin_protocol: None,
                plugin_payload: None,
                pre_script: None,
                post_script: None,
                docs: desc,
                saved_example: None,
                response_notes: std::collections::HashMap::new(),
                is_draft: Some(false),
            });
        }
    }

    Ok(nodes)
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
}

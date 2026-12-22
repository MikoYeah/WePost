use crate::model::{new_id, TreeNode, WorkspaceRecord};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::Path;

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
                if n.is_request() {
                    let headers: Vec<Value> = n
                        .headers
                        .iter()
                        .filter(|h| !h.key.trim().is_empty())
                        .map(|h| {
                            json!({
                                "key": h.key,
                                "value": h.value,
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
                            json!({
                                "key": p.key,
                                "value": p.value,
                                "disabled": !p.enabled,
                                "description": p.description.clone().unwrap_or_default()
                            })
                        })
                        .collect();
                    let mut req_obj = Map::new();
                    req_obj.insert("method".into(), json!(n.method_str()));
                    req_obj.insert("header".into(), json!(headers));
                    req_obj.insert(
                        "url".into(),
                        json!({
                            "raw": n.url_str(),
                            "query": query
                        }),
                    );
                    if !n.body_str().is_empty() {
                        req_obj.insert(
                            "body".into(),
                            json!({
                                "mode": "raw",
                                "raw": n.body_str(),
                                "options": { "raw": { "language": n.body_type_str() } }
                            }),
                        );
                    }
                    if let Some(docs) = &n.docs {
                        req_obj.insert("description".into(), json!(docs));
                    }
                    json!({
                        "name": n.name,
                        "request": Value::Object(req_obj)
                    })
                } else {
                    json!({
                        "name": n.name,
                        "item": build_items(Some(n.id.clone()), map)
                    })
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

/// Export a workspace as an OpenAPI 3.0.3 JSON specification.
pub fn export_openapi_3(ws: &WorkspaceRecord) -> String {
    let mut paths: Map<String, Value> = Map::new();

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
        let path_part = extract_url_path(raw_url);

        let mut parameters: Vec<Value> = Vec::new();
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
        if let Some(docs) = &n.docs {
            op.insert("description".into(), json!(docs));
        }
        if !parameters.is_empty() {
            op.insert("parameters".into(), json!(parameters));
        }
        if !n.body_str().is_empty() && matches!(method.as_str(), "post" | "put" | "patch") {
            let example: Value =
                serde_json::from_str(n.body_str()).unwrap_or_else(|_| json!(n.body_str()));
            op.insert(
                "requestBody".into(),
                json!({
                    "content": {
                        "application/json": { "example": example }
                    }
                }),
            );
        }
        op.insert(
            "responses".into(),
            json!({
                "200": { "description": "OK" }
            }),
        );

        let entry = paths
            .entry(path_part)
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(obj) = entry.as_object_mut() {
            obj.insert(method, Value::Object(op));
        }
    }

    let doc = json!({
        "openapi": "3.0.3",
        "info": {
            "title": ws.name,
            "version": "1.0.0"
        },
        "paths": Value::Object(paths)
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_string())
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
    } else {
        format!("/{}", without_query.trim())
    }
}

/// Export a workspace as a clean Markdown API documentation file.
pub fn export_markdown_docs(ws: &WorkspaceRecord) -> String {
    let mut out = format!("# {} API 文档\n\n", ws.name);
    let mut children_map: HashMap<Option<String>, Vec<&TreeNode>> = HashMap::new();
    for n in &ws.nodes {
        if n.is_draft == Some(true) {
            continue;
        }
        children_map.entry(n.parent_id.clone()).or_default().push(n);
    }

    fn walk_md(
        parent: Option<String>,
        depth: usize,
        map: &HashMap<Option<String>, Vec<&TreeNode>>,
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
                if let Some(docs) = &n.docs {
                    if !docs.trim().is_empty() {
                        out.push_str(docs.trim());
                        out.push_str("\n\n");
                    }
                }
                let active_params: Vec<_> = n
                    .params
                    .iter()
                    .filter(|p| p.enabled && !p.key.trim().is_empty())
                    .collect();
                if !active_params.is_empty() {
                    out.push_str("**Query 参数**\n\n| 参数名 | 示例值 | 备注 |\n| --- | --- | --- |\n");
                    for p in active_params {
                        out.push_str(&format!(
                            "| `{}` | `{}` | {} |\n",
                            p.key,
                            p.value,
                            p.description.as_deref().unwrap_or("")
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
                        out.push_str(&format!(
                            "| `{}` | `{}` | {} |\n",
                            h.key,
                            h.value,
                            h.description.as_deref().unwrap_or("")
                        ));
                    }
                    out.push('\n');
                }
                if !n.body_str().trim().is_empty() {
                    out.push_str(&format!(
                        "**请求体**\n\n```{}\n{}\n```\n\n",
                        n.body_type_str(),
                        n.body_str().trim()
                    ));
                }
                if let Some(ex) = &n.saved_example {
                    if !ex.trim().is_empty() {
                        out.push_str(&format!("**响应示例**\n\n```json\n{}\n```\n\n", ex.trim()));
                    }
                }
                if !n.response_notes.is_empty() {
                    out.push_str("**响应字段说明**\n\n| 字段路径 | 说明 |\n| --- | --- |\n");
                    let mut keys: Vec<_> = n.response_notes.keys().collect();
                    keys.sort();
                    for k in keys {
                        out.push_str(&format!("| `{}` | {} |\n", k, n.response_notes[k]));
                    }
                    out.push('\n');
                }
            } else {
                out.push_str(&format!("{hashes} {}\n\n", n.name));
                walk_md(Some(n.id.clone()), depth + 1, map, out);
            }
        }
    }

    walk_md(None, 0, &children_map, &mut out);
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
            } else if path.extension().and_then(|s| s.to_str()) == Some("json") {
                if let Ok(raw) = std::fs::read_to_string(&path) {
                    if let Ok(mut node) = serde_json::from_str::<TreeNode>(&raw) {
                        node.id = new_id();
                        node.parent_id = parent_id.clone();
                        node.is_draft = None;
                        nodes.push(node);
                    }
                }
            }
        }
        Ok(())
    }

    walk_dir(dir, None, true, &mut nodes)?;
    Ok((root_name, nodes))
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
}

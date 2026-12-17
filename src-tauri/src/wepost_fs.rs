use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KvItem {
    pub id: String,
    pub key: String,
    pub value: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthConfigDto {
    #[serde(rename = "type")]
    pub auth_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key_value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key_in: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssertionRuleDto {
    pub id: String,
    pub expression: String,
    pub operator: String,
    pub expected: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeNodeDto {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub node_type: String,
    pub parent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headers: Option<Vec<KvItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Vec<KvItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graphql_query: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graphql_variables: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grpc_proto: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grpc_method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grpc_tls: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_protocol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_payload: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub form_params: Option<Vec<KvItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<AuthConfigDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assertions: Option<Vec<AssertionRuleDto>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pre_script: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_script: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub docs: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvConfigDto {
    pub id: String,
    pub name: String,
    pub vars: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSnapshot {
    pub workspace_path: String,
    pub workspace_name: String,
    pub nodes: Vec<TreeNodeDto>,
    pub envs: Vec<EnvConfigDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSaveResult {
    pub written_files: usize,
    pub removed_files: usize,
    pub saved_at_ms: u128,
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            '\n' | '\r' | '\t' => ' ',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed.to_string()
    }
}

fn stable_id(prefix: &str, rel_path: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in rel_path.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{}_{:x}", prefix, hash)
}

pub fn serialize_wepost_dsl(node: &TreeNodeDto) -> String {
    let mut sections: Vec<String> = Vec::new();

    sections.push(format!(
        "meta {{\n  id: {}\n  name: {}\n  type: http\n}}",
        node.id, node.name
    ));

    let method = node.method.as_deref().unwrap_or("GET").to_lowercase();
    let url = node.url.as_deref().unwrap_or("");
    let mut method_lines = vec![format!("  url: {}", url)];
    if method == "grpc" {
        if let Some(gm) = node.grpc_method.as_deref().filter(|s| !s.trim().is_empty()) {
            method_lines.push(format!("  method: {}", gm));
        }
        if let Some(tls) = node.grpc_tls {
            method_lines.push(format!("  tls: {}", tls));
        }
    }
    if method == "plugin" {
        if let Some(proto) = node.plugin_protocol.as_deref().filter(|s| !s.trim().is_empty()) {
            method_lines.push(format!("  protocol: {}", proto));
        }
    }
    sections.push(format!("{} {{\n{}\n}}", method, method_lines.join("\n")));

    if let Some(params) = &node.params {
        let lines: Vec<String> = params
            .iter()
            .filter(|p| !p.key.trim().is_empty() || !p.value.trim().is_empty())
            .map(|p| {
                let prefix = if p.enabled { "" } else { "~" };
                format!("  {}{}: {}", prefix, p.key, p.value)
            })
            .collect();
        if !lines.is_empty() {
            sections.push(format!("params {{\n{}\n}}", lines.join("\n")));
        }
    }

    if let Some(headers) = &node.headers {
        let lines: Vec<String> = headers
            .iter()
            .filter(|h| !h.key.trim().is_empty() || !h.value.trim().is_empty())
            .map(|h| {
                let prefix = if h.enabled { "" } else { "~" };
                format!("  {}{}: {}", prefix, h.key, h.value)
            })
            .collect();
        if !lines.is_empty() {
            sections.push(format!("headers {{\n{}\n}}", lines.join("\n")));
        }
    }

    if let Some(auth) = &node.auth {
        match auth.auth_type.as_str() {
            "bearer" => {
                sections.push(format!(
                    "auth:bearer {{\n  token: {}\n}}",
                    auth.token.as_deref().unwrap_or("")
                ));
            }
            "basic" => {
                sections.push(format!(
                    "auth:basic {{\n  username: {}\n  password: {}\n}}",
                    auth.username.as_deref().unwrap_or(""),
                    auth.password.as_deref().unwrap_or("")
                ));
            }
            "digest" => {
                sections.push(format!(
                    "auth:digest {{\n  username: {}\n  password: {}\n}}",
                    auth.username.as_deref().unwrap_or(""),
                    auth.password.as_deref().unwrap_or("")
                ));
            }
            "inherit" => {
                sections.push("auth:inherit {\n}".to_string());
            }
            "apikey" => {
                sections.push(format!(
                    "auth:apikey {{\n  key: {}\n  value: {}\n  in: {}\n}}",
                    auth.api_key_name.as_deref().unwrap_or("X-API-Key"),
                    auth.api_key_value.as_deref().unwrap_or(""),
                    auth.api_key_in.as_deref().unwrap_or("header")
                ));
            }
            _ => {}
        }
    }

    let body_type = node.body_type.as_deref().unwrap_or_else(|| {
        if node.body.as_deref().is_some_and(|b| !b.is_empty()) {
            let trimmed = node.body.as_deref().unwrap_or("").trim();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                "json"
            } else {
                "text"
            }
        } else {
            "none"
        }
    });

    if let Some(proto) = &node.grpc_proto {
        if !proto.trim().is_empty() {
            let indented = proto
                .lines()
                .map(|line| format!("  {}", line))
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!("body:proto {{\n{}\n}}", indented));
        }
    }

    if let Some(payload) = &node.plugin_payload {
        if let Ok(pretty) = serde_json::to_string_pretty(payload) {
            let indented = pretty
                .lines()
                .map(|line| format!("  {}", line))
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!("plugin:payload {{\n{}\n}}", indented));
        }
    }

    if body_type == "graphql" {
        if let Some(q) = &node.graphql_query {
            if !q.trim().is_empty() {
                let indented = q
                    .lines()
                    .map(|line| format!("  {}", line))
                    .collect::<Vec<_>>()
                    .join("\n");
                sections.push(format!("body:graphql {{\n{}\n}}", indented));
            }
        }
        if let Some(vars) = &node.graphql_variables {
            if !vars.trim().is_empty() {
                let indented = vars
                    .lines()
                    .map(|line| format!("  {}", line))
                    .collect::<Vec<_>>()
                    .join("\n");
                sections.push(format!("body:graphql:vars {{\n{}\n}}", indented));
            }
        }
    } else if body_type == "form" {
        if let Some(form_params) = &node.form_params {
            let lines: Vec<String> = form_params
                .iter()
                .filter(|p| !p.key.trim().is_empty() || !p.value.trim().is_empty())
                .map(|p| {
                    let prefix = if p.enabled { "" } else { "~" };
                    format!("  {}{}: {}", prefix, p.key, p.value)
                })
                .collect();
            if !lines.is_empty() {
                sections.push(format!("body:form-urlencoded {{\n{}\n}}", lines.join("\n")));
            }
        }
    } else if body_type != "none" {
        if let Some(body) = &node.body {
            if !body.is_empty() {
                let block_name = if body_type == "text" {
                    "body:text"
                } else {
                    "body:json"
                };
                let indented = body
                    .lines()
                    .map(|line| format!("  {}", line))
                    .collect::<Vec<_>>()
                    .join("\n");
                sections.push(format!("{} {{\n{}\n}}", block_name, indented));
            }
        }
    }

    if let Some(assertions) = &node.assertions {
        let lines: Vec<String> = assertions
            .iter()
            .filter(|a| !a.expression.trim().is_empty())
            .map(|a| {
                let prefix = if a.enabled { "" } else { "~" };
                if a.expected.trim().is_empty() {
                    format!("  {}{}: {}", prefix, a.expression.trim(), a.operator)
                } else {
                    format!(
                        "  {}{}: {} {}",
                        prefix,
                        a.expression.trim(),
                        a.operator,
                        a.expected.trim()
                    )
                }
            })
            .collect();
        if !lines.is_empty() {
            sections.push(format!("assert {{\n{}\n}}", lines.join("\n")));
        }
    }

    if let Some(pre) = &node.pre_script {
        if !pre.trim().is_empty() {
            let indented = pre
                .lines()
                .map(|line| format!("  {}", line))
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!("script:pre-request {{\n{}\n}}", indented));
        }
    }

    if let Some(post) = &node.post_script {
        if !post.trim().is_empty() {
            let indented = post
                .lines()
                .map(|line| format!("  {}", line))
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!("script:post-response {{\n{}\n}}", indented));
        }
    }

    if let Some(docs) = &node.docs {
        if !docs.trim().is_empty() {
            let indented = docs
                .lines()
                .map(|line| format!("  {}", line))
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!("docs {{\n{}\n}}", indented));
        }
    }

    format!("{}\n", sections.join("\n\n"))
}

fn parse_kv_lines(lines: &[String], prefix: &str) -> Vec<KvItem> {
    let mut out = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (enabled, rest) = if let Some(stripped) = trimmed.strip_prefix('~') {
            (false, stripped)
        } else {
            (true, trimmed)
        };
        if let Some((k, v)) = rest.split_once(':') {
            out.push(KvItem {
                id: format!("{}_{}_{}", prefix, idx, stable_id("k", k.trim())),
                key: k.trim().to_string(),
                value: v.trim().to_string(),
                enabled,
            });
        }
    }
    out
}

pub fn parse_wepost_dsl(
    content: &str,
    fallback_name: &str,
    rel_path: &str,
    parent_id: Option<String>,
) -> TreeNodeDto {
    let mut id: Option<String> = None;
    let mut name = fallback_name.to_string();
    let mut method = "GET".to_string();
    let mut url = String::new();
    let mut params: Vec<KvItem> = Vec::new();
    let mut headers: Vec<KvItem> = Vec::new();
    let mut form_params: Vec<KvItem> = Vec::new();
    let mut body = String::new();
    let mut body_type = "none".to_string();
    let mut graphql_query = String::new();
    let mut graphql_variables = String::new();
    let mut grpc_proto = String::new();
    let mut grpc_method: Option<String> = None;
    let mut grpc_tls: Option<bool> = None;
    let mut plugin_protocol: Option<String> = None;
    let mut plugin_payload: Option<serde_json::Value> = None;
    let mut auth: Option<AuthConfigDto> = None;
    let mut assertions: Vec<AssertionRuleDto> = Vec::new();
    let mut pre_script = String::new();
    let mut post_script = String::new();
    let mut docs = String::new();

    let mut current_block: Option<String> = None;
    let mut block_lines: Vec<String> = Vec::new();

    for raw_line in content.lines() {
        if let Some(ref block) = current_block {
            if raw_line == "}" {
                match block.as_str() {
                    "meta" => {
                        for line in &block_lines {
                            if let Some((k, v)) = line.trim().split_once(':') {
                                match k.trim() {
                                    "id" if !v.trim().is_empty() => id = Some(v.trim().to_string()),
                                    "name" if !v.trim().is_empty() => name = v.trim().to_string(),
                                    _ => {}
                                }
                            }
                        }
                    }
                    "get" | "post" | "put" | "delete" | "patch" | "ws" | "grpc" | "plugin" => {
                        method = block.to_uppercase();
                        for line in &block_lines {
                            if let Some((k, v)) = line.trim().split_once(':') {
                                match k.trim() {
                                    "url" => url = v.trim().to_string(),
                                    "method" if !v.trim().is_empty() => {
                                        grpc_method = Some(v.trim().to_string());
                                    }
                                    "tls" => {
                                        grpc_tls = Some(v.trim().eq_ignore_ascii_case("true"));
                                    }
                                    "protocol" if !v.trim().is_empty() => {
                                        plugin_protocol = Some(v.trim().to_string());
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    "params" => {
                        params = parse_kv_lines(&block_lines, "p");
                    }
                    "headers" => {
                        headers = parse_kv_lines(&block_lines, "h");
                    }
                    "body:form-urlencoded" => {
                        body_type = "form".to_string();
                        form_params = parse_kv_lines(&block_lines, "f");
                    }
                    "body:json" | "body" => {
                        body_type = "json".to_string();
                        body = block_lines
                            .iter()
                            .map(|l| l.strip_prefix("  ").unwrap_or(l.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                    "body:graphql" => {
                        body_type = "graphql".to_string();
                        graphql_query = block_lines
                            .iter()
                            .map(|l| l.strip_prefix("  ").unwrap_or(l.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                    "body:graphql:vars" => {
                        graphql_variables = block_lines
                            .iter()
                            .map(|l| l.strip_prefix("  ").unwrap_or(l.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                    "body:proto" => {
                        grpc_proto = block_lines
                            .iter()
                            .map(|l| l.strip_prefix("  ").unwrap_or(l.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                    "plugin:payload" => {
                        let raw = block_lines
                            .iter()
                            .map(|l| l.strip_prefix("  ").unwrap_or(l.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n");
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                            plugin_payload = Some(val);
                        }
                    }
                    "body:text" => {
                        body_type = "text".to_string();
                        body = block_lines
                            .iter()
                            .map(|l| l.strip_prefix("  ").unwrap_or(l.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                    "auth:bearer" => {
                        let mut token = String::new();
                        for line in &block_lines {
                            if let Some((k, v)) = line.trim().split_once(':') {
                                if k.trim() == "token" {
                                    token = v.trim().to_string();
                                }
                            }
                        }
                        auth = Some(AuthConfigDto {
                            auth_type: "bearer".to_string(),
                            token: Some(token),
                            username: None,
                            password: None,
                            api_key_name: None,
                            api_key_value: None,
                            api_key_in: None,
                        });
                    }
                    "auth:basic" => {
                        let mut username = String::new();
                        let mut password = String::new();
                        for line in &block_lines {
                            if let Some((k, v)) = line.trim().split_once(':') {
                                match k.trim() {
                                    "username" => username = v.trim().to_string(),
                                    "password" => password = v.trim().to_string(),
                                    _ => {}
                                }
                            }
                        }
                        auth = Some(AuthConfigDto {
                            auth_type: "basic".to_string(),
                            token: None,
                            username: Some(username),
                            password: Some(password),
                            api_key_name: None,
                            api_key_value: None,
                            api_key_in: None,
                        });
                    }
                    "auth:digest" => {
                        let mut username = String::new();
                        let mut password = String::new();
                        for line in &block_lines {
                            if let Some((k, v)) = line.trim().split_once(':') {
                                match k.trim() {
                                    "username" => username = v.trim().to_string(),
                                    "password" => password = v.trim().to_string(),
                                    _ => {}
                                }
                            }
                        }
                        auth = Some(AuthConfigDto {
                            auth_type: "digest".to_string(),
                            token: None,
                            username: Some(username),
                            password: Some(password),
                            api_key_name: None,
                            api_key_value: None,
                            api_key_in: None,
                        });
                    }
                    "auth:inherit" => {
                        auth = Some(AuthConfigDto {
                            auth_type: "inherit".to_string(),
                            token: None,
                            username: None,
                            password: None,
                            api_key_name: None,
                            api_key_value: None,
                            api_key_in: None,
                        });
                    }
                    "auth:apikey" => {
                        let mut key = "X-API-Key".to_string();
                        let mut value = String::new();
                        let mut loc = "header".to_string();
                        for line in &block_lines {
                            if let Some((k, v)) = line.trim().split_once(':') {
                                match k.trim() {
                                    "key" => key = v.trim().to_string(),
                                    "value" => value = v.trim().to_string(),
                                    "in" => loc = v.trim().to_string(),
                                    _ => {}
                                }
                            }
                        }
                        auth = Some(AuthConfigDto {
                            auth_type: "apikey".to_string(),
                            token: None,
                            username: None,
                            password: None,
                            api_key_name: Some(key),
                            api_key_value: Some(value),
                            api_key_in: Some(loc),
                        });
                    }
                    "assert" => {
                        for (idx, raw) in block_lines.iter().enumerate() {
                            let trimmed = raw.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            let (enabled, rest) = if let Some(s) = trimmed.strip_prefix('~') {
                                (false, s)
                            } else {
                                (true, trimmed)
                            };
                            if let Some((expr, rhs)) = rest.split_once(':') {
                                let rhs = rhs.trim();
                                let (op, exp) = match rhs.split_once(' ') {
                                    Some((o, e)) => (o.trim().to_string(), e.trim().to_string()),
                                    None => (rhs.to_string(), String::new()),
                                };
                                assertions.push(AssertionRuleDto {
                                    id: format!("as_{}", idx),
                                    expression: expr.trim().to_string(),
                                    operator: op,
                                    expected: exp,
                                    enabled,
                                });
                            }
                        }
                    }
                    "script:pre-request" => {
                        pre_script = block_lines
                            .iter()
                            .map(|l| l.strip_prefix("  ").unwrap_or(l.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                    "script:post-response" => {
                        post_script = block_lines
                            .iter()
                            .map(|l| l.strip_prefix("  ").unwrap_or(l.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                    "docs" => {
                        docs = block_lines
                            .iter()
                            .map(|l| l.strip_prefix("  ").unwrap_or(l.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                    _ => {}
                }
                current_block = None;
                block_lines.clear();
            } else {
                block_lines.push(raw_line.to_string());
            }
        } else {
            let trimmed = raw_line.trim();
            if let Some(prefix) = trimmed.strip_suffix('{') {
                let block_name = prefix.trim().to_lowercase();
                if !block_name.is_empty() {
                    current_block = Some(block_name);
                    block_lines.clear();
                }
            }
        }
    }

    TreeNodeDto {
        id: id.unwrap_or_else(|| stable_id("r", rel_path)),
        name,
        node_type: "request".to_string(),
        parent_id,
        method: Some(method),
        url: Some(url),
        headers: Some(headers),
        params: Some(params),
        body: Some(body),
        body_type: Some(body_type),
        graphql_query: if graphql_query.is_empty() { None } else { Some(graphql_query) },
        graphql_variables: if graphql_variables.is_empty() { None } else { Some(graphql_variables) },
        grpc_proto: if grpc_proto.is_empty() { None } else { Some(grpc_proto) },
        grpc_method,
        grpc_tls,
        plugin_protocol,
        plugin_payload,
        form_params: Some(form_params),
        auth,
        assertions: if assertions.is_empty() { None } else { Some(assertions) },
        pre_script: if pre_script.is_empty() { None } else { Some(pre_script) },
        post_script: if post_script.is_empty() { None } else { Some(post_script) },
        docs: Some(docs),
        file_path: Some(rel_path.to_string()),
    }
}

fn walk_dir_recursive(
    root: &Path,
    dir: &Path,
    parent_id: Option<String>,
    depth: usize,
    nodes: &mut Vec<TreeNodeDto>,
) -> Result<(), String> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("Failed to read directory {}: {}", dir.display(), e))?
        .filter_map(|res| res.ok().map(|e| e.path()))
        .collect();

    entries.sort_by(|a, b| match (a.is_dir(), b.is_dir()) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.file_name().cmp(&b.file_name()),
    });

    for path in entries {
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file_name.starts_with('.') || file_name == "node_modules" || file_name == "target" {
            continue;
        }

        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");

        if path.is_dir() {
            let node_type = if depth == 0 { "collection" } else { "folder" };
            let prefix = if depth == 0 { "c" } else { "f" };
            let dir_id = stable_id(prefix, &rel);
            nodes.push(TreeNodeDto {
                id: dir_id.clone(),
                name: file_name.to_string(),
                node_type: node_type.to_string(),
                parent_id: parent_id.clone(),
                method: None,
                url: None,
                headers: None,
                params: None,
                body: None,
                body_type: None,
                graphql_query: None,
                graphql_variables: None,
                grpc_proto: None,
                grpc_method: None,
                grpc_tls: None,
                plugin_protocol: None,
                plugin_payload: None,
                form_params: None,
                auth: None,
                assertions: None,
                pre_script: None,
                post_script: None,
                docs: None,
                file_path: Some(rel),
            });
            walk_dir_recursive(root, &path, Some(dir_id), depth + 1, nodes)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("wepost") {
            let content = fs::read_to_string(&path)
                .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Untitled");
            let node = parse_wepost_dsl(&content, stem, &rel, parent_id.clone());
            nodes.push(node);
        }
    }

    Ok(())
}

pub fn load_workspace_from_disk(workspace_path: &str) -> Result<WorkspaceSnapshot, String> {
    let root = PathBuf::from(workspace_path);
    if !root.exists() || !root.is_dir() {
        return Err(format!("Workspace directory does not exist: {}", workspace_path));
    }

    let workspace_name = root
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Workspace")
        .to_string();

    let mut nodes: Vec<TreeNodeDto> = Vec::new();
    walk_dir_recursive(&root, &root, None, 0, &mut nodes)?;

    let env_file = root.join(".wepost").join("environments.json");
    let envs: Vec<EnvConfigDto> = if env_file.exists() {
        let raw = fs::read_to_string(&env_file)
            .map_err(|e| format!("Failed to read environments.json: {}", e))?;
        serde_json::from_str(&raw).unwrap_or_default()
    } else {
        Vec::new()
    };

    Ok(WorkspaceSnapshot {
        workspace_path: root.to_string_lossy().to_string(),
        workspace_name,
        nodes,
        envs,
    })
}

fn collect_existing_wepost_files(dir: &Path, out: &mut HashSet<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') || name == "node_modules" || name == "target" {
            continue;
        }
        if path.is_dir() {
            collect_existing_wepost_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("wepost") {
            out.insert(path);
        }
    }
}

pub fn save_workspace_to_disk(
    workspace_path: &str,
    nodes: &[TreeNodeDto],
    envs: &[EnvConfigDto],
) -> Result<WorkspaceSaveResult, String> {
    let root = PathBuf::from(workspace_path);
    fs::create_dir_all(&root)
        .map_err(|e| format!("Failed to create workspace root: {}", e))?;

    let mut existing_wepost = HashSet::new();
    collect_existing_wepost_files(&root, &mut existing_wepost);

    let node_map: HashMap<&str, &TreeNodeDto> =
        nodes.iter().map(|n| (n.id.as_str(), n)).collect();

    let mut dir_paths: HashMap<String, PathBuf> = HashMap::new();
    let mut used_dir_paths: HashSet<PathBuf> = HashSet::new();

    fn resolve_container_dir(
        node_id: &str,
        root: &Path,
        node_map: &HashMap<&str, &TreeNodeDto>,
        dir_paths: &mut HashMap<String, PathBuf>,
        used_dir_paths: &mut HashSet<PathBuf>,
        visiting: &mut HashSet<String>,
    ) -> PathBuf {
        if let Some(cached) = dir_paths.get(node_id) {
            return cached.clone();
        }
        if !visiting.insert(node_id.to_string()) {
            return root.to_path_buf();
        }
        let Some(node) = node_map.get(node_id) else {
            visiting.remove(node_id);
            return root.to_path_buf();
        };

        let parent_dir = match node.parent_id.as_deref() {
            Some(pid) => resolve_container_dir(pid, root, node_map, dir_paths, used_dir_paths, visiting),
            None => root.to_path_buf(),
        };

        let base = sanitize_filename(&node.name);
        let mut candidate = parent_dir.join(&base);
        let mut idx = 2;
        while used_dir_paths.contains(&candidate) {
            candidate = parent_dir.join(format!("{} {}", base, idx));
            idx += 1;
        }
        used_dir_paths.insert(candidate.clone());
        dir_paths.insert(node_id.to_string(), candidate.clone());
        visiting.remove(node_id);
        candidate
    }

    for node in nodes {
        if node.node_type != "request" {
            let mut visiting = HashSet::new();
            let dir = resolve_container_dir(
                &node.id,
                &root,
                &node_map,
                &mut dir_paths,
                &mut used_dir_paths,
                &mut visiting,
            );
            fs::create_dir_all(&dir)
                .map_err(|e| format!("Failed to create folder {}: {}", dir.display(), e))?;
        }
    }

    let mut written_wepost: HashSet<PathBuf> = HashSet::new();
    let mut written_files = 0usize;

    for node in nodes {
        if node.node_type != "request" {
            continue;
        }
        let parent_dir = node
            .parent_id
            .as_deref()
            .and_then(|pid| dir_paths.get(pid))
            .cloned()
            .unwrap_or_else(|| root.clone());

        fs::create_dir_all(&parent_dir)
            .map_err(|e| format!("Failed to create parent dir {}: {}", parent_dir.display(), e))?;

        let base = sanitize_filename(&node.name);
        let mut candidate = parent_dir.join(format!("{}.wepost", base));
        let mut idx = 2;
        while written_wepost.contains(&candidate) {
            candidate = parent_dir.join(format!("{} {}.wepost", base, idx));
            idx += 1;
        }

        let content = serialize_wepost_dsl(node);
        fs::write(&candidate, content)
            .map_err(|e| format!("Failed to write {}: {}", candidate.display(), e))?;
        written_wepost.insert(candidate);
        written_files += 1;
    }

    let mut removed_files = 0usize;
    for old_path in existing_wepost {
        if !written_wepost.contains(&old_path) {
            if fs::remove_file(&old_path).is_ok() {
                removed_files += 1;
            }
        }
    }

    let meta_dir = root.join(".wepost");
    fs::create_dir_all(&meta_dir)
        .map_err(|e| format!("Failed to create .wepost metadata dir: {}", e))?;
    let env_json = serde_json::to_string_pretty(envs)
        .map_err(|e| format!("Failed to serialize environments: {}", e))?;
    fs::write(meta_dir.join("environments.json"), env_json)
        .map_err(|e| format!("Failed to write environments.json: {}", e))?;

    let saved_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    Ok(WorkspaceSaveResult {
        written_files,
        removed_files,
        saved_at_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_wepost_dsl_and_workspace_disk_sync() {
        let tmp = std::env::temp_dir().join(format!(
            "wepost_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let tmp_str = tmp.to_string_lossy().to_string();

        let nodes = vec![
            TreeNodeDto {
                id: "c1".into(),
                name: "Travel Service".into(),
                node_type: "collection".into(),
                parent_id: None,
                method: None,
                url: None,
                headers: None,
                params: None,
                body: None,
                body_type: None,
                graphql_query: None,
                graphql_variables: None,
                grpc_proto: None,
                grpc_method: None,
                grpc_tls: None,
                plugin_protocol: None,
                plugin_payload: None,
                form_params: None,
                auth: None,
                assertions: None,
                pre_script: None,
                post_script: None,
                docs: None,
                file_path: None,
            },
            TreeNodeDto {
                id: "r1".into(),
                name: "Create Order".into(),
                node_type: "request".into(),
                parent_id: Some("c1".into()),
                method: Some("POST".into()),
                url: Some("{{baseUrl}}/orders".into()),
                headers: Some(vec![
                    KvItem {
                        id: "h1".into(),
                        key: "Content-Type".into(),
                        value: "application/json".into(),
                        enabled: true,
                    },
                    KvItem {
                        id: "h2".into(),
                        key: "X-Debug".into(),
                        value: "1".into(),
                        enabled: false,
                    },
                ]),
                params: Some(vec![KvItem {
                    id: "p1".into(),
                    key: "dryRun".into(),
                    value: "true".into(),
                    enabled: true,
                }]),
                body: Some("{\n  \"train\": \"G102\"\n}".into()),
                body_type: Some("json".into()),
                graphql_query: None,
                graphql_variables: None,
                grpc_proto: None,
                grpc_method: None,
                grpc_tls: None,
                plugin_protocol: None,
                plugin_payload: None,
                form_params: Some(vec![]),
                auth: Some(AuthConfigDto {
                    auth_type: "bearer".into(),
                    token: Some("{{token}}".into()),
                    username: None,
                    password: None,
                    api_key_name: None,
                    api_key_value: None,
                    api_key_in: None,
                }),
                assertions: Some(vec![AssertionRuleDto {
                    id: "a1".into(),
                    expression: "res.status".into(),
                    operator: "eq".into(),
                    expected: "200".into(),
                    enabled: true,
                }]),
                pre_script: Some("wepost.setEnvVar('ts', String(Date.now()));".into()),
                post_script: Some("test('status 200', () => expect(res.status).toBe(200));".into()),
                docs: Some("# Order API\n\nCreates an order.".into()),
                file_path: None,
            },
        ];

        let envs = vec![EnvConfigDto {
            id: "env-local".into(),
            name: "Local".into(),
            vars: HashMap::from([("baseUrl".into(), "https://example.com".into())]),
        }];

        let save_res = save_workspace_to_disk(&tmp_str, &nodes, &envs).expect("save workspace");
        assert_eq!(save_res.written_files, 1);

        let loaded = load_workspace_from_disk(&tmp_str).expect("load workspace");
        assert_eq!(loaded.envs.len(), 1);
        let req = loaded
            .nodes
            .iter()
            .find(|n| n.node_type == "request")
            .expect("request node");
        assert_eq!(req.id, "r1");
        assert_eq!(req.body_type.as_deref(), Some("json"));
        assert_eq!(req.auth.as_ref().unwrap().auth_type, "bearer");
        assert_eq!(req.auth.as_ref().unwrap().token.as_deref(), Some("{{token}}"));
        assert_eq!(
            req.pre_script.as_deref(),
            Some("wepost.setEnvVar('ts', String(Date.now()));")
        );
        assert_eq!(
            req.post_script.as_deref(),
            Some("test('status 200', () => expect(res.status).toBe(200));")
        );
        assert_eq!(req.body.as_deref(), Some("{\n  \"train\": \"G102\"\n}"));

        let _ = fs::remove_dir_all(&tmp);
    }
}

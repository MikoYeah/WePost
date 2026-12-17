use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::wepost_fs::{AssertionRuleDto, AuthConfigDto, EnvConfigDto, KvItem, TreeNodeDto};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrunoImportResult {
    pub collection_name: String,
    pub nodes: Vec<TreeNodeDto>,
    pub envs: Vec<EnvConfigDto>,
    pub request_count: usize,
    pub env_count: usize,
}

fn next_uid(prefix: &str, counter: &mut usize) -> String {
    *counter += 1;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{}_{}_{}", prefix, ts, *counter)
}

/// Extract top-level `blockName { ... }` and `blockName [ ... ]` sections from a `.bru` file.
/// Handles nested braces safely inside code/JSON blocks and respects single-line comments inside KV blocks.
fn parse_bru_blocks(src: &str) -> Vec<(String, char, String)> {
    let mut blocks = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            i += 1;
            continue;
        }

        let opener = if trimmed.ends_with('{') {
            Some('{')
        } else if trimmed.ends_with('[') {
            Some('[')
        } else {
            None
        };

        if let Some(open_ch) = opener {
            let close_ch = if open_ch == '{' { '}' } else { ']' };
            let name = trimmed[..trimmed.len() - 1].trim().to_string();
            if name.is_empty() {
                i += 1;
                continue;
            }

            let is_raw_block = matches!(
                name.as_str(),
                "body:json"
                    | "body:text"
                    | "body:xml"
                    | "body:sparql"
                    | "body:graphql"
                    | "body:graphql:vars"
                    | "body:grpc"
                    | "script:pre-request"
                    | "script:post-response"
                    | "tests"
                    | "docs"
            );

            i += 1;
            let mut body_lines: Vec<&str> = Vec::new();
            let mut depth: i32 = 1;

            while i < lines.len() {
                let raw_line = lines[i];
                let t = raw_line.trim();
                if is_raw_block {
                    // Bruno indents raw blocks by 2 spaces; top-level closing delimiter sits at col 0
                    if raw_line == "}" && close_ch == '}' {
                        i += 1;
                        break;
                    }
                    if raw_line == "]" && close_ch == ']' {
                        i += 1;
                        break;
                    }
                    body_lines.push(raw_line);
                } else {
                    if t == "}" && close_ch == '}' && depth == 1 {
                        i += 1;
                        break;
                    }
                    if t == "]" && close_ch == ']' && depth == 1 {
                        i += 1;
                        break;
                    }
                    for ch in raw_line.chars() {
                        if ch == open_ch {
                            depth += 1;
                        } else if ch == close_ch {
                            depth -= 1;
                        }
                    }
                    if depth <= 0 {
                        i += 1;
                        break;
                    }
                    body_lines.push(raw_line);
                }
                i += 1;
            }

            let dedented = dedent_block(&body_lines);
            blocks.push((name, open_ch, dedented));
        } else {
            i += 1;
        }
    }

    blocks
}

fn dedent_block(lines: &[&str]) -> String {
    let min_indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start_matches([' ', '\t']).len())
        .min()
        .unwrap_or(0);

    lines
        .iter()
        .map(|l| {
            if l.len() >= min_indent {
                &l[min_indent..]
            } else {
                l.trim_start()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_string()
}

fn parse_kv_lines(body: &str) -> Vec<(String, String, bool)> {
    let mut items = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        if let Some(colon) = trimmed.find(':') {
            let raw_key = trimmed[..colon].trim();
            let raw_val = trimmed[colon + 1..].trim();
            let (enabled, key) = if let Some(stripped) = raw_key.strip_prefix('~') {
                (false, stripped.trim().to_string())
            } else {
                (true, raw_key.to_string())
            };
            if !key.is_empty() {
                items.push((key, raw_val.to_string(), enabled));
            }
        }
    }
    items
}

fn parse_kv_map(body: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for (k, v, enabled) in parse_kv_lines(body) {
        if enabled {
            map.insert(k, v);
        }
    }
    map
}

fn parse_bru_assertion(raw_expr: &str, raw_rhs: &str, enabled: bool, id: String) -> AssertionRuleDto {
    let expr = raw_expr.trim().to_string();
    let rhs = raw_rhs.trim();
    let mut parts = rhs.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or("").trim();
    let rest = parts.next().unwrap_or("").trim();

    let (operator, expected) = match first {
        "eq" | "==" => ("eq", rest),
        "neq" | "!=" => ("neq", rest),
        "gt" | ">" => ("gt", rest),
        "gte" | ">=" => ("gte", rest),
        "lt" | "<" => ("lt", rest),
        "lte" | "<=" => ("lte", rest),
        "contains" => ("contains", rest),
        "notContains" => ("notContains", rest),
        "matches" => ("matches", rest),
        "isDefined" => ("isDefined", ""),
        "isUndefined" | "isNull" => ("isUndefined", ""),
        "isNumber" => ("isNumber", ""),
        "isString" => ("isString", ""),
        "isBoolean" => ("isBoolean", ""),
        "isArray" => ("isArray", ""),
        _ => ("eq", rhs),
    };

    AssertionRuleDto {
        id,
        expression: expr,
        operator: operator.to_string(),
        expected: expected.to_string(),
        enabled,
    }
}

fn translate_bruno_script(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let needs_shim = trimmed.contains("bru.") || trimmed.contains("res.");
    if !needs_shim {
        return trimmed.to_string();
    }
    let shim = r#"// Auto-bridged from Bruno script
const bru = {
  getEnvVar: (k) => wepost.env.get(k),
  setEnvVar: (k, v) => wepost.env.set(k, String(v ?? '')),
  deleteEnvVar: (k) => wepost.env.unset(k),
  getVar: (k) => wepost.env.get(k),
  setVar: (k, v) => wepost.env.set(k, String(v ?? '')),
};
const res = typeof wepost.response !== 'undefined' ? {
  getStatus: () => wepost.response.status,
  getBody: () => { try { return wepost.response.json(); } catch { return wepost.response.text(); } },
  getHeader: (k) => wepost.response.header(k),
  getResponseTime: () => wepost.response.durationMs,
} : undefined;
"#;
    format!("{}\n{}", shim, trimmed)
}

#[derive(Default)]
struct ParsedBruAuthAndMeta {
    auth: Option<AuthConfigDto>,
    headers: Vec<KvItem>,
    docs: Option<String>,
    pre_script: Option<String>,
    post_script: Option<String>,
}

fn extract_auth_from_blocks(
    blocks: &[(String, char, String)],
    auth_hint: Option<&str>,
) -> Option<AuthConfigDto> {
    let mut auth_map: HashMap<&str, HashMap<String, String>> = HashMap::new();
    for (name, _, body) in blocks {
        if let Some(kind) = name.strip_prefix("auth:") {
            auth_map.insert(kind, parse_kv_map(body));
        }
    }

    let chosen = auth_hint.unwrap_or("").to_ascii_lowercase();
    if chosen == "inherit" {
        return Some(AuthConfigDto {
            auth_type: "inherit".to_string(),
            token: None,
            username: None,
            password: None,
            api_key_name: None,
            api_key_value: None,
            api_key_in: None,
        });
    }
    if chosen == "none" && auth_map.is_empty() {
        return Some(AuthConfigDto {
            auth_type: "none".to_string(),
            token: None,
            username: None,
            password: None,
            api_key_name: None,
            api_key_value: None,
            api_key_in: None,
        });
    }

    let kind = if !chosen.is_empty() && chosen != "none" {
        chosen.as_str()
    } else if auth_map.contains_key("bearer") {
        "bearer"
    } else if auth_map.contains_key("basic") {
        "basic"
    } else if auth_map.contains_key("apikey") {
        "apikey"
    } else if auth_map.contains_key("digest") {
        "digest"
    } else {
        return None;
    };

    match kind {
        "bearer" => {
            let m = auth_map.get("bearer")?;
            Some(AuthConfigDto {
                auth_type: "bearer".to_string(),
                token: m.get("token").cloned(),
                username: None,
                password: None,
                api_key_name: None,
                api_key_value: None,
                api_key_in: None,
            })
        }
        "basic" => {
            let m = auth_map.get("basic")?;
            Some(AuthConfigDto {
                auth_type: "basic".to_string(),
                token: None,
                username: m.get("username").cloned(),
                password: m.get("password").cloned(),
                api_key_name: None,
                api_key_value: None,
                api_key_in: None,
            })
        }
        "digest" => {
            let m = auth_map.get("digest")?;
            Some(AuthConfigDto {
                auth_type: "digest".to_string(),
                token: None,
                username: m.get("username").cloned(),
                password: m.get("password").cloned(),
                api_key_name: None,
                api_key_value: None,
                api_key_in: None,
            })
        }
        "apikey" => {
            let m = auth_map.get("apikey")?;
            let placement = m
                .get("placement")
                .map(|p| if p.eq_ignore_ascii_case("queryparams") || p.eq_ignore_ascii_case("query") { "query" } else { "header" })
                .unwrap_or("header");
            Some(AuthConfigDto {
                auth_type: "apikey".to_string(),
                token: None,
                username: None,
                password: None,
                api_key_name: m.get("key").cloned().or_else(|| Some("X-API-Key".to_string())),
                api_key_value: m.get("value").cloned(),
                api_key_in: Some(placement.to_string()),
            })
        }
        _ => None,
    }
}

fn parse_container_bru(src: &str, counter: &mut usize) -> ParsedBruAuthAndMeta {
    let blocks = parse_bru_blocks(src);
    let mut out = ParsedBruAuthAndMeta::default();
    let mut auth_hint: Option<String> = None;

    for (name, _, body) in &blocks {
        match name.as_str() {
            "auth" => {
                let m = parse_kv_map(body);
                if let Some(mode) = m.get("mode") {
                    auth_hint = Some(mode.clone());
                }
            }
            "headers" => {
                for (k, v, enabled) in parse_kv_lines(body) {
                    out.headers.push(KvItem {
                        id: next_uid("h", counter),
                        key: k,
                        value: v,
                        enabled,
                    });
                }
            }
            "docs" => {
                let d = body.trim().to_string();
                if !d.is_empty() {
                    out.docs = Some(d);
                }
            }
            "script:pre-request" => {
                let s = translate_bruno_script(body);
                if !s.is_empty() {
                    out.pre_script = Some(s);
                }
            }
            "script:post-response" | "tests" => {
                let s = translate_bruno_script(body);
                if !s.is_empty() {
                    out.post_script = Some(match out.post_script.take() {
                        Some(prev) => format!("{}\n\n{}", prev, s),
                        None => s,
                    });
                }
            }
            _ => {}
        }
    }

    out.auth = extract_auth_from_blocks(&blocks, auth_hint.as_deref());
    out
}

fn parse_request_bru(
    src: &str,
    fallback_name: &str,
    parent_id: &str,
    counter: &mut usize,
) -> Option<(i32, TreeNodeDto)> {
    let blocks = parse_bru_blocks(src);
    let mut req_name = fallback_name.to_string();
    let mut seq: i32 = 10_000;
    let mut meta_type = "http".to_string();

    let mut method = "GET".to_string();
    let mut url = String::new();
    let mut body_hint = String::new();
    let mut auth_hint: Option<String> = None;

    let mut headers: Vec<KvItem> = Vec::new();
    let mut params: Vec<KvItem> = Vec::new();
    let mut form_params: Vec<KvItem> = Vec::new();
    let mut assertions: Vec<AssertionRuleDto> = Vec::new();

    let mut body_type = "none".to_string();
    let mut body = String::new();
    let mut graphql_query: Option<String> = None;
    let mut graphql_variables: Option<String> = None;
    let mut pre_script: Option<String> = None;
    let mut post_script: Option<String> = None;
    let mut docs: Option<String> = None;

    let mut found_method_block = false;

    for (name, _, content) in &blocks {
        match name.as_str() {
            "meta" => {
                let m = parse_kv_map(content);
                if let Some(n) = m.get("name").filter(|s| !s.is_empty()) {
                    req_name = n.clone();
                }
                if let Some(t) = m.get("type").filter(|s| !s.is_empty()) {
                    meta_type = t.to_ascii_lowercase();
                }
                if let Some(s) = m.get("seq").and_then(|v| v.parse::<i32>().ok()) {
                    seq = s;
                }
            }
            "get" | "post" | "put" | "delete" | "patch" | "head" | "options" | "ws" | "grpc" => {
                found_method_block = true;
                let upper = name.to_ascii_uppercase();
                method = match upper.as_str() {
                    "HEAD" | "OPTIONS" => "GET".to_string(),
                    other => other.to_string(),
                };
                let m = parse_kv_map(content);
                if let Some(u) = m.get("url") {
                    url = u.clone();
                }
                if let Some(b) = m.get("body") {
                    body_hint = b.to_ascii_lowercase();
                }
                if let Some(a) = m.get("auth") {
                    auth_hint = Some(a.clone());
                }
            }
            "params:query" | "query" => {
                for (k, v, enabled) in parse_kv_lines(content) {
                    params.push(KvItem {
                        id: next_uid("p", counter),
                        key: k,
                        value: v,
                        enabled,
                    });
                }
            }
            "headers" => {
                for (k, v, enabled) in parse_kv_lines(content) {
                    headers.push(KvItem {
                        id: next_uid("h", counter),
                        key: k,
                        value: v,
                        enabled,
                    });
                }
            }
            "body:json" => {
                body_type = "json".to_string();
                body = content.clone();
            }
            "body:text" | "body:xml" | "body:sparql" => {
                body_type = "text".to_string();
                body = content.clone();
            }
            "body:grpc" => {
                body_type = "json".to_string();
                body = content.clone();
            }
            "body:graphql" => {
                body_type = "graphql".to_string();
                graphql_query = Some(content.clone());
            }
            "body:graphql:vars" => {
                graphql_variables = Some(content.clone());
            }
            "body:form-urlencoded" => {
                body_type = "form".to_string();
                for (k, v, enabled) in parse_kv_lines(content) {
                    form_params.push(KvItem {
                        id: next_uid("fp", counter),
                        key: k,
                        value: v,
                        enabled,
                    });
                }
            }
            "body:multipart-form" => {
                body_type = "form".to_string();
                for (k, v, enabled) in parse_kv_lines(content) {
                    form_params.push(KvItem {
                        id: next_uid("fp", counter),
                        key: k,
                        value: v,
                        enabled,
                    });
                }
            }
            "assert" => {
                for (k, v, enabled) in parse_kv_lines(content) {
                    assertions.push(parse_bru_assertion(&k, &v, enabled, next_uid("as", counter)));
                }
            }
            "script:pre-request" => {
                let s = translate_bruno_script(content);
                if !s.is_empty() {
                    pre_script = Some(s);
                }
            }
            "script:post-response" | "tests" => {
                let s = translate_bruno_script(content);
                if !s.is_empty() {
                    post_script = Some(match post_script.take() {
                        Some(prev) => format!("{}\n\n{}", prev, s),
                        None => s,
                    });
                }
            }
            "docs" => {
                let d = content.trim().to_string();
                if !d.is_empty() {
                    docs = Some(d);
                }
            }
            _ => {}
        }
    }

    if !found_method_block && url.is_empty() && graphql_query.is_none() {
        return None;
    }

    if meta_type == "graphql" || body_hint == "graphql" {
        body_type = "graphql".to_string();
        if method == "GET" {
            method = "POST".to_string();
        }
    } else if meta_type == "grpc" {
        method = "GRPC".to_string();
    }

    let auth = extract_auth_from_blocks(&blocks, auth_hint.as_deref())
        .or_else(|| Some(AuthConfigDto {
            auth_type: "inherit".to_string(),
            token: None,
            username: None,
            password: None,
            api_key_name: None,
            api_key_value: None,
            api_key_in: None,
        }));

    Some((
        seq,
        TreeNodeDto {
            id: next_uid("r", counter),
            name: req_name,
            node_type: "request".to_string(),
            parent_id: Some(parent_id.to_string()),
            method: Some(method),
            url: Some(url),
            headers: Some(headers),
            params: Some(params),
            body: Some(body),
            body_type: Some(body_type),
            graphql_query,
            graphql_variables,
            grpc_proto: None,
            grpc_method: None,
            grpc_tls: None,
            plugin_protocol: None,
            plugin_payload: None,
            form_params: Some(form_params),
            auth,
            assertions: if assertions.is_empty() {
                None
            } else {
                Some(assertions)
            },
            pre_script,
            post_script,
            docs,
            file_path: None,
        },
    ))
}

fn parse_env_bru(src: &str, env_name: &str, counter: &mut usize) -> EnvConfigDto {
    let blocks = parse_bru_blocks(src);
    let mut vars: HashMap<String, String> = HashMap::new();

    for (name, open_ch, content) in &blocks {
        if name == "vars" && *open_ch == '{' {
            for (k, v, enabled) in parse_kv_lines(content) {
                if enabled {
                    vars.insert(k, v);
                }
            }
        } else if name == "vars:secret" && *open_ch == '[' {
            for line in content.lines() {
                let k = line.trim().trim_end_matches(',').trim();
                if !k.is_empty() && !k.starts_with('#') && !k.starts_with("//") {
                    vars.entry(k.to_string()).or_default();
                }
            }
        }
    }

    EnvConfigDto {
        id: next_uid("env", counter),
        name: env_name.to_string(),
        vars,
    }
}

pub fn import_bruno_folder_from_disk(folder_path: &str) -> Result<BrunoImportResult, String> {
    let root = Path::new(folder_path);
    if !root.is_dir() {
        return Err(format!("Bruno folder does not exist: {}", folder_path));
    }

    let mut counter = 0usize;
    let mut ignore_dirs: HashSet<String> = HashSet::from([
        ".git".to_string(),
        "node_modules".to_string(),
        "environments".to_string(),
        ".wepost".to_string(),
    ]);

    let mut collection_name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Bruno Collection")
        .to_string();

    // Parse bruno.json if present
    let bruno_json = root.join("bruno.json");
    if bruno_json.is_file() {
        if let Ok(raw) = fs::read_to_string(&bruno_json) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(name) = val
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    collection_name = name.to_string();
                }
                if let Some(arr) = val.get("ignore").and_then(|v| v.as_array()) {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            ignore_dirs.insert(s.to_string());
                        }
                    }
                }
            }
        }
    }

    // Parse collection.bru if present
    let mut col_meta = ParsedBruAuthAndMeta::default();
    let col_bru = root.join("collection.bru");
    if col_bru.is_file() {
        if let Ok(raw) = fs::read_to_string(&col_bru) {
            col_meta = parse_container_bru(&raw, &mut counter);
        }
    }

    let collection_id = next_uid("c", &mut counter);
    let mut nodes: Vec<TreeNodeDto> = vec![TreeNodeDto {
        id: collection_id.clone(),
        name: collection_name.clone(),
        node_type: "collection".to_string(),
        parent_id: None,
        method: None,
        url: None,
        headers: if col_meta.headers.is_empty() {
            None
        } else {
            Some(col_meta.headers)
        },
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
        auth: col_meta.auth,
        assertions: None,
        pre_script: col_meta.pre_script,
        post_script: col_meta.post_script,
        docs: col_meta.docs,
        file_path: None,
    }];

    let mut request_count = 0usize;

    fn walk_dir(
        dir: &Path,
        parent_id: &str,
        ignore_dirs: &HashSet<String>,
        nodes: &mut Vec<TreeNodeDto>,
        request_count: &mut usize,
        counter: &mut usize,
    ) -> Result<(), String> {
        let entries = fs::read_dir(dir)
            .map_err(|e| format!("Failed to read directory '{}': {}", dir.display(), e))?;

        let mut subdirs: Vec<PathBuf> = Vec::new();
        let mut bru_files: Vec<PathBuf> = Vec::new();

        for entry in entries.flatten() {
            let path = entry.path();
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                if !ignore_dirs.contains(&fname) {
                    subdirs.push(path);
                }
            } else if path.is_file() {
                let lower = fname.to_ascii_lowercase();
                if lower.ends_with(".bru") && lower != "collection.bru" && lower != "folder.bru" {
                    bru_files.push(path);
                }
            }
        }

        subdirs.sort();
        bru_files.sort();

        // Parse requests in this directory, sorted by Bruno `seq`
        let mut parsed_reqs: Vec<(i32, String, TreeNodeDto)> = Vec::new();
        for file in bru_files {
            if let Ok(raw) = fs::read_to_string(&file) {
                let fallback = file
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Request");
                if let Some((seq, dto)) = parse_request_bru(&raw, fallback, parent_id, counter) {
                    let sort_name = dto.name.to_ascii_lowercase();
                    parsed_reqs.push((seq, sort_name, dto));
                }
            }
        }
        parsed_reqs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (_, _, dto) in parsed_reqs {
            nodes.push(dto);
            *request_count += 1;
        }

        // Recurse into subfolders
        for subdir in subdirs {
            let folder_name = subdir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Folder")
                .to_string();

            let mut f_meta = ParsedBruAuthAndMeta::default();
            let folder_bru = subdir.join("folder.bru");
            let mut display_name = folder_name;
            if folder_bru.is_file() {
                if let Ok(raw) = fs::read_to_string(&folder_bru) {
                    let blocks = parse_bru_blocks(&raw);
                    for (bn, _, content) in &blocks {
                        if bn == "meta" {
                            let m = parse_kv_map(content);
                            if let Some(n) = m.get("name").filter(|s| !s.is_empty()) {
                                display_name = n.clone();
                            }
                        }
                    }
                    f_meta = parse_container_bru(&raw, counter);
                }
            }

            let folder_id = next_uid("f", counter);
            let before_len = nodes.len();
            nodes.push(TreeNodeDto {
                id: folder_id.clone(),
                name: display_name,
                node_type: "folder".to_string(),
                parent_id: Some(parent_id.to_string()),
                method: None,
                url: None,
                headers: if f_meta.headers.is_empty() {
                    None
                } else {
                    Some(f_meta.headers)
                },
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
                auth: f_meta.auth,
                assertions: None,
                pre_script: f_meta.pre_script,
                post_script: f_meta.post_script,
                docs: f_meta.docs,
                file_path: None,
            });

            let before_reqs = *request_count;
            walk_dir(&subdir, &folder_id, ignore_dirs, nodes, request_count, counter)?;
            // Drop completely empty non-Bruno folders (e.g. random asset dirs)
            if *request_count == before_reqs && nodes.len() == before_len + 1 {
                nodes.pop();
            }
        }

        Ok(())
    }

    walk_dir(
        root,
        &collection_id,
        &ignore_dirs,
        &mut nodes,
        &mut request_count,
        &mut counter,
    )?;

    // Parse environments/*.bru
    let mut envs: Vec<EnvConfigDto> = Vec::new();
    let env_dir = root.join("environments");
    if env_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&env_dir) {
            let mut env_files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .and_then(|s| s.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("bru"))
                })
                .collect();
            env_files.sort();
            for ef in env_files {
                if let Ok(raw) = fs::read_to_string(&ef) {
                    let env_name = ef
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Bruno Env");
                    envs.push(parse_env_bru(&raw, env_name, &mut counter));
                }
            }
        }
    }

    if request_count == 0 && envs.is_empty() {
        return Err("No .bru request or environment files found in the selected folder.".to_string());
    }

    let env_count = envs.len();
    Ok(BrunoImportResult {
        collection_name,
        nodes,
        envs,
        request_count,
        env_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bruno_folder_requests_and_envs() {
        let tmp = std::env::temp_dir().join(format!(
            "wepost_bruno_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(tmp.join("Users")).unwrap();
        fs::create_dir_all(tmp.join("environments")).unwrap();

        fs::write(
            tmp.join("bruno.json"),
            r#"{"version":"1","name":"Acme API","type":"collection"}"#,
        )
        .unwrap();

        fs::write(
            tmp.join("collection.bru"),
            "auth {\n  mode: bearer\n}\n\nauth:bearer {\n  token: {{apiToken}}\n}\n",
        )
        .unwrap();

        fs::write(
            tmp.join("Users/Create User.bru"),
            r#"meta {
  name: Create User
  type: http
  seq: 1
}

post {
  url: {{baseUrl}}/users
  body: json
  auth: inherit
}

params:query {
  dryRun: false
  ~debug: true
}

headers {
  X-Client: bruno
  ~X-Disabled: 1
}

body:json {
  {
    "name": "Ada",
    "role": "admin"
  }
}

assert {
  res.status: eq 201
  res.body.id: isDefined
}

docs {
  Creates a user record.
}
"#,
        )
        .unwrap();

        fs::write(
            tmp.join("environments/Staging.bru"),
            "vars {\n  baseUrl: https://staging.acme.test\n}\n\nvars:secret [\n  apiToken\n]\n",
        )
        .unwrap();

        let res = import_bruno_folder_from_disk(tmp.to_str().unwrap()).unwrap();
        assert_eq!(res.collection_name, "Acme API");
        assert_eq!(res.request_count, 1);
        assert_eq!(res.env_count, 1);
        assert_eq!(res.envs[0].name, "Staging");
        assert_eq!(
            res.envs[0].vars.get("baseUrl").map(String::as_str),
            Some("https://staging.acme.test")
        );
        assert!(res.envs[0].vars.contains_key("apiToken"));

        let req = res.nodes.iter().find(|n| n.node_type == "request").unwrap();
        assert_eq!(req.name, "Create User");
        assert_eq!(req.method.as_deref(), Some("POST"));
        assert_eq!(req.body_type.as_deref(), Some("json"));
        assert!(req.body.as_deref().unwrap().contains("\"Ada\""));
        assert_eq!(req.params.as_ref().unwrap().len(), 2);
        assert!(!req.params.as_ref().unwrap()[1].enabled);
        assert_eq!(req.assertions.as_ref().unwrap().len(), 2);
        assert_eq!(req.assertions.as_ref().unwrap()[0].operator, "eq");
        assert_eq!(req.assertions.as_ref().unwrap()[1].operator, "isDefined");

        let _ = fs::remove_dir_all(&tmp);
    }
}

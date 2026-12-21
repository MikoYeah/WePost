use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Debug)]
pub struct JsonTreeRow {
    pub path: String,
    pub depth: usize,
    pub key: Option<String>,
    pub value_preview: String,
    pub raw_scalar: Option<String>,
    pub kind: JsonNodeKind,
    pub is_expandable: bool,
    pub is_collapsed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsonNodeKind {
    Object,
    Array,
    String,
    Number,
    Bool,
    Null,
}

/// Flatten a `serde_json::Value` into visible tree rows respecting `collapsed_paths`.
pub fn flatten_json_tree(root: &Value, collapsed_paths: &HashSet<String>, max_rows: usize) -> Vec<JsonTreeRow> {
    let mut rows = Vec::new();
    walk_value(root, "$".to_string(), None, 0, collapsed_paths, max_rows, &mut rows);
    rows
}

fn walk_value(
    val: &Value,
    path: String,
    key: Option<String>,
    depth: usize,
    collapsed_paths: &HashSet<String>,
    max_rows: usize,
    out: &mut Vec<JsonTreeRow>,
) {
    if out.len() >= max_rows {
        return;
    }
    match val {
        Value::Object(map) => {
            let collapsed = collapsed_paths.contains(&path);
            out.push(JsonTreeRow {
                path: path.clone(),
                depth,
                key,
                value_preview: format!("{{ {} keys }}", map.len()),
                raw_scalar: None,
                kind: JsonNodeKind::Object,
                is_expandable: !map.is_empty(),
                is_collapsed: collapsed,
            });
            if !collapsed {
                for (k, v) in map {
                    let child_path = format!("{path}.{k}");
                    walk_value(v, child_path, Some(k.clone()), depth + 1, collapsed_paths, max_rows, out);
                }
            }
        }
        Value::Array(arr) => {
            let collapsed = collapsed_paths.contains(&path);
            out.push(JsonTreeRow {
                path: path.clone(),
                depth,
                key,
                value_preview: format!("[ {} items ]", arr.len()),
                raw_scalar: None,
                kind: JsonNodeKind::Array,
                is_expandable: !arr.is_empty(),
                is_collapsed: collapsed,
            });
            if !collapsed {
                for (idx, v) in arr.iter().enumerate() {
                    let child_path = format!("{path}[{idx}]");
                    walk_value(
                        v,
                        child_path,
                        Some(format!("[{idx}]")),
                        depth + 1,
                        collapsed_paths,
                        max_rows,
                        out,
                    );
                }
            }
        }
        Value::String(s) => {
            out.push(JsonTreeRow {
                path,
                depth,
                key,
                value_preview: format!("\"{s}\""),
                raw_scalar: Some(s.clone()),
                kind: JsonNodeKind::String,
                is_expandable: false,
                is_collapsed: false,
            });
        }
        Value::Number(n) => {
            let s = n.to_string();
            out.push(JsonTreeRow {
                path,
                depth,
                key,
                value_preview: s.clone(),
                raw_scalar: Some(s),
                kind: JsonNodeKind::Number,
                is_expandable: false,
                is_collapsed: false,
            });
        }
        Value::Bool(b) => {
            let s = b.to_string();
            out.push(JsonTreeRow {
                path,
                depth,
                key,
                value_preview: s.clone(),
                raw_scalar: Some(s),
                kind: JsonNodeKind::Bool,
                is_expandable: false,
                is_collapsed: false,
            });
        }
        Value::Null => {
            out.push(JsonTreeRow {
                path,
                depth,
                key,
                value_preview: "null".to_string(),
                raw_scalar: Some("null".to_string()),
                kind: JsonNodeKind::Null,
                is_expandable: false,
                is_collapsed: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattens_and_respects_collapsed_paths() {
        let v = serde_json::json!({
            "code": "0000",
            "data": { "token": "abc", "list": [1, 2] }
        });
        let mut collapsed = HashSet::new();
        let all = flatten_json_tree(&v, &collapsed, 100);
        assert!(all.iter().any(|r| r.path == "$.data.token" && r.raw_scalar.as_deref() == Some("abc")));
        assert!(all.iter().any(|r| r.path == "$.data.list[1]" && r.raw_scalar.as_deref() == Some("2")));

        collapsed.insert("$.data".to_string());
        let after = flatten_json_tree(&v, &collapsed, 100);
        assert!(!after.iter().any(|r| r.path == "$.data.token"));
    }
}

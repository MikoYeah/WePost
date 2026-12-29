use serde_json::Value;
use std::collections::HashSet;
use std::fmt::Write as _;

const MAX_STRING_PREVIEW_CHARS: usize = 180;
const MAX_TREE_DEPTH: usize = 64;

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

fn needs_bracket_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return true;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return true;
    }
    !chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn format_object_child_path(parent: &str, key: &str) -> String {
    if needs_bracket_key(key) {
        let mut escaped = String::with_capacity(key.len());
        for ch in key.chars() {
            match ch {
                '\\' => escaped.push_str("\\\\"),
                '"' => escaped.push_str("\\\""),
                '\n' => escaped.push_str("\\n"),
                '\r' => escaped.push_str("\\r"),
                '\t' => escaped.push_str("\\t"),
                c if c.is_control() => {
                    let _ = write!(escaped, "\\u{:04x}", c as u32);
                }
                c => escaped.push(c),
            }
        }
        format!("{parent}[\"{escaped}\"]")
    } else {
        format!("{parent}.{key}")
    }
}

fn format_string_preview(s: &str) -> String {
    let mut preview = String::with_capacity(s.len().min(MAX_STRING_PREVIEW_CHARS * 2) + 2);
    preview.push('"');
    let mut truncated = false;
    for (taken, ch) in s.chars().enumerate() {
        if taken >= MAX_STRING_PREVIEW_CHARS {
            truncated = true;
            break;
        }
        match ch {
            '\n' => preview.push_str("\\n"),
            '\r' => preview.push_str("\\r"),
            '\t' => preview.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(preview, "\\u{:04x}", c as u32);
            }
            c => preview.push(c),
        }
    }
    if truncated {
        // Count Unicode scalar values without decoding every codepoint on multi-MB strings.
        let total_chars = s.bytes().filter(|b| (b & 0xC0) != 0x80).count();
        let _ = write!(preview, "… ({total_chars} chars)");
    }
    preview.push('"');
    preview
}

/// Flatten a `serde_json::Value` into visible tree rows respecting `collapsed_paths`.
pub fn flatten_json_tree(
    root: &Value,
    collapsed_paths: &HashSet<String>,
    max_rows: usize,
) -> Vec<JsonTreeRow> {
    let mut rows = Vec::new();
    let mut total = 0usize;
    walk_value(
        root,
        "$".to_string(),
        None,
        0,
        collapsed_paths,
        max_rows,
        false,
        &mut rows,
        &mut total,
    );
    rows
}

/// Flatten a `serde_json::Value` into visible tree rows (capped at `max_rows`) and also
/// return the total number of visible rows in the uncollapsed tree so callers can display
/// a truncation banner when `total > rows.len()`.
#[allow(dead_code)]
pub fn flatten_json_tree_with_total(
    root: &Value,
    collapsed_paths: &HashSet<String>,
    max_rows: usize,
) -> (Vec<JsonTreeRow>, usize) {
    let mut rows = Vec::new();
    let mut total = 0usize;
    walk_value(
        root,
        "$".to_string(),
        None,
        0,
        collapsed_paths,
        max_rows,
        true,
        &mut rows,
        &mut total,
    );
    (rows, total)
}

fn count_visible_nodes(
    val: &Value,
    path: Option<&str>,
    collapsed_paths: &HashSet<String>,
) -> usize {
    match val {
        Value::Object(map) => {
            if let Some(p) = path
                && collapsed_paths.contains(p)
            {
                return 1;
            }
            let mut n = 1;
            for (k, v) in map {
                if collapsed_paths.is_empty() {
                    n += count_visible_nodes(v, None, collapsed_paths);
                } else {
                    let cp = format_object_child_path(path.unwrap_or("$"), k);
                    n += count_visible_nodes(v, Some(&cp), collapsed_paths);
                }
            }
            n
        }
        Value::Array(arr) => {
            if let Some(p) = path
                && collapsed_paths.contains(p)
            {
                return 1;
            }
            let mut n = 1;
            for (idx, v) in arr.iter().enumerate() {
                if collapsed_paths.is_empty() {
                    n += count_visible_nodes(v, None, collapsed_paths);
                } else {
                    let cp = format!("{}[{idx}]", path.unwrap_or("$"));
                    n += count_visible_nodes(v, Some(&cp), collapsed_paths);
                }
            }
            n
        }
        _ => 1,
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_value(
    val: &Value,
    path: String,
    key: Option<String>,
    depth: usize,
    collapsed_paths: &HashSet<String>,
    max_rows: usize,
    count_total: bool,
    out: &mut Vec<JsonTreeRow>,
    total: &mut usize,
) {
    if depth > MAX_TREE_DEPTH {
        return;
    }
    if out.len() >= max_rows {
        if count_total {
            *total += count_visible_nodes(val, Some(&path), collapsed_paths);
        }
        return;
    }
    *total += 1;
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
                    if out.len() >= max_rows && !count_total {
                        break;
                    }
                    let child_path = format_object_child_path(&path, k);
                    walk_value(
                        v,
                        child_path,
                        Some(k.clone()),
                        depth + 1,
                        collapsed_paths,
                        max_rows,
                        count_total,
                        out,
                        total,
                    );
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
                    if out.len() >= max_rows && !count_total {
                        break;
                    }
                    let child_path = format!("{path}[{idx}]");
                    walk_value(
                        v,
                        child_path,
                        Some(format!("[{idx}]")),
                        depth + 1,
                        collapsed_paths,
                        max_rows,
                        count_total,
                        out,
                        total,
                    );
                }
            }
        }
        Value::String(s) => {
            out.push(JsonTreeRow {
                path,
                depth,
                key,
                value_preview: format_string_preview(s),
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

/// Filter a JSON tree by keyword query, retaining matching leaf/key nodes and their ancestor paths (#187).
pub fn filter_json_tree(root: &Value, query: &str) -> Option<Value> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(root.clone());
    }
    filter_json_node(root, None, &q, 0)
}

fn filter_json_node(val: &Value, key: Option<&str>, q: &str, depth: usize) -> Option<Value> {
    if depth > MAX_TREE_DEPTH {
        return None;
    }
    let key_hit = key.is_some_and(|k| k.to_ascii_lowercase().contains(q));
    if key_hit {
        return Some(val.clone());
    }
    match val {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                if let Some(sub) = filter_json_node(v, Some(k), q, depth + 1) {
                    out.insert(k.clone(), sub);
                }
            }
            (!out.is_empty()).then_some(Value::Object(out))
        }
        Value::Array(arr) => {
            let mut out = Vec::new();
            for item in arr {
                if let Some(sub) = filter_json_node(item, None, q, depth + 1) {
                    out.push(sub);
                }
            }
            (!out.is_empty()).then_some(Value::Array(out))
        }
        other => {
            let s = other
                .as_str()
                .map(|x| x.to_ascii_lowercase())
                .unwrap_or_else(|| other.to_string().to_ascii_lowercase());
            s.contains(q).then(|| other.clone())
        }
    }
}

/// Collect all expandable JSON paths at `depth >= max_depth` for "Collapse to depth N" (#187).
pub fn collect_paths_to_collapse_at_depth(root: &Value, max_depth: usize) -> HashSet<String> {
    let rows = flatten_json_tree(root, &HashSet::new(), 50_000);
    rows.into_iter()
        .filter(|r| r.is_expandable && r.depth >= max_depth)
        .map(|r| r.path)
        .collect()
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
        assert!(
            all.iter()
                .any(|r| r.path == "$.data.token" && r.raw_scalar.as_deref() == Some("abc"))
        );
        assert!(
            all.iter()
                .any(|r| r.path == "$.data.list[1]" && r.raw_scalar.as_deref() == Some("2"))
        );

        collapsed.insert("$.data".to_string());
        let after = flatten_json_tree(&v, &collapsed, 100);
        assert!(!after.iter().any(|r| r.path == "$.data.token"));
    }

    #[test]
    fn bracket_quotes_special_keys_to_prevent_path_collisions() {
        let v = serde_json::json!({
            "a.b": 1,
            "a": { "b": 2 },
            "arr[0]": 3,
            "with space": 4
        });
        let collapsed = HashSet::new();
        let rows = flatten_json_tree(&v, &collapsed, 100);
        assert!(
            rows.iter()
                .any(|r| r.path == r#"$["a.b"]"# && r.raw_scalar.as_deref() == Some("1"))
        );
        assert!(
            rows.iter()
                .any(|r| r.path == "$.a.b" && r.raw_scalar.as_deref() == Some("2"))
        );
        assert!(
            rows.iter()
                .any(|r| r.path == r#"$["arr[0]"]"# && r.raw_scalar.as_deref() == Some("3"))
        );
        assert!(
            rows.iter()
                .any(|r| r.path == r#"$["with space"]"# && r.raw_scalar.as_deref() == Some("4"))
        );

        // Verify unique paths across all rows
        let unique: HashSet<&str> = rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(unique.len(), rows.len());
    }

    #[test]
    fn escapes_control_chars_and_truncates_huge_string_previews() {
        let multiline = "line1\nline2\r\tend";
        let huge = "中".repeat(500);
        let v = serde_json::json!({
            "ml": multiline,
            "big": huge
        });
        let rows = flatten_json_tree(&v, &HashSet::new(), 100);
        let ml_row = rows.iter().find(|r| r.path == "$.ml").unwrap();
        assert_eq!(ml_row.value_preview, r#""line1\nline2\r\tend""#);
        assert_eq!(ml_row.raw_scalar.as_deref(), Some(multiline));

        let big_row = rows.iter().find(|r| r.path == "$.big").unwrap();
        assert!(big_row.value_preview.ends_with("… (500 chars)\""));
        assert_eq!(
            big_row.value_preview.chars().count(),
            1 + 180 + "… (500 chars)".chars().count() + 1
        );
        assert_eq!(
            big_row.raw_scalar.as_deref().map(|s| s.chars().count()),
            Some(500)
        );
    }

    #[test]
    fn flatten_with_total_reports_uncapped_visible_count() {
        let v = serde_json::json!({
            "a": [1, 2, 3, 4, 5],
            "b": { "x": 1, "y": 2 }
        });
        let mut collapsed = HashSet::new();
        // Root(1) + a(1) + 5 items + b(1) + 2 keys = 10 total rows
        let (rows, total) = flatten_json_tree_with_total(&v, &collapsed, 4);
        assert_eq!(rows.len(), 4);
        assert_eq!(total, 10);

        collapsed.insert("$.a".to_string());
        // Root(1) + a(1, collapsed) + b(1) + 2 keys = 5 total rows
        let (rows2, total2) = flatten_json_tree_with_total(&v, &collapsed, 3);
        assert_eq!(rows2.len(), 3);
        assert_eq!(total2, 5);
    }
}

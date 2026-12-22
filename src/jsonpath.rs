use serde_json::Value;

/// Pure-Rust JSONPath evaluator supporting:
/// - `$.a.b.c`
/// - `$.list[0].name`
/// - `$.list[*].name`
/// - `$..key` (recursive descent)
pub fn eval_jsonpath(root: &Value, expr: &str) -> Vec<Value> {
    let trimmed = expr.trim();
    if trimmed.is_empty() || trimmed == "$" {
        return vec![root.clone()];
    }
    let rest = trimmed.strip_prefix('$').unwrap_or(trimmed);
    let tokens = parse_path_tokens(rest);
    let mut current: Vec<&Value> = vec![root];

    for tok in tokens {
        let mut next: Vec<&Value> = Vec::new();
        match tok {
            PathTok::Field(name) => {
                for v in current {
                    if let Some(child) = v.get(&name) {
                        next.push(child);
                    }
                }
            }
            PathTok::Index(idx) => {
                for v in current {
                    if let Some(arr) = v.as_array() {
                        if let Some(item) = arr.get(idx) {
                            next.push(item);
                        }
                    }
                }
            }
            PathTok::Wildcard => {
                for v in current {
                    match v {
                        Value::Array(arr) => next.extend(arr.iter()),
                        Value::Object(map) => next.extend(map.values()),
                        _ => {}
                    }
                }
            }
            PathTok::Recursive(name) => {
                fn collect<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
                    match v {
                        Value::Object(map) => {
                            if let Some(hit) = map.get(key) {
                                out.push(hit);
                            }
                            for val in map.values() {
                                collect(val, key, out);
                            }
                        }
                        Value::Array(arr) => {
                            for item in arr {
                                collect(item, key, out);
                            }
                        }
                        _ => {}
                    }
                }
                for v in current {
                    collect(v, &name, &mut next);
                }
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }

    current.into_iter().cloned().collect()
}

/// Format JSONPath evaluation results cleanly as JSON (single value or array).
pub fn eval_jsonpath_pretty(root: &Value, expr: &str) -> String {
    let hits = eval_jsonpath(root, expr);
    if hits.is_empty() {
        "null".to_string()
    } else if hits.len() == 1 {
        serde_json::to_string_pretty(&hits[0]).unwrap_or_else(|_| "null".to_string())
    } else {
        serde_json::to_string_pretty(&Value::Array(hits)).unwrap_or_else(|_| "[]".to_string())
    }
}

/// Extract a scalar string representation for variable extraction / assertions.
#[allow(dead_code)]
pub fn eval_jsonpath_scalar(root: &Value, expr: &str) -> Option<String> {
    let hits = eval_jsonpath(root, expr);
    let first = hits.first()?;
    match first {
        Value::Null => Some("null".to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

#[derive(Debug)]
enum PathTok {
    Field(String),
    Index(usize),
    Wildcard,
    Recursive(String),
}

fn parse_path_tokens(s: &str) -> Vec<PathTok> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'.' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'.' {
                i += 2;
                let start = i;
                while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'[' {
                    i += 1;
                }
                let name = &s[start..i];
                if !name.is_empty() {
                    out.push(PathTok::Recursive(name.to_string()));
                }
            } else {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'[' {
                    i += 1;
                }
                let name = &s[start..i];
                if name == "*" {
                    out.push(PathTok::Wildcard);
                } else if !name.is_empty() {
                    out.push(PathTok::Field(name.to_string()));
                }
            }
        } else if bytes[i] == b'[' {
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != b']' {
                i += 1;
            }
            let inner = s[start..i].trim().trim_matches('\'').trim_matches('"');
            if i < bytes.len() && bytes[i] == b']' {
                i += 1;
            }
            if inner == "*" {
                out.push(PathTok::Wildcard);
            } else if let Ok(idx) = inner.parse::<usize>() {
                out.push(PathTok::Index(idx));
            } else if !inner.is_empty() {
                out.push(PathTok::Field(inner.to_string()));
            }
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'[' {
                i += 1;
            }
            let name = &s[start..i];
            if !name.is_empty() {
                out.push(PathTok::Field(name.to_string()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn evaluates_nested_wildcard_and_recursive_jsonpath() {
        let doc = json!({
            "code": 0,
            "data": {
                "list": [
                    {"id": 101, "name": "Alice"},
                    {"id": 102, "name": "Bob"}
                ]
            }
        });
        assert_eq!(eval_jsonpath_scalar(&doc, "$.code").as_deref(), Some("0"));
        assert_eq!(
            eval_jsonpath_scalar(&doc, "$.data.list[1].name").as_deref(),
            Some("Bob")
        );
        let names = eval_jsonpath(&doc, "$.data.list[*].name");
        assert_eq!(names, vec![json!("Alice"), json!("Bob")]);
        let ids = eval_jsonpath(&doc, "$..id");
        assert_eq!(ids, vec![json!(101), json!(102)]);
    }
}

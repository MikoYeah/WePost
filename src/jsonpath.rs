use serde_json::Value;

/// Pure-Rust JSONPath evaluator supporting:
/// - `$.a.b.c`
/// - `$["a]b"]`, `$['a.b']` (quote-aware bracket notation)
/// - `$.list[0].name`, `$.list[-1].name` (positive & negative indices)
/// - `$.list[0:5]`, `$.list[:3]`, `$.list[1:]` (slices)
/// - `$.list[0,2]`, `$['a','b']` (index & key unions)
/// - `$.list[*].name` (wildcards)
/// - `$..key` (recursive descent)
pub fn eval_jsonpath(root: &Value, expr: &str) -> Vec<Value> {
    eval_jsonpath_checked(root, expr).unwrap_or_default()
}

const MAX_JSONPATH_DEPTH: usize = 64;
const MAX_JSONPATH_HITS: usize = 10_000;

fn eval_jsonpath_refs<'a>(root: &'a Value, expr: &str) -> Result<Vec<&'a Value>, String> {
    let trimmed = expr.trim();
    if trimmed.is_empty() || trimmed == "$" {
        return Ok(vec![root]);
    }
    let rest = trimmed.strip_prefix('$').unwrap_or(trimmed);
    let tokens = parse_path_tokens_checked(rest)?;
    let mut current: Vec<&'a Value> = vec![root];

    for tok in tokens {
        let mut next: Vec<&'a Value> = Vec::new();
        match tok {
            PathTok::Field(name) => {
                for v in current {
                    if let Some(child) = v.get(&name) {
                        next.push(child);
                        if next.len() >= MAX_JSONPATH_HITS {
                            break;
                        }
                    }
                }
            }
            PathTok::Index(idx) => {
                for v in current {
                    if let Some(arr) = v.as_array()
                        && let Some(item) = resolve_array_index(arr, idx)
                    {
                        next.push(item);
                    }
                }
            }
            PathTok::Slice { start, end, step } => {
                for v in current {
                    if let Some(arr) = v.as_array() {
                        apply_slice(arr, start, end, step, &mut next);
                    }
                }
            }
            PathTok::Filter(expr_str) => {
                for v in current {
                    match v {
                        Value::Array(arr) => {
                            for item in arr {
                                if eval_filter_expr(&expr_str, item, root) {
                                    next.push(item);
                                    if next.len() >= MAX_JSONPATH_HITS {
                                        break;
                                    }
                                }
                            }
                        }
                        Value::Object(map) => {
                            for item in map.values() {
                                if eval_filter_expr(&expr_str, item, root) {
                                    next.push(item);
                                    if next.len() >= MAX_JSONPATH_HITS {
                                        break;
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            PathTok::Union(selectors) => {
                for v in current {
                    for sel in &selectors {
                        match sel {
                            UnionSelector::Field(name) => {
                                if let Some(child) = v.get(name) {
                                    next.push(child);
                                }
                            }
                            UnionSelector::Index(idx) => {
                                if let Some(arr) = v.as_array()
                                    && let Some(item) = resolve_array_index(arr, *idx)
                                {
                                    next.push(item);
                                }
                            }
                            UnionSelector::Slice { start, end, step } => {
                                if let Some(arr) = v.as_array() {
                                    apply_slice(arr, *start, *end, *step, &mut next);
                                }
                            }
                        }
                    }
                }
            }
            PathTok::Wildcard => {
                for v in current {
                    match v {
                        Value::Array(arr) => {
                            next.extend(arr.iter().take(MAX_JSONPATH_HITS - next.len()))
                        }
                        Value::Object(map) => {
                            next.extend(map.values().take(MAX_JSONPATH_HITS - next.len()))
                        }
                        _ => {}
                    }
                    if next.len() >= MAX_JSONPATH_HITS {
                        break;
                    }
                }
            }
            PathTok::Recursive(name) => {
                fn collect<'a>(v: &'a Value, key: &str, depth: usize, out: &mut Vec<&'a Value>) {
                    if depth > MAX_JSONPATH_DEPTH || out.len() >= MAX_JSONPATH_HITS {
                        return;
                    }
                    match v {
                        Value::Object(map) => {
                            if let Some(hit) = map.get(key) {
                                out.push(hit);
                            }
                            for val in map.values() {
                                collect(val, key, depth + 1, out);
                            }
                        }
                        Value::Array(arr) => {
                            for item in arr {
                                collect(item, key, depth + 1, out);
                            }
                        }
                        _ => {}
                    }
                }
                for v in current {
                    collect(v, &name, 0, &mut next);
                }
            }
            PathTok::RecursiveWildcard => {
                fn collect_all<'a>(v: &'a Value, depth: usize, out: &mut Vec<&'a Value>) {
                    if depth > MAX_JSONPATH_DEPTH || out.len() >= MAX_JSONPATH_HITS {
                        return;
                    }
                    match v {
                        Value::Object(map) => {
                            for val in map.values() {
                                if out.len() >= MAX_JSONPATH_HITS {
                                    return;
                                }
                                out.push(val);
                                collect_all(val, depth + 1, out);
                            }
                        }
                        Value::Array(arr) => {
                            for item in arr {
                                if out.len() >= MAX_JSONPATH_HITS {
                                    return;
                                }
                                out.push(item);
                                collect_all(item, depth + 1, out);
                            }
                        }
                        _ => {}
                    }
                }
                for v in current {
                    collect_all(v, 0, &mut next);
                }
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }

    Ok(current)
}

fn eval_jsonpath_checked(root: &Value, expr: &str) -> Result<Vec<Value>, String> {
    Ok(eval_jsonpath_refs(root, expr)?
        .into_iter()
        .cloned()
        .collect())
}

fn eval_filter_operand<'a>(raw: &str, item: &'a Value, root: &'a Value) -> Option<Value> {
    let t = raw.trim();
    if let Some(inner) = t.strip_prefix("length(").and_then(|s| s.strip_suffix(')')) {
        let val = eval_filter_operand(inner, item, root)?;
        let len = match val {
            Value::String(s) => s.chars().count(),
            Value::Array(a) => a.len(),
            Value::Object(o) => o.len(),
            _ => return None,
        };
        return Some(Value::Number((len as u64).into()));
    }
    if let Some(stripped) = t.strip_prefix('@') {
        let sub = format!("${stripped}");
        return eval_jsonpath_refs(item, &sub)
            .ok()?
            .into_iter()
            .next()
            .cloned();
    }
    if t.starts_with('$') {
        return eval_jsonpath_refs(root, t)
            .ok()?
            .into_iter()
            .next()
            .cloned();
    }
    if let Ok(Some(unq)) = unescape_quoted(t) {
        return Some(Value::String(unq));
    }
    if t == "true" {
        return Some(Value::Bool(true));
    }
    if t == "false" {
        return Some(Value::Bool(false));
    }
    if t == "null" {
        return Some(Value::Null);
    }
    if let Ok(i) = t.parse::<i64>() {
        return Some(Value::Number(i.into()));
    }
    if let Ok(f) = t.parse::<f64>()
        && let Some(n) = serde_json::Number::from_f64(f)
    {
        return Some(Value::Number(n));
    }
    None
}

fn eval_filter_atom(atom: &str, item: &Value, root: &Value) -> bool {
    let t = strip_balanced_outer_parens(atom);
    if let Some(rest) = t.strip_prefix('!') {
        return !eval_filter_atom(rest, item, root);
    }
    for kw in [" contains ", " startsWith "] {
        if let Some(pos) = find_op_outside_quotes(t, kw) {
            let lhs = eval_filter_operand(&t[..pos], item, root);
            let rhs = eval_filter_operand(&t[pos + kw.len()..], item, root);
            return match (lhs, rhs) {
                (Some(Value::String(a)), Some(Value::String(b))) => {
                    if kw.contains("contains") {
                        a.contains(&b)
                    } else {
                        a.starts_with(&b)
                    }
                }
                (Some(Value::Array(arr)), Some(val)) if kw.contains("contains") => {
                    arr.contains(&val)
                }
                _ => false,
            };
        }
    }
    for op in ["==", "!=", ">=", "<=", ">", "<"] {
        if let Some(pos) = find_op_outside_quotes(t, op) {
            let lhs = eval_filter_operand(&t[..pos], item, root);
            let rhs = eval_filter_operand(&t[pos + op.len()..], item, root);
            return match (lhs, rhs) {
                (Some(l), Some(r)) => match op {
                    "==" => l == r,
                    "!=" => l != r,
                    ">" | ">=" | "<" | "<=" => match (l.as_f64(), r.as_f64()) {
                        (Some(a), Some(b)) => match op {
                            ">" => a > b,
                            ">=" => a >= b,
                            "<" => a < b,
                            _ => a <= b,
                        },
                        _ => match (l.as_str(), r.as_str()) {
                            (Some(a), Some(b)) => match op {
                                ">" => a > b,
                                ">=" => a >= b,
                                "<" => a < b,
                                _ => a <= b,
                            },
                            _ => false,
                        },
                    },
                    _ => false,
                },
                (None, Some(Value::Null)) | (Some(Value::Null), None) => op == "==",
                _ => op == "!=",
            };
        }
    }
    // Existence / truthiness check e.g. `[?(@.active)]`
    match eval_filter_operand(t, item, root) {
        Some(Value::Bool(b)) => b,
        Some(Value::Null) | None => false,
        Some(_) => true,
    }
}

fn find_op_outside_quotes(s: &str, op: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let ob = op.as_bytes();
    let mut in_q: Option<u8> = None;
    let mut esc = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_q {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == q {
                in_q = None;
            }
        } else if b == b'"' || b == b'\'' {
            in_q = Some(b);
        } else if i + ob.len() <= bytes.len() && &bytes[i..i + ob.len()] == ob {
            // Avoid matching `=` inside `==`, `!=`, `>=`, `<=` when searching `<` or `>`
            if ob.len() == 1 && i + 1 < bytes.len() && bytes[i + 1] == b'=' {
                i += 2;
                continue;
            }
            return Some(i);
        }
        i += 1;
    }
    None
}

fn strip_balanced_outer_parens(mut s: &str) -> &str {
    loop {
        s = s.trim();
        if !s.starts_with('(') || !s.ends_with(')') || s.len() < 2 {
            return s;
        }
        let bytes = s.as_bytes();
        let mut depth = 0i32;
        let mut in_q: Option<u8> = None;
        let mut esc = false;
        let mut wraps_whole = true;
        for (i, &b) in bytes.iter().enumerate() {
            if let Some(q) = in_q {
                if esc {
                    esc = false;
                } else if b == b'\\' {
                    esc = true;
                } else if b == q {
                    in_q = None;
                }
            } else if b == b'"' || b == b'\'' {
                in_q = Some(b);
            } else if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 && i + 1 < bytes.len() {
                    wraps_whole = false;
                    break;
                }
            }
        }
        if wraps_whole && depth == 0 {
            s = &s[1..s.len() - 1];
        } else {
            return s;
        }
    }
}

fn split_filter_outside_quotes<'a>(s: &'a str, sep: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let sb = sep.as_bytes();
    let mut in_q: Option<u8> = None;
    let mut esc = false;
    let mut paren_depth = 0i32;
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_q {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == q {
                in_q = None;
            }
        } else if b == b'"' || b == b'\'' {
            in_q = Some(b);
        } else if b == b'(' {
            paren_depth += 1;
        } else if b == b')' {
            paren_depth = (paren_depth - 1).max(0);
        } else if paren_depth == 0 && i + sb.len() <= bytes.len() && &bytes[i..i + sb.len()] == sb {
            out.push(&s[start..i]);
            i += sb.len();
            start = i;
            continue;
        }
        i += 1;
    }
    out.push(&s[start..]);
    out
}

fn eval_filter_expr(expr: &str, item: &Value, root: &Value) -> bool {
    let mut t = expr.trim();
    if let Some(rest) = t.strip_prefix('?') {
        t = rest.trim();
    }
    t = strip_balanced_outer_parens(t);
    let or_parts = split_filter_outside_quotes(t, "||");
    if or_parts.len() > 1 {
        return or_parts
            .into_iter()
            .any(|or_part| eval_filter_expr(or_part, item, root));
    }
    let and_parts = split_filter_outside_quotes(t, "&&");
    if and_parts.len() > 1 {
        return and_parts
            .into_iter()
            .all(|and_part| eval_filter_expr(and_part, item, root));
    }
    eval_filter_atom(t, item, root)
}

fn resolve_array_index(arr: &[Value], idx: isize) -> Option<&Value> {
    let resolved = if idx < 0 {
        arr.len() as isize + idx
    } else {
        idx
    };
    if resolved >= 0 && (resolved as usize) < arr.len() {
        arr.get(resolved as usize)
    } else {
        None
    }
}

fn apply_slice<'a>(
    arr: &'a [Value],
    start: Option<isize>,
    end: Option<isize>,
    step: Option<isize>,
    out: &mut Vec<&'a Value>,
) {
    let step_val = step.unwrap_or(1);
    if step_val == 0 || arr.is_empty() {
        return;
    }
    let len = arr.len() as isize;
    if step_val > 0 {
        let s = start
            .map(|x| if x < 0 { (len + x).max(0) } else { x.min(len) })
            .unwrap_or(0);
        let e = end
            .map(|x| if x < 0 { (len + x).max(0) } else { x.min(len) })
            .unwrap_or(len);
        let mut i = s;
        while i < e {
            if i >= 0 && i < len {
                out.push(&arr[i as usize]);
            }
            i += step_val;
        }
    } else {
        let s = start
            .map(|x| {
                if x < 0 {
                    (len + x).max(-1)
                } else {
                    x.min(len - 1)
                }
            })
            .unwrap_or(len - 1);
        let e = end
            .map(|x| {
                if x < 0 {
                    (len + x).max(-1)
                } else {
                    x.min(len - 1)
                }
            })
            .unwrap_or(-1);
        let mut i = s;
        while i > e {
            if i >= 0 && i < len {
                out.push(&arr[i as usize]);
            }
            i += step_val;
        }
    }
}

/// Evaluate JSONPath and format as pretty JSON, distinguishing `Ok(None)` (no match)
/// from `Ok(Some("null"))` (matched JSON `null`) and `Err(...)` (invalid syntax).
pub fn eval_jsonpath_pretty_opt(root: &Value, expr: &str) -> Result<Option<String>, String> {
    let hits = eval_jsonpath_refs(root, expr)?;
    if hits.is_empty() {
        Ok(None)
    } else if hits.len() == 1 {
        let pretty = serde_json::to_string_pretty(hits[0]).map_err(|e| e.to_string())?;
        Ok(Some(pretty))
    } else {
        let pretty = serde_json::to_string_pretty(&hits).map_err(|e| e.to_string())?;
        Ok(Some(pretty))
    }
}

/// Format JSONPath evaluation results cleanly as JSON (single value or array).
pub fn eval_jsonpath_pretty(root: &Value, expr: &str) -> String {
    eval_jsonpath_pretty_opt(root, expr)
        .ok()
        .flatten()
        .unwrap_or_else(|| "null".to_string())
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
enum UnionSelector {
    Field(String),
    Index(isize),
    Slice {
        start: Option<isize>,
        end: Option<isize>,
        step: Option<isize>,
    },
}

#[derive(Debug)]
enum PathTok {
    Field(String),
    Index(isize),
    Slice {
        start: Option<isize>,
        end: Option<isize>,
        step: Option<isize>,
    },
    Filter(String),
    Union(Vec<UnionSelector>),
    Wildcard,
    Recursive(String),
    RecursiveWildcard,
}

fn unescape_quoted(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        let quote = trimmed.as_bytes()[0] as char;
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('b') => out.push('\x08'),
                    Some('f') => out.push('\x0c'),
                    Some('/') => out.push('/'),
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some('\'') => out.push('\''),
                    Some('u') => {
                        let hex: String = chars.by_ref().take(4).collect();
                        if hex.len() == 4
                            && let Ok(code) = u32::from_str_radix(&hex, 16)
                            && let Some(decoded) = char::from_u32(code)
                        {
                            out.push(decoded);
                        } else {
                            return Err(format!("JSONPath 非法 \\u 转义: \\u{hex}"));
                        }
                    }
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => return Err("JSONPath 字符串转义未闭合".to_string()),
                }
            } else if ch == quote {
                return Err("JSONPath 字符串引号格式错误".to_string());
            } else {
                out.push(ch);
            }
        }
        return Ok(Some(out));
    }
    Ok(None)
}

fn parse_slice_spec(spec: &str) -> Result<(Option<isize>, Option<isize>, Option<isize>), String> {
    let parts: Vec<&str> = spec.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return Err(format!("无效的切片语法: [{spec}]"));
    }
    let parse_opt = |s: &str| -> Result<Option<isize>, String> {
        let t = s.trim();
        if t.is_empty() {
            Ok(None)
        } else {
            t.parse::<isize>()
                .map(Some)
                .map_err(|_| format!("无效的切片索引: `{t}`"))
        }
    };
    let start = parse_opt(parts[0])?;
    let end = parse_opt(parts[1])?;
    let step = if parts.len() == 3 {
        parse_opt(parts[2])?
    } else {
        None
    };
    Ok((start, end, step))
}

fn split_bracket_items(inner: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let bytes = inner.as_bytes();
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    let mut start = 0;
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            in_quote = Some(b);
        } else if b == b',' {
            parts.push(&inner[start..i]);
            start = i + 1;
        }
        i += 1;
    }
    parts.push(&inner[start..]);
    parts
}

fn parse_bracket_token(inner: &str) -> Result<Option<PathTok>, String> {
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return Err("空的方括号选择器 `[]`".to_string());
    }
    if trimmed.starts_with('?') {
        return Ok(Some(PathTok::Filter(trimmed.to_string())));
    }
    let items = split_bracket_items(trimmed);
    if items.len() > 1 {
        let mut selectors = Vec::with_capacity(items.len());
        for raw_item in items {
            let item = raw_item.trim();
            if item.is_empty() {
                continue;
            }
            if let Some(unquoted) = unescape_quoted(item)? {
                selectors.push(UnionSelector::Field(unquoted));
            } else if item.contains(':') {
                let (start, end, step) = parse_slice_spec(item)?;
                selectors.push(UnionSelector::Slice { start, end, step });
            } else if let Ok(idx) = item.parse::<isize>() {
                selectors.push(UnionSelector::Index(idx));
            } else {
                selectors.push(UnionSelector::Field(item.to_string()));
            }
        }
        if selectors.is_empty() {
            return Ok(None);
        }
        return Ok(Some(PathTok::Union(selectors)));
    }

    if let Some(unquoted) = unescape_quoted(trimmed)? {
        return Ok(Some(PathTok::Field(unquoted)));
    }
    if trimmed == "*" {
        return Ok(Some(PathTok::Wildcard));
    }
    if trimmed.contains(':') {
        let (start, end, step) = parse_slice_spec(trimmed)?;
        return Ok(Some(PathTok::Slice { start, end, step }));
    }
    if let Ok(idx) = trimmed.parse::<isize>() {
        return Ok(Some(PathTok::Index(idx)));
    }
    Ok(Some(PathTok::Field(trimmed.to_string())))
}

/// Scan from `[` to matching `]` while respecting single/double quotes and backslash escapes.
fn find_closing_bracket(s: &str, open_pos: usize) -> Result<usize, String> {
    let bytes = s.as_bytes();
    let mut i = open_pos + 1;
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            in_quote = Some(b);
        } else if b == b']' {
            return Ok(i);
        }
        i += 1;
    }
    if in_quote.is_some() {
        Err("JSONPath 引号未闭合".to_string())
    } else {
        Err("JSONPath 方括号 `[` 未闭合".to_string())
    }
}

fn parse_path_tokens_checked(s: &str) -> Result<Vec<PathTok>, String> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'.' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'.' {
                i += 2;
                if i < bytes.len() && bytes[i] == b'[' {
                    let close = find_closing_bracket(s, i)?;
                    let inner = &s[i + 1..close];
                    i = close + 1;
                    if let Some(unquoted) = unescape_quoted(inner)? {
                        out.push(PathTok::Recursive(unquoted));
                    } else if inner.trim() == "*" {
                        out.push(PathTok::RecursiveWildcard);
                    } else if !inner.trim().is_empty() {
                        out.push(PathTok::Recursive(inner.trim().to_string()));
                    }
                } else {
                    let start = i;
                    while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'[' {
                        i += 1;
                    }
                    let name = &s[start..i];
                    if name == "*" {
                        out.push(PathTok::RecursiveWildcard);
                    } else if !name.is_empty() {
                        out.push(PathTok::Recursive(name.to_string()));
                    }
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
            let close = find_closing_bracket(s, i)?;
            let inner = &s[i + 1..close];
            i = close + 1;
            if let Some(tok) = parse_bracket_token(inner)? {
                out.push(tok);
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
    Ok(out)
}

/// Evaluate a JSONPath query and return `(normalized_path, matched_value)` pairs for one-click extraction (#280).
pub fn eval_jsonpath_with_paths(root: &Value, query: &str) -> Result<Vec<(String, Value)>, String> {
    let vals = eval_jsonpath(root, query);
    let base = query.trim();
    Ok(vals
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            let p = if base.contains("[*]") || base.contains("..") {
                format!("{base}#{i}")
            } else {
                base.to_string()
            };
            (p, v)
        })
        .collect())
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

    #[test]
    fn quote_aware_bracket_keys_work() {
        let doc = json!({
            "a]b": 1,
            "a.b": { "c]d": "ok" },
            "x,y": "comma"
        });
        assert_eq!(eval_jsonpath(&doc, r#"$["a]b"]"#), vec![json!(1)]);
        assert_eq!(eval_jsonpath(&doc, r#"$['a.b']["c]d"]"#), vec![json!("ok")]);
        assert_eq!(eval_jsonpath(&doc, r#"$['x,y']"#), vec![json!("comma")]);
    }

    #[test]
    fn supports_negative_indices_slices_and_unions() {
        let doc = json!([10, 20, 30, 40, 50]);
        assert_eq!(eval_jsonpath(&doc, "$[-1]"), vec![json!(50)]);
        assert_eq!(eval_jsonpath(&doc, "$[-2]"), vec![json!(40)]);
        assert_eq!(
            eval_jsonpath(&doc, "$[0:3]"),
            vec![json!(10), json!(20), json!(30)]
        );
        assert_eq!(eval_jsonpath(&doc, "$[:2]"), vec![json!(10), json!(20)]);
        assert_eq!(eval_jsonpath(&doc, "$[3:]"), vec![json!(40), json!(50)]);
        assert_eq!(
            eval_jsonpath(&doc, "$[0,2,4]"),
            vec![json!(10), json!(30), json!(50)]
        );
        assert_eq!(eval_jsonpath(&doc, "$[0,-1]"), vec![json!(10), json!(50)]);

        let obj = json!({"a": 1, "b": 2, "c": 3});
        assert_eq!(eval_jsonpath(&obj, "$['a','c']"), vec![json!(1), json!(3)]);
    }

    #[test]
    fn pretty_opt_distinguishes_no_match_from_json_null_and_syntax_error() {
        let doc = json!({ "empty": null, "val": 42 });
        assert_eq!(
            eval_jsonpath_pretty_opt(&doc, "$.empty").unwrap(),
            Some("null".to_string())
        );
        assert_eq!(eval_jsonpath_pretty_opt(&doc, "$.missing").unwrap(), None);
        assert!(eval_jsonpath_pretty_opt(&doc, "$[unclosed").is_err());
        // Compatibility wrapper still returns "null"
        assert_eq!(eval_jsonpath_pretty(&doc, "$.missing"), "null");
    }
}

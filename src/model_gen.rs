use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelLang {
    Java,
    TypeScript,
    Go,
    Rust,
}

impl ModelLang {
    pub const ALL: &'static [ModelLang] = &[
        ModelLang::Java,
        ModelLang::TypeScript,
        ModelLang::Go,
        ModelLang::Rust,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ModelLang::Java => "Java Entity",
            ModelLang::TypeScript => "TypeScript",
            ModelLang::Go => "Go Struct",
            ModelLang::Rust => "Rust Struct",
        }
    }
}

/// Convert any string into a valid ASCII PascalCase identifier with `fallback`.
fn to_pascal_ascii(s: &str, fallback: &str) -> String {
    let mut out = String::new();
    let mut cap_next = true;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            if cap_next {
                out.push(ch.to_ascii_uppercase());
                cap_next = false;
            } else {
                out.push(ch);
            }
        } else {
            cap_next = true;
        }
    }
    if out.is_empty() {
        fallback.to_string()
    } else if out.as_bytes()[0].is_ascii_digit() {
        format!("Model{out}")
    } else {
        out
    }
}

/// Convert any string into a valid ASCII snake_case identifier for Rust fields.
fn to_snake_ascii(s: &str) -> String {
    let mut out = String::new();
    let mut prev_underscore = true;
    let mut prev_lower_or_digit = false;
    for ch in s.chars() {
        if ch.is_ascii_uppercase() {
            if !out.is_empty() && prev_lower_or_digit && !prev_underscore {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
            prev_underscore = false;
            prev_lower_or_digit = false;
        } else if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            out.push(ch);
            prev_underscore = false;
            prev_lower_or_digit = true;
        } else if !prev_underscore && !out.is_empty() {
            out.push('_');
            prev_underscore = true;
            prev_lower_or_digit = false;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "field".to_string()
    } else if out.as_bytes()[0].is_ascii_digit() {
        format!("f_{out}")
    } else {
        out
    }
}

/// Match serde's `#[serde(rename_all = "camelCase")]` transformation on a Rust field identifier.
fn serde_camel_case(snake: &str) -> String {
    let mut out = String::with_capacity(snake.len());
    let mut cap_next = false;
    for ch in snake.chars() {
        if ch == '_' {
            if !out.is_empty() {
                cap_next = true;
            }
        } else if cap_next {
            out.push(ch.to_ascii_uppercase());
            cap_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// Convert any JSON key into a valid ASCII Java field identifier.
fn to_java_field(s: &str) -> String {
    let mut out = String::new();
    let mut cap_next = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            if out.is_empty() {
                if ch == '_' {
                    out.push('_');
                } else {
                    out.push(ch.to_ascii_lowercase());
                }
                cap_next = false;
            } else if cap_next {
                out.push(ch.to_ascii_uppercase());
                cap_next = false;
            } else {
                out.push(ch);
            }
        } else if !out.is_empty() {
            cap_next = true;
        }
    }
    if out.is_empty() {
        "field".to_string()
    } else if out.as_bytes()[0].is_ascii_digit() {
        format!("field{out}")
    } else if is_java_keyword(&out) {
        format!("{out}Value")
    } else {
        out
    }
}

fn is_java_keyword(s: &str) -> bool {
    matches!(
        s,
        "abstract"
            | "assert"
            | "boolean"
            | "break"
            | "byte"
            | "case"
            | "catch"
            | "char"
            | "class"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extends"
            | "false"
            | "final"
            | "finally"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "implements"
            | "import"
            | "instanceof"
            | "int"
            | "interface"
            | "long"
            | "native"
            | "new"
            | "null"
            | "package"
            | "permits"
            | "private"
            | "protected"
            | "public"
            | "record"
            | "return"
            | "sealed"
            | "short"
            | "static"
            | "strictfp"
            | "super"
            | "switch"
            | "synchronized"
            | "this"
            | "throw"
            | "throws"
            | "transient"
            | "true"
            | "try"
            | "var"
            | "void"
            | "volatile"
            | "while"
            | "yield"
            | "_"
    )
}

fn to_go_field(k: &str) -> String {
    to_pascal_ascii(k, "Field")
}

fn format_go_json_tag(raw_key: &str) -> String {
    let escaped = escape_quoted_key(raw_key);
    if escaped.contains('`') {
        format!("\"json:\\\"{escaped}\\\"\"")
    } else {
        format!("`json:\"{escaped}\"`")
    }
}

fn escape_block_comment(note: &str) -> String {
    note.replace("\r\n", " ")
        .replace(['\r', '\n'], " ")
        .replace("*/", "* /")
}

fn escape_line_comment(note: &str) -> String {
    note.replace("\r\n", " ").replace(['\r', '\n'], " ")
}

fn lookup_field_note<'a>(
    notes: &'a HashMap<String, String>,
    path: &str,
    flat_key: &str,
) -> Option<&'a String> {
    notes.get(path).or_else(|| notes.get(flat_key))
}

fn alloc_unique_field(base: String, used: &mut HashSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    let mut i = 2usize;
    loop {
        let cand = format!("{base}{i}");
        if used.insert(cand.clone()) {
            return cand;
        }
        i += 1;
    }
}

fn is_ts_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

fn escape_quoted_key(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Escape Rust keywords. Returns `(rust_ident_for_code, serde_raw_field_name)`.
/// Note: `self`, `Self`, `super`, `crate` cannot use `r#` in Rust, so they receive a `_field` suffix.
fn sanitize_rust_field(raw_snake: &str) -> (String, String) {
    match raw_snake {
        "self" | "Self" | "super" | "crate" => {
            let renamed = format!("{raw_snake}_field");
            (renamed.clone(), renamed)
        }
        "as" | "async" | "await" | "break" | "const" | "continue" | "dyn" | "else" | "enum"
        | "extern" | "false" | "fn" | "for" | "if" | "impl" | "in" | "let" | "loop" | "match"
        | "mod" | "move" | "mut" | "pub" | "ref" | "return" | "static" | "struct" | "trait"
        | "true" | "type" | "unsafe" | "use" | "where" | "while" | "abstract" | "become"
        | "box" | "do" | "final" | "macro" | "override" | "priv" | "try" | "typeof" | "unsized"
        | "virtual" | "yield" | "gen" => (format!("r#{raw_snake}"), raw_snake.to_string()),
        _ => (raw_snake.to_string(), raw_snake.to_string()),
    }
}

/// Merge two JSON values so that missing/null fields across array elements are unioned.
fn merge_json_values(existing: &Value, incoming: &Value) -> Value {
    match (existing, incoming) {
        (Value::Null, other) => other.clone(),
        (other, Value::Null) => other.clone(),
        (Value::Object(a), Value::Object(b)) => {
            let mut merged = a.clone();
            for (k, v) in b {
                match merged.get(k) {
                    Some(prev) => {
                        let next = merge_json_values(prev, v);
                        merged.insert(k.clone(), next);
                    }
                    None => {
                        merged.insert(k.clone(), v.clone());
                    }
                }
            }
            Value::Object(merged)
        }
        (Value::Array(a), Value::Array(b)) => {
            let mut combined = a.clone();
            combined.extend(b.iter().cloned());
            Value::Array(combined)
        }
        (Value::Number(na), Value::Number(nb)) => {
            // Prefer float if either is float; prefer u64 > i64::MAX if either is
            let a_float = na.is_f64() && !na.is_i64() && !na.is_u64();
            let b_float = nb.is_f64() && !nb.is_i64() && !nb.is_u64();
            if b_float && !a_float {
                incoming.clone()
            } else if nb.is_u64() && !nb.is_i64() && !(na.is_u64() && !na.is_i64()) {
                incoming.clone()
            } else {
                existing.clone()
            }
        }
        _ => existing.clone(),
    }
}

/// Merge all object elements of a JSON array into a single representative `Value::Object`.
fn merge_array_objects(arr: &[Value]) -> Option<Value> {
    let mut merged: Option<Map<String, Value>> = None;
    for item in arr {
        if let Value::Object(obj) = item {
            match &mut merged {
                None => merged = Some(obj.clone()),
                Some(acc) => {
                    for (k, v) in obj {
                        match acc.get(k) {
                            Some(prev) => {
                                let next = merge_json_values(prev, v);
                                acc.insert(k.clone(), next);
                            }
                            None => {
                                acc.insert(k.clone(), v.clone());
                            }
                        }
                    }
                }
            }
        }
    }
    merged.map(Value::Object)
}

/// Pick the best merged representative element from an array of primitives/objects.
fn representative_array_element(arr: &[Value]) -> Option<Value> {
    if arr.is_empty() {
        return None;
    }
    if let Some(merged_obj) = merge_array_objects(arr) {
        return Some(merged_obj);
    }
    let mut acc = arr[0].clone();
    for item in &arr[1..] {
        acc = merge_json_values(&acc, item);
    }
    Some(acc)
}

/// Count occurrences of raw nested struct names so colliding names like `user.meta` & `order.meta`
/// are both disambiguated with their parent prefix (`UserMeta`, `OrderMeta`).
fn count_nested_type_names(val: &Value, counts: &mut HashMap<String, usize>) {
    let Some(map) = val.as_object() else {
        return;
    };
    for (k, v) in map {
        match v {
            Value::Object(_) => {
                let simple = to_pascal_ascii(k, "NestedModel");
                *counts.entry(simple).or_insert(0) += 1;
                count_nested_type_names(v, counts);
            }
            Value::Array(arr) => {
                // Recurse through arbitrarily nested arrays so multi-dimensional object arrays are counted
                fn unwrap_array_obj(a: &[Value], key: &str, counts: &mut HashMap<String, usize>) {
                    if let Some(rep) = representative_array_element(a) {
                        match rep {
                            Value::Object(_) => {
                                let item_key = format!("{key}Item");
                                let simple = to_pascal_ascii(&item_key, "ItemModel");
                                *counts.entry(simple).or_insert(0) += 1;
                                count_nested_type_names(&rep, counts);
                            }
                            Value::Array(inner) => {
                                unwrap_array_obj(&inner, &format!("{key}Item"), counts);
                            }
                            _ => {}
                        }
                    }
                }
                unwrap_array_obj(arr, k, counts);
            }
            _ => {}
        }
    }
}

struct NameAlloc {
    counts: HashMap<String, usize>,
    used: HashSet<String>,
}

impl NameAlloc {
    fn new(root_name: &str, root_val: &Value) -> Self {
        let mut counts = HashMap::new();
        *counts.entry(root_name.to_string()).or_insert(0) += 1;
        count_nested_type_names(root_val, &mut counts);
        let mut used = HashSet::new();
        used.insert(root_name.to_string());
        // Protect ubiquitous standard library type names across Java / TS / Go / Rust
        for reserved in [
            "String", "Object", "List", "Map", "Set", "Array", "Record", "Result", "Option", "Vec",
            "Error",
        ] {
            used.insert(reserved.to_string());
        }
        Self { counts, used }
    }

    fn alloc_nested(&mut self, parent_name: &str, field_key: &str, fallback: &str) -> String {
        let simple = to_pascal_ascii(field_key, fallback);
        let is_colliding =
            self.counts.get(&simple).copied().unwrap_or(0) > 1 || self.used.contains(&simple);
        let base_candidate = if is_colliding {
            format!("{parent_name}{simple}")
        } else {
            simple
        };
        if self.used.insert(base_candidate.clone()) {
            return base_candidate;
        }
        let mut idx = 2usize;
        loop {
            let candidate = format!("{base_candidate}{idx}");
            if self.used.insert(candidate.clone()) {
                return candidate;
            }
            idx += 1;
        }
    }
}

/// Generate strongly-typed data model code from a JSON payload,
/// automatically embedding any field comments from `notes` (`response_notes` + `shared_field_notes`).
pub fn generate_model(
    root_name: &str,
    json_str: &str,
    notes: &HashMap<String, String>,
    lang: ModelLang,
) -> Result<String, String> {
    let val: Value =
        serde_json::from_str(json_str.trim()).map_err(|e| format!("响应不是合法 JSON: {e}"))?;
    let root_obj: Value = match &val {
        Value::Object(_) => val.clone(),
        Value::Array(arr) => {
            merge_array_objects(arr).ok_or_else(|| "JSON 数组为空或元素非对象".to_string())?
        }
        _ => return Err("仅支持从 JSON 对象或对象数组生成实体模型".to_string()),
    };

    let mut sections: Vec<String> = Vec::new();
    let base_name = to_pascal_ascii(root_name, "RootModel");
    let mut alloc = NameAlloc::new(&base_name, &root_obj);
    emit_struct(
        &base_name,
        "$",
        &root_obj,
        notes,
        lang,
        true,
        &mut alloc,
        &mut sections,
    );
    Ok(sections.join("\n\n"))
}

#[allow(clippy::too_many_arguments)]
fn emit_struct(
    name: &str,
    json_path: &str,
    val: &Value,
    notes: &HashMap<String, String>,
    lang: ModelLang,
    is_root: bool,
    alloc: &mut NameAlloc,
    out: &mut Vec<String>,
) {
    let Some(map) = val.as_object() else {
        return;
    };
    let mut nested: Vec<(String, String, Value)> = Vec::new();
    let mut used_fields: HashSet<String> = HashSet::new();
    let mut buf = String::new();

    match lang {
        ModelLang::Java => {
            let vis = if is_root { "public class" } else { "class" };
            buf.push_str(&format!("@Data\n{vis} {name} {{\n"));
            for (k, v) in map {
                let child_path = format!("{json_path}.{k}");
                if let Some(note) = lookup_field_note(notes, &child_path, k) {
                    buf.push_str(&format!("    /** {} */\n", escape_block_comment(note)));
                }
                let ty = infer_type(name, &child_path, k, v, lang, alloc, &mut nested);
                let java_field = alloc_unique_field(to_java_field(k), &mut used_fields);
                if java_field != *k {
                    buf.push_str(&format!(
                        "    @JsonProperty(\"{}\")\n",
                        escape_quoted_key(k)
                    ));
                }
                buf.push_str(&format!("    private {ty} {java_field};\n"));
            }
            buf.push('}');
        }
        ModelLang::TypeScript => {
            buf.push_str(&format!("export interface {name} {{\n"));
            for (k, v) in map {
                let child_path = format!("{json_path}.{k}");
                if let Some(note) = lookup_field_note(notes, &child_path, k) {
                    buf.push_str(&format!("  /** {} */\n", escape_block_comment(note)));
                }
                let ty = infer_type(name, &child_path, k, v, lang, alloc, &mut nested);
                let opt = if v.is_null() { "?" } else { "" };
                let prop_name = if is_ts_identifier(k) {
                    k.clone()
                } else {
                    format!("\"{}\"", escape_quoted_key(k))
                };
                buf.push_str(&format!("  {prop_name}{opt}: {ty};\n"));
            }
            buf.push('}');
        }
        ModelLang::Go => {
            buf.push_str(&format!("type {name} struct {{\n"));
            for (k, v) in map {
                let child_path = format!("{json_path}.{k}");
                let go_field = alloc_unique_field(to_go_field(k), &mut used_fields);
                let ty = infer_type(name, &child_path, k, v, lang, alloc, &mut nested);
                let comment = lookup_field_note(notes, &child_path, k)
                    .map(|n| format!(" // {}", escape_line_comment(n)))
                    .unwrap_or_default();
                let tag = format_go_json_tag(k);
                buf.push_str(&format!("\t{go_field} {ty} {tag}{comment}\n"));
            }
            buf.push('}');
        }
        ModelLang::Rust => {
            buf.push_str("#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]\n");
            buf.push_str("#[serde(rename_all = \"camelCase\")]\n");
            buf.push_str(&format!("pub struct {name} {{\n"));
            for (k, v) in map {
                let child_path = format!("{json_path}.{k}");
                if let Some(note) = lookup_field_note(notes, &child_path, k) {
                    buf.push_str(&format!("    /// {}\n", escape_line_comment(note)));
                }
                let raw_snake = to_snake_ascii(k);
                let (base_ident, base_serde) = sanitize_rust_field(&raw_snake);
                let rust_ident = alloc_unique_field(base_ident.clone(), &mut used_fields);
                let serde_field_name = if rust_ident == base_ident {
                    base_serde
                } else {
                    rust_ident.trim_start_matches("r#").to_string()
                };
                let ty = infer_type(name, &child_path, k, v, lang, alloc, &mut nested);
                if serde_camel_case(&serde_field_name) != *k {
                    buf.push_str(&format!(
                        "    #[serde(rename = \"{}\")]\n",
                        escape_quoted_key(k)
                    ));
                }
                buf.push_str(&format!("    pub {rust_ident}: {ty},\n"));
            }
            buf.push('}');
        }
    }

    out.push(buf);
    for (sub_name, sub_path, sub_val) in nested {
        emit_struct(
            &sub_name, &sub_path, &sub_val, notes, lang, false, alloc, out,
        );
    }
}

fn infer_type(
    parent_name: &str,
    field_path: &str,
    key: &str,
    v: &Value,
    lang: ModelLang,
    alloc: &mut NameAlloc,
    nested: &mut Vec<(String, String, Value)>,
) -> String {
    match v {
        Value::Null => match lang {
            ModelLang::Java => "Object".into(),
            ModelLang::TypeScript => "any".into(),
            ModelLang::Go => "any".into(),
            ModelLang::Rust => "Option<serde_json::Value>".into(),
        },
        Value::Bool(_) => match lang {
            ModelLang::Java => "Boolean".into(),
            ModelLang::TypeScript => "boolean".into(),
            ModelLang::Go => "bool".into(),
            ModelLang::Rust => "bool".into(),
        },
        Value::Number(n) => {
            let is_large_u64 = n.is_u64() && !n.is_i64();
            let is_float = n.is_f64() && !n.is_i64() && !n.is_u64();
            match lang {
                ModelLang::Java => {
                    if is_large_u64 {
                        "BigInteger".into()
                    } else if is_float {
                        "Double".into()
                    } else {
                        "Long".into()
                    }
                }
                ModelLang::TypeScript => "number".into(),
                ModelLang::Go => {
                    if is_large_u64 {
                        "uint64".into()
                    } else if is_float {
                        "float64".into()
                    } else {
                        "int64".into()
                    }
                }
                ModelLang::Rust => {
                    if is_large_u64 {
                        "u64".into()
                    } else if is_float {
                        "f64".into()
                    } else {
                        "i64".into()
                    }
                }
            }
        }
        Value::String(_) => match lang {
            ModelLang::Java => "String".into(),
            ModelLang::TypeScript => "string".into(),
            ModelLang::Go => "string".into(),
            ModelLang::Rust => "String".into(),
        },
        Value::Object(_) => {
            let sub_name = alloc.alloc_nested(parent_name, key, "NestedModel");
            nested.push((sub_name.clone(), field_path.to_string(), v.clone()));
            sub_name
        }
        Value::Array(arr) => {
            if let Some(rep) = representative_array_element(arr) {
                let item_key = format!("{key}Item");
                let item_path = format!("{field_path}[]");
                let inner = infer_type(
                    parent_name,
                    &item_path,
                    &item_key,
                    &rep,
                    lang,
                    alloc,
                    nested,
                );
                match lang {
                    ModelLang::Java => format!("List<{inner}>"),
                    ModelLang::TypeScript => format!("{inner}[]"),
                    ModelLang::Go => format!("[]{inner}"),
                    ModelLang::Rust => format!("Vec<{inner}>"),
                }
            } else {
                match lang {
                    ModelLang::Java => "List<Object>".into(),
                    ModelLang::TypeScript => "any[]".into(),
                    ModelLang::Go => "[]any".into(),
                    ModelLang::Rust => "Vec<serde_json::Value>".into(),
                }
            }
        }
    }
}

/// Additional entity model generators: Python Pydantic v2, Kotlin data class, Swift Codable, C# record (#261, #262).
pub fn generate_extended_model(
    json_str: &str,
    root_name: &str,
    target: &str,
) -> Result<String, String> {
    let val: serde_json::Value =
        serde_json::from_str(json_str.trim()).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let Some(obj) = val.as_object() else {
        return Err("根节点必须是 JSON 对象".to_string());
    };
    let mut out = String::new();
    match target.to_ascii_lowercase().as_str() {
        "pydantic" | "python" => {
            out.push_str("from pydantic import BaseModel\nfrom typing import Any, Optional\n\n");
            out.push_str(&format!("class {root_name}(BaseModel):\n"));
            for (k, v) in obj {
                let ty = match v {
                    serde_json::Value::String(_) => "str",
                    serde_json::Value::Bool(_) => "bool",
                    serde_json::Value::Number(n) if n.is_i64() || n.is_u64() => "int",
                    serde_json::Value::Number(_) => "float",
                    serde_json::Value::Array(_) => "list[Any]",
                    serde_json::Value::Object(_) => "dict[str, Any]",
                    serde_json::Value::Null => "Optional[Any] = None",
                };
                out.push_str(&format!("    {k}: {ty}\n"));
            }
        }
        "kotlin" => {
            out.push_str(&format!("data class {root_name}(\n"));
            for (k, v) in obj {
                let ty = match v {
                    serde_json::Value::String(_) => "String",
                    serde_json::Value::Bool(_) => "Boolean",
                    serde_json::Value::Number(n) if n.is_i64() || n.is_u64() => "Long",
                    serde_json::Value::Number(_) => "Double",
                    serde_json::Value::Array(_) => "List<Any>",
                    serde_json::Value::Object(_) => "Map<String, Any>",
                    serde_json::Value::Null => "Any? = null",
                };
                out.push_str(&format!("    val {k}: {ty},\n"));
            }
            out.push_str(")\n");
        }
        "swift" => {
            out.push_str(&format!("struct {root_name}: Codable {{\n"));
            for (k, v) in obj {
                let ty = match v {
                    serde_json::Value::String(_) => "String",
                    serde_json::Value::Bool(_) => "Bool",
                    serde_json::Value::Number(n) if n.is_i64() || n.is_u64() => "Int64",
                    serde_json::Value::Number(_) => "Double",
                    serde_json::Value::Null => "String?",
                    _ => "AnyCodable",
                };
                out.push_str(&format!("    let {k}: {ty}\n"));
            }
            out.push_str("}\n");
        }
        "csharp" | "cs" => {
            out.push_str(&format!("public record {root_name}(\n"));
            let keys: Vec<_> = obj.iter().collect();
            for (idx, (k, v)) in keys.iter().enumerate() {
                let ty = match v {
                    serde_json::Value::String(_) => "string",
                    serde_json::Value::Bool(_) => "bool",
                    serde_json::Value::Number(n) if n.is_i64() || n.is_u64() => "long",
                    serde_json::Value::Number(_) => "double",
                    serde_json::Value::Null => "object?",
                    _ => "object",
                };
                let comma = if idx + 1 < keys.len() { "," } else { "" };
                out.push_str(&format!("    {ty} {k}{comma}\n"));
            }
            out.push_str(");\n");
        }
        other => return Err(format!("不支持的目标模型语言: {other}")),
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_models_with_field_notes_in_all_four_languages() {
        let json = r#"{"code": 0, "orderNo": "ORD-1", "data": {"amount": 99.5}}"#;
        let mut notes = HashMap::new();
        notes.insert("orderNo".to_string(), "订单编号".to_string());

        for &lang in ModelLang::ALL {
            let out = generate_model("OrderResp", json, &notes, lang).unwrap();
            assert!(out.contains("订单编号"), "missing note in {:?}", lang);
            assert!(out.contains("OrderResp"), "missing struct in {:?}", lang);
            assert!(out.contains("Data"), "missing nested struct in {:?}", lang);
        }
    }

    #[test]
    fn sanitizes_non_ascii_root_and_escapes_keywords_across_languages() {
        let json = r#"{
            "class": "vip",
            "async": true,
            "self": "me",
            "user_id": 123,
            "content-type": "application/json",
            "bigId": 18446744073709551615
        }"#;
        let notes = HashMap::new();

        let java = generate_model("订单响应", json, &notes, ModelLang::Java).unwrap();
        assert!(java.contains("public class RootModel"));
        assert!(java.contains("@JsonProperty(\"class\")"));
        assert!(java.contains("private String classValue;"));
        assert!(java.contains("@JsonProperty(\"content-type\")"));
        assert!(java.contains("BigInteger bigId;"));

        let ts = generate_model("订单响应", json, &notes, ModelLang::TypeScript).unwrap();
        assert!(ts.contains("export interface RootModel"));
        assert!(ts.contains("\"content-type\": string;"));

        let go = generate_model("订单响应", json, &notes, ModelLang::Go).unwrap();
        assert!(go.contains("type RootModel struct"));
        assert!(go.contains("BigId uint64 `json:\"bigId\"`"));

        let rust = generate_model("订单响应", json, &notes, ModelLang::Rust).unwrap();
        assert!(rust.contains("pub struct RootModel"));
        assert!(rust.contains("pub r#async: bool,"));
        assert!(rust.contains("#[serde(rename = \"self\")]\n    pub self_field: String,"));
        assert!(rust.contains("#[serde(rename = \"user_id\")]\n    pub user_id: i64,"));
        assert!(
            rust.contains("#[serde(rename = \"content-type\")]\n    pub content_type: String,")
        );
        assert!(rust.contains("pub big_id: u64,"));
    }

    #[test]
    fn disambiguates_colliding_nested_structs_and_merges_array_elements() {
        let json = r#"{
            "user": { "meta": { "role": "admin" } },
            "order": { "meta": { "region": "us" } },
            "items": [
                { "id": 1, "extra": null },
                { "id": 2, "extra": "ok", "price": 9.99 }
            ]
        }"#;
        let notes = HashMap::new();
        let rust = generate_model("Root", json, &notes, ModelLang::Rust).unwrap();
        assert!(rust.contains("pub struct UserMeta"));
        assert!(rust.contains("pub struct OrderMeta"));
        assert!(rust.contains("pub extra: String,"));
        assert!(rust.contains("pub price: f64,"));
    }
}

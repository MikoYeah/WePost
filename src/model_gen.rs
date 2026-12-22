use serde_json::Value;
use std::collections::HashMap;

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

fn to_pascal(s: &str) -> String {
    let mut out = String::new();
    let mut cap_next = true;
    for ch in s.chars() {
        if ch == '_' || ch == '-' || ch == ' ' {
            cap_next = true;
        } else if cap_next {
            out.extend(ch.to_uppercase());
            cap_next = false;
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        "ResponseModel".to_string()
    } else {
        out
    }
}

fn to_snake(s: &str) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if ch.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(ch.to_lowercase());
        } else if ch == '-' {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    out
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
    let root_obj = match &val {
        Value::Object(_) => &val,
        Value::Array(arr) => arr
            .first()
            .filter(|v| v.is_object())
            .ok_or_else(|| "JSON 数组为空或元素非对象".to_string())?,
        _ => return Err("仅支持从 JSON 对象或对象数组生成实体模型".to_string()),
    };

    let mut sections: Vec<String> = Vec::new();
    let base_name = to_pascal(root_name);
    emit_struct(&base_name, root_obj, notes, lang, &mut sections);
    Ok(sections.join("\n\n"))
}

fn emit_struct(
    name: &str,
    val: &Value,
    notes: &HashMap<String, String>,
    lang: ModelLang,
    out: &mut Vec<String>,
) {
    let Some(map) = val.as_object() else {
        return;
    };
    let mut nested: Vec<(String, Value)> = Vec::new();
    let mut buf = String::new();

    match lang {
        ModelLang::Java => {
            buf.push_str(&format!("@Data\npublic class {name} {{\n"));
            for (k, v) in map {
                if let Some(note) = notes.get(k) {
                    buf.push_str(&format!("    /** {note} */\n"));
                }
                let ty = infer_type(k, v, lang, &mut nested);
                buf.push_str(&format!("    private {ty} {k};\n"));
            }
            buf.push('}');
        }
        ModelLang::TypeScript => {
            buf.push_str(&format!("export interface {name} {{\n"));
            for (k, v) in map {
                if let Some(note) = notes.get(k) {
                    buf.push_str(&format!("  /** {note} */\n"));
                }
                let ty = infer_type(k, v, lang, &mut nested);
                let opt = if v.is_null() { "?" } else { "" };
                buf.push_str(&format!("  {k}{opt}: {ty};\n"));
            }
            buf.push('}');
        }
        ModelLang::Go => {
            buf.push_str(&format!("type {name} struct {{\n"));
            for (k, v) in map {
                let go_field = to_pascal(k);
                let ty = infer_type(k, v, lang, &mut nested);
                let comment = notes
                    .get(k)
                    .map(|n| format!(" // {n}"))
                    .unwrap_or_default();
                buf.push_str(&format!("\t{go_field} {ty} `json:\"{k}\"`{comment}\n"));
            }
            buf.push('}');
        }
        ModelLang::Rust => {
            buf.push_str("#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]\n");
            buf.push_str("#[serde(rename_all = \"camelCase\")]\n");
            buf.push_str(&format!("pub struct {name} {{\n"));
            for (k, v) in map {
                if let Some(note) = notes.get(k) {
                    buf.push_str(&format!("    /// {note}\n"));
                }
                let raw_rust_field = to_snake(k);
                let rust_field = match raw_rust_field.as_str() {
                    "type" | "match" | "ref" | "mod" | "fn" | "in" | "loop" | "move" | "use" => {
                        format!("r#{raw_rust_field}")
                    }
                    _ => raw_rust_field,
                };
                let ty = infer_type(k, v, lang, &mut nested);
                if rust_field != *k && !k.contains('_') {
                    // camelCase handled by rename_all
                } else if rust_field != *k {
                    buf.push_str(&format!("    #[serde(rename = \"{k}\")]\n"));
                }
                buf.push_str(&format!("    pub {rust_field}: {ty},\n"));
            }
            buf.push('}');
        }
    }

    out.push(buf);
    for (sub_name, sub_val) in nested {
        emit_struct(&sub_name, &sub_val, notes, lang, out);
    }
}

fn infer_type(
    key: &str,
    v: &Value,
    lang: ModelLang,
    nested: &mut Vec<(String, Value)>,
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
            let is_float = n.is_f64() && !n.is_i64() && !n.is_u64();
            match lang {
                ModelLang::Java => if is_float { "Double" } else { "Long" }.into(),
                ModelLang::TypeScript => "number".into(),
                ModelLang::Go => if is_float { "float64" } else { "int64" }.into(),
                ModelLang::Rust => if is_float { "f64" } else { "i64" }.into(),
            }
        }
        Value::String(_) => match lang {
            ModelLang::Java => "String".into(),
            ModelLang::TypeScript => "string".into(),
            ModelLang::Go => "string".into(),
            ModelLang::Rust => "String".into(),
        },
        Value::Object(_) => {
            let sub_name = to_pascal(key);
            nested.push((sub_name.clone(), v.clone()));
            sub_name
        }
        Value::Array(arr) => {
            if let Some(first) = arr.first() {
                let item_key = format!("{key}Item");
                let inner = infer_type(&item_key, first, lang, nested);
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
}

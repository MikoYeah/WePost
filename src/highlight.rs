use crate::theme::AppTheme;
use gpui::{div, prelude::*, px, rgba, AnyElement, Hsla};

struct SyntaxPalette {
    key: Hsla,
    string: Hsla,
    number: Hsla,
    keyword: Hsla,
    punct: Hsla,
    tag: Hsla,
    attr: Hsla,
    plain: Hsla,
}

fn syntax_palette(theme: &AppTheme) -> SyntaxPalette {
    if theme.is_dark {
        SyntaxPalette {
            key: rgba(0x7dd3fcff).into(),     // sky-300
            string: rgba(0x86efacff).into(),  // green-300
            number: rgba(0xfcd34dff).into(),  // amber-300
            keyword: rgba(0xd8b4feff).into(), // purple-300
            punct: rgba(0x64748bff).into(),   // slate-500
            tag: rgba(0x60a5faff).into(),     // blue-400
            attr: rgba(0xc4b5fdff).into(),    // violet-300
            plain: theme.text_primary,
        }
    } else {
        SyntaxPalette {
            key: rgba(0x0369a1ff).into(),     // sky-700
            string: rgba(0x15803dff).into(),  // green-700
            number: rgba(0xb45309ff).into(),  // amber-700
            keyword: rgba(0x7e22ceff).into(), // purple-700
            punct: rgba(0x64748bff).into(),   // slate-500
            tag: rgba(0x1d4ed8ff).into(),     // blue-700
            attr: rgba(0x6d28d9ff).into(),    // violet-700
            plain: theme.text_primary,
        }
    }
}

#[derive(Clone, Copy)]
enum TokKind {
    Key,
    Str,
    Num,
    Kw,
    Punct,
    Tag,
    Attr,
    Plain,
}

fn tokenize_json_line(line: &str) -> Vec<(String, TokKind)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        // Whitespace
        if b.is_ascii_whitespace() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push((line[start..i].to_string(), TokKind::Plain));
            continue;
        }
        // Quoted string (check if followed by ':' -> Key)
        if b == b'"' {
            let start = i;
            i += 1;
            let mut escaped = false;
            while i < bytes.len() {
                if escaped {
                    escaped = false;
                } else if bytes[i] == b'\\' {
                    escaped = true;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let mut look = i;
            while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                look += 1;
            }
            let kind = if look < bytes.len() && bytes[look] == b':' {
                TokKind::Key
            } else {
                TokKind::Str
            };
            out.push((line[start..i].to_string(), kind));
            continue;
        }
        // Punctuation
        if matches!(b, b'{' | b'}' | b'[' | b']' | b':' | b',') {
            out.push(((b as char).to_string(), TokKind::Punct));
            i += 1;
            continue;
        }
        // Number
        if b == b'-' || b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            out.push((line[start..i].to_string(), TokKind::Num));
            continue;
        }
        // Keywords: true / false / null
        if line[i..].starts_with("true") {
            out.push(("true".to_string(), TokKind::Kw));
            i += 4;
            continue;
        }
        if line[i..].starts_with("false") {
            out.push(("false".to_string(), TokKind::Kw));
            i += 5;
            continue;
        }
        if line[i..].starts_with("null") {
            out.push(("null".to_string(), TokKind::Kw));
            i += 4;
            continue;
        }

        // Fallback char
        let ch = line[i..].chars().next().unwrap();
        let start = i;
        i += ch.len_utf8();
        out.push((line[start..i].to_string(), TokKind::Plain));
    }
    out
}

fn tokenize_xml_line(line: &str) -> Vec<(String, TokKind)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            let start = i;
            if let Some(rel_end) = line[i..].find('>') {
                let tag_slice = &line[start..start + rel_end + 1];
                // Split into <tagName and attributes
                if let Some(sp) = tag_slice.find(|c: char| c.is_ascii_whitespace()) {
                    out.push((tag_slice[..sp].to_string(), TokKind::Tag));
                    let rest = &tag_slice[sp..tag_slice.len() - 1];
                    // Highlight attribute values inside quotes
                    let mut ri = 0;
                    let rb = rest.as_bytes();
                    while ri < rb.len() {
                        if rb[ri] == b'"' {
                            let qs = ri;
                            ri += 1;
                            while ri < rb.len() && rb[ri] != b'"' {
                                ri += 1;
                            }
                            if ri < rb.len() {
                                ri += 1;
                            }
                            out.push((rest[qs..ri].to_string(), TokKind::Str));
                        } else {
                            let as_start = ri;
                            while ri < rb.len() && rb[ri] != b'"' {
                                ri += 1;
                            }
                            out.push((rest[as_start..ri].to_string(), TokKind::Attr));
                        }
                    }
                    out.push((">".to_string(), TokKind::Tag));
                } else {
                    out.push((tag_slice.to_string(), TokKind::Tag));
                }
                i = start + rel_end + 1;
                continue;
            } else {
                // Bare '<' without closing '>' on this line — emit it as plain text to avoid infinite loop
                out.push(("<".to_string(), TokKind::Plain));
                i += 1;
                continue;
            }
        }
        let start = i;
        while i < bytes.len() && bytes[i] != b'<' {
            let ch = line[i..].chars().next().unwrap();
            i += ch.len_utf8();
        }
        out.push((line[start..i].to_string(), TokKind::Plain));
    }
    out
}

pub fn render_highlighted_line(
    line: &str,
    lang: &str,
    theme: &AppTheme,
    search_needle: &str,
) -> AnyElement {
    let pal = syntax_palette(theme);
    let tokens = match lang {
        "json" => tokenize_json_line(line),
        "xml" => tokenize_xml_line(line),
        _ => vec![(line.to_string(), TokKind::Plain)],
    };

    let matched = !search_needle.is_empty()
        && line.to_lowercase().contains(&search_needle.to_lowercase());
    let mut match_bg = theme.status_warn;
    match_bg.a = if theme.is_dark { 0.20 } else { 0.16 };

    div()
        .min_w_0()
        .flex()
        .flex_wrap()
        .when(matched, |d| d.bg(match_bg).rounded(px(3.0)))
        .children(tokens.into_iter().map(|(text, kind)| {
            let color = match kind {
                TokKind::Key => pal.key,
                TokKind::Str => pal.string,
                TokKind::Num => pal.number,
                TokKind::Kw => pal.keyword,
                TokKind::Punct => pal.punct,
                TokKind::Tag => pal.tag,
                TokKind::Attr => pal.attr,
                TokKind::Plain => pal.plain,
            };
            div().text_color(color).child(text)
        }))
        .into_any_element()
}

pub fn detect_body_lang(content_type: &str, body: &str) -> &'static str {
    let ct = content_type.to_lowercase();
    let trimmed = body.trim_start();
    if ct.contains("json") || trimmed.starts_with('{') || trimmed.starts_with('[') {
        "json"
    } else if ct.contains("xml") || ct.contains("html") || trimmed.starts_with('<') {
        "xml"
    } else {
        "text"
    }
}

/// Extract the leading JSON property key name from a pretty-printed JSON line (e.g. `  "agentid": 1001,` -> `Some("agentid")`).
pub fn extract_json_key(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('"')?;
    let end = rest.find('"')?;
    let after = rest[end + 1..].trim_start();
    if after.starts_with(':') && end > 0 {
        Some(&rest[..end])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_tokenizer_handles_utf8_and_types() {
        let toks = tokenize_json_line(r#"  "message": "中文测试", "ok": true, "code": 501"#);
        assert!(toks.iter().any(|(t, k)| t == "\"message\"" && matches!(k, TokKind::Key)));
        assert!(toks.iter().any(|(t, k)| t == "\"中文测试\"" && matches!(k, TokKind::Str)));
        assert!(toks.iter().any(|(t, k)| t == "true" && matches!(k, TokKind::Kw)));
        assert!(toks.iter().any(|(t, k)| t == "501" && matches!(k, TokKind::Num)));
    }

    #[test]
    fn xml_tokenizer_handles_bare_lt_without_hanging() {
        let toks = tokenize_xml_line(r#"<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org">a < b"#);
        let joined: String = toks.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(joined, r#"<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org">a < b"#);
    }

    #[test]
    fn extract_json_key_parses_property_lines() {
        assert_eq!(extract_json_key(r#"  "agentid": 1001,"#), Some("agentid"));
        assert_eq!(extract_json_key(r#"    "status" : "ok""#), Some("status"));
        assert_eq!(extract_json_key(r#"  "just a string element","#), None);
        assert_eq!(extract_json_key("  {"), None);
        assert_eq!(extract_json_key("  }"), None);
    }
}

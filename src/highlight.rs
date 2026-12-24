use crate::theme::AppTheme;
use gpui::{
    canvas, div, fill, prelude::*, px, rgba, AnimationExt, AnyElement, Bounds, HighlightStyle,
    Hsla, Point, SharedString, Size, StyledText,
};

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
    render_highlighted_line_with_cursor(line, lang, theme, search_needle, None, None, false)
}

fn char_advance_px(c: char) -> f32 {
    if c.is_ascii() {
        #[cfg(target_os = "macos")]
        {
            7.418 // Exact SF Mono (.AppleSystemUIFontMonospaced) advance at 12.0pt
        }
        #[cfg(not(target_os = "macos"))]
        {
            7.22
        }
    } else {
        12.25
    }
}

/// Convert a horizontal pixel offset (relative to code start) into the nearest char column.
#[allow(dead_code)]
pub fn x_to_char_col(line: &str, rel_x: f32) -> usize {
    x_to_char_col_sized(line, rel_x, 12.0)
}

pub fn x_to_char_col_sized(line: &str, rel_x: f32, font_size: f32) -> usize {
    if rel_x <= 0.0 {
        return 0;
    }
    let scale = (font_size / 12.0).max(0.5);
    let mut acc = 0.0_f32;
    for (idx, ch) in line.chars().enumerate() {
        let w = char_advance_px(ch) * scale;
        if rel_x < acc + w * 0.5 {
            return idx;
        }
        acc += w;
    }
    line.chars().count()
}

/// Convert a horizontal pixel offset in a proportional UI sans-serif field (e.g. URL bar)
/// into the nearest char column (calibrated against macOS SF Pro Text at 13.0pt).
pub fn x_to_char_col_proportional(line: &str, rel_x: f32, font_size: f32) -> usize {
    if rel_x <= 0.0 {
        return 0;
    }
    let scale = (font_size / 13.0).max(0.5);
    let mut acc = 0.0_f32;
    for (idx, ch) in line.chars().enumerate() {
        let base_w = if !ch.is_ascii() {
            13.0
        } else {
            match ch {
                'i' | 'l' | '!' | '|' | '\'' => 3.3,
                '.' | ',' | ':' | ';' | '/' | '\\' => 3.9,
                'I' | 'j' | 't' | 'f' | 'r' | '(' | ')' | '[' | ']' | '-' => 4.8,
                'm' | 'M' | 'W' => 11.2,
                'w' | '@' | '%' => 10.1,
                c if c.is_ascii_uppercase() => 9.1,
                c if c.is_ascii_digit() => 8.2,
                ' ' => 3.7,
                _ => 7.4,
            }
        };
        let w = base_w * scale;
        if rel_x < acc + w * 0.5 {
            return idx;
        }
        acc += w;
    }
    line.chars().count()
}

/// Select the word/value token around `col` on double-click.
pub fn word_bounds_at(line: &str, col: usize) -> (usize, usize) {
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    if n == 0 {
        return (0, 0);
    }
    let is_word = |c: char| {
        c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '/' | '@' | '$')
    };
    let mut idx = col.min(n.saturating_sub(1));
    if !is_word(chars[idx]) && idx > 0 && is_word(chars[idx - 1]) {
        idx -= 1;
    }
    if !is_word(chars[idx]) {
        return (idx, (idx + 1).min(n));
    }
    let mut start = idx;
    while start > 0 && is_word(chars[start - 1]) {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < n && is_word(chars[end]) {
        end += 1;
    }
    (start, end)
}

/// Extract unique JSON field names with their type and sample value for the field-notes table.
pub fn extract_json_fields(val: &serde_json::Value) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    fn walk(
        v: &serde_json::Value,
        seen: &mut std::collections::HashSet<String>,
        out: &mut Vec<(String, String, String)>,
        limit: usize,
    ) {
        if out.len() >= limit {
            return;
        }
        match v {
            serde_json::Value::Object(map) => {
                for (k, child) in map {
                    if seen.insert(k.clone()) {
                        let (ty, sample) = match child {
                            serde_json::Value::String(s) => {
                                let preview: String = s.chars().take(36).collect();
                                ("string", preview)
                            }
                            serde_json::Value::Number(n) => ("number", n.to_string()),
                            serde_json::Value::Bool(b) => ("boolean", b.to_string()),
                            serde_json::Value::Null => ("null", "null".to_string()),
                            serde_json::Value::Array(a) => ("array", format!("[{} 项]", a.len())),
                            serde_json::Value::Object(o) => ("object", format!("{{{} 字段}}", o.len())),
                        };
                        out.push((k.clone(), ty.to_string(), sample));
                        if out.len() >= limit {
                            return;
                        }
                    }
                    walk(child, seen, out, limit);
                }
            }
            serde_json::Value::Array(arr) => {
                for item in arr.iter().take(5) {
                    walk(item, seen, out, limit);
                }
            }
            _ => {}
        }
    }

    walk(val, &mut seen, &mut out, 300);
    out
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

pub fn render_highlighted_line_with_cursor(
    line: &str,
    lang: &str,
    theme: &AppTheme,
    search_needle: &str,
    cursor_col: Option<usize>,
    sel_cols: Option<(usize, usize)>,
    wrap: bool,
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

    let mut sel_bg = theme.accent;
    sel_bg.a = if theme.is_dark { 0.34 } else { 0.22 };
    let (s_lo_char, s_hi_char) = sel_cols.unwrap_or((0, 0));
    let has_sel = s_hi_char > s_lo_char;
    let sel_b_lo = if has_sel {
        char_to_byte_idx(line, s_lo_char)
    } else {
        0
    };
    let sel_b_hi = if has_sel {
        char_to_byte_idx(line, s_hi_char)
    } else {
        0
    };

    // Build sorted, non-overlapping highlight ranges over the single unbroken `line` string
    // so moving the caret or changing selection NEVER splits tokens or shifts text layout.
    let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    let mut byte_pos = 0usize;
    for (text, kind) in tokens {
        let tok_len = text.len();
        if tok_len == 0 {
            continue;
        }
        let b_start = byte_pos;
        let b_end = (byte_pos + tok_len).min(line.len());
        byte_pos = b_end;
        if b_start >= b_end {
            continue;
        }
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
        if has_sel && b_end > sel_b_lo && b_start < sel_b_hi {
            let mid_lo = b_start.max(sel_b_lo);
            let mid_hi = b_end.min(sel_b_hi);
            if b_start < mid_lo {
                highlights.push((
                    b_start..mid_lo,
                    HighlightStyle {
                        color: Some(color),
                        ..Default::default()
                    },
                ));
            }
            if mid_lo < mid_hi {
                highlights.push((
                    mid_lo..mid_hi,
                    HighlightStyle {
                        color: Some(color),
                        background_color: Some(sel_bg),
                        ..Default::default()
                    },
                ));
            }
            if mid_hi < b_end {
                highlights.push((
                    mid_hi..b_end,
                    HighlightStyle {
                        color: Some(color),
                        ..Default::default()
                    },
                ));
            }
        } else {
            highlights.push((
                b_start..b_end,
                HighlightStyle {
                    color: Some(color),
                    ..Default::default()
                },
            ));
        }
    }

    let styled = if line.is_empty() {
        StyledText::new(SharedString::from(" "))
    } else {
        StyledText::new(SharedString::from(line.to_string())).with_highlights(highlights)
    };

    let caret_overlay: Option<AnyElement> = if let Some(col) = cursor_col {
        let caret_color = theme.accent;
        let line_owned = line.to_string();
        let byte_idx = char_to_byte_idx(&line_owned, col);
        Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    canvas(
                        move |bounds, window, _| {
                            let style = window.text_style();
                            let font_size = style.font_size.to_pixels(window.rem_size());
                            let line_height = style.line_height_in_pixels(window.rem_size());
                            if line_owned.is_empty() {
                                return (Point::new(px(0.0), px(0.0)), line_height);
                            }
                            let run = style.to_run(line_owned.len());
                            if wrap
                                && bounds.size.width > px(1.0)
                                && let Ok(wrapped) = window.text_system().shape_text(
                                    SharedString::from(line_owned.clone()),
                                    font_size,
                                    std::slice::from_ref(&run),
                                    Some(bounds.size.width),
                                    None,
                                )
                                && let Some(first) = wrapped.first()
                                && let Some(pos) =
                                    first.position_for_index(byte_idx, line_height)
                            {
                                return (pos, line_height);
                            }
                            let shaped = window.text_system().shape_line(
                                SharedString::from(line_owned.clone()),
                                font_size,
                                &[run],
                                None,
                            );
                            (Point::new(shaped.x_for_index(byte_idx), px(0.0)), line_height)
                        },
                        move |bounds, (pos, line_height), window, _| {
                            let caret_h = px(15.0).min(line_height);
                            let top_pad = ((line_height - caret_h) * 0.5).max(px(0.0));
                            let origin = Point::new(
                                bounds.origin.x + pos.x - px(0.75),
                                bounds.origin.y + pos.y + top_pad,
                            );
                            let mut quad = fill(
                                Bounds::new(origin, Size::new(px(1.5), caret_h)),
                                caret_color,
                            );
                            quad.corner_radii = px(1.0).into();
                            window.paint_quad(quad);
                        },
                    )
                    .size_full(),
                )
                .with_animation(
                    "code-caret-blink",
                    gpui::Animation::new(std::time::Duration::from_millis(1060))
                        .repeat_synced()
                        .with_max_fps(10.0),
                    |el, t| el.opacity(if t < 0.55 { 1.0 } else { 0.0 }),
                )
                .into_any_element(),
        )
    } else {
        None
    };

    div()
        .relative()
        .min_w_0()
        .w_full()
        .when(!wrap, |d| d.whitespace_nowrap())
        .when(matched, |d| d.bg(match_bg).rounded(px(3.0)))
        .child(styled)
        .children(caret_overlay)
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

/// Compute foldable `{ ... }` / `[ ... ]` line ranges for pretty-printed JSON.
/// Returns a map `start_line_idx -> end_line_idx` for every multi-line block.
pub fn compute_json_fold_ranges(lines: &[String]) -> std::collections::HashMap<usize, usize> {
    let mut ranges = std::collections::HashMap::new();
    let mut stack: Vec<(usize, char)> = Vec::new();
    for (line_idx, line) in lines.iter().enumerate() {
        let mut in_str = false;
        let mut escaped = false;
        for ch in line.chars() {
            if in_str {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                }
                continue;
            }
            match ch {
                '"' => in_str = true,
                '{' | '[' => stack.push((line_idx, ch)),
                '}' => {
                    if let Some((start, '{')) = stack.pop()
                        && line_idx > start {
                            ranges.insert(start, line_idx);
                        }
                }
                ']' => {
                    if let Some((start, '[')) = stack.pop()
                        && line_idx > start {
                            ranges.insert(start, line_idx);
                        }
                }
                _ => {}
            }
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_fold_ranges_match_multiline_blocks() {
        let lines: Vec<String> = vec![
            "{".into(),
            "  \"a\": {".into(),
            "    \"x\": 1".into(),
            "  },".into(),
            "  \"b\": [1, 2]".into(),
            "}".into(),
        ];
        let ranges = compute_json_fold_ranges(&lines);
        assert_eq!(ranges.get(&0), Some(&5));
        assert_eq!(ranges.get(&1), Some(&3));
        assert!(!ranges.contains_key(&4)); // single-line array not folded
    }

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

    #[test]
    fn word_bounds_and_x_to_col_work() {
        let line = r#"    "oaApplyNo": "HDY-TR-202600003","#;
        let (s, e) = word_bounds_at(line, 20);
        let word: String = line.chars().skip(s).take(e - s).collect();
        assert_eq!(word, "HDY-TR-202600003");
        assert_eq!(x_to_char_col(line, 0.0), 0);
        assert!(x_to_char_col(line, 1000.0) == line.chars().count());
    }
}

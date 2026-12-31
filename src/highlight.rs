use crate::theme::AppTheme;
use gpui::{
    AnimationExt, AnyElement, Bounds, HighlightStyle, Hsla, Pixels, Point, ShapedLine,
    SharedString, Size, StyledText, WrappedLine, canvas, div, fill, prelude::*, px, rgba,
};
use std::sync::{Arc, Mutex, OnceLock};

static LAST_CARET_BOUNDS: OnceLock<Mutex<Option<Bounds<Pixels>>>> = OnceLock::new();

pub fn set_last_caret_bounds(bounds: Bounds<Pixels>) {
    if let Ok(mut g) = LAST_CARET_BOUNDS.get_or_init(|| Mutex::new(None)).lock() {
        *g = Some(bounds);
    }
}

pub fn last_caret_bounds() -> Option<Bounds<Pixels>> {
    LAST_CARET_BOUNDS
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .and_then(|g| *g)
}

/// Clear any cached IME caret bounds (e.g. on focus or scroll transitions).
#[allow(dead_code)]
pub fn clear_last_caret_bounds() {
    if let Ok(mut g) = LAST_CARET_BOUNDS.get_or_init(|| Mutex::new(None)).lock() {
        *g = None;
    }
}

#[derive(Clone, Default)]
pub struct LineHitBox {
    inner: Arc<Mutex<Option<LineHitData>>>,
}

struct SegmentHitData {
    origin: Point<Pixels>,
    char_start: usize,
    text: String,
    shaped: ShapedLine,
}

struct LineHitData {
    origin: Point<Pixels>,
    line_height: Pixels,
    text: Arc<str>,
    wrapped: Option<WrappedLine>,
    shaped: Option<ShapedLine>,
    segments: Vec<SegmentHitData>,
}

impl LineHitBox {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn char_col_for_pos(&self, pos: Point<Pixels>, fallback_x: f32, font_size: f32) -> usize {
        if let Ok(g) = self.inner.lock()
            && let Some(ref d) = *g
        {
            if d.text.is_empty() {
                return 0;
            }
            if !d.segments.is_empty() && d.line_height > px(0.0) {
                let mut picked = &d.segments[0];
                for seg in &d.segments {
                    if pos.y >= seg.origin.y {
                        picked = seg;
                    }
                }
                let rel_x = (pos.x - picked.origin.x).max(px(0.0));
                let bi = picked
                    .shaped
                    .closest_index_for_x(rel_x)
                    .min(picked.text.len());
                let mut safe = bi;
                while safe > 0 && !picked.text.is_char_boundary(safe) {
                    safe -= 1;
                }
                return picked.char_start + picked.text[..safe].chars().count();
            }
            let rel = Point::new(
                (pos.x - d.origin.x).max(px(0.0)),
                (pos.y - d.origin.y).max(px(0.0)),
            );
            let byte_idx = if let Some(ref w) = d.wrapped {
                if d.line_height <= px(0.0) {
                    return x_to_char_col_sized(&d.text, rel.x.into(), font_size);
                }
                let wrapped_h = w.size(d.line_height).height;
                if wrapped_h > px(0.0) && rel.y >= wrapped_h {
                    d.text.len()
                } else {
                    match w.closest_index_for_position(rel, d.line_height) {
                        Ok(bi) => bi,
                        Err(0) if rel.y >= d.line_height => d.text.len(),
                        Err(bi) => bi,
                    }
                }
            } else if let Some(ref s) = d.shaped {
                s.closest_index_for_x(rel.x)
            } else {
                return x_to_char_col_sized(&d.text, rel.x.into(), font_size);
            };
            let mut safe = byte_idx.min(d.text.len());
            while safe > 0 && !d.text.is_char_boundary(safe) {
                safe -= 1;
            }
            return d.text[..safe].chars().count();
        }
        // Fallback when LineHitData has not been painted yet: estimate column via mono advance
        if fallback_x > 0.0 {
            let scale = (font_size / 12.0).max(0.5);
            let step = char_advance_px(' ') * scale;
            if step > 0.0 {
                let est = ((fallback_x / step) + 0.5).floor().max(0.0) as usize;
                return est;
            }
        }
        0
    }
}

struct SyntaxPalette {
    key: Hsla,
    string: Hsla,
    number: Hsla,
    keyword: Hsla,
    punct: Hsla,
    tag: Hsla,
    attr: Hsla,
    comment: Hsla,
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
            comment: rgba(0x7c8594ff).into(), // muted slate-gray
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
            comment: rgba(0x8b949eff).into(), // muted slate-gray
            plain: theme.text_primary,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokKind {
    Key,
    Str,
    Num,
    Kw,
    Punct,
    Tag,
    Attr,
    Comment,
    Plain,
}

fn is_valid_json_number(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && b[i] == b'-' {
        i += 1;
    }
    if i >= b.len() || !b[i].is_ascii_digit() {
        return false;
    }
    if b[i] == b'0' {
        i += 1;
        if i < b.len() && b[i].is_ascii_digit() {
            return false;
        }
    } else {
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == frac_start {
            return false;
        }
    }
    if i < b.len() && matches!(b[i], b'e' | b'E') {
        i += 1;
        if i < b.len() && matches!(b[i], b'+' | b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp_start {
            return false;
        }
    }
    i == b.len()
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
        // Candidate JSON number (strict RFC 8259 grammar validation)
        if b == b'-' || b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric()
                    || matches!(bytes[i], b'.' | b'+' | b'-' | b'_'))
            {
                i += 1;
            }
            let tok = &line[start..i];
            let kind = if is_valid_json_number(tok) {
                TokKind::Num
            } else {
                TokKind::Plain
            };
            out.push((tok.to_string(), kind));
            continue;
        }
        // Identifier / keyword with strict word boundary (`true_id` -> Plain, `true` -> Kw)
        let first_ch = line[i..].chars().next().unwrap();
        if first_ch.is_alphabetic() || first_ch == '_' {
            let start = i;
            i += first_ch.len_utf8();
            while i < bytes.len() {
                let ch = line[i..].chars().next().unwrap();
                if ch.is_alphanumeric() || ch == '_' {
                    i += ch.len_utf8();
                } else {
                    break;
                }
            }
            let ident = &line[start..i];
            let kind = if matches!(ident, "true" | "false" | "null") {
                TokKind::Kw
            } else {
                TokKind::Plain
            };
            out.push((ident.to_string(), kind));
            continue;
        }

        // Fallback char
        let start = i;
        i += first_ch.len_utf8();
        out.push((line[start..i].to_string(), TokKind::Plain));
    }
    out
}

fn is_xml_tag_start(line: &str, lt_idx: usize) -> bool {
    let Some(next_ch) = line[lt_idx + 1..].chars().next() else {
        return false;
    };
    next_ch.is_alphabetic() || matches!(next_ch, '/' | '?' | '!' | '_' | ':')
}

fn find_xml_tag_end(line: &str, start: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut j = start + 1;
    let mut quote: Option<u8> = None;
    while j < bytes.len() {
        let b = bytes[j];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(j);
        }
        j += 1;
    }
    None
}

/// Precompute for each line whether it starts inside an open multi-line XML `<!-- ... -->` comment.
/// Properly respects quoted attribute values (`"..."`, `'...'`) and `<![CDATA[...]]>` blocks.
pub fn compute_xml_comment_starts(lines: &[&str]) -> Vec<bool> {
    let mut out = Vec::with_capacity(lines.len());
    let mut in_comment = false;
    let mut in_cdata = false;
    let mut in_tag = false;
    let mut tag_quote: Option<u8> = None;

    for line in lines {
        out.push(in_comment);
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if in_comment {
                if let Some(end) = line[i..].find("-->") {
                    in_comment = false;
                    i += end + 3;
                } else {
                    break;
                }
            } else if in_cdata {
                if let Some(end) = line[i..].find("]]>") {
                    in_cdata = false;
                    i += end + 3;
                } else {
                    break;
                }
            } else if in_tag {
                let b = bytes[i];
                if let Some(q) = tag_quote {
                    if b == q {
                        tag_quote = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    tag_quote = Some(b);
                } else if b == b'>' {
                    in_tag = false;
                }
                i += 1;
            } else if line[i..].starts_with("<!--") {
                in_comment = true;
                i += 4;
            } else if line[i..].starts_with("<![CDATA[") {
                in_cdata = true;
                i += 9;
            } else if bytes[i] == b'<' && is_xml_tag_start(line, i) {
                in_tag = true;
                i += 1;
            } else {
                let ch = line[i..].chars().next().unwrap();
                i += ch.len_utf8();
            }
        }
    }
    out
}

fn tokenize_xml_line_with_state(line: &str, starts_in_comment: bool) -> Vec<(String, TokKind)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut in_comment = starts_in_comment;

    while i < bytes.len() {
        if in_comment {
            if let Some(end) = line[i..].find("-->") {
                out.push((line[i..i + end + 3].to_string(), TokKind::Comment));
                i += end + 3;
                in_comment = false;
            } else {
                out.push((line[i..].to_string(), TokKind::Comment));
                break;
            }
            continue;
        }
        if line[i..].starts_with("<!--") {
            if let Some(end) = line[i + 4..].find("-->") {
                out.push((line[i..i + 7 + end].to_string(), TokKind::Comment));
                i += 7 + end;
            } else {
                out.push((line[i..].to_string(), TokKind::Comment));
                break;
            }
            continue;
        }
        if line[i..].starts_with("<![CDATA[") {
            if let Some(end) = line[i + 9..].find("]]>") {
                out.push((line[i..i + 12 + end].to_string(), TokKind::Str));
                i += 12 + end;
            } else {
                out.push((line[i..].to_string(), TokKind::Str));
                break;
            }
            continue;
        }
        if bytes[i] == b'<' {
            let start = i;
            if is_xml_tag_start(line, start)
                && let Some(end_idx) = find_xml_tag_end(line, start)
            {
                let tag_slice = &line[start..=end_idx];
                if let Some(sp) = tag_slice.find(|c: char| c.is_ascii_whitespace()) {
                    out.push((tag_slice[..sp].to_string(), TokKind::Tag));
                    let close_len = if (tag_slice.ends_with("/>") || tag_slice.ends_with("?>"))
                        && tag_slice.len() - 2 >= sp
                    {
                        2
                    } else {
                        1
                    };
                    let rest = &tag_slice[sp..tag_slice.len() - close_len];
                    // Highlight attribute values inside both double and single quotes
                    let mut ri = 0;
                    let rb = rest.as_bytes();
                    while ri < rb.len() {
                        if rb[ri] == b'"' || rb[ri] == b'\'' {
                            let q = rb[ri];
                            let qs = ri;
                            ri += 1;
                            while ri < rb.len() && rb[ri] != q {
                                ri += 1;
                            }
                            if ri < rb.len() {
                                ri += 1;
                            }
                            out.push((rest[qs..ri].to_string(), TokKind::Str));
                        } else {
                            let as_start = ri;
                            while ri < rb.len() && rb[ri] != b'"' && rb[ri] != b'\'' {
                                ri += 1;
                            }
                            out.push((rest[as_start..ri].to_string(), TokKind::Attr));
                        }
                    }
                    out.push((
                        tag_slice[tag_slice.len() - close_len..].to_string(),
                        TokKind::Tag,
                    ));
                } else {
                    out.push((tag_slice.to_string(), TokKind::Tag));
                }
                i = end_idx + 1;
                continue;
            } else {
                // Bare '<' or unclosed tag on this line — emit as plain text without hanging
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

fn tokenize_graphql_line(line: &str) -> Vec<(String, TokKind)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push((line[start..i].to_string(), TokKind::Plain));
            continue;
        }
        // `#` line comment
        if b == b'#' {
            out.push((line[i..].to_string(), TokKind::Comment));
            break;
        }
        // Triple-quoted or standard string
        if line[i..].starts_with("\"\"\"") {
            let start = i;
            if let Some(end) = line[i + 3..].find("\"\"\"") {
                i += 6 + end;
            } else {
                i = bytes.len();
            }
            out.push((line[start..i].to_string(), TokKind::Str));
            continue;
        }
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
            out.push((line[start..i].to_string(), TokKind::Str));
            continue;
        }
        // GraphQL variables (`$id`, `$input`)
        if b == b'$' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push((line[start..i].to_string(), TokKind::Attr));
            continue;
        }
        // GraphQL directives (`@include`, `@skip`)
        if b == b'@' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push((line[start..i].to_string(), TokKind::Tag));
            continue;
        }
        // Spread operator `...`
        if line[i..].starts_with("...") {
            out.push(("...".to_string(), TokKind::Punct));
            i += 3;
            continue;
        }
        // Punctuation
        if matches!(
            b,
            b'{' | b'}' | b'(' | b')' | b'[' | b']' | b':' | b',' | b'!' | b'=' | b'|' | b'&'
        ) {
            out.push(((b as char).to_string(), TokKind::Punct));
            i += 1;
            continue;
        }
        // Numbers
        if b.is_ascii_digit() || (b == b'-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit())
        {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric()
                    || matches!(bytes[i], b'.' | b'+' | b'-' | b'_'))
            {
                i += 1;
            }
            let tok = &line[start..i];
            let kind = if is_valid_json_number(tok) {
                TokKind::Num
            } else {
                TokKind::Plain
            };
            out.push((tok.to_string(), kind));
            continue;
        }
        // Keywords / field identifiers
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let ident = &line[start..i];
            let kind = if matches!(
                ident,
                "query"
                    | "mutation"
                    | "subscription"
                    | "fragment"
                    | "on"
                    | "true"
                    | "false"
                    | "null"
            ) {
                TokKind::Kw
            } else {
                let mut look = i;
                while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                    look += 1;
                }
                if look < bytes.len() && bytes[look] == b':' {
                    TokKind::Key
                } else {
                    TokKind::Plain
                }
            };
            out.push((ident.to_string(), kind));
            continue;
        }
        let ch = line[i..].chars().next().unwrap();
        let start = i;
        i += ch.len_utf8();
        out.push((line[start..i].to_string(), TokKind::Plain));
    }
    out
}

fn tokenize_script_line(line: &str) -> Vec<(String, TokKind)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push((line[start..i].to_string(), TokKind::Plain));
            continue;
        }
        // `//` line comment
        if line[i..].starts_with("//") {
            out.push((line[i..].to_string(), TokKind::Comment));
            break;
        }
        // `/* ... */` inline block comment
        if line[i..].starts_with("/*") {
            if let Some(end) = line[i + 2..].find("*/") {
                out.push((line[i..i + 4 + end].to_string(), TokKind::Comment));
                i += 4 + end;
            } else {
                out.push((line[i..].to_string(), TokKind::Comment));
                break;
            }
            continue;
        }
        // Quoted strings: `"..."`, `'...'`, or `` `...` ``
        if matches!(b, b'"' | b'\'' | b'`') {
            let quote = b;
            let start = i;
            i += 1;
            let mut escaped = false;
            while i < bytes.len() {
                if escaped {
                    escaped = false;
                } else if bytes[i] == b'\\' {
                    escaped = true;
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push((line[start..i].to_string(), TokKind::Str));
            continue;
        }
        // Numbers (integer, float, hex, scientific)
        if b.is_ascii_digit() {
            let start = i;
            if b == b'0' && i + 1 < bytes.len() && matches!(bytes[i + 1], b'x' | b'X') {
                i += 2;
                while i < bytes.len() && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
                    i += 1;
                }
                out.push((line[start..i].to_string(), TokKind::Num));
            } else {
                i += 1;
                let mut has_dot = false;
                while i < bytes.len() {
                    let c = bytes[i];
                    if c.is_ascii_digit() || c == b'_' {
                        i += 1;
                    } else if c == b'.'
                        && !has_dot
                        && i + 1 < bytes.len()
                        && bytes[i + 1].is_ascii_digit()
                    {
                        has_dot = true;
                        i += 1;
                    } else if matches!(c, b'e' | b'E') {
                        let mut k = i + 1;
                        if k < bytes.len() && matches!(bytes[k], b'+' | b'-') {
                            k += 1;
                        }
                        if k < bytes.len() && bytes[k].is_ascii_digit() {
                            i = k + 1;
                            while i < bytes.len() && bytes[i].is_ascii_digit() {
                                i += 1;
                            }
                        }
                        break;
                    } else {
                        break;
                    }
                }
                out.push((line[start..i].to_string(), TokKind::Num));
            }
            continue;
        }
        // Identifiers & keywords
        if b.is_ascii_alphabetic() || b == b'_' || b == b'$' {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$')
            {
                i += 1;
            }
            let ident = &line[start..i];
            let kind = if matches!(
                ident,
                "let"
                    | "const"
                    | "var"
                    | "fn"
                    | "function"
                    | "if"
                    | "else"
                    | "for"
                    | "while"
                    | "return"
                    | "true"
                    | "false"
                    | "null"
                    | "in"
                    | "break"
                    | "continue"
                    | "try"
                    | "catch"
                    | "throw"
                    | "new"
                    | "async"
                    | "await"
                    | "undefined"
            ) {
                TokKind::Kw
            } else {
                TokKind::Plain
            };
            out.push((ident.to_string(), kind));
            continue;
        }
        // Punctuation / operators
        if matches!(
            b,
            b'{' | b'}'
                | b'('
                | b')'
                | b'['
                | b']'
                | b';'
                | b','
                | b'.'
                | b':'
                | b'?'
                | b'='
                | b'+'
                | b'-'
                | b'*'
                | b'/'
                | b'%'
                | b'!'
                | b'&'
                | b'|'
                | b'<'
                | b'>'
                | b'^'
                | b'~'
        ) {
            out.push(((b as char).to_string(), TokKind::Punct));
            i += 1;
            continue;
        }
        let ch = line[i..].chars().next().unwrap();
        let start = i;
        i += ch.len_utf8();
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

/// Returns true only for East Asian Wide (CJK, Hangul, Kana, fullwidth) and wide Emoji codepoints.
/// Latin accented chars, Cyrillic, Greek, and narrow Unicode symbols stay at 1.0x mono advance.
fn is_wide_char(c: char) -> bool {
    let cp = c as u32;
    matches!(
        cp,
        0x1100..=0x115F
            | 0x231A..=0x231B
            | 0x2329..=0x232A
            | 0x23E9..=0x23EC
            | 0x23F0
            | 0x23F3
            | 0x25FD..=0x25FE
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267F
            | 0x2693
            | 0x26A1
            | 0x26AA..=0x26AB
            | 0x26BD..=0x26BE
            | 0x26C4..=0x26C5
            | 0x26CE
            | 0x26D4
            | 0x26EA
            | 0x26F2..=0x26F3
            | 0x26F5
            | 0x26FA
            | 0x26FD
            | 0x2705
            | 0x270A..=0x270B
            | 0x2728
            | 0x274C
            | 0x274E
            | 0x2753..=0x2755
            | 0x2757
            | 0x2795..=0x2797
            | 0x27B0
            | 0x27BF
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
            | 0x2E80..=0x2FDF
            | 0x2FF0..=0x303E
            | 0x3040..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0xA4CF
            | 0xA960..=0xA97C
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F004
            | 0x1F0CF
            | 0x1F170..=0x1F251
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

fn char_advance_px(c: char) -> f32 {
    if is_wide_char(c) {
        12.25
    } else {
        #[cfg(target_os = "macos")]
        {
            7.418 // Exact SF Mono (.AppleSystemUIFontMonospaced) advance at 12.0pt
        }
        #[cfg(not(target_os = "macos"))]
        {
            7.22
        }
    }
}

/// Estimate the rendered horizontal width in pixels of a single monospace code line.
pub fn estimate_code_line_px(line: &str, font_size: f32) -> f32 {
    let scale = (font_size / 12.0).max(0.5);
    line.chars()
        .fold(0.0_f32, |acc, c| acc + char_advance_px(c) * scale)
}

/// Estimate visual wrapped row count for a single code line at `wrap_width_px`,
/// mirroring `render_highlighted_line_with_wrap`'s fast-path and 64KB safety guard so
/// windowed virtualization keeps exact vertical scroll offsets on large wrapped responses.
pub fn wrapped_line_visual_rows(line: &str, wrap_width_px: Option<f32>, font_size: f32) -> usize {
    let Some(avail_w) = wrap_width_px else {
        return 1;
    };
    if avail_w <= 64.0 || line.is_empty() {
        return 1;
    }
    let upper_px = (line.len() as f32) * (font_size * 0.66);
    if upper_px <= avail_w - 8.0 {
        return 1;
    }
    if estimate_code_line_px(line, font_size) <= avail_w - 8.0 {
        return 1;
    }
    const MAX_WRAP_LINE_BYTES: usize = 64 * 1024;
    let slice = if line.len() > MAX_WRAP_LINE_BYTES {
        let mut cut = MAX_WRAP_LINE_BYTES;
        while cut > 0 && !line.is_char_boundary(cut) {
            cut -= 1;
        }
        &line[..cut]
    } else {
        line
    };
    wrap_code_line_segments(slice, avail_w, font_size)
        .0
        .len()
        .max(1)
}

/// Split a long code line into VS Code-style visual wrapped segments:
/// fills the entire available width of each visual line (preferring clean punctuation
/// breaks only in the trailing ~28% of the line) and aligns continuation lines to the
/// line's leading indentation instead of dropping values onto column 0.
///
/// Returns `(segments, hanging_indent_px)` where each segment is
/// `(char_start, char_end, byte_start, byte_end)`.
pub fn wrap_code_line_segments(
    line: &str,
    max_width_px: f32,
    font_size: f32,
) -> (Vec<(usize, usize, usize, usize)>, f32) {
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let total_chars = chars.len();
    let total_bytes = line.len();
    if total_chars == 0 || max_width_px <= 48.0 {
        return (vec![(0, total_chars, 0, total_bytes)], 0.0);
    }

    let scale = (font_size / 12.0).max(0.5);
    let mut indent_px = 0.0_f32;
    for &(_, ch) in &chars {
        if ch == ' ' || ch == '\t' {
            indent_px += if ch == '\t' {
                char_advance_px(' ') * 4.0 * scale
            } else {
                char_advance_px(' ') * scale
            };
        } else {
            break;
        }
    }
    let hanging_indent_px = indent_px.min(max_width_px * 0.35);
    let usable_first = (max_width_px - 8.0).max(40.0);
    let usable_cont = (max_width_px - hanging_indent_px - 8.0).max(40.0);

    let mut segments = Vec::new();
    let mut seg_start = 0usize;
    while seg_start < total_chars {
        let budget = if segments.is_empty() {
            usable_first
        } else {
            usable_cont
        };
        let mut acc = 0.0_f32;
        let mut i = seg_start;
        let mut soft_break: Option<usize> = None;
        while i < total_chars {
            let ch = chars[i].1;
            let w = char_advance_px(ch) * scale;
            if i > seg_start && acc + w > budget {
                break;
            }
            acc += w;
            if acc >= budget * 0.72 && matches!(ch, ',' | ';' | '&' | '/' | '?' | ' ' | '-' | '_') {
                soft_break = Some(i + 1);
            }
            i += 1;
        }
        let seg_end = if i >= total_chars {
            total_chars
        } else if let Some(sb) = soft_break {
            if sb > seg_start && sb <= i { sb } else { i }
        } else {
            i.max(seg_start + 1)
        };
        let b_start = chars[seg_start].0;
        let b_end = if seg_end < total_chars {
            chars[seg_end].0
        } else {
            total_bytes
        };
        segments.push((seg_start, seg_end, b_start, b_end));
        seg_start = seg_end;
    }
    (segments, hanging_indent_px)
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
        let base_w = if is_wide_char(ch) {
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
    let is_word =
        |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '/' | '@' | '$');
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
                            serde_json::Value::Object(o) => {
                                ("object", format!("{{{} 字段}}", o.len()))
                            }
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

/// Bounded line-level highlight LRU cache keyed by `(line_hash, lang, is_dark, xml_in_comment, needle_hash)`.
/// Eliminates redundant tokenization and per-token allocations on unchanged visible code lines.
type HighlightCacheKey = (u64, u8, bool, bool, u64);
type HighlightCacheVal = Arc<Vec<(std::ops::Range<usize>, HighlightStyle)>>;

const MAX_HIGHLIGHT_CACHE_ENTRIES: usize = 4096;

static HIGHLIGHT_LRU: OnceLock<
    Mutex<std::collections::HashMap<HighlightCacheKey, HighlightCacheVal>>,
> = OnceLock::new();

fn hash_str_u64(s: &str) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn lang_code_u8(lang: &str) -> u8 {
    match lang {
        "json" => 1,
        "xml" | "html" => 2,
        "graphql" => 3,
        "script" | "rhai" | "js" => 4,
        _ => 0,
    }
}

/// Zero-copy slice-based JSON tokenizer returning `(Range<usize>, TokKind)` without allocating per-token `String`s.
pub fn tokenize_json_ranges(line: &str) -> Vec<(std::ops::Range<usize>, u8)> {
    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut out = Vec::with_capacity(16);
    let mut i = 0usize;
    while i < n {
        let b = bytes[i];
        if b == b' ' || b == b'\t' {
            let start = i;
            while i < n && (bytes[i] == b' ' || bytes[i] == b'\t') {
                i += 1;
            }
            out.push((start..i, 8)); // Plain
        } else if b == b'"' {
            let start = i;
            i += 1;
            while i < n {
                if bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let mut look = i;
            while look < n && (bytes[look] == b' ' || bytes[look] == b'\t') {
                look += 1;
            }
            let kind = if look < n && bytes[look] == b':' {
                0
            } else {
                1
            }; // Key vs Str
            out.push((start..i, kind));
        } else if b == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            out.push((i..n, 7)); // Comment
            break;
        } else if b == b'-' || b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < n
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'+' | b'-'))
            {
                i += 1;
            }
            let kind = if is_valid_json_number(&line[start..i]) {
                2
            } else {
                8
            };
            out.push((start..i, kind));
        } else if matches!(b, b'{' | b'}' | b'[' | b']' | b':' | b',') {
            out.push((i..i + 1, 4)); // Punct
            i += 1;
        } else if b.is_ascii_alphabetic() {
            let start = i;
            while i < n && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            let tok = &line[start..i];
            let kind = if matches!(tok, "true" | "false" | "null") {
                3
            } else {
                8
            };
            out.push((start..i, kind));
        } else {
            let ch_len = line[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            out.push((i..i + ch_len, 8));
            i += ch_len;
        }
    }
    out
}

/// Compute collapsible XML/HTML tag line ranges (`start_line -> end_line`) (#193).
#[allow(dead_code)]
pub fn compute_xml_fold_ranges(lines: &[String]) -> std::collections::HashMap<usize, usize> {
    let mut ranges = std::collections::HashMap::new();
    let mut stack: Vec<(String, usize)> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with("<!--") || t.starts_with("<?") || t.starts_with("<!") {
            continue;
        }
        if let Some(rest) = t.strip_prefix("</") {
            let tag = rest
                .split(['>', ' '])
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if let Some(pos) = stack.iter().rposition(|(open_t, _)| open_t == &tag) {
                let (_, start_line) = stack.remove(pos);
                if idx > start_line {
                    ranges.insert(start_line, idx);
                }
            }
        } else if let Some(rest) = t.strip_prefix('<')
            && !t.ends_with("/>")
            && !t.contains("</")
        {
            let tag = rest
                .split(['>', ' ', '\t'])
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !tag.is_empty() {
                stack.push((tag, idx));
            }
        }
    }
    ranges
}

/// Find matching bracket index for `{}` / `[]` / `()` at `cursor_byte` for bracket-pair highlighting (#183).
#[allow(dead_code)]
pub fn find_matching_bracket(text: &str, cursor_byte: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let b = *bytes.get(cursor_byte)?;
    let (open, close, forward) = match b {
        b'{' => (b'{', b'}', true),
        b'[' => (b'[', b']', true),
        b'(' => (b'(', b')', true),
        b'}' => (b'{', b'}', false),
        b']' => (b'[', b']', false),
        b')' => (b'(', b')', false),
        _ => return None,
    };
    let mut depth = 0i32;
    if forward {
        for (i, &ch) in bytes.iter().enumerate().skip(cursor_byte) {
            if ch == open {
                depth += 1;
            } else if ch == close {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
    } else {
        for i in (0..=cursor_byte).rev() {
            if bytes[i] == close {
                depth += 1;
            } else if bytes[i] == open {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
    }
    None
}

/// Compute multi-line block-comment start states (`/* ... */`) for JS/Rhai scripts (#182).
#[allow(dead_code)]
pub fn compute_script_line_states(lines: &[String]) -> Vec<bool> {
    let mut states = Vec::with_capacity(lines.len());
    let mut in_block = false;
    for line in lines {
        states.push(in_block);
        let bytes = line.as_bytes();
        let mut i = 0;
        while i + 1 < bytes.len() {
            if !in_block && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                in_block = true;
                i += 2;
            } else if in_block && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                in_block = false;
                i += 2;
            } else {
                i += 1;
            }
        }
    }
    states
}

/// Clip ultra-long single lines (>4096 chars, e.g. minified JSON / Base64) to a visible
/// character window so GPUI text shaping & syntax tokenization stay O(viewport) (#436).
pub fn clip_long_line_window(line: &str, start_col: usize, max_cols: usize) -> (&str, bool) {
    let cap = max_cols.max(64);
    let mut char_iter = line.char_indices();
    let start_byte = char_iter
        .nth(start_col)
        .map(|(b, _)| b)
        .unwrap_or(line.len());
    let rest = &line[start_byte..];
    if let Some((end_rel, _)) = rest.char_indices().nth(cap) {
        (&rest[..end_rel], true)
    } else {
        (rest, false)
    }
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
    render_highlighted_line_with_hit(
        line,
        lang,
        theme,
        search_needle,
        cursor_col,
        sel_cols,
        wrap,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_highlighted_line_with_hit(
    line: &str,
    lang: &str,
    theme: &AppTheme,
    search_needle: &str,
    cursor_col: Option<usize>,
    sel_cols: Option<(usize, usize)>,
    wrap: bool,
    hit_box: Option<LineHitBox>,
) -> AnyElement {
    render_highlighted_line_with_hit_state(
        line,
        lang,
        theme,
        search_needle,
        cursor_col,
        sel_cols,
        wrap,
        hit_box,
        false,
    )
}

/// Find all non-overlapping case-insensitive byte ranges of `needle` within `line`.
/// Guaranteed to return sorted, non-overlapping ranges aligned to valid UTF-8 char boundaries on `line`.
fn find_search_match_ranges(line: &str, needle: &str) -> Vec<std::ops::Range<usize>> {
    if needle.is_empty() || line.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    // Fast path for ASCII needles: UTF-8 continuation/leading bytes (>= 0x80) never match ASCII (< 0x80),
    // so byte-level ASCII case-insensitive matches always land on exact UTF-8 char boundaries.
    if needle.is_ascii() {
        let lb = line.as_bytes();
        let nb = needle.as_bytes();
        let nlen = nb.len();
        if nlen > lb.len() {
            return ranges;
        }
        let mut i = 0;
        while i + nlen <= lb.len() {
            if lb[i..i + nlen].eq_ignore_ascii_case(nb) {
                ranges.push(i..i + nlen);
                i += nlen;
            } else {
                i += 1;
            }
        }
        return ranges;
    }

    // Unicode-safe char-level matching preserving exact byte offsets on `line`
    let line_chars: Vec<(usize, char)> = line.char_indices().collect();
    let needle_chars: Vec<char> = needle.chars().collect();
    let n_chars = needle_chars.len();
    if n_chars == 0 || n_chars > line_chars.len() {
        return ranges;
    }
    let mut ci = 0;
    while ci + n_chars <= line_chars.len() {
        let all_match = (0..n_chars).all(|k| {
            let a = line_chars[ci + k].1;
            let b = needle_chars[k];
            a == b
                || (a.is_ascii() && b.is_ascii() && a.eq_ignore_ascii_case(&b))
                || a.to_lowercase().eq(b.to_lowercase())
        });
        if all_match {
            let start_b = line_chars[ci].0;
            let (last_b, last_ch) = line_chars[ci + n_chars - 1];
            let end_b = last_b + last_ch.len_utf8();
            ranges.push(start_b..end_b);
            ci += n_chars;
        } else {
            ci += 1;
        }
    }
    ranges
}

#[allow(clippy::too_many_arguments)]
pub fn render_highlighted_line_with_wrap(
    line: &str,
    lang: &str,
    theme: &AppTheme,
    search_needle: &str,
    cursor_col: Option<usize>,
    sel_cols: Option<(usize, usize)>,
    wrap_width_px: Option<f32>,
    font_size: f32,
    hit_box: Option<LineHitBox>,
    starts_in_comment: bool,
) -> AnyElement {
    let Some(avail_w) = wrap_width_px else {
        return render_highlighted_line_with_hit_state(
            line,
            lang,
            theme,
            search_needle,
            cursor_col,
            sel_cols,
            false,
            hit_box,
            starts_in_comment,
        );
    };
    if avail_w <= 64.0 || estimate_code_line_px(line, font_size) <= avail_w - 8.0 {
        return render_highlighted_line_with_hit_state(
            line,
            lang,
            theme,
            search_needle,
            cursor_col,
            sel_cols,
            false,
            hit_box,
            starts_in_comment,
        );
    }

    // Safety guard: never wrap/tokenize multi-megabyte minified single lines in the non-virtualized
    // segment path (avoids UI freezes on >64KB minified JSON/log lines).
    const MAX_WRAP_LINE_BYTES: usize = 64 * 1024;
    let effective_line: std::borrow::Cow<'_, str> = if line.len() > MAX_WRAP_LINE_BYTES {
        let mut cut = MAX_WRAP_LINE_BYTES;
        while cut > 0 && !line.is_char_boundary(cut) {
            cut -= 1;
        }
        std::borrow::Cow::Owned(format!(
            "{}  /* [WePost] 单行超长 ({} 字节)，已折叠预览以保护性能；请点击格式化或关闭软换行查看完整内容 */",
            &line[..cut],
            line.len()
        ))
    } else {
        std::borrow::Cow::Borrowed(line)
    };
    let line = effective_line.as_ref();

    let (segments, hanging_indent_px) = wrap_code_line_segments(line, avail_w, font_size);
    if segments.len() <= 1 {
        return render_highlighted_line_with_hit_state(
            line,
            lang,
            theme,
            search_needle,
            cursor_col,
            sel_cols,
            false,
            hit_box,
            starts_in_comment,
        );
    }

    let pal = syntax_palette(theme);
    let tokens = match lang {
        "json" => tokenize_json_line(line),
        "xml" | "html" => tokenize_xml_line_with_state(line, starts_in_comment),
        "graphql" | "gql" => tokenize_graphql_line(line),
        "js" | "javascript" | "rhai" => tokenize_script_line(line),
        _ => vec![(line.to_string(), TokKind::Plain)],
    };
    let search_ranges = find_search_match_ranges(line, search_needle);
    let matched = !search_ranges.is_empty();
    let mut match_row_bg = theme.status_warn;
    match_row_bg.a = if theme.is_dark { 0.12 } else { 0.10 };
    let mut search_span_bg = theme.status_warn;
    search_span_bg.a = if theme.is_dark { 0.42 } else { 0.36 };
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

    let mut full_highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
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
            TokKind::Comment => pal.comment,
            TokKind::Plain => pal.plain,
        };
        let font_style = if kind == TokKind::Comment {
            Some(gpui::FontStyle::Italic)
        } else {
            None
        };
        let overlaps_sel = has_sel && b_end > sel_b_lo && b_start < sel_b_hi;
        let overlaps_search = matched
            && search_ranges
                .iter()
                .any(|r| b_end > r.start && b_start < r.end);
        if !overlaps_sel && !overlaps_search {
            full_highlights.push((
                b_start..b_end,
                HighlightStyle {
                    color: Some(color),
                    font_style,
                    ..Default::default()
                },
            ));
            continue;
        }
        let mut cuts = vec![b_start, b_end];
        if overlaps_sel {
            cuts.push(sel_b_lo.clamp(b_start, b_end));
            cuts.push(sel_b_hi.clamp(b_start, b_end));
        }
        if overlaps_search {
            for r in &search_ranges {
                if r.end > b_start && r.start < b_end {
                    cuts.push(r.start.clamp(b_start, b_end));
                    cuts.push(r.end.clamp(b_start, b_end));
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            let (seg_lo, seg_hi) = (w[0], w[1]);
            if seg_lo >= seg_hi {
                continue;
            }
            let background_color = if has_sel && seg_lo >= sel_b_lo && seg_hi <= sel_b_hi {
                Some(sel_bg)
            } else if matched
                && search_ranges
                    .iter()
                    .any(|r| seg_lo >= r.start && seg_hi <= r.end)
            {
                Some(search_span_bg)
            } else {
                None
            };
            full_highlights.push((
                seg_lo..seg_hi,
                HighlightStyle {
                    color: Some(color),
                    font_style,
                    background_color,
                    ..Default::default()
                },
            ));
        }
    }

    let seg_count = segments.len();
    let total_chars = line.chars().count();
    let line_full_arc: Arc<str> = Arc::from(line);
    let mut rows: Vec<AnyElement> = Vec::with_capacity(seg_count);
    let mut hl_cursor = 0usize;

    for (seg_idx, (c_start, c_end, b_start, b_end)) in segments.into_iter().enumerate() {
        let seg_text = &line[b_start..b_end];
        let mut seg_hl: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
        // Monotonic cursor keeps highlight slicing O(Segments + Tokens) instead of O(Segments * Tokens)
        while hl_cursor < full_highlights.len() && full_highlights[hl_cursor].0.end <= b_start {
            hl_cursor += 1;
        }
        let mut scan = hl_cursor;
        while scan < full_highlights.len() && full_highlights[scan].0.start < b_end {
            let (ref r, style) = full_highlights[scan];
            let lo = r.start.max(b_start);
            let hi = r.end.min(b_end);
            if lo < hi {
                seg_hl.push(((lo - b_start)..(hi - b_start), style));
            }
            scan += 1;
        }
        let styled = if seg_text.is_empty() {
            StyledText::new(SharedString::from(" "))
        } else {
            StyledText::new(SharedString::from(seg_text.to_string())).with_highlights(seg_hl)
        };

        let is_last = seg_idx + 1 == seg_count;
        let seg_caret_col = cursor_col.and_then(|col| {
            if (col >= c_start && col < c_end) || (is_last && col == total_chars) {
                Some(col.saturating_sub(c_start))
            } else {
                None
            }
        });

        let seg_probe: Option<AnyElement> = hit_box.clone().map(|hb| {
            let seg_owned = seg_text.to_string();
            let line_full = Arc::clone(&line_full_arc);
            canvas(
                move |bounds, window, _| {
                    let style = window.text_style();
                    let fs = style.font_size.to_pixels(window.rem_size());
                    let lh = style.line_height_in_pixels(window.rem_size());
                    let run = style.to_run(seg_owned.len());
                    let shaped = window.text_system().shape_line(
                        SharedString::from(seg_owned.clone()),
                        fs,
                        &[run],
                        None,
                    );
                    if let Ok(mut g) = hb.inner.lock() {
                        let data = g.get_or_insert_with(|| LineHitData {
                            origin: bounds.origin,
                            line_height: lh,
                            text: Arc::clone(&line_full),
                            wrapped: None,
                            shaped: None,
                            segments: Vec::new(),
                        });
                        if seg_idx == 0 {
                            data.origin = bounds.origin;
                            data.line_height = lh;
                            data.text = Arc::clone(&line_full);
                            data.segments.clear();
                        }
                        data.segments.push(SegmentHitData {
                            origin: bounds.origin,
                            char_start: c_start,
                            text: seg_owned.clone(),
                            shaped,
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .into_any_element()
        });

        let seg_caret: Option<AnyElement> = seg_caret_col.map(|col| {
            let caret_color = theme.accent;
            let seg_owned = seg_text.to_string();
            let byte_idx = char_to_byte_idx(&seg_owned, col);
            div()
                .absolute()
                .inset_0()
                .child(
                    canvas(
                        move |_bounds, window, _| {
                            let style = window.text_style();
                            let lh = style.line_height_in_pixels(window.rem_size());
                            if seg_owned.is_empty() {
                                return (Point::new(px(0.0), px(0.0)), lh);
                            }
                            let fs = style.font_size.to_pixels(window.rem_size());
                            let run = style.to_run(seg_owned.len());
                            let shaped = window.text_system().shape_line(
                                SharedString::from(seg_owned.clone()),
                                fs,
                                &[run],
                                None,
                            );
                            (Point::new(shaped.x_for_index(byte_idx), px(0.0)), lh)
                        },
                        move |bounds, (pos, lh), window, _| {
                            let caret_h = px(15.0).min(lh);
                            let top_pad = ((lh - caret_h) * 0.5).max(px(0.0));
                            let origin = Point::new(
                                bounds.origin.x + pos.x - px(0.75),
                                bounds.origin.y + pos.y + top_pad,
                            );
                            let caret_bounds = Bounds::new(origin, Size::new(px(1.5), caret_h));
                            set_last_caret_bounds(caret_bounds);
                            let mut quad = fill(caret_bounds, caret_color);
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
                .into_any_element()
        });

        rows.push(
            div()
                .when(seg_idx > 0 && hanging_indent_px > 0.5, |d| {
                    d.pl(px(hanging_indent_px))
                })
                .child(
                    div()
                        .relative()
                        .whitespace_nowrap()
                        .children(seg_probe)
                        .child(styled)
                        .children(seg_caret),
                )
                .into_any_element(),
        );
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .when(matched, |d| d.bg(match_row_bg).rounded(px(3.0)))
        .children(rows)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub fn render_highlighted_line_with_hit_state(
    line: &str,
    lang: &str,
    theme: &AppTheme,
    search_needle: &str,
    cursor_col: Option<usize>,
    sel_cols: Option<(usize, usize)>,
    wrap: bool,
    hit_box: Option<LineHitBox>,
    starts_in_comment: bool,
) -> AnyElement {
    let pal = syntax_palette(theme);
    let tokens = match lang {
        "json" => tokenize_json_line(line),
        "xml" | "html" => tokenize_xml_line_with_state(line, starts_in_comment),
        "graphql" | "gql" => tokenize_graphql_line(line),
        "js" | "javascript" | "rhai" => tokenize_script_line(line),
        _ => vec![(line.to_string(), TokKind::Plain)],
    };

    let search_ranges = find_search_match_ranges(line, search_needle);
    let matched = !search_ranges.is_empty();
    let mut match_row_bg = theme.status_warn;
    match_row_bg.a = if theme.is_dark { 0.12 } else { 0.10 };
    let mut search_span_bg = theme.status_warn;
    search_span_bg.a = if theme.is_dark { 0.42 } else { 0.36 };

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

    let cache_key: Option<HighlightCacheKey> = if !has_sel {
        Some((
            hash_str_u64(line),
            lang_code_u8(lang),
            theme.is_dark,
            starts_in_comment,
            hash_str_u64(search_needle),
        ))
    } else {
        None
    };

    let cached_highlights: Option<HighlightCacheVal> = cache_key.and_then(|k| {
        HIGHLIGHT_LRU
            .get_or_init(|| Mutex::new(std::collections::HashMap::with_capacity(512)))
            .lock()
            .ok()
            .and_then(|g| g.get(&k).cloned())
    });

    let highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = if let Some(hit) =
        cached_highlights
    {
        (*hit).clone()
    } else {
        let mut computed: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
        if lang == "json" {
            for (range, kind_code) in tokenize_json_ranges(line) {
                let b_start = range.start;
                let b_end = range.end.min(line.len());
                if b_start >= b_end {
                    continue;
                }
                let color = match kind_code {
                    0 => pal.key,
                    1 => pal.string,
                    2 => pal.number,
                    3 => pal.keyword,
                    4 => pal.punct,
                    7 => pal.comment,
                    _ => pal.plain,
                };
                let font_style = if kind_code == 7 {
                    Some(gpui::FontStyle::Italic)
                } else {
                    None
                };
                let overlaps_sel = has_sel && b_end > sel_b_lo && b_start < sel_b_hi;
                let overlaps_search = matched
                    && search_ranges
                        .iter()
                        .any(|r| b_end > r.start && b_start < r.end);
                if !overlaps_sel && !overlaps_search {
                    computed.push((
                        b_start..b_end,
                        HighlightStyle {
                            color: Some(color),
                            font_style,
                            ..Default::default()
                        },
                    ));
                    continue;
                }
                let mut pts = Vec::with_capacity(8);
                pts.push(b_start);
                pts.push(b_end);
                if overlaps_sel {
                    pts.push(sel_b_lo.clamp(b_start, b_end));
                    pts.push(sel_b_hi.clamp(b_start, b_end));
                }
                if overlaps_search {
                    for r in &search_ranges {
                        if b_end > r.start && b_start < r.end {
                            pts.push(r.start.clamp(b_start, b_end));
                            pts.push(r.end.clamp(b_start, b_end));
                        }
                    }
                }
                pts.sort_unstable();
                pts.dedup();
                for seg in pts.windows(2) {
                    let (seg_lo, seg_hi) = (seg[0], seg[1]);
                    if seg_lo >= seg_hi {
                        continue;
                    }
                    let background_color = if has_sel && seg_lo >= sel_b_lo && seg_hi <= sel_b_hi {
                        Some(sel_bg)
                    } else if matched
                        && search_ranges
                            .iter()
                            .any(|r| seg_lo >= r.start && seg_hi <= r.end)
                    {
                        Some(search_span_bg)
                    } else {
                        None
                    };
                    computed.push((
                        seg_lo..seg_hi,
                        HighlightStyle {
                            color: Some(color),
                            font_style,
                            background_color,
                            ..Default::default()
                        },
                    ));
                }
            }
        } else {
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
                    TokKind::Comment => pal.comment,
                    TokKind::Plain => pal.plain,
                };
                let font_style = if kind == TokKind::Comment {
                    Some(gpui::FontStyle::Italic)
                } else {
                    None
                };

                let overlaps_sel = has_sel && b_end > sel_b_lo && b_start < sel_b_hi;
                let overlaps_search = matched
                    && search_ranges
                        .iter()
                        .any(|r| b_end > r.start && b_start < r.end);

                if !overlaps_sel && !overlaps_search {
                    computed.push((
                        b_start..b_end,
                        HighlightStyle {
                            color: Some(color),
                            font_style,
                            ..Default::default()
                        },
                    ));
                    continue;
                }

                let mut pts = Vec::with_capacity(8);
                pts.push(b_start);
                pts.push(b_end);
                if overlaps_sel {
                    pts.push(sel_b_lo.clamp(b_start, b_end));
                    pts.push(sel_b_hi.clamp(b_start, b_end));
                }
                if overlaps_search {
                    for r in &search_ranges {
                        if b_end > r.start && b_start < r.end {
                            pts.push(r.start.clamp(b_start, b_end));
                            pts.push(r.end.clamp(b_start, b_end));
                        }
                    }
                }
                pts.sort_unstable();
                pts.dedup();

                for seg in pts.windows(2) {
                    let seg_lo = seg[0];
                    let seg_hi = seg[1];
                    if seg_lo >= seg_hi {
                        continue;
                    }
                    let background_color = if has_sel && seg_lo >= sel_b_lo && seg_hi <= sel_b_hi {
                        Some(sel_bg)
                    } else if matched
                        && search_ranges
                            .iter()
                            .any(|r| seg_lo >= r.start && seg_hi <= r.end)
                    {
                        Some(search_span_bg)
                    } else {
                        None
                    };
                    computed.push((
                        seg_lo..seg_hi,
                        HighlightStyle {
                            color: Some(color),
                            font_style,
                            background_color,
                            ..Default::default()
                        },
                    ));
                }
            }
        }
        if let Some(k) = cache_key
            && let Ok(mut g) = HIGHLIGHT_LRU
                .get_or_init(|| Mutex::new(std::collections::HashMap::with_capacity(512)))
                .lock()
        {
            if g.len() >= MAX_HIGHLIGHT_CACHE_ENTRIES {
                g.clear();
            }
            g.insert(k, Arc::new(computed.clone()));
        }
        computed
    };

    let styled = if line.is_empty() {
        StyledText::new(SharedString::from(" "))
    } else {
        StyledText::new(SharedString::from(line.to_string())).with_highlights(highlights)
    };

    let caret_hit_box = hit_box.clone();
    let need_precise_shape = cursor_col.is_some() || has_sel;
    let hit_probe: Option<AnyElement> = hit_box.map(|hb| {
        let line_hit = line.to_string();
        canvas(
            move |bounds, window, _| {
                let style = window.text_style();
                let font_size = style.font_size.to_pixels(window.rem_size());
                let line_height = style.line_height_in_pixels(window.rem_size());
                // Only shape text on the active caret/selection line (#178); all other visible
                // code lines skip redundant per-frame `shape_line`/`shape_text` CPU work and
                // fall back to exact monospace advance hit-testing on click.
                let (wrapped, shaped) = if !need_precise_shape || line_hit.is_empty() {
                    (None, None)
                } else {
                    let run = style.to_run(line_hit.len());
                    if wrap && bounds.size.width > px(1.0) {
                        let w = window
                            .text_system()
                            .shape_text(
                                SharedString::from(line_hit.clone()),
                                font_size,
                                std::slice::from_ref(&run),
                                Some(bounds.size.width),
                                None,
                            )
                            .ok()
                            .and_then(|mut v| {
                                if v.is_empty() {
                                    None
                                } else {
                                    Some(v.remove(0))
                                }
                            });
                        if w.is_some() {
                            (w, None)
                        } else {
                            let s = window.text_system().shape_line(
                                SharedString::from(line_hit.clone()),
                                font_size,
                                &[run],
                                None,
                            );
                            (None, Some(s))
                        }
                    } else {
                        let s = window.text_system().shape_line(
                            SharedString::from(line_hit.clone()),
                            font_size,
                            &[run],
                            None,
                        );
                        (None, Some(s))
                    }
                };
                if let Ok(mut g) = hb.inner.lock() {
                    *g = Some(LineHitData {
                        origin: bounds.origin,
                        line_height,
                        text: Arc::from(line_hit.as_str()),
                        wrapped,
                        shaped,
                        segments: Vec::new(),
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    });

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
                            let line_height = style.line_height_in_pixels(window.rem_size());
                            if line_owned.is_empty() {
                                return (Point::new(px(0.0), px(0.0)), line_height);
                            }
                            // Reuse ShapedLine / WrappedLine computed by `hit_probe` earlier in this frame
                            // so lines are not shaped a 3rd time every frame.
                            if let Some(ref hb) = caret_hit_box
                                && let Ok(g) = hb.inner.lock()
                                && let Some(ref d) = *g
                                && d.text.as_ref() == line_owned.as_str()
                            {
                                if let Some(ref w) = d.wrapped
                                    && let Some(pos) = w.position_for_index(byte_idx, d.line_height)
                                {
                                    return (pos, d.line_height);
                                }
                                if let Some(ref s) = d.shaped {
                                    return (
                                        Point::new(s.x_for_index(byte_idx), px(0.0)),
                                        d.line_height,
                                    );
                                }
                            }
                            let font_size = style.font_size.to_pixels(window.rem_size());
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
                                && let Some(pos) = first.position_for_index(byte_idx, line_height)
                            {
                                return (pos, line_height);
                            }
                            let shaped = window.text_system().shape_line(
                                SharedString::from(line_owned.clone()),
                                font_size,
                                &[run],
                                None,
                            );
                            (
                                Point::new(shaped.x_for_index(byte_idx), px(0.0)),
                                line_height,
                            )
                        },
                        move |bounds, (pos, line_height), window, _| {
                            let caret_h = px(15.0).min(line_height);
                            let top_pad = ((line_height - caret_h) * 0.5).max(px(0.0));
                            let origin = Point::new(
                                bounds.origin.x + pos.x - px(0.75),
                                bounds.origin.y + pos.y + top_pad,
                            );
                            let caret_bounds = Bounds::new(origin, Size::new(px(1.5), caret_h));
                            set_last_caret_bounds(caret_bounds);
                            let mut quad = fill(caret_bounds, caret_color);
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
        .when(wrap, |d| d.min_w_0().w_full())
        .when(!wrap, |d| d.whitespace_nowrap())
        .when(matched, |d| d.bg(match_row_bg).rounded(px(3.0)))
        .children(hit_probe)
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
    } else if ct.contains("graphql") {
        "graphql"
    } else if ct.contains("javascript") {
        "js"
    } else {
        "text"
    }
}

/// Extract the leading JSON property key name from a pretty-printed JSON line (e.g. `  "agentid": 1001,` -> `Some("agentid")`).
/// Properly handles escaped quotes (`\"`) and backslashes inside keys.
pub fn extract_json_key(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('"')?;
    let bytes = rest.as_bytes();
    let mut i = 0;
    let mut escaped = false;
    let mut end = None;
    while i < bytes.len() {
        if escaped {
            escaped = false;
        } else if bytes[i] == b'\\' {
            escaped = true;
        } else if bytes[i] == b'"' {
            end = Some(i);
            break;
        }
        i += 1;
    }
    let end = end?;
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
                    if let Some(&(start, '{')) = stack.last() {
                        stack.pop();
                        if line_idx > start {
                            ranges.insert(start, line_idx);
                        }
                    }
                }
                ']' => {
                    if let Some(&(start, '[')) = stack.last() {
                        stack.pop();
                        if line_idx > start {
                            ranges.insert(start, line_idx);
                        }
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
    fn json_fold_ranges_ignore_mismatched_closers() {
        let lines: Vec<String> = vec![
            "{".into(),
            "  \"arr\": [".into(),
            "    }".into(), // mismatched closer must NOT pop '[' or '{'
            "  ]".into(),
            "}".into(),
        ];
        let ranges = compute_json_fold_ranges(&lines);
        assert_eq!(ranges.get(&1), Some(&3));
        assert_eq!(ranges.get(&0), Some(&4));
    }

    #[test]
    fn json_tokenizer_handles_utf8_and_types() {
        let toks = tokenize_json_line(r#"  "message": "中文测试", "ok": true, "code": 501"#);
        assert!(
            toks.iter()
                .any(|(t, k)| t == "\"message\"" && matches!(k, TokKind::Key))
        );
        assert!(
            toks.iter()
                .any(|(t, k)| t == "\"中文测试\"" && matches!(k, TokKind::Str))
        );
        assert!(
            toks.iter()
                .any(|(t, k)| t == "true" && matches!(k, TokKind::Kw))
        );
        assert!(
            toks.iter()
                .any(|(t, k)| t == "501" && matches!(k, TokKind::Num))
        );
    }

    #[test]
    fn json_tokenizer_enforces_keyword_word_boundaries_and_number_grammar() {
        let toks = tokenize_json_line("true_id false2 my_null true false null");
        assert!(
            toks.iter()
                .any(|(t, k)| t == "true_id" && *k == TokKind::Plain)
        );
        assert!(
            toks.iter()
                .any(|(t, k)| t == "false2" && *k == TokKind::Plain)
        );
        assert!(
            toks.iter()
                .any(|(t, k)| t == "my_null" && *k == TokKind::Plain)
        );
        assert!(toks.iter().any(|(t, k)| t == "true" && *k == TokKind::Kw));
        assert!(toks.iter().any(|(t, k)| t == "false" && *k == TokKind::Kw));
        assert!(toks.iter().any(|(t, k)| t == "null" && *k == TokKind::Kw));

        // Valid numbers
        assert!(is_valid_json_number("0"));
        assert!(is_valid_json_number("-42"));
        assert!(is_valid_json_number("3.1415"));
        assert!(is_valid_json_number("-0.5e+10"));
        assert!(is_valid_json_number("1E-3"));

        // Invalid numbers must NOT be highlighted as Num
        let bad = tokenize_json_line("- --1 1.2.3 1e 1e+ 1. 01 123abc");
        assert!(!bad.iter().any(|(_, k)| *k == TokKind::Num));
    }

    #[test]
    fn xml_tokenizer_handles_bare_lt_without_hanging() {
        let toks = tokenize_xml_line_with_state(
            r#"<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org">a < b"#,
            false,
        );
        let joined: String = toks.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            joined,
            r#"<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org">a < b"#
        );
    }

    #[test]
    fn xml_tokenizer_handles_cdata_single_quotes_and_gt_in_attrs() {
        let line = r#"<el expr="a > b" mode='c > d'><![CDATA[<raw><!-- x -->]]></el>"#;
        let toks = tokenize_xml_line_with_state(line, false);
        let joined: String = toks.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(joined, line);
        assert!(
            toks.iter()
                .any(|(t, k)| t == "\"a > b\"" && *k == TokKind::Str)
        );
        assert!(
            toks.iter()
                .any(|(t, k)| t == "'c > d'" && *k == TokKind::Str)
        );
        assert!(
            toks.iter()
                .any(|(t, k)| t == "<![CDATA[<raw><!-- x -->]]>" && *k == TokKind::Str)
        );
        assert!(!toks.iter().any(|(_, k)| *k == TokKind::Comment));
    }

    #[test]
    fn xml_comment_starts_respects_quoted_attrs_and_cdata() {
        let lines = vec![
            r#"<el title="<!-- not a comment" expr="a > b" note='<!-- also not'>"#,
            "<child><![CDATA[ <!-- fake comment ]]></child>",
            "<![CDATA[",
            "<!-- still inside cdata",
            "]]>",
            "<!-- real multiline",
            "inside comment",
            "end -->",
            "<after/>",
        ];
        let starts = compute_xml_comment_starts(&lines);
        assert_eq!(
            starts,
            vec![false, false, false, false, false, false, true, true, false]
        );
    }

    #[test]
    fn graphql_and_script_tokenizers_highlight_expected_tokens() {
        let gql = tokenize_graphql_line(
            r#"query GetUser($id: ID!) { user(id: $id) { name } } # comment"#,
        );
        assert!(gql.iter().any(|(t, k)| t == "query" && *k == TokKind::Kw));
        assert!(gql.iter().any(|(t, k)| t == "$id" && *k == TokKind::Attr));
        assert!(
            gql.iter()
                .any(|(t, k)| t == "# comment" && *k == TokKind::Comment)
        );

        let js = tokenize_script_line(r#"const count = 42; if (ok) { return "hi"; } // done"#);
        assert!(js.iter().any(|(t, k)| t == "const" && *k == TokKind::Kw));
        assert!(js.iter().any(|(t, k)| t == "42" && *k == TokKind::Num));
        assert!(js.iter().any(|(t, k)| t == "if" && *k == TokKind::Kw));
        assert!(js.iter().any(|(t, k)| t == "return" && *k == TokKind::Kw));
        assert!(js.iter().any(|(t, k)| t == "\"hi\"" && *k == TokKind::Str));
        assert!(
            js.iter()
                .any(|(t, k)| t == "// done" && *k == TokKind::Comment)
        );
    }

    #[test]
    fn extract_json_key_parses_property_lines_and_escaped_quotes() {
        assert_eq!(extract_json_key(r#"  "agentid": 1001,"#), Some("agentid"));
        assert_eq!(extract_json_key(r#"    "status" : "ok""#), Some("status"));
        assert_eq!(extract_json_key(r#"  "a\"b": 1,"#), Some(r#"a\"b"#));
        assert_eq!(
            extract_json_key(r#"  "dir\\path": "x""#),
            Some(r#"dir\\path"#)
        );
        assert_eq!(extract_json_key(r#"  "just a string element","#), None);
        assert_eq!(extract_json_key("  {"), None);
        assert_eq!(extract_json_key("  }"), None);
    }

    #[test]
    fn search_match_ranges_are_utf8_safe_and_accurate() {
        let line = "Hello 世界 HELLO Café";
        let ascii_hits = find_search_match_ranges(line, "hello");
        assert_eq!(ascii_hits.len(), 2);
        assert_eq!(&line[ascii_hits[0].clone()], "Hello");
        assert_eq!(&line[ascii_hits[1].clone()], "HELLO");

        let unicode_hits = find_search_match_ranges(line, "café");
        assert_eq!(unicode_hits.len(), 1);
        assert_eq!(&line[unicode_hits[0].clone()], "Café");

        // Must never panic on characters whose lowercase expands byte length (e.g. 'İ': 2B -> 3B)
        let turkish = "İstanbul İZMİR";
        let hits = find_search_match_ranges(turkish, "bul");
        assert_eq!(hits.len(), 1);
        assert_eq!(&turkish[hits[0].clone()], "bul");
        // Non-ASCII needle against Turkish dotted I must also stay UTF-8 safe
        let non_ascii_hits = find_search_match_ranges(turkish, "İZMİR");
        assert_eq!(non_ascii_hits.len(), 1);
        assert_eq!(&turkish[non_ascii_hits[0].clone()], "İZMİR");
        for r in hits.iter().chain(non_ascii_hits.iter()) {
            assert!(turkish.is_char_boundary(r.start));
            assert!(turkish.is_char_boundary(r.end));
        }
    }

    #[test]
    fn char_advance_distinguishes_narrow_unicode_from_wide_cjk_and_emoji() {
        let mono = char_advance_px('a');
        // Latin accented, Greek, Cyrillic, narrow symbols -> 1.0x mono advance
        assert_eq!(char_advance_px('é'), mono);
        assert_eq!(char_advance_px('ü'), mono);
        assert_eq!(char_advance_px('Ω'), mono);
        assert_eq!(char_advance_px('Д'), mono);
        assert_eq!(char_advance_px('→'), mono);
        assert_eq!(char_advance_px('—'), mono);

        // CJK, Kana, Hangul, Emoji -> wide advance
        assert!(char_advance_px('中') > mono * 1.4);
        assert!(char_advance_px('あ') > mono * 1.4);
        assert!(char_advance_px('カ') > mono * 1.4);
        assert!(char_advance_px('한') > mono * 1.4);
        assert!(char_advance_px('😀') > mono * 1.4);
    }

    #[test]
    fn hit_box_fallback_and_clear_caret_bounds_work() {
        let hb = LineHitBox::new();
        assert_eq!(
            hb.char_col_for_pos(Point::new(px(0.0), px(0.0)), 0.0, 12.0),
            0
        );
        // Unpainted fallback uses fallback_x
        let col = hb.char_col_for_pos(
            Point::new(px(0.0), px(0.0)),
            char_advance_px('a') * 5.0,
            12.0,
        );
        assert_eq!(col, 5);

        set_last_caret_bounds(Bounds::new(
            Point::new(px(10.0), px(20.0)),
            Size::new(px(1.5), px(15.0)),
        ));
        assert!(last_caret_bounds().is_some());
        clear_last_caret_bounds();
        assert!(last_caret_bounds().is_none());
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

    #[test]
    fn wrap_code_line_fills_first_line_and_keeps_hanging_indent() {
        let line = r#"    "multiCorpcode_e": "powerchinaTempCorp,testgff,djtest123TempCorp,test123,djcorptest123","#;
        let (segs, hang) = wrap_code_line_segments(line, 360.0, 12.0);
        assert!(segs.len() >= 2);
        // First line MUST include the key AND start of the value (not kick the whole value onto line 2!)
        let first_seg = &line[segs[0].2..segs[0].3];
        assert!(first_seg.contains("\"multiCorpcode_e\": \"powerchinaTempCorp"));
        // Hanging indent preserves the 4-space leading indentation
        assert!(hang > 20.0);
        // Rejoining all segments reproduces the exact original line losslessly
        let rejoined: String = segs.iter().map(|&(_, _, bs, be)| &line[bs..be]).collect();
        assert_eq!(rejoined, line);
    }

    #[test]
    fn wrapped_line_visual_rows_handles_short_cjk_and_huge_lines() {
        assert_eq!(wrapped_line_visual_rows("    \"id\": 1,", None, 12.0), 1);
        assert_eq!(
            wrapped_line_visual_rows("    \"id\": 1,", Some(320.0), 12.0),
            1
        );
        let cjk_cities = r#"    "cities": "北京/上海/广州/深圳/三亚/厦门/杭州/成都/重庆/武汉/西安/南京/苏州/青岛/大连/天津","#;
        let rows = wrapped_line_visual_rows(cjk_cities, Some(280.0), 12.0);
        assert!(
            rows >= 2,
            "long CJK city list must wrap into multiple visual rows, got {rows}"
        );
        // Huge >64KB line must stay bounded and never panic on UTF-8 boundaries
        let huge = "城市/".repeat(25_000);
        let huge_rows = wrapped_line_visual_rows(&huge, Some(320.0), 12.0);
        assert!(huge_rows > 10);
    }
}

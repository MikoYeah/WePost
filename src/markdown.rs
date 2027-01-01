use crate::theme::{AppTheme, FONT_MONO};
use gpui::{
    AnyElement, FontStyle, FontWeight, HighlightStyle, Hsla, SharedString, StrikethroughStyle,
    StyledText, UnderlineStyle, div, prelude::*, px,
};
use std::ops::Range;

#[derive(Debug, PartialEq, Eq)]
enum InlineSpan {
    Text(String),
    Bold(String),
    Italic(String),
    Strike(String),
    Code(String),
    Link { label: String, url: String },
}

fn find_closing_single_star(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut j = 0;
    while j < b.len() {
        if b[j] == b'*' {
            if j + 1 < b.len() && b[j + 1] == b'*' {
                j += 2;
                continue;
            }
            if j > 0 && !b[j - 1].is_ascii_whitespace() {
                return Some(j);
            }
        }
        j += 1;
    }
    None
}

fn parse_inline(line: &str) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut start = 0;

    while i < bytes.len() {
        // Inline `code`
        if bytes[i] == b'`'
            && let Some(end_rel) = line[i + 1..].find('`')
        {
            if i > start {
                spans.push(InlineSpan::Text(line[start..i].to_string()));
            }
            spans.push(InlineSpan::Code(line[i + 1..i + 1 + end_rel].to_string()));
            i += 1 + end_rel + 1;
            start = i;
            continue;
        }
        // Inline **bold**
        if line[i..].starts_with("**")
            && let Some(end_rel) = line[i + 2..].find("**")
            && end_rel > 0
        {
            if i > start {
                spans.push(InlineSpan::Text(line[start..i].to_string()));
            }
            spans.push(InlineSpan::Bold(line[i + 2..i + 2 + end_rel].to_string()));
            i += 2 + end_rel + 2;
            start = i;
            continue;
        }
        // Inline ~~strikethrough~~
        if line[i..].starts_with("~~")
            && let Some(end_rel) = line[i + 2..].find("~~")
            && end_rel > 0
        {
            if i > start {
                spans.push(InlineSpan::Text(line[start..i].to_string()));
            }
            spans.push(InlineSpan::Strike(line[i + 2..i + 2 + end_rel].to_string()));
            i += 2 + end_rel + 2;
            start = i;
            continue;
        }
        // Inline *italic* (avoid matching standalone `* ` or `2 * 3 * 4`)
        if bytes[i] == b'*'
            && !line[i..].starts_with("**")
            && i + 1 < bytes.len()
            && !bytes[i + 1].is_ascii_whitespace()
            && let Some(end_rel) = find_closing_single_star(&line[i + 1..])
        {
            if i > start {
                spans.push(InlineSpan::Text(line[start..i].to_string()));
            }
            spans.push(InlineSpan::Italic(line[i + 1..i + 1 + end_rel].to_string()));
            i += 1 + end_rel + 1;
            start = i;
            continue;
        }
        // WikiLink: [[target]] or [[target|alias]]
        if i + 3 < bytes.len()
            && bytes[i] == b'['
            && bytes[i + 1] == b'['
            && let Some(close_rel) = line[i + 2..].find("]]")
            && close_rel > 0
        {
            let inner = line[i + 2..i + 2 + close_rel].trim();
            if !inner.is_empty() {
                let display = inner
                    .split_once('|')
                    .map(|(_, alias)| alias.trim())
                    .filter(|a| !a.is_empty())
                    .unwrap_or(inner);
                if i > start {
                    spans.push(InlineSpan::Text(line[start..i].to_string()));
                }
                spans.push(InlineSpan::Link {
                    label: display.to_string(),
                    url: String::new(),
                });
                i = i + 2 + close_rel + 2;
                start = i;
                continue;
            }
        }
        // Inline [label](url)
        if bytes[i] == b'['
            && let Some(close_bracket_rel) = line[i + 1..].find("](")
        {
            let label = &line[i + 1..i + 1 + close_bracket_rel];
            let url_start = i + 1 + close_bracket_rel + 2;
            let mut depth = 0usize;
            let mut close_paren = None;
            for (rel, ch) in line[url_start..].char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        if depth == 0 {
                            close_paren = Some(rel);
                            break;
                        }
                        depth -= 1;
                    }
                    _ => {}
                }
            }
            if let Some(close_paren_rel) = close_paren
                && !label.is_empty()
                && close_paren_rel > 0
            {
                let url = &line[url_start..url_start + close_paren_rel];
                if i > start {
                    spans.push(InlineSpan::Text(line[start..i].to_string()));
                }
                spans.push(InlineSpan::Link {
                    label: label.to_string(),
                    url: url.to_string(),
                });
                i = url_start + close_paren_rel + 1;
                start = i;
                continue;
            }
        }

        let ch = line[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    if start < line.len() {
        spans.push(InlineSpan::Text(line[start..].to_string()));
    }
    spans
}

/// Clamp any byte offset safely down to a UTF-8 character boundary within `0..=text.len()`.
pub fn clamp_char_boundary(text: &str, mut idx: usize) -> usize {
    if idx >= text.len() {
        return text.len();
    }
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// Compute double-click word selection bounds (in UTF-8 byte indices) around `byte_idx`.
pub fn word_byte_bounds_at(text: &str, byte_idx: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let pos = clamp_char_boundary(text, byte_idx);
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    if chars.is_empty() {
        return 0..0;
    }
    let mut ci = chars
        .iter()
        .position(|(b, _)| *b >= pos)
        .unwrap_or(chars.len() - 1);
    if ci > 0 && chars[ci].0 > pos {
        ci -= 1;
    }
    let cls = |c: char| -> u8 {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            1
        } else if c.is_whitespace() {
            2
        } else if c as u32 >= 0x4E00 && c as u32 <= 0x9FFF {
            3
        } else {
            4
        }
    };
    let target = cls(chars[ci].1);
    let mut start_ci = ci;
    while start_ci > 0 && cls(chars[start_ci - 1].1) == target {
        start_ci -= 1;
    }
    let mut end_ci = ci + 1;
    while end_ci < chars.len() && cls(chars[end_ci].1) == target {
        end_ci += 1;
    }
    let start_b = chars[start_ci].0;
    let end_b = if end_ci < chars.len() {
        chars[end_ci].0
    } else {
        text.len()
    };
    start_b..end_b
}

/// Build continuous plain text + sorted non-overlapping `HighlightStyle` runs + monospace overrides
/// for inline Markdown (`**bold**`, `*italic*`, `~~strike~~`, `` `code` ``, `[label](url)`).
/// Using native `StyledText` guarantees natural inline line-wrapping with zero orphan punctuation!
pub fn build_inline_styled_parts(
    line: &str,
    theme: &AppTheme,
) -> (
    String,
    Vec<(Range<usize>, HighlightStyle)>,
    Vec<(Range<usize>, SharedString)>,
) {
    let spans = parse_inline(line);
    let mut text = String::with_capacity(line.len());
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let mut font_overrides: Vec<(Range<usize>, SharedString)> = Vec::new();

    let mut code_bg = if theme.is_dark {
        theme.bg_elevated
    } else {
        theme.bg_subtle
    };
    code_bg.a = if theme.is_dark { 0.50 } else { 0.40 };
    let code_fg = theme.text_primary;

    for span in spans {
        let start = text.len();
        match span {
            InlineSpan::Text(t) => {
                text.push_str(&t);
            }
            InlineSpan::Bold(t) => {
                text.push_str(&t);
                let end = text.len();
                if end > start {
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            color: Some(theme.text_primary),
                            font_weight: Some(FontWeight::SEMIBOLD),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Italic(t) => {
                text.push_str(&t);
                let end = text.len();
                if end > start {
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            font_style: Some(FontStyle::Italic),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Strike(t) => {
                text.push_str(&t);
                let end = text.len();
                if end > start {
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            color: Some(theme.text_muted),
                            strikethrough: Some(StrikethroughStyle {
                                thickness: px(1.0),
                                color: Some(theme.text_muted),
                            }),
                            ..Default::default()
                        },
                    ));
                }
            }
            InlineSpan::Code(c) => {
                text.push_str(&c);
                let end = text.len();
                if end > start {
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            color: Some(code_fg),
                            background_color: Some(code_bg),
                            font_weight: Some(FontWeight::MEDIUM),
                            ..Default::default()
                        },
                    ));
                    font_overrides.push((start..end, SharedString::from(FONT_MONO)));
                }
            }
            InlineSpan::Link { label, url } => {
                text.push_str(&label);
                let end = text.len();
                if end > start {
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            color: Some(theme.accent),
                            underline: Some(UnderlineStyle {
                                thickness: px(1.0),
                                color: Some(theme.accent),
                                wavy: false,
                            }),
                            ..Default::default()
                        },
                    ));
                }
                if !url.is_empty() && !label.contains(&url) {
                    let hint_start = text.len();
                    text.push_str(" (");
                    text.push_str(&url);
                    text.push(')');
                    let hint_end = text.len();
                    highlights.push((
                        hint_start..hint_end,
                        HighlightStyle {
                            color: Some(theme.text_muted),
                            ..Default::default()
                        },
                    ));
                }
            }
        }
    }

    (text, highlights, font_overrides)
}

/// Overlay a character-accurate selection highlight onto existing sorted, non-overlapping highlights,
/// producing strictly sorted, non-overlapping UTF-8-safe ranges suitable for `StyledText::with_highlights`.
pub fn merge_selection_highlight(
    text: &str,
    base: &[(Range<usize>, HighlightStyle)],
    sel: Option<Range<usize>>,
    sel_bg: Hsla,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let Some(raw_sel) = sel else {
        return base.to_vec();
    };
    let s = clamp_char_boundary(text, raw_sel.start.min(raw_sel.end));
    let e = clamp_char_boundary(text, raw_sel.start.max(raw_sel.end));
    if s >= e {
        return base.to_vec();
    }

    let mut cuts: Vec<usize> = Vec::with_capacity(base.len() * 2 + 4);
    cuts.push(0);
    cuts.push(text.len());
    cuts.push(s);
    cuts.push(e);
    for (r, _) in base {
        let rs = clamp_char_boundary(text, r.start);
        let re = clamp_char_boundary(text, r.end);
        if rs < re {
            cuts.push(rs);
            cuts.push(re);
        }
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut merged: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for pair in cuts.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if a >= b {
            continue;
        }
        let in_sel = a >= s && b <= e;
        let base_style = base
            .iter()
            .find(|(r, _)| r.start <= a && r.end >= b)
            .map(|(_, st)| *st);
        match (base_style, in_sel) {
            (Some(mut st), true) => {
                st.background_color = Some(sel_bg);
                merged.push((a..b, st));
            }
            (None, true) => {
                merged.push((
                    a..b,
                    HighlightStyle {
                        background_color: Some(sel_bg),
                        ..Default::default()
                    },
                ));
            }
            (Some(st), false) => {
                merged.push((a..b, st));
            }
            (None, false) => {}
        }
    }
    merged
}

/// Build a native `StyledText` element with optional selection highlight overlay.
pub fn build_styled_text(
    text: &str,
    base_highlights: &[(Range<usize>, HighlightStyle)],
    font_overrides: &[(Range<usize>, SharedString)],
    sel: Option<Range<usize>>,
    sel_bg: Hsla,
) -> StyledText {
    if text.is_empty() {
        return StyledText::new(SharedString::from(" "));
    }
    let merged = merge_selection_highlight(text, base_highlights, sel, sel_bg);
    let mut st = StyledText::new(SharedString::from(text.to_string()));
    if !merged.is_empty() {
        st = st.with_highlights(merged);
    }
    if !font_overrides.is_empty() {
        st = st.with_font_family_overrides(font_overrides.iter().cloned());
    }
    st
}

pub fn render_inline_row(line: &str, theme: &AppTheme, font_size: f32) -> AnyElement {
    render_inline_row_with_style(
        line,
        theme,
        font_size,
        theme.text_secondary,
        FontWeight::NORMAL,
    )
}

pub fn render_inline_row_with_style(
    line: &str,
    theme: &AppTheme,
    font_size: f32,
    base_color: Hsla,
    base_weight: FontWeight,
) -> AnyElement {
    let (plain, highlights, font_overrides) = build_inline_styled_parts(line, theme);
    let st = build_styled_text(
        &plain,
        &highlights,
        &font_overrides,
        None,
        gpui::transparent_black(),
    );

    div()
        .w_full()
        .min_w_0()
        .text_size(px(font_size))
        .line_height(px(font_size * 1.68))
        .font_weight(base_weight)
        .text_color(base_color)
        .child(st)
        .into_any_element()
}

/// Structured Markdown block representation for rich selectable rendering (AI Stream View & Docs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownBlock {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph(String),
    Blockquote(String),
    Bullet {
        indent: usize,
        text: String,
    },
    Ordered {
        indent: usize,
        num: String,
        text: String,
    },
    Task {
        indent: usize,
        checked: bool,
        text: String,
    },
    CodeBlock {
        lang: String,
        code: String,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Rule,
}

fn leading_indent_level(raw: &str) -> usize {
    let mut spaces = 0usize;
    for ch in raw.chars() {
        match ch {
            ' ' => spaces += 1,
            '\t' => spaces += 2,
            _ => break,
        }
    }
    (spaces / 2).min(4)
}

/// Parse Markdown source into clean structured blocks (handles headings, fenced code,
/// tables, nested lists, tasks, blockquotes, horizontal rules, and continuous paragraphs).
pub fn parse_markdown_blocks(source: &str) -> Vec<MarkdownBlock> {
    let mut blocks = Vec::new();
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let raw = lines[i];
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        let indent = leading_indent_level(raw);

        if trimmed.starts_with("```") {
            let lang = trimmed.trim_start_matches('`').trim().to_string();
            let (code, next_i) = collect_fenced_code(&lines, i + 1);
            i = next_i;
            blocks.push(MarkdownBlock::CodeBlock { lang, code });
            continue;
        }

        if trimmed.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1]) {
            let headers = split_table_cells(trimmed);
            let col_count = headers.len().max(1);
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim().contains('|') {
                rows.push(normalize_table_row(lines[i], col_count));
                i += 1;
            }
            blocks.push(MarkdownBlock::Table { headers, rows });
            continue;
        }

        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            blocks.push(MarkdownBlock::Rule);
            i += 1;
            continue;
        }

        if let Some((level, rest)) = parse_heading(trimmed) {
            blocks.push(MarkdownBlock::Heading {
                level,
                text: rest.to_string(),
            });
            i += 1;
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("> ") {
            blocks.push(MarkdownBlock::Blockquote(rest.trim().to_string()));
            i += 1;
            continue;
        }

        if let Some((checked, rest)) = parse_task_item(trimmed) {
            blocks.push(MarkdownBlock::Task {
                indent,
                checked,
                text: rest.to_string(),
            });
            i += 1;
            continue;
        }

        if let Some((num, rest)) = parse_ordered_list_item(trimmed) {
            blocks.push(MarkdownBlock::Ordered {
                indent,
                num: num.to_string(),
                text: rest.to_string(),
            });
            i += 1;
            continue;
        }

        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            blocks.push(MarkdownBlock::Bullet {
                indent,
                text: rest.to_string(),
            });
            i += 1;
            continue;
        }

        blocks.push(MarkdownBlock::Paragraph(trimmed.to_string()));
        i += 1;
    }

    blocks
}

/// Parse Markdown ATX heading H1..H6 (`# `..`###### `).
fn parse_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = trimmed[hashes..].strip_prefix(' ')?;
    Some((hashes as u8, rest.trim()))
}

/// Parse Markdown task list item (`- [x] `, `- [X] `, `- [ ] `, `* [x] `, `* [ ] `).
fn parse_task_item(trimmed: &str) -> Option<(bool, &str)> {
    let rest = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))?;
    if let Some(after) = rest
        .strip_prefix("[x] ")
        .or_else(|| rest.strip_prefix("[X] "))
    {
        return Some((true, after));
    }
    if let Some(after) = rest.strip_prefix("[ ] ") {
        return Some((false, after));
    }
    if rest == "[x]" || rest == "[X]" {
        return Some((true, ""));
    }
    if rest == "[ ]" {
        return Some((false, ""));
    }
    None
}

/// Parse Markdown ordered list item (`1. item`, `12. step`).
fn parse_ordered_list_item(trimmed: &str) -> Option<(&str, &str)> {
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let rest = trimmed[digits..].strip_prefix(". ")?;
    Some((&trimmed[..digits], rest))
}

fn is_table_separator(line: &str) -> bool {
    let t = line.trim();
    if !t.contains('|') || !t.contains('-') {
        return false;
    }
    if !t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
        return false;
    }
    let inner = t.trim_start_matches('|').trim_end_matches('|');
    let mut has_cell = false;
    for cell in inner.split('|') {
        let c = cell.trim();
        if c.is_empty() || !c.contains('-') {
            return false;
        }
        has_cell = true;
    }
    has_cell
}

fn split_table_cells(line: &str) -> Vec<String> {
    let mut t = line.trim();
    if let Some(rest) = t.strip_prefix('|') {
        t = rest;
    }
    if t.ends_with('|') {
        let before_pipe = &t[..t.len() - 1];
        let trailing_backslashes = before_pipe
            .bytes()
            .rev()
            .take_while(|&b| b == b'\\')
            .count();
        if trailing_backslashes % 2 == 0 {
            t = before_pipe;
        }
    }

    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = t.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'|') {
            chars.next();
            cur.push('|');
        } else if ch == '|' {
            cells.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

fn normalize_table_row(line: &str, col_count: usize) -> Vec<String> {
    let mut row = split_table_cells(line);
    row.resize(col_count.max(1), String::new());
    row
}

/// Reads a single cell value (0-indexed) from a Markdown table row line.
pub fn get_table_cell(line: &str, col_idx: usize) -> String {
    split_table_cells(line)
        .get(col_idx)
        .cloned()
        .unwrap_or_default()
}

/// Updates a single cell value (0-indexed) inside a Markdown table row line and re-serializes it cleanly.
pub fn set_table_cell(line: &str, col_idx: usize, new_val: &str, min_cols: usize) -> String {
    let mut cells = split_table_cells(line);
    let target_len = cells.len().max(col_idx + 1).max(min_cols).max(1);
    cells.resize(target_len, String::new());
    let sanitized = new_val.replace(['\r', '\n'], " ");
    cells[col_idx] = sanitized;
    let escaped: Vec<String> = cells.into_iter().map(|c| c.replace('|', "\\|")).collect();
    format!("| {} |", escaped.join(" | "))
}

/// Sets the alignment marker (`left` / `center` / `right`) for `col_idx` in a Markdown table separator line.
pub fn set_table_col_align(sep_line: &str, col_idx: usize, align: &str, min_cols: usize) -> String {
    let mut cells = split_table_cells(sep_line);
    let target_len = cells.len().max(col_idx + 1).max(min_cols).max(1);
    cells.resize(target_len, "---".to_string());
    cells[col_idx] = match align {
        "center" => ":---:".to_string(),
        "right" => "---:".to_string(),
        _ => ":---".to_string(),
    };
    format!("| {} |", cells.join(" | "))
}

/// Inserts a new column at `insert_at_col` (0-indexed) across every row of `[start_li..=end_li]`.
pub fn insert_table_column(
    lines: &mut [String],
    start_li: usize,
    end_li: usize,
    insert_at_col: usize,
) {
    if end_li >= lines.len() || start_li + 1 > end_li {
        return;
    }
    let col_count = split_table_cells(&lines[start_li]).len().max(1);
    let idx = insert_at_col.min(col_count);
    for (offset, line) in lines[start_li..=end_li].iter_mut().enumerate() {
        if offset == 1 {
            let mut cells = split_table_cells(line);
            cells.resize(col_count, "---".to_string());
            cells.insert(idx, ":---".to_string());
            *line = format!("| {} |", cells.join(" | "));
        } else {
            let mut cells = split_table_cells(line);
            cells.resize(col_count, String::new());
            cells.insert(
                idx,
                if offset == 0 {
                    format!("列{}", col_count + 1)
                } else {
                    String::new()
                },
            );
            let escaped: Vec<String> = cells.into_iter().map(|c| c.replace('|', "\\|")).collect();
            *line = format!("| {} |", escaped.join(" | "));
        }
    }
}

/// Deletes column `target_col` across `[start_li..=end_li]`. Keeps at least 1 column.
pub fn delete_table_column(
    lines: &mut [String],
    start_li: usize,
    end_li: usize,
    target_col: usize,
) -> bool {
    if end_li >= lines.len() || start_li + 1 > end_li {
        return false;
    }
    let col_count = split_table_cells(&lines[start_li]).len();
    if col_count <= 1 || target_col >= col_count {
        return false;
    }
    for (offset, line) in lines[start_li..=end_li].iter_mut().enumerate() {
        let mut cells = split_table_cells(line);
        cells.resize(
            col_count,
            if offset == 1 {
                "---".to_string()
            } else {
                String::new()
            },
        );
        cells.remove(target_col);
        if offset == 1 {
            *line = format!("| {} |", cells.join(" | "));
        } else {
            let escaped: Vec<String> = cells.into_iter().map(|c| c.replace('|', "\\|")).collect();
            *line = format!("| {} |", escaped.join(" | "));
        }
    }
    true
}

/// Deletes a body row `target_li` inside `[start_li..=end_li]` (protects header & separator).
pub fn delete_table_row(
    lines: &mut Vec<String>,
    start_li: usize,
    end_li: usize,
    target_li: usize,
) -> bool {
    if end_li >= lines.len() || target_li < start_li + 2 || target_li > end_li {
        return false;
    }
    lines.remove(target_li);
    true
}

/// Reads the alignment (`"left"` / `"center"` / `"right"`) for `col_idx` in a Markdown table separator line.
pub fn get_table_col_align(sep_line: &str, col_idx: usize) -> &'static str {
    let cells = split_table_cells(sep_line);
    let cell = cells.get(col_idx).map(String::as_str).unwrap_or("").trim();
    let l = cell.starts_with(':');
    let r = cell.ends_with(':');
    if l && r {
        "center"
    } else if r {
        "right"
    } else {
        "left"
    }
}

/// Resizes a Markdown table `[start_li..=end_li]` to `target_cols` columns × `target_rows` total rows
/// (including header; minimum 1 col × 2 rows), preserving existing cell contents.
pub fn resize_table_dimensions(
    lines: &mut Vec<String>,
    start_li: usize,
    end_li: usize,
    target_cols: usize,
    target_rows: usize,
) {
    if end_li >= lines.len() || start_li + 1 > end_li {
        return;
    }
    let cols = target_cols.max(1);
    let total_rows = target_rows.max(2); // header + at least 1 body row
    let target_body_rows = total_rows - 1;
    let cur_body_rows = end_li.saturating_sub(start_li + 1);

    // 1. Adjust row count first
    if target_body_rows > cur_body_rows {
        let cur_cols = split_table_cells(&lines[start_li]).len().max(1);
        let empty = format!("| {} |", vec![" "; cur_cols].join(" | "));
        for k in 0..(target_body_rows - cur_body_rows) {
            lines.insert((end_li + 1 + k).min(lines.len()), empty.clone());
        }
    } else if target_body_rows < cur_body_rows {
        let keep_end = start_li + 1 + target_body_rows;
        lines.drain((keep_end + 1)..=end_li);
    }
    let new_end = start_li + 1 + target_body_rows;

    // 2. Adjust column count across every row of the resized table
    for (offset, line) in lines[start_li..=new_end].iter_mut().enumerate() {
        let mut cells = split_table_cells(line);
        if offset == 1 {
            cells.resize(cols, ":---".to_string());
            *line = format!("| {} |", cells.join(" | "));
        } else {
            let old_len = cells.len();
            if cols > old_len {
                for c in old_len..cols {
                    cells.push(if offset == 0 {
                        format!("列{}", c + 1)
                    } else {
                        String::new()
                    });
                }
            } else {
                cells.truncate(cols);
            }
            let escaped: Vec<String> = cells.into_iter().map(|c| c.replace('|', "\\|")).collect();
            *line = format!("| {} |", escaped.join(" | "));
        }
    }
}

/// Extracts all `[[target]]` (or `[[target|alias]]` -> `target`) document cross-references
/// from a Markdown text fragment, ignoring inline code spans.
pub fn extract_doc_wikilinks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut in_code = false;
    while i < n {
        if bytes[i] == b'`' {
            in_code = !in_code;
            i += 1;
            continue;
        }
        if !in_code
            && i + 3 < n
            && bytes[i] == b'['
            && bytes[i + 1] == b'['
            && let Some(close_rel) = text[i + 2..].find("]]")
            && close_rel > 0
        {
            let inner = text[i + 2..i + 2 + close_rel].trim();
            let target = inner
                .split_once('|')
                .map(|(t, _)| t.trim())
                .unwrap_or(inner);
            if !target.is_empty() && !out.iter().any(|x| x == target) {
                out.push(target.to_string());
            }
            i = i + 2 + close_rel + 2;
            continue;
        }
        let ch = text[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    out
}

/// Extracts Markdown headings `(level 1..=3, title, start_char_offset)` outside fenced code blocks.
pub fn extract_markdown_headings(md: &str) -> Vec<(u8, String, usize)> {
    let mut out = Vec::new();
    let mut in_code = false;
    let mut offset = 0usize;
    for line in md.split('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_code = !in_code;
        } else if !in_code {
            let level = trimmed.bytes().take_while(|&b| b == b'#').count();
            if (1..=3).contains(&level) && trimmed.as_bytes().get(level) == Some(&b' ') {
                let title = trimmed[level + 1..].trim().to_string();
                if !title.is_empty() {
                    out.push((level as u8, title, offset));
                }
            }
        }
        offset += line.chars().count() + 1;
    }
    out
}

/// Strip raw inline Markdown syntax (backticks, bold/italic/strikethrough markers,
/// WikiLink brackets, and `[label](url)` links) so TOC outline titles render cleanly.
pub fn strip_markdown_inline_for_toc(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    while let Some(start) = s.find("[[") {
        let rest = &s[start + 2..];
        let Some(end_rel) = rest.find("]]") else {
            break;
        };
        let inner = &rest[..end_rel];
        let disp = inner
            .split_once('|')
            .map(|(_, alias)| alias.trim())
            .unwrap_or_else(|| inner.trim())
            .to_string();
        s.replace_range(start..start + 2 + end_rel + 2, &disp);
    }
    while let Some(lbr) = s.find('[') {
        let rest = &s[lbr + 1..];
        let Some(rbr) = rest.find("](") else {
            break;
        };
        let after_paren = &rest[rbr + 2..];
        let Some(rparen) = after_paren.find(')') else {
            break;
        };
        let label = rest[..rbr].to_string();
        s.replace_range(lbr..lbr + 1 + rbr + 2 + rparen + 1, &label);
    }
    s.replace(['`', '*', '~'], "")
        .replace("__", "")
        .trim()
        .to_string()
}

/// Detects a Markdown table starting at `start_idx` (header row + separator row + 0..N body rows).
/// Returns `(end_line_idx_inclusive, headers, normalized_body_rows)`.
pub fn detect_live_table_block(
    lines: &[String],
    start_idx: usize,
) -> Option<(usize, Vec<String>, Vec<Vec<String>>)> {
    let header_line = lines.get(start_idx)?.trim();
    if !header_line.contains('|') {
        return None;
    }
    let sep_line = lines.get(start_idx + 1)?;
    if !is_table_separator(sep_line) {
        return None;
    }
    let headers = split_table_cells(header_line);
    let col_count = headers.len().max(1);
    let mut end_idx = start_idx + 1;
    let mut rows = Vec::new();
    let mut i = start_idx + 2;
    while i < lines.len() && lines[i].trim().contains('|') {
        rows.push(normalize_table_row(&lines[i], col_count));
        end_idx = i;
        i += 1;
    }
    Some((end_idx, headers, rows))
}

fn render_heading_block(level: u8, text: &str, theme: &AppTheme, compact: bool) -> AnyElement {
    let (font_size, weight, color, with_border, mt, mb, pb) = match level {
        1 => (
            if compact { 16.0 } else { 15.5 },
            FontWeight::BOLD,
            theme.text_primary,
            true,
            4.0,
            if compact { 4.0 } else { 6.0 },
            if compact { 4.0 } else { 5.0 },
        ),
        2 => (
            if compact { 14.5 } else { 14.0 },
            FontWeight::SEMIBOLD,
            theme.text_primary,
            true,
            if compact { 8.0 } else { 12.0 },
            if compact { 3.0 } else { 4.0 },
            if compact { 3.0 } else { 4.0 },
        ),
        3 => (
            if compact { 13.5 } else { 13.0 },
            FontWeight::SEMIBOLD,
            theme.text_primary,
            false,
            if compact { 6.0 } else { 10.0 },
            if compact { 1.0 } else { 2.0 },
            0.0,
        ),
        4 => (
            12.5,
            FontWeight::SEMIBOLD,
            theme.text_primary,
            false,
            if compact { 5.0 } else { 8.0 },
            1.0,
            0.0,
        ),
        5 => (
            12.0,
            FontWeight::SEMIBOLD,
            theme.text_secondary,
            false,
            if compact { 4.0 } else { 6.0 },
            1.0,
            0.0,
        ),
        _ => (
            11.5,
            FontWeight::SEMIBOLD,
            theme.text_muted,
            false,
            if compact { 4.0 } else { 6.0 },
            1.0,
            0.0,
        ),
    };

    div()
        .w_full()
        .min_w_0()
        .mt(px(mt))
        .mb(px(mb))
        .when(pb > 0.0, |d| d.pb(px(pb)))
        .when(with_border, |d| {
            d.border_b_1().border_color(theme.border_hairline)
        })
        .child(render_inline_row_with_style(
            text, theme, font_size, color, weight,
        ))
        .into_any_element()
}

fn render_task_item_block(checked: bool, rest: &str, theme: &AppTheme) -> AnyElement {
    let checkbox = div()
        .mt(px(4.0))
        .w(px(14.0))
        .h(px(14.0))
        .rounded(px(3.5))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .text_size(px(10.0))
        .font_weight(FontWeight::BOLD)
        .when(checked, |d| {
            d.bg(theme.accent).text_color(theme.accent_fg).child("✓")
        })
        .when(!checked, |d| {
            d.border_1()
                .border_color(theme.border_subtle)
                .bg(theme.bg_input)
        });

    let content = if checked {
        div()
            .flex_1()
            .min_w_0()
            .line_through()
            .child(render_inline_row_with_style(
                rest,
                theme,
                12.5,
                theme.text_muted,
                FontWeight::NORMAL,
            ))
    } else {
        div()
            .flex_1()
            .min_w_0()
            .child(render_inline_row(rest, theme, 12.5))
    };

    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_start()
        .gap(px(8.0))
        .pl(px(4.0))
        .child(checkbox)
        .child(content)
        .into_any_element()
}

fn render_ordered_list_item_block(num: &str, rest: &str, theme: &AppTheme) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_start()
        .gap(px(6.0))
        .pl(px(4.0))
        .child(
            div()
                .min_w(px(18.0))
                .text_size(px(12.5))
                .line_height(px(12.5 * 1.65))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_muted)
                .flex_shrink_0()
                .child(format!("{num}.")),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(render_inline_row(rest, theme, 12.5)),
        )
        .into_any_element()
}

fn collect_fenced_code(lines: &[&str], start_after_fence: usize) -> (String, usize) {
    let mut i = start_after_fence;
    let mut code_lines = Vec::new();
    while i < lines.len() && !lines[i].trim().starts_with("```") {
        code_lines.push(lines[i]);
        i += 1;
    }
    if i < lines.len() {
        i += 1;
    }
    (code_lines.join("\n"), i)
}

#[allow(dead_code)]
pub fn render_markdown(source: &str, theme: &AppTheme) -> AnyElement {
    let mut blocks: Vec<AnyElement> = Vec::new();
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let raw = lines[i];
        let trimmed = raw.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block (never inject U+200B so copied code stays clean!)
        if trimmed.starts_with("```") {
            let lang = trimmed.trim_start_matches('`').trim();
            let (code_text, next_i) = collect_fenced_code(&lines, i + 1);
            i = next_i;
            blocks.push(
                div()
                    .w_full()
                    .min_w_0()
                    .my(px(4.0))
                    .rounded(px(7.0))
                    .bg(theme.bg_subtle)
                    .border_1()
                    .border_color(theme.border_hairline)
                    .overflow_hidden()
                    .when(!lang.is_empty(), |d| {
                        d.child(
                            div()
                                .px(px(10.0))
                                .py(px(3.0))
                                .border_b_1()
                                .border_color(theme.border_hairline)
                                .text_size(px(10.0))
                                .font_family(FONT_MONO)
                                .text_color(theme.text_muted)
                                .child(lang.to_string()),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .p(px(10.0))
                            .font_family(FONT_MONO)
                            .text_size(px(11.5))
                            .line_height(px(18.0))
                            .text_color(theme.text_primary)
                            .child(code_text),
                    )
                    .into_any_element(),
            );
            continue;
        }

        // Markdown table
        if trimmed.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1]) {
            let headers = split_table_cells(trimmed);
            let col_count = headers.len().max(1);
            i += 2;
            let mut rows_data: Vec<Vec<String>> = Vec::new();
            while i < lines.len() && lines[i].trim().contains('|') {
                rows_data.push(normalize_table_row(lines[i], col_count));
                i += 1;
            }
            let total_body_rows = rows_data.len();
            let tbl_border = theme.border_subtle;
            let mut zebra_bg = theme.bg_subtle;
            zebra_bg.a = if theme.is_dark { 0.25 } else { 0.30 };
            blocks.push(
                div()
                    .w_full()
                    .min_w_0()
                    .my(px(6.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(tbl_border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .bg(theme.bg_subtle)
                            .when(total_body_rows > 0, |d| {
                                d.border_b_1().border_color(tbl_border)
                            })
                            .flex()
                            .items_stretch()
                            .children(headers.into_iter().enumerate().map(|(ci, h)| {
                                let is_last_col = ci + 1 == col_count;
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .when(!is_last_col, |d| d.border_r_1().border_color(tbl_border))
                                    .flex()
                                    .items_center()
                                    .child(render_inline_row_with_style(
                                        &h,
                                        theme,
                                        11.5,
                                        theme.text_primary,
                                        FontWeight::SEMIBOLD,
                                    ))
                            })),
                    )
                    .children(rows_data.into_iter().enumerate().map(|(ri, row)| {
                        let is_last_row = ri + 1 == total_body_rows;
                        let bg = if ri % 2 == 1 {
                            zebra_bg
                        } else {
                            gpui::transparent_black()
                        };
                        div()
                            .w_full()
                            .bg(bg)
                            .when(!is_last_row, |d| d.border_b_1().border_color(tbl_border))
                            .flex()
                            .items_stretch()
                            .children(row.into_iter().enumerate().map(|(ci, c)| {
                                let is_last_col = ci + 1 == col_count;
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .when(!is_last_col, |d| d.border_r_1().border_color(tbl_border))
                                    .flex()
                                    .items_center()
                                    .child(render_inline_row(&c, theme, 12.0))
                            }))
                    }))
                    .into_any_element(),
            );
            continue;
        }

        // Horizontal rule
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            blocks.push(
                div()
                    .my(px(6.0))
                    .h(px(1.0))
                    .w_full()
                    .bg(theme.border_hairline)
                    .into_any_element(),
            );
            i += 1;
            continue;
        }

        // Headings H1..H6 (with inline formatting support)
        if let Some((level, rest)) = parse_heading(trimmed) {
            blocks.push(render_heading_block(level, rest, theme, false));
            i += 1;
            continue;
        }

        // Blockquote
        if let Some(rest) = trimmed.strip_prefix("> ") {
            blocks.push(
                div()
                    .w_full()
                    .min_w_0()
                    .my(px(2.0))
                    .pl(px(10.0))
                    .pr(px(8.0))
                    .py(px(4.0))
                    .border_l_2()
                    .border_color(theme.border_subtle)
                    .bg(theme.bg_subtle)
                    .rounded_r(px(4.0))
                    .child(render_inline_row(rest.trim(), theme, 12.0))
                    .into_any_element(),
            );
            i += 1;
            continue;
        }

        // Task list item (`- [x] ` / `- [ ] `)
        if let Some((checked, rest)) = parse_task_item(trimmed) {
            blocks.push(render_task_item_block(checked, rest, theme));
            i += 1;
            continue;
        }

        // Ordered list item (`1. item`)
        if let Some((num, rest)) = parse_ordered_list_item(trimmed) {
            blocks.push(render_ordered_list_item_block(num, rest, theme));
            i += 1;
            continue;
        }

        // Bullet list item
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            blocks.push(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .pl(px(4.0))
                    .child(
                        div()
                            .mt(px(8.0))
                            .w(px(4.5))
                            .h(px(4.5))
                            .rounded_full()
                            .bg(theme.text_muted)
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(render_inline_row(rest, theme, 12.5)),
                    )
                    .into_any_element(),
            );
            i += 1;
            continue;
        }

        // Regular paragraph line
        blocks.push(render_inline_row(trimmed, theme, 12.5));
        i += 1;
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .children(blocks)
        .into_any_element()
}

/// Render a single Markdown line as a rich WYSIWYG block (Typora Live Preview mode).
#[allow(dead_code)]
pub fn render_markdown_single_line(raw: &str, theme: &AppTheme) -> AnyElement {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return div().h(px(21.0)).w_full().into_any_element();
    }
    if trimmed == "---" || trimmed == "***" || trimmed == "___" {
        return div()
            .w_full()
            .py(px(7.0))
            .child(div().h(px(1.0)).w_full().bg(theme.border_hairline))
            .into_any_element();
    }
    if trimmed.starts_with("```") {
        let lang = trimmed.trim_start_matches('`').trim();
        return div()
            .w_full()
            .px(px(8.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .bg(theme.bg_subtle)
            .font_family(FONT_MONO)
            .text_size(px(10.5))
            .text_color(theme.text_muted)
            .child(if lang.is_empty() {
                "```".to_string()
            } else {
                format!("```{lang}")
            })
            .into_any_element();
    }
    if let Some((level, rest)) = parse_heading(trimmed) {
        return render_heading_block(level, rest, theme, true);
    }
    if let Some(rest) = trimmed.strip_prefix("> ") {
        return div()
            .w_full()
            .min_w_0()
            .pl(px(10.0))
            .pr(px(8.0))
            .py(px(3.0))
            .border_l_2()
            .border_color(theme.accent)
            .bg(theme.bg_subtle)
            .rounded_r(px(4.0))
            .child(render_inline_row(rest.trim(), theme, 12.0))
            .into_any_element();
    }
    if let Some((checked, rest)) = parse_task_item(trimmed) {
        return render_task_item_block(checked, rest, theme);
    }
    if let Some((num, rest)) = parse_ordered_list_item(trimmed) {
        return render_ordered_list_item_block(num, rest, theme);
    }
    if let Some(rest) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
    {
        return div()
            .w_full()
            .min_w_0()
            .flex()
            .items_start()
            .gap(px(8.0))
            .pl(px(4.0))
            .child(
                div()
                    .mt(px(8.0))
                    .w(px(4.5))
                    .h(px(4.5))
                    .rounded_full()
                    .bg(theme.text_muted)
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(render_inline_row(rest, theme, 12.5)),
            )
            .into_any_element();
    }
    if trimmed.starts_with('|') && trimmed.ends_with('|') {
        if is_table_separator(trimmed) {
            return div()
                .w_full()
                .h(px(1.0))
                .bg(theme.border_hairline)
                .into_any_element();
        }
        let cells = split_table_cells(trimmed);
        return div()
            .w_full()
            .min_w_0()
            .px(px(8.0))
            .py(px(4.0))
            .bg(theme.bg_subtle)
            .border_b_1()
            .border_color(theme.border_hairline)
            .flex()
            .items_start()
            .gap(px(8.0))
            .children(cells.into_iter().map(|c| {
                div()
                    .flex_1()
                    .min_w_0()
                    .child(render_inline_row(&c, theme, 11.5))
            }))
            .into_any_element();
    }

    render_inline_row(trimmed, theme, 12.5)
}

/// Lightweight, zero-dependency syntax highlighter for fenced Markdown code blocks
/// (SQL, JSON, Rust, Java, JS/TS, Go, Python, Bash/cURL, YAML, XML/HTML).
/// Returns strictly sorted, non-overlapping UTF-8 byte ranges suitable for `StyledText`.
pub fn highlight_code_block(
    code: &str,
    lang: &str,
    theme: &AppTheme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut out: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    if code.is_empty() {
        return out;
    }

    let l = lang.trim().to_ascii_lowercase();
    let is_sql = matches!(
        l.as_str(),
        "sql" | "mysql" | "postgres" | "postgresql" | "oracle" | "sqlite" | "plsql" | "tsql"
    );
    let is_json = matches!(l.as_str(), "json" | "jsonc" | "json5");
    let is_shell = matches!(l.as_str(), "bash" | "sh" | "shell" | "zsh" | "curl");

    let kw_col: Hsla = if theme.is_dark {
        gpui::rgb(0xc084fc).into()
    } else {
        gpui::rgb(0x7c3aed).into()
    };
    let str_col: Hsla = if theme.is_dark {
        gpui::rgb(0x34d399).into()
    } else {
        gpui::rgb(0x059669).into()
    };
    let num_col: Hsla = if theme.is_dark {
        gpui::rgb(0xfbbf24).into()
    } else {
        gpui::rgb(0xd97706).into()
    };
    let key_col: Hsla = if theme.is_dark {
        gpui::rgb(0x38bdf8).into()
    } else {
        gpui::rgb(0x0284c7).into()
    };
    let cmt_col = theme.text_muted;

    let kw_style = HighlightStyle {
        color: Some(kw_col),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..Default::default()
    };
    let str_style = HighlightStyle {
        color: Some(str_col),
        ..Default::default()
    };
    let num_style = HighlightStyle {
        color: Some(num_col),
        ..Default::default()
    };
    let key_style = HighlightStyle {
        color: Some(key_col),
        ..Default::default()
    };
    let cmt_style = HighlightStyle {
        color: Some(cmt_col),
        font_style: Some(FontStyle::Italic),
        ..Default::default()
    };

    let bytes = code.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;

    while i < n {
        let b = bytes[i];

        // Block comment /* ... */
        if b == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            while i + 1 < n && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(n);
            out.push((start..i, cmt_style));
            continue;
        }

        // Line comments: `--` (SQL), `//` (C-like/JSONC), `#` (shell/python/yaml)
        let is_line_cmt = (is_sql && b == b'-' && i + 1 < n && bytes[i + 1] == b'-')
            || (!is_sql && b == b'/' && i + 1 < n && bytes[i + 1] == b'/')
            || (!is_sql && !is_json && b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()));
        if is_line_cmt {
            let start = i;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            out.push((start..i, cmt_style));
            continue;
        }

        // Quoted strings: '...', "...", `...`
        if b == b'\'' || b == b'"' || (!is_sql && b == b'`') {
            let quote = b;
            let start = i;
            i += 1;
            while i < n {
                if bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    if is_sql && quote == b'\'' && i + 1 < n && bytes[i + 1] == b'\'' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' && quote != b'`' {
                    break;
                }
                i += 1;
            }
            let end = clamp_char_boundary(code, i);
            let mut is_json_key = false;
            if is_json && quote == b'"' {
                let mut k = end;
                while k < n && matches!(bytes[k], b' ' | b'\t') {
                    k += 1;
                }
                if k < n && bytes[k] == b':' {
                    is_json_key = true;
                }
            }
            out.push((start..end, if is_json_key { key_style } else { str_style }));
            continue;
        }

        // Shell flags (--flag, -X)
        if is_shell
            && b == b'-'
            && (i == 0 || bytes[i - 1].is_ascii_whitespace())
            && i + 1 < n
            && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'-')
        {
            let start = i;
            i += 1;
            while i < n && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                i += 1;
            }
            out.push((start..i, key_style));
            continue;
        }

        // Numbers (standalone)
        if b.is_ascii_digit()
            && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'))
        {
            let start = i;
            i += 1;
            while i < n
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_')
            {
                i += 1;
            }
            out.push((start..i, num_style));
            continue;
        }

        // Identifiers / Keywords
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &code[start..i];
            let is_kw = if is_sql {
                matches!(
                    word.to_ascii_uppercase().as_str(),
                    "SELECT"
                        | "DISTINCT"
                        | "FROM"
                        | "WHERE"
                        | "LEFT"
                        | "RIGHT"
                        | "INNER"
                        | "OUTER"
                        | "FULL"
                        | "CROSS"
                        | "JOIN"
                        | "ON"
                        | "AND"
                        | "OR"
                        | "NOT"
                        | "IN"
                        | "IS"
                        | "NULL"
                        | "AS"
                        | "ORDER"
                        | "BY"
                        | "GROUP"
                        | "HAVING"
                        | "LIMIT"
                        | "OFFSET"
                        | "INSERT"
                        | "INTO"
                        | "VALUES"
                        | "UPDATE"
                        | "SET"
                        | "DELETE"
                        | "CREATE"
                        | "ALTER"
                        | "DROP"
                        | "TABLE"
                        | "INDEX"
                        | "VIEW"
                        | "CONCURRENTLY"
                        | "DESC"
                        | "ASC"
                        | "CASE"
                        | "WHEN"
                        | "THEN"
                        | "ELSE"
                        | "END"
                        | "UNION"
                        | "ALL"
                        | "EXISTS"
                        | "LIKE"
                        | "ILIKE"
                        | "BETWEEN"
                        | "TRUE"
                        | "FALSE"
                        | "COUNT"
                        | "SUM"
                        | "AVG"
                        | "MIN"
                        | "MAX"
                        | "COALESCE"
                )
            } else if is_json {
                matches!(word, "true" | "false" | "null")
            } else {
                matches!(
                    word,
                    "fn" | "let"
                        | "mut"
                        | "pub"
                        | "struct"
                        | "enum"
                        | "impl"
                        | "trait"
                        | "use"
                        | "mod"
                        | "match"
                        | "if"
                        | "else"
                        | "for"
                        | "while"
                        | "loop"
                        | "return"
                        | "async"
                        | "await"
                        | "const"
                        | "static"
                        | "type"
                        | "where"
                        | "class"
                        | "interface"
                        | "public"
                        | "private"
                        | "protected"
                        | "void"
                        | "new"
                        | "import"
                        | "export"
                        | "from"
                        | "function"
                        | "var"
                        | "def"
                        | "try"
                        | "catch"
                        | "throw"
                        | "package"
                        | "func"
                        | "go"
                        | "defer"
                        | "true"
                        | "false"
                        | "null"
                        | "None"
                        | "True"
                        | "False"
                        | "curl"
                        | "echo"
                )
            };
            if is_kw {
                out.push((start..i, kw_style));
            } else if !is_sql && !is_json {
                let is_call = bytes.get(i) == Some(&b'(');
                let is_builtin = matches!(
                    word,
                    "pm" | "console"
                        | "JSON"
                        | "req_body"
                        | "req_url"
                        | "req_method"
                        | "resp_status"
                        | "resp_body"
                        | "resp_time"
                );
                if is_call || is_builtin {
                    out.push((start..i, key_style));
                }
            }
            continue;
        }

        let ch = code[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }

    out
}

/// Render a single raw Markdown line with lightweight syntax coloring for Source Mode.
/// Never injects U+200B zero-width spaces so source lines remain exact.
pub fn render_markdown_source_line(line: &str, theme: &AppTheme) -> AnyElement {
    let trimmed = line.trim_start();
    let color = if trimmed.starts_with('#') {
        theme.accent
    } else if trimmed.starts_with("```") || trimmed.starts_with("---") {
        theme.text_muted
    } else if trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || trimmed.starts_with("> ")
        || parse_ordered_list_item(trimmed).is_some()
    {
        theme.text_primary
    } else {
        theme.text_secondary
    };
    let weight = if trimmed.starts_with('#') {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::NORMAL
    };
    div()
        .flex_1()
        .min_w_0()
        .font_weight(weight)
        .text_color(color)
        .child(if line.is_empty() {
            " ".to_string()
        } else {
            line.to_string()
        })
        .into_any_element()
}

/// Block-level classification for Typora-style live editing where structural syntax
/// (`# `, `- `, `1. `, `- [ ] `, `> `) stays visual instead of reverting to raw text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveBlockKind {
    Heading(u8),
    Bullet { indent: usize },
    Ordered { indent: usize, num: String },
    Task { indent: usize, checked: bool },
    Quote,
    Divider,
    Paragraph,
}

/// Splits a Markdown line into `(LiveBlockKind, prefix_char_len, body_str)`.
pub fn parse_live_block_line(line: &str) -> (LiveBlockKind, usize, &str) {
    let trimmed = line.trim();
    if trimmed == "---" || trimmed == "***" || trimmed == "___" {
        return (LiveBlockKind::Divider, 0, line);
    }
    let lead_bytes = line.len() - line.trim_start_matches([' ', '\t']).len();
    let lead_chars = line[..lead_bytes].chars().count();
    let rest = &line[lead_bytes..];
    let indent = lead_chars / 2;

    // Heading: `# ` .. `###### ` (only at column 0)
    if lead_bytes == 0 && rest.starts_with('#') {
        let hashes = rest.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) && rest.as_bytes().get(hashes) == Some(&b' ') {
            return (
                LiveBlockKind::Heading(hashes as u8),
                hashes + 1,
                &rest[hashes + 1..],
            );
        }
    }

    // Blockquote: `> `
    if let Some(body) = rest.strip_prefix("> ") {
        return (LiveBlockKind::Quote, lead_chars + 2, body);
    }

    // Task list: `- [ ] ` / `- [x] ` / `- [X] ` / `* [ ] ` ...
    for (pat, checked) in [
        ("- [ ] ", false),
        ("- [x] ", true),
        ("- [X] ", true),
        ("* [ ] ", false),
        ("* [x] ", true),
        ("* [X] ", true),
    ] {
        if let Some(body) = rest.strip_prefix(pat) {
            return (
                LiveBlockKind::Task { indent, checked },
                lead_chars + 6,
                body,
            );
        }
    }

    // Unordered list: `- ` / `* `
    if let Some(body) = rest.strip_prefix("- ").or_else(|| rest.strip_prefix("* ")) {
        return (LiveBlockKind::Bullet { indent }, lead_chars + 2, body);
    }

    // Ordered list: `1. `
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0
        && rest.as_bytes().get(digits) == Some(&b'.')
        && rest.as_bytes().get(digits + 1) == Some(&b' ')
    {
        let num = rest[..digits].to_string();
        return (
            LiveBlockKind::Ordered { indent, num },
            lead_chars + digits + 2,
            &rest[digits + 2..],
        );
    }

    (LiveBlockKind::Paragraph, 0, line)
}

/// Token-level Typora inline layout with exact bidirectional mapping between
/// raw Markdown character indices and visible `StyledText` UTF-8 byte offsets.
#[derive(Debug, Clone)]
pub struct TyporaInlineLayout {
    pub vis_text: String,
    pub vis_len_without_sentinel: usize,
    pub highlights: Vec<(Range<usize>, HighlightStyle)>,
    pub font_overrides: Vec<(Range<usize>, SharedString)>,
    raw_char_to_vis_byte: Vec<usize>,
    vis_byte_to_raw_char: Vec<(usize, usize)>,
}

impl TyporaInlineLayout {
    pub fn caret_vis_byte(&self, raw_char: usize) -> usize {
        self.raw_char_to_vis_byte
            .get(raw_char)
            .copied()
            .unwrap_or(self.vis_len_without_sentinel)
    }

    pub fn selection_vis_bytes(&self, raw_start: usize, raw_end: usize) -> Option<Range<usize>> {
        if raw_start >= raw_end {
            return None;
        }
        let s = self.caret_vis_byte(raw_start);
        let e = self.caret_vis_byte(raw_end);
        if s < e { Some(s..e) } else { None }
    }

    pub fn vis_byte_to_raw_char(&self, vis_byte: usize) -> usize {
        if self.vis_byte_to_raw_char.is_empty() {
            return 0;
        }
        let clamped = vis_byte.min(self.vis_len_without_sentinel);
        match self
            .vis_byte_to_raw_char
            .binary_search_by_key(&clamped, |&(vb, _)| vb)
        {
            Ok(i) => self.vis_byte_to_raw_char[i].1,
            Err(0) => self.vis_byte_to_raw_char[0].1,
            Err(i) => self.vis_byte_to_raw_char[i - 1].1,
        }
    }
}

/// Builds a Typora-style token-level live inline line:
/// - Only the specific inline token (`code`, **bold**, *italic*, ~~strike~~, [link](url))
///   that contains `caret_in_body` or intersects `sel_in_body` reveals its Markdown markers
///   (in muted hint color while preserving semantic styling).
/// - All other inline tokens on the same line remain cleanly rendered!
pub fn build_typora_inline_line(
    raw_body: &str,
    caret_in_body: Option<usize>,
    sel_in_body: Option<(usize, usize)>,
    theme: &AppTheme,
) -> TyporaInlineLayout {
    let chars: Vec<char> = raw_body.chars().collect();
    let total_chars = chars.len();

    let mut vis_text = String::with_capacity(raw_body.len() + 2);
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let mut font_overrides: Vec<(Range<usize>, SharedString)> = Vec::new();
    let mut raw_char_to_vis_byte: Vec<usize> = vec![0; total_chars + 1];
    let mut vis_byte_to_raw_char: Vec<(usize, usize)> = Vec::with_capacity(total_chars + 2);

    let mut code_bg = if theme.is_dark {
        theme.bg_elevated
    } else {
        theme.bg_subtle
    };
    code_bg.a = if theme.is_dark { 0.50 } else { 0.40 };
    let code_fg = theme.text_primary;
    let marker_style = HighlightStyle {
        color: Some(theme.text_muted),
        ..Default::default()
    };

    let token_is_revealed = |start_c: usize, end_c: usize| -> bool {
        if let Some(c) = caret_in_body
            && c >= start_c
            && c <= end_c
        {
            return true;
        }
        if let Some((sa, sb)) = sel_in_body
            && sa < end_c
            && sb > start_c
        {
            return true;
        }
        false
    };

    let push_slice_visible = |start_c: usize,
                              end_c: usize,
                              chars: &[char],
                              vis_text: &mut String,
                              r2v: &mut [usize],
                              v2r: &mut Vec<(usize, usize)>|
     -> Range<usize> {
        let byte_start = vis_text.len();
        for ci in start_c..end_c {
            let vb = vis_text.len();
            r2v[ci] = vb;
            v2r.push((vb, ci));
            vis_text.push(chars[ci]);
        }
        byte_start..vis_text.len()
    };

    let mut i = 0usize;
    while i < total_chars {
        // 1. Inline code: `...`
        if chars[i] == '`'
            && let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == '`')
            && rel_end > 0
        {
            let tok_end = i + 1 + rel_end + 1;
            let revealed = token_is_revealed(i, tok_end);
            let code_style = HighlightStyle {
                color: Some(code_fg),
                background_color: Some(code_bg),
                font_weight: Some(FontWeight::MEDIUM),
                ..Default::default()
            };
            if revealed {
                let open_r = push_slice_visible(
                    i,
                    i + 1,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let inner_r = push_slice_visible(
                    i + 1,
                    tok_end - 1,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let close_r = push_slice_visible(
                    tok_end - 1,
                    tok_end,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let marker_code = HighlightStyle {
                    color: Some(theme.text_muted),
                    background_color: Some(code_bg),
                    ..Default::default()
                };
                highlights.push((open_r.clone(), marker_code));
                highlights.push((inner_r.clone(), code_style));
                highlights.push((close_r.clone(), marker_code));
                font_overrides.push((open_r.start..close_r.end, SharedString::from(FONT_MONO)));
            } else {
                raw_char_to_vis_byte[i] = vis_text.len();
                let inner_r = push_slice_visible(
                    i + 1,
                    tok_end - 1,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                raw_char_to_vis_byte[tok_end - 1] = vis_text.len();
                highlights.push((inner_r.clone(), code_style));
                font_overrides.push((inner_r, SharedString::from(FONT_MONO)));
            }
            i = tok_end;
            continue;
        }

        // 2. Bold: **...**
        if i + 1 < total_chars
            && chars[i] == '*'
            && chars[i + 1] == '*'
            && let Some(rel_end) = (i + 2..total_chars.saturating_sub(1))
                .find(|&k| chars[k] == '*' && chars[k + 1] == '*')
            && rel_end > i + 2
        {
            let tok_end = rel_end + 2;
            let revealed = token_is_revealed(i, tok_end);
            let bold_style = HighlightStyle {
                color: Some(theme.text_primary),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            };
            if revealed {
                let open_r = push_slice_visible(
                    i,
                    i + 2,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let inner_r = push_slice_visible(
                    i + 2,
                    rel_end,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let close_r = push_slice_visible(
                    rel_end,
                    tok_end,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                highlights.push((open_r, marker_style));
                highlights.push((inner_r, bold_style));
                highlights.push((close_r, marker_style));
            } else {
                raw_char_to_vis_byte[i] = vis_text.len();
                raw_char_to_vis_byte[i + 1] = vis_text.len();
                let inner_r = push_slice_visible(
                    i + 2,
                    rel_end,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                raw_char_to_vis_byte[rel_end] = vis_text.len();
                raw_char_to_vis_byte[rel_end + 1] = vis_text.len();
                highlights.push((inner_r, bold_style));
            }
            i = tok_end;
            continue;
        }

        // 3. Strikethrough: ~~...~~
        if i + 1 < total_chars
            && chars[i] == '~'
            && chars[i + 1] == '~'
            && let Some(rel_end) = (i + 2..total_chars.saturating_sub(1))
                .find(|&k| chars[k] == '~' && chars[k + 1] == '~')
            && rel_end > i + 2
        {
            let tok_end = rel_end + 2;
            let revealed = token_is_revealed(i, tok_end);
            let strike_style = HighlightStyle {
                color: Some(theme.text_muted),
                strikethrough: Some(gpui::StrikethroughStyle {
                    thickness: px(1.0),
                    color: Some(theme.text_muted),
                }),
                ..Default::default()
            };
            if revealed {
                let open_r = push_slice_visible(
                    i,
                    i + 2,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let inner_r = push_slice_visible(
                    i + 2,
                    rel_end,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let close_r = push_slice_visible(
                    rel_end,
                    tok_end,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                highlights.push((open_r, marker_style));
                highlights.push((inner_r, strike_style));
                highlights.push((close_r, marker_style));
            } else {
                raw_char_to_vis_byte[i] = vis_text.len();
                raw_char_to_vis_byte[i + 1] = vis_text.len();
                let inner_r = push_slice_visible(
                    i + 2,
                    rel_end,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                raw_char_to_vis_byte[rel_end] = vis_text.len();
                raw_char_to_vis_byte[rel_end + 1] = vis_text.len();
                highlights.push((inner_r, strike_style));
            }
            i = tok_end;
            continue;
        }

        // 4. Italic: *...*
        if chars[i] == '*'
            && chars.get(i + 1) != Some(&'*')
            && chars.get(i + 1) != Some(&' ')
            && let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == '*')
            && rel_end > 0
        {
            let tok_end = i + 1 + rel_end + 1;
            let revealed = token_is_revealed(i, tok_end);
            let italic_style = HighlightStyle {
                font_style: Some(gpui::FontStyle::Italic),
                ..Default::default()
            };
            if revealed {
                let open_r = push_slice_visible(
                    i,
                    i + 1,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let inner_r = push_slice_visible(
                    i + 1,
                    tok_end - 1,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let close_r = push_slice_visible(
                    tok_end - 1,
                    tok_end,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                highlights.push((open_r, marker_style));
                highlights.push((inner_r, italic_style));
                highlights.push((close_r, marker_style));
            } else {
                raw_char_to_vis_byte[i] = vis_text.len();
                let inner_r = push_slice_visible(
                    i + 1,
                    tok_end - 1,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                raw_char_to_vis_byte[tok_end - 1] = vis_text.len();
                highlights.push((inner_r, italic_style));
            }
            i = tok_end;
            continue;
        }

        // 4.5. Document WikiLink: [[target]]
        if i + 3 < total_chars
            && chars[i] == '['
            && chars[i + 1] == '['
            && let Some(rel_close) = (i + 2..total_chars.saturating_sub(1))
                .find(|&k| chars[k] == ']' && chars[k + 1] == ']')
            && rel_close > i + 2
        {
            let tok_end = rel_close + 2;
            let revealed = token_is_revealed(i, tok_end);
            let link_style = HighlightStyle {
                color: Some(theme.accent),
                font_weight: Some(FontWeight::MEDIUM),
                underline: Some(gpui::UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(theme.accent),
                    wavy: false,
                }),
                ..Default::default()
            };
            if revealed {
                let open_r = push_slice_visible(
                    i,
                    i + 2,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let inner_r = push_slice_visible(
                    i + 2,
                    rel_close,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let close_r = push_slice_visible(
                    rel_close,
                    tok_end,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                highlights.push((open_r, marker_style));
                highlights.push((inner_r, link_style));
                highlights.push((close_r, marker_style));
            } else {
                raw_char_to_vis_byte[i] = vis_text.len();
                raw_char_to_vis_byte[i + 1] = vis_text.len();
                let inner_r = push_slice_visible(
                    i + 2,
                    rel_close,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                raw_char_to_vis_byte[rel_close] = vis_text.len();
                raw_char_to_vis_byte[rel_close + 1] = vis_text.len();
                highlights.push((inner_r, link_style));
            }
            i = tok_end;
            continue;
        }

        // 5. Markdown Link: [label](url)
        if chars[i] == '['
            && let Some(rb) = (i + 1..total_chars).find(|&k| chars[k] == ']')
            && rb > i + 1
            && chars.get(rb + 1) == Some(&'(')
            && let Some(rp) = (rb + 2..total_chars).find(|&k| chars[k] == ')')
        {
            let tok_end = rp + 1;
            let revealed = token_is_revealed(i, tok_end);
            let link_style = HighlightStyle {
                color: Some(theme.accent),
                underline: Some(gpui::UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(theme.accent),
                    wavy: false,
                }),
                ..Default::default()
            };
            if revealed {
                let open_r = push_slice_visible(
                    i,
                    i + 1,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let label_r = push_slice_visible(
                    i + 1,
                    rb,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                let tail_r = push_slice_visible(
                    rb,
                    tok_end,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                highlights.push((open_r, marker_style));
                highlights.push((label_r, link_style));
                highlights.push((tail_r, marker_style));
            } else {
                raw_char_to_vis_byte[i] = vis_text.len();
                let label_r = push_slice_visible(
                    i + 1,
                    rb,
                    &chars,
                    &mut vis_text,
                    &mut raw_char_to_vis_byte,
                    &mut vis_byte_to_raw_char,
                );
                for slot in raw_char_to_vis_byte.iter_mut().take(tok_end).skip(rb) {
                    *slot = vis_text.len();
                }
                highlights.push((label_r, link_style));
            }
            i = tok_end;
            continue;
        }

        // Plain character
        let vb = vis_text.len();
        raw_char_to_vis_byte[i] = vb;
        vis_byte_to_raw_char.push((vb, i));
        vis_text.push(chars[i]);
        i += 1;
    }

    let vis_len_without_sentinel = vis_text.len();
    raw_char_to_vis_byte[total_chars] = vis_len_without_sentinel;
    vis_byte_to_raw_char.push((vis_len_without_sentinel, total_chars));
    // Trailing space sentinel ensures GPUI TextLayout::position_for_index at end-of-line is always exact.
    vis_text.push(' ');

    TyporaInlineLayout {
        vis_text,
        vis_len_without_sentinel,
        highlights,
        font_overrides,
        raw_char_to_vis_byte,
        vis_byte_to_raw_char,
    }
}

/// Returns the `(start_char, end_char)` character range of the fenced code block body
/// containing `cursor_char` (excluding the opening/closing ``` fence lines), or `None`
/// if the cursor is outside any fenced code block.
pub fn fenced_code_block_char_range(doc: &str, cursor_char: usize) -> Option<(usize, usize)> {
    let mut offset = 0usize;
    let mut in_code = false;
    let mut block_start: Option<usize> = None;
    let mut last_code_line_end = 0usize;

    for line in doc.split('\n') {
        let line_len = line.chars().count();
        let line_start = offset;
        let line_end = line_start + line_len;
        offset = line_end + 1;

        if line.trim().starts_with("```") {
            if !in_code {
                in_code = true;
                block_start = Some(offset.min(doc.chars().count()));
                last_code_line_end = offset.min(doc.chars().count());
            } else {
                if let Some(bs) = block_start {
                    let be = last_code_line_end.max(bs);
                    if cursor_char >= bs && cursor_char <= be {
                        return Some((bs, be));
                    }
                }
                in_code = false;
                block_start = None;
            }
        } else if in_code {
            last_code_line_end = line_end;
        }
    }

    if in_code && let Some(bs) = block_start {
        let be = last_code_line_end.max(bs);
        if cursor_char >= bs && cursor_char <= be {
            return Some((bs, be));
        }
    }
    None
}

/// Per-line fenced code block classification for Typora live editing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeLineRole {
    Normal,
    Open(String),
    Body(String),
    Close,
}

/// Classifies fenced code blocks safely so typing an unclosed ``` on `editing_line`
/// NEVER flips or corrupts existing code blocks below it!
pub fn classify_fenced_code_lines(
    lines: &[String],
    editing_line: Option<usize>,
) -> Vec<CodeLineRole> {
    let mut roles = vec![CodeLineRole::Normal; lines.len()];
    let mut i = 0usize;
    while i < lines.len() {
        let t = lines[i].trim();
        if t.starts_with("```") && editing_line != Some(i) {
            if let Some(close_idx) = ((i + 1)..lines.len()).find(|&j| {
                let jt = lines[j].trim();
                jt.starts_with("```") && jt.trim_start_matches('`').trim().is_empty()
            }) {
                let has_inner_lang_open = ((i + 1)..close_idx).any(|k| {
                    let kt = lines[k].trim();
                    kt.starts_with("```") && !kt.trim_start_matches('`').trim().is_empty()
                });
                if !has_inner_lang_open {
                    let lang = t.trim_start_matches('`').trim().to_string();
                    roles[i] = CodeLineRole::Open(lang.clone());
                    for r in roles.iter_mut().take(close_idx).skip(i + 1) {
                        *r = CodeLineRole::Body(lang.clone());
                    }
                    roles[close_idx] = CodeLineRole::Close;
                    i = close_idx + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    roles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_unclosed_backticks_never_corrupts_code_block_below() {
        let lines: Vec<String> = vec![
            "如果code为空".into(),
            "```".into(),
            "".into(),
            "查询用户".into(),
            "```sql".into(),
            "SELECT * FROM demo;".into(),
            "```".into(),
        ];
        for editing in [Some(1), None] {
            let roles = classify_fenced_code_lines(&lines, editing);
            assert_eq!(roles[1], CodeLineRole::Normal);
            assert_eq!(roles[4], CodeLineRole::Open("sql".into()));
            assert_eq!(roles[5], CodeLineRole::Body("sql".into()));
            assert_eq!(roles[6], CodeLineRole::Close);
        }
    }

    #[test]
    fn caret_on_closing_fence_never_breaks_code_block() {
        let lines: Vec<String> = vec!["```sql".into(), "SELECT * FROM demo;".into(), "```".into()];
        let roles = classify_fenced_code_lines(&lines, Some(2));
        assert_eq!(roles[0], CodeLineRole::Open("sql".into()));
        assert_eq!(roles[1], CodeLineRole::Body("sql".into()));
        assert_eq!(roles[2], CodeLineRole::Close);
    }

    #[test]
    fn typora_inline_reveals_only_token_under_caret() {
        let theme = crate::theme::theme_for(false, "matcha");
        let raw = "**底层表**: `TABLE_A`、`TABLE_B`、Redis `CACHE`。";

        // 1. Caret outside all formatted tokens (e.g. on "Redis") -> all tokens stay visual!
        let redis_pos = raw.chars().position(|c| c == 'R').unwrap();
        let lay_plain = build_typora_inline_line(raw, Some(redis_pos), None, &theme);
        assert_eq!(
            &lay_plain.vis_text[..lay_plain.vis_len_without_sentinel],
            "底层表: TABLE_A、TABLE_B、Redis CACHE。"
        );

        // 2. Caret inside `TABLE_A` -> ONLY `TABLE_A` reveals backticks; **底层表**, `TABLE_B`, `CACHE` stay visual!
        let ta_pos = raw.chars().position(|c| c == 'A').unwrap();
        let lay_code = build_typora_inline_line(raw, Some(ta_pos), None, &theme);
        assert_eq!(
            &lay_code.vis_text[..lay_code.vis_len_without_sentinel],
            "底层表: `TABLE_A`、TABLE_B、Redis CACHE。"
        );
        // Round-trip coordinate mapping
        let vb = lay_code.caret_vis_byte(ta_pos);
        assert_eq!(lay_code.vis_byte_to_raw_char(vb), ta_pos);

        // 3. Block prefix parsing keeps bullet visual
        let (kind, plen, body) = parse_live_block_line("- **底层表**: `TABLE_A`");
        assert_eq!(kind, LiveBlockKind::Bullet { indent: 0 });
        assert_eq!(plen, 2);
        assert_eq!(body, "**底层表**: `TABLE_A`");
    }

    #[test]
    fn fenced_code_block_range_scopes_select_all_to_active_code_block() {
        let doc = "标题\n```json\n{\n  \"a\": 1\n}\n```\n正文";
        let pos_in_code = doc.chars().position(|c| c == '{').unwrap() + 1;
        let (s, e) = fenced_code_block_char_range(doc, pos_in_code).expect("inside code block");
        let selected: String = doc.chars().skip(s).take(e - s).collect();
        assert_eq!(selected, "{\n  \"a\": 1\n}");

        // Outside code block returns None
        assert_eq!(fenced_code_block_char_range(doc, 0), None);
        assert_eq!(fenced_code_block_char_range(doc, doc.chars().count()), None);
    }

    #[test]
    fn parses_headings_h1_through_h6() {
        assert_eq!(parse_heading("# Title"), Some((1, "Title")));
        assert_eq!(
            parse_heading("#### Heading 4 with `code`"),
            Some((4, "Heading 4 with `code`"))
        );
        assert_eq!(parse_heading("##### Heading 5"), Some((5, "Heading 5")));
        assert_eq!(parse_heading("###### Heading 6"), Some((6, "Heading 6")));
        assert_eq!(parse_heading("####### Too many"), None);
        assert_eq!(parse_heading("#NoSpace"), None);
    }

    #[test]
    fn parses_ordered_and_task_lists() {
        assert_eq!(
            parse_ordered_list_item("1. First item"),
            Some(("1", "First item"))
        );
        assert_eq!(parse_ordered_list_item("42. Step"), Some(("42", "Step")));
        assert_eq!(parse_ordered_list_item("1.NoSpace"), None);
        assert_eq!(parse_ordered_list_item("abc. Nope"), None);

        assert_eq!(
            parse_task_item("- [x] Done task"),
            Some((true, "Done task"))
        );
        assert_eq!(
            parse_task_item("- [X] Also done"),
            Some((true, "Also done"))
        );
        assert_eq!(
            parse_task_item("- [ ] Pending task"),
            Some((false, "Pending task"))
        );
        assert_eq!(
            parse_task_item("* [ ] Star task"),
            Some((false, "Star task"))
        );
        assert_eq!(parse_task_item("- Regular bullet"), None);
    }

    #[test]
    fn table_separator_requires_dash_and_rejects_bare_pipe() {
        assert!(!is_table_separator("|"));
        assert!(!is_table_separator("||"));
        assert!(!is_table_separator("|   |   |"));
        assert!(!is_table_separator("| : | : |"));
        assert!(!is_table_separator("---"));
        assert!(is_table_separator("| --- | :---: | ---: |"));
        assert!(is_table_separator("---|---|---"));
        assert!(is_table_separator("| - |"));
    }

    #[test]
    fn table_cells_handle_escaped_pipes_and_ragged_padding() {
        assert_eq!(
            split_table_cells(r"| a \| b | c |"),
            vec!["a | b".to_string(), "c".to_string()]
        );
        assert_eq!(
            split_table_cells(r"| left | right\|"),
            vec!["left".to_string(), "right|".to_string()]
        );
        assert_eq!(
            normalize_table_row("| only_one |", 3),
            vec!["only_one".to_string(), "".to_string(), "".to_string()]
        );
        assert_eq!(
            normalize_table_row("| a | b | c | extra |", 2),
            vec!["a".to_string(), "b".to_string()]
        );
    }

    #[test]
    fn detects_live_markdown_table_block_bounds() {
        let lines: Vec<String> = vec![
            "## 参数".into(),
            "| Header | 示例值 | 说明 |".into(),
            "| :--- | :--- | :--- |".into(),
            "| `Content-Type` | `application/json` | JSON |".into(),
            "| `source` | `H5` | 来源 |".into(),
            "".into(),
            "后续正文".into(),
        ];
        assert!(detect_live_table_block(&lines, 0).is_none());
        let (end_li, headers, rows) =
            detect_live_table_block(&lines, 1).expect("should detect table at line 1");
        assert_eq!(end_li, 4);
        assert_eq!(headers, vec!["Header", "示例值", "说明"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][0], "`source`");

        // In-place cell read/write round-trip
        assert_eq!(get_table_cell(&lines[3], 1), "`application/json`");
        let updated = set_table_cell(&lines[3], 2, "JSON | Body", 3);
        assert_eq!(
            updated,
            r"| `Content-Type` | `application/json` | JSON \| Body |"
        );
        assert_eq!(get_table_cell(&updated, 2), "JSON | Body");

        // Column insert/delete & row delete
        let mut tbl = lines.clone();
        insert_table_column(&mut tbl, 1, 4, 1);
        assert_eq!(split_table_cells(&tbl[1]).len(), 4);
        assert!(delete_table_column(&mut tbl, 1, 4, 1));
        assert_eq!(split_table_cells(&tbl[1]).len(), 3);
        assert!(!delete_table_row(&mut tbl, 1, 4, 1)); // header protected
        assert!(delete_table_row(&mut tbl, 1, 4, 3));
        assert_eq!(tbl.len(), lines.len() - 1);

        // Typora-style grid resize (grow & shrink)
        let mut rtbl = lines.clone();
        resize_table_dimensions(&mut rtbl, 1, 4, 5, 4);
        let (re, rh, rr) = detect_live_table_block(&rtbl, 1).unwrap();
        assert_eq!(rh.len(), 5);
        assert_eq!(rr.len(), 3);
        resize_table_dimensions(&mut rtbl, 1, re, 2, 2);
        let (_, rh2, rr2) = detect_live_table_block(&rtbl, 1).unwrap();
        assert_eq!(rh2.len(), 2);
        assert_eq!(rr2.len(), 1);
    }

    #[test]
    fn extracts_markdown_headings_ignoring_fenced_code() {
        let md = "# 总览\n正文\n```bash\n# 注释不是标题\n```\n## 请求头说明\n### 子项";
        let hs = extract_markdown_headings(md);
        assert_eq!(hs.len(), 3);
        assert_eq!((hs[0].0, hs[0].1.as_str()), (1, "总览"));
        assert_eq!((hs[1].0, hs[1].1.as_str()), (2, "请求头说明"));
        assert_eq!((hs[2].0, hs[2].1.as_str()), (3, "子项"));
    }

    #[test]
    fn extracts_doc_wikilinks_ignoring_code_spans() {
        let s =
            "先调 [[获取token]] 再参考 `[[忽略代码里的]]` 和 [[授权认证/航信H5账号登录|H5登录]]。";
        let links = extract_doc_wikilinks(s);
        assert_eq!(links, vec!["获取token", "授权认证/航信H5账号登录"]);
    }

    #[test]
    fn parse_inline_supports_italic_strike_link_bold_code() {
        let spans = parse_inline(
            "See **bold**, *italic*, ~~old~~, `code`, and [WePost](https://example.com/a_(b)).",
        );
        assert_eq!(
            spans,
            vec![
                InlineSpan::Text("See ".into()),
                InlineSpan::Bold("bold".into()),
                InlineSpan::Text(", ".into()),
                InlineSpan::Italic("italic".into()),
                InlineSpan::Text(", ".into()),
                InlineSpan::Strike("old".into()),
                InlineSpan::Text(", ".into()),
                InlineSpan::Code("code".into()),
                InlineSpan::Text(", and ".into()),
                InlineSpan::Link {
                    label: "WePost".into(),
                    url: "https://example.com/a_(b)".into(),
                },
                InlineSpan::Text(".".into()),
            ]
        );

        // Math multiplication with spaces must not be parsed as italic
        let math = parse_inline("2 * 3 * 4 = 24");
        assert_eq!(math, vec![InlineSpan::Text("2 * 3 * 4 = 24".into())]);
    }

    #[test]
    fn fenced_code_blocks_do_not_inject_zero_width_spaces() {
        let lines = vec![
            "```bash",
            "curl https://api.example.com/v1/users/profile?include=roles,permissions&format=json",
            "```",
        ];
        let (code, next_i) = collect_fenced_code(&lines, 1);
        assert_eq!(next_i, 3);
        assert_eq!(code, lines[1]);
        assert!(!code.contains('\u{200B}'));
    }

    #[test]
    fn styled_inline_preserves_chinese_punctuation_continuity_and_selection_merge() {
        let theme = crate::theme::theme_for(false, "antigravity");
        let line = "**基于作用域自动释放**：当所有者变量离开其作用域时，释放 `Box<T>` 内存。";
        let (plain, hl, fonts) = build_inline_styled_parts(line, &theme);
        assert_eq!(
            plain,
            "基于作用域自动释放：当所有者变量离开其作用域时，释放 Box<T> 内存。"
        );
        assert_eq!(hl.len(), 2); // bold + inline code
        assert_eq!(fonts.len(), 1); // inline code mono override
        assert_eq!(&plain[hl[0].0.clone()], "基于作用域自动释放");
        assert_eq!(&plain[hl[1].0.clone()], "Box<T>");

        // Overlay a selection spanning across bold + colon + normal text + partial code
        let sel_start = "基于".len();
        let sel_end = plain.find("Box<T>").unwrap() + 3;
        let sel_bg: Hsla = gpui::rgba(0x3b82f644).into();
        let merged = merge_selection_highlight(&plain, &hl, Some(sel_start..sel_end), sel_bg);
        let mut prev_end = 0usize;
        for (r, _) in &merged {
            assert!(
                r.start >= prev_end,
                "ranges must be sorted and non-overlapping"
            );
            assert!(r.start < r.end);
            assert!(plain.is_char_boundary(r.start));
            assert!(plain.is_char_boundary(r.end));
            prev_end = r.end;
        }
        assert!(
            merged
                .iter()
                .any(|(_, st)| st.background_color == Some(sel_bg))
        );
    }

    #[test]
    fn highlight_code_block_handles_sql_json_and_utf8_safely() {
        let theme = crate::theme::theme_for(false, "antigravity");
        let sql =
            "SELECT DISTINCT a.id FROM tbl a WHERE a.code = '替换成DXID' -- 注释\nAND a.num = 42;";
        let spans = highlight_code_block(sql, "sql", &theme);
        assert!(spans.len() >= 7);
        let mut prev = 0;
        for (r, _) in &spans {
            assert!(r.start >= prev && r.start < r.end);
            assert!(sql.is_char_boundary(r.start) && sql.is_char_boundary(r.end));
            prev = r.end;
        }

        let json = r#"{"status": "ok", "count": 12, "active": true}"#;
        let jspans = highlight_code_block(json, "json", &theme);
        assert!(jspans.len() >= 6);
    }

    #[test]
    fn strip_markdown_inline_for_toc_cleans_backticks_and_links() {
        assert_eq!(
            strip_markdown_inline_for_toc("与 OBT 登录 (`/admin/login/obt`)"),
            "与 OBT 登录 (/admin/login/obt)"
        );
        assert_eq!(
            strip_markdown_inline_for_toc(
                "**核心** [[授权认证/登录|登录接口]] 和 [文档](https://a.b)"
            ),
            "核心 登录接口 和 文档"
        );
    }
}

use crate::theme::{AppTheme, FONT_MONO};
use gpui::{div, prelude::*, px, AnyElement, FontWeight, Hsla};

#[derive(Debug, PartialEq, Eq)]
enum InlineSpan {
    Text(String),
    Bold(String),
    Italic(String),
    Strike(String),
    Code(String),
    Link { label: String, url: String },
}

/// Insert zero-width break opportunities after `/`, `.`, `,`, `(`, `:` in long unbroken prose tokens
/// (like Java package names, method signatures, and file paths) so GPUI wraps them cleanly
/// without clipping at the right edge of the docs pane.
/// NOTE: Never use this on fenced code blocks or raw source mode lines so copied text stays clean.
fn soft_break_long_code(s: &str) -> String {
    if s.chars().count() <= 24 {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 16);
    for ch in s.chars() {
        out.push(ch);
        if matches!(ch, '/' | '.' | ',' | '(' | ':' | '?' | '&' | '=') {
            out.push('\u{200B}');
        }
    }
    out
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

fn render_inline_row(line: &str, theme: &AppTheme, font_size: f32) -> AnyElement {
    render_inline_row_with_style(
        line,
        theme,
        font_size,
        theme.text_secondary,
        FontWeight::NORMAL,
    )
}

fn render_inline_row_with_style(
    line: &str,
    theme: &AppTheme,
    font_size: f32,
    base_color: Hsla,
    base_weight: FontWeight,
) -> AnyElement {
    let spans = parse_inline(line);
    if spans.len() == 1
        && let InlineSpan::Text(ref t) = spans[0]
    {
        return div()
            .w_full()
            .min_w_0()
            .text_size(px(font_size))
            .line_height(px(font_size * 1.65))
            .font_weight(base_weight)
            .text_color(base_color)
            .child(soft_break_long_code(t))
            .into_any_element();
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(3.0))
        .gap_y(px(2.0))
        .text_size(px(font_size))
        .line_height(px(font_size * 1.65))
        .font_weight(base_weight)
        .children(spans.into_iter().map(|span| match span {
            InlineSpan::Text(t) => div()
                .min_w_0()
                .text_color(base_color)
                .child(soft_break_long_code(&t)),
            InlineSpan::Bold(t) => div()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(soft_break_long_code(&t)),
            InlineSpan::Italic(t) => div()
                .min_w_0()
                .italic()
                .text_color(base_color)
                .child(soft_break_long_code(&t)),
            InlineSpan::Strike(t) => div()
                .min_w_0()
                .line_through()
                .text_color(theme.text_muted)
                .child(soft_break_long_code(&t)),
            InlineSpan::Code(c) => div()
                .min_w_0()
                .max_w_full()
                .px(px(5.0))
                .py(px(1.0))
                .rounded(px(4.5))
                .bg(theme.bg_subtle)
                .border_1()
                .border_color(theme.border_hairline)
                .font_family(FONT_MONO)
                .font_weight(FontWeight::NORMAL)
                .text_size(px((font_size - 1.2).max(10.0)))
                .line_height(px(((font_size - 1.0).max(10.0)) * 1.55))
                .text_color(theme.text_primary)
                .child(soft_break_long_code(&c)),
            InlineSpan::Link { label, url: _ } => div()
                .min_w_0()
                .underline()
                .text_color(theme.accent)
                .child(soft_break_long_code(&label)),
        }))
        .into_any_element()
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
            blocks.push(
                div()
                    .w_full()
                    .min_w_0()
                    .my(px(4.0))
                    .rounded(px(7.0))
                    .border_1()
                    .border_color(theme.border_hairline)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .px(px(10.0))
                            .py(px(6.0))
                            .bg(theme.bg_subtle)
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .children(headers.into_iter().map(|h| {
                                div().flex_1().min_w_0().child(render_inline_row_with_style(
                                    &h,
                                    theme,
                                    11.0,
                                    theme.text_secondary,
                                    FontWeight::SEMIBOLD,
                                ))
                            })),
                    )
                    .children(rows_data.into_iter().enumerate().map(|(ri, row)| {
                        let bg = if ri % 2 == 1 {
                            theme.bg_window
                        } else {
                            gpui::transparent_black()
                        };
                        div()
                            .w_full()
                            .px(px(10.0))
                            .py(px(5.0))
                            .bg(bg)
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_start()
                            .gap(px(8.0))
                            .children(row.into_iter().map(|c| {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(render_inline_row(&c, theme, 11.5))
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
        return div().h(px(18.0)).w_full().into_any_element();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_h1_through_h6() {
        assert_eq!(parse_heading("# Title"), Some((1, "Title")));
        assert_eq!(parse_heading("#### Heading 4 with `code`"), Some((4, "Heading 4 with `code`")));
        assert_eq!(parse_heading("##### Heading 5"), Some((5, "Heading 5")));
        assert_eq!(parse_heading("###### Heading 6"), Some((6, "Heading 6")));
        assert_eq!(parse_heading("####### Too many"), None);
        assert_eq!(parse_heading("#NoSpace"), None);
    }

    #[test]
    fn parses_ordered_and_task_lists() {
        assert_eq!(parse_ordered_list_item("1. First item"), Some(("1", "First item")));
        assert_eq!(parse_ordered_list_item("42. Step"), Some(("42", "Step")));
        assert_eq!(parse_ordered_list_item("1.NoSpace"), None);
        assert_eq!(parse_ordered_list_item("abc. Nope"), None);

        assert_eq!(parse_task_item("- [x] Done task"), Some((true, "Done task")));
        assert_eq!(parse_task_item("- [X] Also done"), Some((true, "Also done")));
        assert_eq!(parse_task_item("- [ ] Pending task"), Some((false, "Pending task")));
        assert_eq!(parse_task_item("* [ ] Star task"), Some((false, "Star task")));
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
}

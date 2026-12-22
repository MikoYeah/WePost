use crate::theme::AppTheme;
use gpui::{div, prelude::*, px, AnyElement, FontWeight};

enum InlineSpan {
    Text(String),
    Bold(String),
    Code(String),
}

/// Insert zero-width break opportunities after `/`, `.`, `,`, `(`, `:` in long unbroken tokens
/// (like Java package names, method signatures, and file paths) so GPUI wraps them cleanly
/// without ever clipping at the right edge of the docs pane.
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

fn parse_inline(line: &str) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut start = 0;

    while i < bytes.len() {
        // Inline `code`
        if bytes[i] == b'`' {
            if let Some(end_rel) = line[i + 1..].find('`') {
                if i > start {
                    spans.push(InlineSpan::Text(line[start..i].to_string()));
                }
                spans.push(InlineSpan::Code(line[i + 1..i + 1 + end_rel].to_string()));
                i += 1 + end_rel + 1;
                start = i;
                continue;
            }
        }
        // Inline **bold**
        if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'*' {
            if let Some(end_rel) = line[i + 2..].find("**") {
                if i > start {
                    spans.push(InlineSpan::Text(line[start..i].to_string()));
                }
                spans.push(InlineSpan::Bold(line[i + 2..i + 2 + end_rel].to_string()));
                i += 2 + end_rel + 2;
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
    let spans = parse_inline(line);
    if spans.len() == 1 {
        if let InlineSpan::Text(ref t) = spans[0] {
            return div()
                .w_full()
                .min_w_0()
                .text_size(px(font_size))
                .line_height(px(font_size * 1.65))
                .text_color(theme.text_secondary)
                .child(soft_break_long_code(t))
                .into_any_element();
        }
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
        .children(spans.into_iter().map(|span| match span {
            InlineSpan::Text(t) => div()
                .min_w_0()
                .text_color(theme.text_secondary)
                .child(soft_break_long_code(&t)),
            InlineSpan::Bold(t) => div()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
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
                .font_family("Menlo")
                .text_size(px(font_size - 1.2))
                .line_height(px((font_size - 1.0) * 1.55))
                .text_color(theme.text_primary)
                .child(soft_break_long_code(&c)),
        }))
        .into_any_element()
}

fn is_table_separator(line: &str) -> bool {
    let t = line.trim();
    t.contains('|') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn split_table_cells(line: &str) -> Vec<String> {
    let t = line.trim().trim_start_matches('|').trim_end_matches('|');
    t.split('|').map(|s| s.trim().to_string()).collect()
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

        // Fenced code block
        if trimmed.starts_with("```") {
            let lang = trimmed.trim_start_matches('`').trim();
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(soft_break_long_code(lines[i]));
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            let code_text = code_lines.join("\n");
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
                                .font_family("Menlo")
                                .text_color(theme.text_muted)
                                .child(lang.to_string()),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .p(px(10.0))
                            .font_family("Menlo")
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
            i += 2;
            let mut rows_data: Vec<Vec<String>> = Vec::new();
            while i < lines.len() && lines[i].trim().contains('|') {
                rows_data.push(split_table_cells(lines[i]));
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
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_secondary)
                                    .child(h)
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

        // Headings
        if let Some(rest) = trimmed.strip_prefix("### ") {
            blocks.push(
                div()
                    .w_full()
                    .min_w_0()
                    .mt(px(10.0))
                    .mb(px(2.0))
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(soft_break_long_code(rest.trim()))
                    .into_any_element(),
            );
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push(
                div()
                    .w_full()
                    .min_w_0()
                    .mt(px(12.0))
                    .mb(px(4.0))
                    .pb(px(4.0))
                    .border_b_1()
                    .border_color(theme.border_hairline)
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(soft_break_long_code(rest.trim()))
                    .into_any_element(),
            );
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            blocks.push(
                div()
                    .w_full()
                    .min_w_0()
                    .mt(px(4.0))
                    .mb(px(6.0))
                    .pb(px(5.0))
                    .border_b_1()
                    .border_color(theme.border_hairline)
                    .text_size(px(15.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(soft_break_long_code(rest.trim()))
                    .into_any_element(),
            );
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
            .font_family("Menlo")
            .text_size(px(10.5))
            .text_color(theme.text_muted)
            .child(if lang.is_empty() {
                "```".to_string()
            } else {
                format!("```{lang}")
            })
            .into_any_element();
    }
    if let Some(rest) = trimmed.strip_prefix("### ") {
        return div()
            .w_full()
            .min_w_0()
            .pt(px(6.0))
            .pb(px(1.0))
            .text_size(px(13.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.text_primary)
            .child(soft_break_long_code(rest.trim()))
            .into_any_element();
    }
    if let Some(rest) = trimmed.strip_prefix("## ") {
        return div()
            .w_full()
            .min_w_0()
            .pt(px(8.0))
            .pb(px(3.0))
            .border_b_1()
            .border_color(theme.border_hairline)
            .text_size(px(14.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.text_primary)
            .child(soft_break_long_code(rest.trim()))
            .into_any_element();
    }
    if let Some(rest) = trimmed.strip_prefix("# ") {
        return div()
            .w_full()
            .min_w_0()
            .pt(px(4.0))
            .pb(px(4.0))
            .border_b_1()
            .border_color(theme.border_hairline)
            .text_size(px(16.0))
            .font_weight(FontWeight::BOLD)
            .text_color(theme.text_primary)
            .child(soft_break_long_code(rest.trim()))
            .into_any_element();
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
pub fn render_markdown_source_line(line: &str, theme: &AppTheme) -> AnyElement {
    let trimmed = line.trim_start();
    let color = if trimmed.starts_with('#') {
        theme.accent
    } else if trimmed.starts_with("```") || trimmed.starts_with("---") {
        theme.text_muted
    } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("> ") {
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
            soft_break_long_code(line)
        })
        .into_any_element()
}

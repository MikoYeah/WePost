use crate::theme::AppTheme;
use gpui::{div, prelude::*, px, AnyElement, FontWeight};

enum InlineSpan {
    Text(String),
    Bold(String),
    Code(String),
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
                .text_size(px(font_size))
                .line_height(px(font_size * 1.65))
                .text_color(theme.text_secondary)
                .child(t.clone())
                .into_any_element();
        }
    }

    div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_x(px(2.0))
        .text_size(px(font_size))
        .line_height(px(font_size * 1.65))
        .children(spans.into_iter().map(|span| match span {
            InlineSpan::Text(t) => div().text_color(theme.text_secondary).child(t),
            InlineSpan::Bold(t) => div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(t),
            InlineSpan::Code(c) => div()
                .px(px(4.5))
                .py(px(0.5))
                .rounded(px(4.0))
                .bg(theme.bg_subtle)
                .font_family("Menlo")
                .text_size(px(font_size - 1.0))
                .text_color(theme.text_primary)
                .child(c),
        }))
        .into_any_element()
}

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
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            let code_text = code_lines.join("\n");
            blocks.push(
                div()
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
                    .mt(px(10.0))
                    .mb(px(2.0))
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(rest.trim().to_string())
                    .into_any_element(),
            );
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push(
                div()
                    .mt(px(12.0))
                    .mb(px(4.0))
                    .pb(px(4.0))
                    .border_b_1()
                    .border_color(theme.border_hairline)
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(rest.trim().to_string())
                    .into_any_element(),
            );
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            blocks.push(
                div()
                    .mt(px(4.0))
                    .mb(px(6.0))
                    .pb(px(5.0))
                    .border_b_1()
                    .border_color(theme.border_hairline)
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(rest.trim().to_string())
                    .into_any_element(),
            );
            i += 1;
            continue;
        }

        // Blockquote
        if let Some(rest) = trimmed.strip_prefix("> ") {
            blocks.push(
                div()
                    .my(px(2.0))
                    .pl(px(10.0))
                    .py(px(3.0))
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
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .pl(px(6.0))
                    .child(
                        div()
                            .mt(px(7.0))
                            .w(px(4.5))
                            .h(px(4.5))
                            .rounded_full()
                            .bg(theme.text_muted)
                            .flex_shrink_0(),
                    )
                    .child(div().flex_1().min_w_0().child(render_inline_row(rest, theme, 12.5)))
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
        .flex()
        .flex_col()
        .gap(px(4.0))
        .children(blocks)
        .into_any_element()
}

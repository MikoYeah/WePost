//! Response Semantic JSON Diff & Unified Line Diff panel (`RespTab::Diff`).

use crate::WePostApp;
use crate::icons::icon_svg;
use crate::theme::{AppTheme, FONT_MONO};
use gpui::{ClipboardItem, Context, FontWeight, MouseButton, SharedString, div, prelude::*, px};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};
use wepost::diff::{
    DiffLineKind, JsonChangeKind, ResponseDiffReport, diff_responses, format_unified_diff,
};
use wepost::model::HttpResponseData;

type CachedDiffEntry = (u64, u64, Arc<ResponseDiffReport>, Arc<String>);

fn cached_diff_report(left: &str, right: &str) -> (Arc<ResponseDiffReport>, Arc<String>) {
    let mut hl = DefaultHasher::new();
    left.hash(&mut hl);
    let lh = hl.finish();
    let mut hr = DefaultHasher::new();
    right.hash(&mut hr);
    let rh = hr.finish();

    static DIFF_CACHE: OnceLock<Mutex<Option<CachedDiffEntry>>> = OnceLock::new();
    let cache = DIFF_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(g) = cache.lock()
        && let Some((cl, cr, ref rep, ref uni)) = *g
        && cl == lh
        && cr == rh
    {
        return (Arc::clone(rep), Arc::clone(uni));
    }
    let rep = Arc::new(diff_responses(left, right));
    let uni = Arc::new(format_unified_diff(&rep));
    if let Ok(mut g) = cache.lock() {
        *g = Some((lh, rh, Arc::clone(&rep), Arc::clone(&uni)));
    }
    (rep, uni)
}

impl WePostApp {
    pub(crate) fn render_response_diff_pane(
        &self,
        res: &HttpResponseData,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let req_id = self.active_req_id.clone().unwrap_or_default();
        let right_body = if self.resp_raw_mode {
            res.body.clone()
        } else {
            res.formatted_body.clone()
        };
        let pinned = self.diff_baselines.get(&req_id).cloned();
        let fallback_example = self
            .active_request()
            .and_then(|r| r.saved_example.clone())
            .filter(|s| !s.trim().is_empty());

        let (baseline_label, left_body_opt) = if let Some((label, body)) = pinned.clone() {
            (label, Some(body))
        } else if let Some(ex) = fallback_example {
            ("已保存示例".to_string(), Some(ex))
        } else {
            ("未设置基准".to_string(), None)
        };

        let right_for_pin = right_body.clone();
        let req_id_pin = req_id.clone();
        let req_id_clear = req_id.clone();
        let status_label = format!("HTTP {} 基准", res.status);
        let has_pinned = pinned.is_some();

        let toolbar = div()
            .h(px(36.0))
            .flex_shrink_0()
            .px(px(12.0))
            .border_b_1()
            .border_color(theme.border_hairline)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .bg(theme.bg_subtle)
                            .text_size(px(10.5))
                            .text_color(theme.text_secondary)
                            .child(format!("基准: {baseline_label}")),
                    )
                    .child(
                        div()
                            .id("btn-diff-pin-current")
                            .h(px(24.0))
                            .px(px(9.0))
                            .rounded(px(5.5))
                            .bg(theme.accent_soft)
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.accent)
                            .child("将当前响应设为基准")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.diff_baselines.insert(
                                        req_id_pin.clone(),
                                        (status_label.clone(), right_for_pin.clone()),
                                    );
                                    this.show_toast("已将当前响应固定为对比基准", cx);
                                }),
                            ),
                    )
                    .when(has_pinned, |d| {
                        d.child(
                            div()
                                .id("btn-diff-clear-pin")
                                .h(px(24.0))
                                .px(px(8.0))
                                .rounded(px(5.5))
                                .bg(theme.bg_subtle)
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .text_color(theme.text_muted)
                                .child("清除")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.diff_baselines.remove(&req_id_clear);
                                        cx.notify();
                                    }),
                                ),
                        )
                    }),
            )
            .child(
                div().flex().items_center().gap(px(6.0)).child(
                    div()
                        .id("btn-diff-mode-toggle")
                        .h(px(24.0))
                        .px(px(8.0))
                        .rounded(px(5.5))
                        .bg(theme.bg_subtle)
                        .hover(|s| s.bg(theme.bg_hover))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(px(11.0))
                        .text_color(theme.text_secondary)
                        .child(if self.diff_unified_mode {
                            "视图: Unified 文本"
                        } else {
                            "视图: 语义 JSON"
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.diff_unified_mode = !this.diff_unified_mode;
                                cx.notify();
                            }),
                        ),
                ),
            );

        let Some(left_body) = left_body_opt else {
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(toolbar)
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .p(px(24.0))
                        .child(icon_svg("icons/layers.svg", px(26.0), theme.text_muted))
                        .child(
                            div()
                                .w_full()
                                .max_w(px(360.0))
                                .text_center()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child("尚未设置对比基准响应"),
                        )
                        .child(
                            div()
                                .w_full()
                                .max_w(px(360.0))
                                .text_center()
                                .text_size(px(11.5))
                                .text_color(theme.text_muted)
                                .child("点击上方「将当前响应设为基准」，或先保存响应示例，再重新发送请求即可自动做语义 JSON / 文本差异对比。"),
                        ),
                )
                .into_any_element();
        };

        let (report, unified_text_arc) = cached_diff_report(&left_body, &right_body);
        let unified_text = (*unified_text_arc).clone();
        let identical =
            report.json_changes.is_empty() && report.added_count == 0 && report.removed_count == 0;
        let show_semantic = report.is_json_semantic && !self.diff_unified_mode;

        let summary_bar = div()
            .px(px(12.0))
            .py(px(7.0))
            .border_b_1()
            .border_color(theme.border_hairline)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(11.0))
                    .font_family(FONT_MONO)
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .bg(theme.bg_subtle)
                            .text_color(theme.status_ok)
                            .child(format!("+{} added", report.added_count)),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .bg(theme.bg_subtle)
                            .text_color(theme.status_err)
                            .child(format!("-{} removed", report.removed_count)),
                    )
                    .when(report.is_json_semantic, |d| {
                        d.child(
                            div()
                                .px(px(6.0))
                                .py(px(1.5))
                                .rounded(px(4.0))
                                .bg(theme.bg_subtle)
                                .text_color(theme.status_warn)
                                .child(format!("~{} semantic changes", report.json_changes.len())),
                        )
                    }),
            )
            .child(
                div()
                    .id("btn-copy-unified-diff")
                    .h(px(22.0))
                    .px(px(8.0))
                    .rounded(px(5.0))
                    .bg(theme.bg_subtle)
                    .hover(|s| s.bg(theme.bg_hover))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .cursor_pointer()
                    .text_size(px(11.0))
                    .text_color(theme.text_secondary)
                    .child(icon_svg("icons/copy.svg", px(11.0), theme.text_muted))
                    .child("复制 Unified Diff")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            cx.write_to_clipboard(ClipboardItem::new_string(unified_text.clone()));
                            this.show_toast("已复制 Unified Diff", cx);
                        }),
                    ),
            );

        let body_view = if identical {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.0))
                .child(
                    div()
                        .px(px(14.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .bg(theme.bg_subtle)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.status_ok)
                        .child("✓ 当前响应与基准完全一致（0 处差异）"),
                )
                .into_any_element()
        } else if show_semantic {
            div()
                .id("resp-diff-semantic-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .children(report.json_changes.iter().enumerate().map(|(i, c)| {
                    let (tag, col) = match c.kind {
                        JsonChangeKind::Added => ("ADD", theme.status_ok),
                        JsonChangeKind::Removed => ("DEL", theme.status_err),
                        JsonChangeKind::Changed => ("CHG", theme.status_warn),
                        JsonChangeKind::TypeChanged => ("TYPE", theme.status_err),
                    };
                    let mut bg = col;
                    bg.a = if theme.is_dark { 0.12 } else { 0.08 };
                    div()
                        .id(SharedString::from(format!("jdiff-row-{i}")))
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(7.0))
                        .bg(bg)
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .font_family(FONT_MONO)
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(col)
                                        .child(tag),
                                )
                                .child(
                                    div()
                                        .font_family(FONT_MONO)
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(c.path.clone()),
                                ),
                        )
                        .when_some(c.left.as_ref(), |d, b| {
                            d.child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(11.0))
                                    .text_color(theme.status_err)
                                    .child(format!("- {b}")),
                            )
                        })
                        .when_some(c.right.as_ref(), |d, a| {
                            d.child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(11.0))
                                    .text_color(theme.status_ok)
                                    .child(format!("+ {a}")),
                            )
                        })
                }))
                .into_any_element()
        } else {
            div()
                .id("resp-diff-text-scroll")
                .flex_1()
                .min_h_0()
                .overflow_scroll()
                .py(px(8.0))
                .flex()
                .flex_col()
                .children(
                    report
                        .text_lines
                        .iter()
                        .take(2000)
                        .enumerate()
                        .map(|(i, line)| {
                            let (sigil, fg, mut bg) = match line.kind {
                                DiffLineKind::Added => ('+', theme.status_ok, theme.status_ok),
                                DiffLineKind::Removed => ('-', theme.status_err, theme.status_err),
                                DiffLineKind::Unchanged => {
                                    (' ', theme.text_secondary, gpui::transparent_black())
                                }
                            };
                            if line.kind != DiffLineKind::Unchanged {
                                bg.a = if theme.is_dark { 0.14 } else { 0.10 };
                            }
                            let lno = line
                                .left_line
                                .map(|n| format!("{n:>4}"))
                                .unwrap_or_else(|| "    ".to_string());
                            let rno = line
                                .right_line
                                .map(|n| format!("{n:>4}"))
                                .unwrap_or_else(|| "    ".to_string());
                            div()
                                .id(SharedString::from(format!("tdiff-row-{i}")))
                                .px(px(10.0))
                                .py(px(1.5))
                                .bg(bg)
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .font_family(FONT_MONO)
                                .text_size(px(11.5))
                                .whitespace_nowrap()
                                .child(
                                    div()
                                        .text_color(theme.text_muted)
                                        .child(format!("{lno} {rno}")),
                                )
                                .child(
                                    div()
                                        .text_color(fg)
                                        .font_weight(FontWeight::BOLD)
                                        .child(sigil.to_string()),
                                )
                                .child(div().text_color(fg).child(line.text.clone()))
                        }),
                )
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(summary_bar)
            .child(body_view)
            .into_any_element()
    }
}

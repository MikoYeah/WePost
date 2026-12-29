//! Extracted UI module `realtime_pane.rs` from `src/main.rs`.

#[allow(unused_imports)]
use crate::WePostApp;
#[allow(unused_imports)]
use crate::highlight::{
    LineHitBox, clear_last_caret_bounds, compute_json_fold_ranges, compute_xml_comment_starts,
    detect_body_lang, estimate_code_line_px, extract_json_fields, extract_json_key,
    last_caret_bounds, render_highlighted_line, render_highlighted_line_with_cursor,
    render_highlighted_line_with_hit, render_highlighted_line_with_wrap, set_last_caret_bounds,
    word_bounds_at, x_to_char_col_proportional, x_to_char_col_sized,
};
#[allow(unused_imports)]
use crate::icons::icon_svg;
#[allow(unused_imports)]
use crate::markdown::{
    MarkdownBlock, build_inline_styled_parts, build_styled_text, clamp_char_boundary,
    highlight_code_block, parse_markdown_blocks, render_markdown, render_markdown_source_line,
    word_byte_bounds_at,
};
#[allow(unused_imports)]
use crate::motion::{
    SPRING_GENTLE, animate_modal_card, animate_popover, animate_reveal, animate_toast,
    render_loading_dots, render_loading_sweep_bar, render_pulse_dot, render_spring_switch,
    set_reduce_motion,
};
#[allow(unused_imports)]
use crate::theme::{
    AppTheme, ENTER_KEY, FONT_MONO, FONT_UI, MOD_KEY, SHIFT_KEY, THEME_PRESETS, menu_danger_hover,
    menu_item_hover, method_color, method_short_label, method_tint_bg, shadow_accent,
    shadow_canvas, shadow_focus_ring, shadow_modal, shadow_popover, shadow_sm, theme_for,
};
#[allow(unused_imports)]
use crate::ui::overlays::{DragPreview, DragTabId, DragTreeNode, tab_tip_fn, tip_fn};
#[allow(unused_imports)]
use crate::ui::state::{
    ALL_METHODS, AUTH_TYPES, ActiveField, AiRespViewMode, BODY_MODES, DocsMode, PopupMenu,
    PowerTab, ReqTab, RespTab, SettingsTab, SidebarTab, SplitFocus, TabFocusGroup,
};
#[allow(unused_imports)]
use gpui::{
    AnimationExt, App, Bounds, ClipboardItem, Context, EntityInputHandler, ExternalPaths,
    FocusHandle, FontWeight, KeyDownEvent, Menu, MenuItem, MouseButton, MouseMoveEvent,
    MouseUpEvent, PinchEvent, Pixels, Render, ScrollHandle, SharedString, SpringAnimation,
    TitlebarOptions, TouchPhase, UTF16Selection, Window, WindowAppearance, WindowBounds,
    WindowOptions, canvas, div, point, prelude::*, px, size, uniform_list,
};
#[allow(unused_imports)]
use std::collections::{HashMap, HashSet};
#[allow(unused_imports)]
use std::sync::Arc;
#[allow(unused_imports)]
use std::sync::atomic::{AtomicBool, Ordering};
#[allow(unused_imports)]
use wepost::ai_stream::format_ms_compact;
#[allow(unused_imports)]
use wepost::codegen::{CodeLang, generate_code};
#[allow(unused_imports)]
use wepost::curl_import::{
    looks_like_curl, parse_curl_to_node, rebuild_url_with_params, split_url_query,
};
#[allow(unused_imports)]
use wepost::exporters::{
    build_scoped_workspace, export_markdown_docs, export_openapi_3, export_postman_v21,
    export_wepost_json,
};
#[allow(unused_imports)]
use wepost::flow_runner::{FlowStep, FlowStepResult, execute_flow};
#[allow(unused_imports)]
use wepost::http_engine::{
    BenchReport, ReleaseInfo, build_curl_command, check_latest_release, download_release_asset,
    execute_request_with_options, extract_set_cookies, format_bytes, format_graphql_pretty,
    format_json_pretty, format_xml_pretty, install_and_relaunch_update, run_load_benchmark,
    test_proxy_connection,
};
#[allow(unused_imports)]
use wepost::i18n::{
    SUPPORTED_LOCALES, locale_display_name, normalize_lang_code, theme_preset_label, tr,
    translate_toast,
};
#[allow(unused_imports)]
use wepost::importers::{import_bruno_dir, import_from_path, import_postman_or_openapi};
#[allow(unused_imports)]
use wepost::json_tree::{JsonNodeKind, flatten_json_tree};
#[allow(unused_imports)]
use wepost::jsonpath::eval_jsonpath_pretty;
#[allow(unused_imports)]
use wepost::mcp_server::{
    CachedResponseSnapshot, McpBridge, McpUiMutation, mcp_auth_token, run_mcp_http_server,
    sanitize_custom_watermark_svg,
};
#[allow(unused_imports)]
use wepost::mock_server::{MockHitLog, MockRoute, build_mock_routes, run_mock_http_server};
#[allow(unused_imports)]
use wepost::model::{
    AppData, AuthConfig, CookieRecord, EnvConfig, HistoryEntry, HttpResponseData, KVItem,
    ProxyProfile, ResponseState, TreeNode, UiStateSnapshot, WatermarkPluginPreset, WorkspaceRecord,
    new_id,
};
#[allow(unused_imports)]
use wepost::model_gen::{ModelLang, generate_model};
#[allow(unused_imports)]
use wepost::plugins::{
    InstalledPlugin, execute_plugin_node, install_plugin_from_path, list_plugins, open_plugins_dir,
    toggle_plugin_enabled, uninstall_plugin, update_plugin_config_field,
};
#[allow(unused_imports)]
use wepost::script_engine::{ScriptExecutionResult, apply_added_headers, run_script};
#[allow(unused_imports)]
use wepost::storage::{
    export_workspace_git_dir, flush_storage, import_from_legacy_webview, import_workspace_git_dir,
    list_backups, load_app_data, restore_backup, save_app_data, save_app_data_async,
    save_ui_state_async, take_storage_warnings,
};
#[allow(unused_imports)]
use wepost::toolbox::{
    base64_decode, base64_encode, decode_jwt, strip_json_comments, unescape_json_string,
    url_decode, url_encode,
};
#[allow(unused_imports)]
use wepost::{
    ai_stream, codegen, curl_import, exporters, flow_runner, grpc_engine, http_engine, i18n,
    importers, json_tree, jsonpath, mcp_server, mock_server, model, model_gen, plugins, realtime,
    script_engine, security, storage, toolbox, wsdl,
};

impl WePostApp {
    pub(crate) fn render_realtime_response_pane(
        &self,
        theme: &AppTheme,
        req_id: &str,
        protocol: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let session = self.realtime_sessions.get(req_id);
        let connected = session.map(|s| s.is_connected()).unwrap_or(false);
        let events = session.map(|s| s.snapshot_events()).unwrap_or_default();
        let req_id_clear = req_id.to_string();

        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .when(!theme.is_soft_style, |d| d.bg(theme.bg_surface))
            .child(
                div()
                    .h(px(36.0))
                    .flex_shrink_0()
                    .px(px(14.0))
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
                            .child(render_pulse_dot(
                                "rt-pane-dot",
                                if connected {
                                    theme.status_ok
                                } else {
                                    theme.text_muted
                                },
                                6.5,
                            ))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(if protocol == "WS" {
                                        format!("WebSocket 消息流 ({})", events.len())
                                    } else {
                                        format!("SSE 实时事件流 ({})", events.len())
                                    }),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(theme.bg_subtle)
                                    .text_size(px(10.5))
                                    .text_color(if connected {
                                        theme.status_ok
                                    } else {
                                        theme.text_muted
                                    })
                                    .child(if connected { "已连接" } else { "未连接" }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-rt-clear")
                            .h(px(24.0))
                            .px(px(8.0))
                            .rounded(px(5.0))
                            .bg(theme.bg_subtle)
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.0))
                            .text_color(theme.text_secondary)
                            .child("清空日志")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if let Some(s) = this.realtime_sessions.get(&req_id_clear) {
                                        s.clear_events();
                                    }
                                    cx.notify();
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .id("rt-events-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .when(events.is_empty(), |d| {
                        d.items_center().justify_center().child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_muted)
                                .child(if protocol == "WS" {
                                    "输入 ws:// 或 wss:// 地址并点击「连接」开始实时收发"
                                } else {
                                    "输入 SSE 流式接口地址并点击「连接」实时接收事件流"
                                }),
                        )
                    })
                    .children(events.into_iter().rev().enumerate().map(|(idx, ev)| {
                        let (badge, col) = match ev.direction {
                            realtime::EventDir::Sent => ("↑ 发送", theme.badge_post),
                            realtime::EventDir::Received => ("↓ 接收", theme.status_ok),
                            realtime::EventDir::System => ("• 系统", theme.text_muted),
                            realtime::EventDir::Error => ("✕ 错误", theme.status_err),
                        };
                        let payload_copy = ev.payload.clone();
                        div()
                            .id(SharedString::from(format!("rt-ev-{idx}")))
                            .p(px(8.0))
                            .rounded(px(7.0))
                            .bg(theme.bg_window)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .hover(|s| s.bg(theme.bg_hover))
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        payload_copy.clone(),
                                    ));
                                    this.show_toast("已复制消息内容", cx);
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(col)
                                                    .child(badge),
                                            )
                                            .when_some(ev.event_type, |d, et| {
                                                d.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .rounded(px(4.0))
                                                        .bg(theme.bg_subtle)
                                                        .text_size(px(10.0))
                                                        .text_color(theme.text_muted)
                                                        .child(et),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .font_family(FONT_MONO)
                                            .text_size(px(10.0))
                                            .text_color(theme.text_muted)
                                            .child(ev.timestamp),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(11.5))
                                    .text_color(theme.text_primary)
                                    .child(ev.payload),
                            )
                    })),
            )
    }

    pub(crate) fn var_autocomplete_candidates(&self) -> Option<(usize, Vec<(String, String)>)> {
        let supported = matches!(
            self.active_field,
            ActiveField::Url
                | ActiveField::UrlSuffix
                | ActiveField::Body
                | ActiveField::GqlVars
                | ActiveField::ParamVal(_)
                | ActiveField::HeaderVal(_)
                | ActiveField::AuthToken
                | ActiveField::AuthApiKeyVal
                | ActiveField::AuthOAuth2Url
                | ActiveField::AuthOAuth2ClientId
                | ActiveField::AuthOAuth2ClientSecret
                | ActiveField::AuthOAuth2Scope
        );
        if !supported {
            return None;
        }
        let text = self.current_field_text()?;
        let before: String = text.chars().take(self.cursor_pos).collect();
        let open_pos = before.rfind("{{")?;
        let after_open = &before[open_pos + 2..];
        if after_open.contains("}}") || after_open.contains('\n') {
            return None;
        }
        let needle = after_open.to_lowercase();
        let mut out: Vec<(String, String)> = Vec::new();
        if let Some(env) = self.active_env() {
            let mut pairs: Vec<(&String, &String)> = env.vars.iter().collect();
            pairs.sort_by(|a, b| a.0.cmp(b.0));
            for (k, v) in pairs {
                if needle.is_empty() || k.to_lowercase().contains(&needle) {
                    out.push((k.clone(), v.clone()));
                }
            }
        }
        for (bk, bv) in [
            ("$uuid", "随机 UUID v4"),
            ("$timestamp", "当前秒级时间戳"),
            ("$isoTimestamp", "ISO 8601 时间"),
            ("$randomInt", "随机整数"),
        ] {
            if needle.is_empty() || bk.to_lowercase().contains(&needle) {
                out.push((bk.to_string(), bv.to_string()));
            }
        }
        if out.is_empty() {
            None
        } else {
            Some((after_open.chars().count(), out))
        }
    }
}

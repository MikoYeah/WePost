//! Extracted UI module `modals.rs` from `src/main.rs`.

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
    pub(crate) fn render_env_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let env = self.active_env();
        let env_name = env.map(|e| e.name.clone()).unwrap_or_default();
        let mut entries: Vec<(String, String)> = env
            .map(|e| e.vars.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        entries.sort_by(|a, b| a.0.cmp(&b.0));

        div()
            .id("env-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.env_modal_open = false;
                    this.active_field = ActiveField::None;
                    this.persist();
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-env-card",
                div()
                    .id("env-card")
                    .w(px(580.0))
                    .max_h(px(480.0))
                    .rounded(px(theme.radius_lg))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(px(44.0))
                            .px(px(16.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(format!("环境变量 — {env_name}")),
                            )
                            .child(
                                div()
                                    .id("btn-close-env-modal")
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded(px(6.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg("icons/x.svg", px(14.0), theme.text_muted))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.env_modal_open = false;
                                            this.active_field = ActiveField::None;
                                            this.persist();
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("env-vars-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(14.0))
                            .child(
                                div()
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .h(px(28.0))
                                            .px(px(10.0))
                                            .rounded_t(px(7.0))
                                            .bg(theme.bg_subtle)
                                            .border_b_1()
                                            .border_color(theme.border_hairline)
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_muted)
                                            .child(div().w(px(150.0)).child("变量名"))
                                            .child(div().flex_1().child("值（点击编辑）")),
                                    )
                                    .children(entries.into_iter().map(|(k, v)| {
                                        let field = ActiveField::EnvVarVal(k.clone());
                                        let focused = self.active_field == field;
                                        let k_del = k.clone();
                                        let k_id = k.clone();
                                        div()
                                            .h(px(34.0))
                                            .px(px(10.0))
                                            .border_b_1()
                                            .border_color(theme.border_hairline)
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .text_size(px(13.0))
                                            .child(
                                                div()
                                                    .w(px(140.0))
                                                    .flex_shrink_0()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.badge_get)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(k),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "env-v-{:?}",
                                                        field
                                                    )))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .h(px(26.0))
                                                    .px(px(7.0))
                                                    .rounded(px(theme.radius_sm))
                                                    .bg(if focused {
                                                        theme.bg_input
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .border_1()
                                                    .border_color(if focused {
                                                        theme.border_focus
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .cursor_text()
                                                    .text_color(theme.text_primary)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(
                                                        self.render_with_caret_el(&v, focused, cx),
                                                    )
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.set_active_field(field.clone());
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "env-del-{k_id}"
                                                    )))
                                                    .w(px(20.0))
                                                    .h(px(20.0))
                                                    .rounded(px(4.0))
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .flex_shrink_0()
                                                    .child(icon_svg(
                                                        "icons/x.svg",
                                                        px(11.0),
                                                        theme.text_muted,
                                                    ))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            if let Some(env) = this.active_env_mut()
                                                            {
                                                                env.vars.remove(&k_del);
                                                            }
                                                            if this.active_field
                                                                == ActiveField::EnvVarVal(
                                                                    k_del.clone(),
                                                                )
                                                            {
                                                                this.active_field =
                                                                    ActiveField::None;
                                                            }
                                                            this.persist();
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                    })),
                            )
                            .child(
                                div()
                                    .mt(px(10.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("new-env-key")
                                            .w(px(140.0))
                                            .h(px(32.0))
                                            .px(px(9.0))
                                            .rounded(px(theme.radius_sm))
                                            .bg(theme.bg_input)
                                            .border_1()
                                            .border_color(
                                                if self.active_field == ActiveField::NewEnvKey {
                                                    theme.border_focus
                                                } else {
                                                    theme.border_subtle
                                                },
                                            )
                                            .flex()
                                            .items_center()
                                            .cursor_text()
                                            .text_size(px(12.5))
                                            .text_color(if self.new_env_key.is_empty() {
                                                theme.text_muted
                                            } else {
                                                theme.text_primary
                                            })
                                            .child(
                                                if self.new_env_key.is_empty()
                                                    && self.active_field != ActiveField::NewEnvKey
                                                {
                                                    div().child("新变量名...").into_any_element()
                                                } else {
                                                    self.render_with_caret_el(
                                                        &self.new_env_key,
                                                        self.active_field == ActiveField::NewEnvKey,
                                                        cx,
                                                    )
                                                },
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    window.focus(&this.focus_handle, cx);
                                                    this.set_active_field(ActiveField::NewEnvKey);
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("new-env-val")
                                            .flex_1()
                                            .min_w_0()
                                            .h(px(32.0))
                                            .px(px(9.0))
                                            .rounded(px(theme.radius_sm))
                                            .bg(theme.bg_input)
                                            .border_1()
                                            .border_color(
                                                if self.active_field == ActiveField::NewEnvVal {
                                                    theme.border_focus
                                                } else {
                                                    theme.border_subtle
                                                },
                                            )
                                            .flex()
                                            .items_center()
                                            .cursor_text()
                                            .text_size(px(12.5))
                                            .text_color(if self.new_env_val.is_empty() {
                                                theme.text_muted
                                            } else {
                                                theme.text_primary
                                            })
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(
                                                if self.new_env_val.is_empty()
                                                    && self.active_field != ActiveField::NewEnvVal
                                                {
                                                    div().child("变量值...").into_any_element()
                                                } else {
                                                    self.render_with_caret_el(
                                                        &self.new_env_val,
                                                        self.active_field == ActiveField::NewEnvVal,
                                                        cx,
                                                    )
                                                },
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    window.focus(&this.focus_handle, cx);
                                                    this.set_active_field(ActiveField::NewEnvVal);
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-add-env-var")
                                            .h(px(30.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.accent)
                                            .hover(|s| s.bg(theme.accent_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.accent_fg)
                                            .child("添加")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.commit_new_env_var(cx);
                                                }),
                                            ),
                                    ),
                            ),
                    ),
            ))
    }

    pub(crate) fn render_update_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = &self.data.language;
        let current_ver = format!("v{}", env!("CARGO_PKG_VERSION"));
        let is_busy = self.update_downloading || self.update_installing;
        let has_update = self.update_available.is_some();
        let status_msg = self
            .update_status
            .clone()
            .unwrap_or_else(|| format!("当前 {current_ver} 已是最新版本"));
        let is_checking = !is_busy && !has_update && status_msg.contains("正在检查");
        let is_error = !is_busy
            && !has_update
            && !is_checking
            && (status_msg.contains("失败")
                || status_msg.contains("超时")
                || status_msg.contains("错误")
                || status_msg.to_lowercase().contains("error")
                || status_msg.to_lowercase().contains("failed"));

        let (dl_val, tot_val) = self
            .update_progress
            .as_ref()
            .map(|(dl, tot)| {
                (
                    dl.load(std::sync::atomic::Ordering::Relaxed),
                    tot.load(std::sync::atomic::Ordering::Relaxed),
                )
            })
            .unwrap_or((0, 0));
        let ratio = if self.update_installing {
            1.0_f32
        } else if tot_val > 0 {
            (dl_val as f32 / tot_val as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pct = (ratio * 100.0).round() as u32;

        let card_w = if has_update { 520.0_f32 } else { 448.0_f32 };
        let mut ok_bg = theme.status_ok;
        ok_bg.a = if theme.is_dark { 0.18 } else { 0.12 };
        let mut err_bg = theme.status_err;
        err_bg.a = if theme.is_dark { 0.16 } else { 0.09 };

        div()
            .id("update-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if !this.update_downloading && !this.update_installing {
                        this.update_modal_open = false;
                        cx.notify();
                    }
                }),
            )
            .child(animate_modal_card(
                "anim-update-modal",
                div()
                    .id("update-modal-card")
                    .w(px(card_w))
                    .max_w(gpui::relative(0.92))
                    .max_h(gpui::relative(0.84))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    // Refined Architectural Header
                    .child(
                        div()
                            .px(px(20.0))
                            .pt(px(18.0))
                            .pb(px(14.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(11.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .w(px(36.0))
                                            .h(px(36.0))
                                            .rounded(px(10.0))
                                            .flex_shrink_0()
                                            .bg(theme.bg_subtle)
                                            .border_1()
                                            .border_color(theme.border_hairline)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icon_svg(
                                                if has_update {
                                                    "icons/download.svg"
                                                } else {
                                                    "icons/layers.svg"
                                                },
                                                px(17.0),
                                                theme.accent,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.5))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(7.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(14.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(theme.text_primary)
                                                            .child(if has_update {
                                                                tr(
                                                                    lang,
                                                                    "发现新版本",
                                                                    "Update Available",
                                                                )
                                                            } else {
                                                                tr(
                                                                    lang,
                                                                    "软件更新",
                                                                    "Software Update",
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .px(px(6.5))
                                                            .py(px(1.0))
                                                            .rounded(px(5.0))
                                                            .bg(if has_update {
                                                                theme.accent_soft
                                                            } else {
                                                                theme.bg_subtle
                                                            })
                                                            .font_family(FONT_MONO)
                                                            .text_size(px(10.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(if has_update {
                                                                theme.accent
                                                            } else {
                                                                theme.text_muted
                                                            })
                                                            .child(
                                                                self.update_available
                                                                    .as_ref()
                                                                    .map(|i| i.tag.clone())
                                                                    .unwrap_or_else(|| {
                                                                        current_ver.clone()
                                                                    }),
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child(match &self.update_available {
                                                        Some(info) => format!(
                                                            "{current_ver} → {}  ·  {}",
                                                            info.tag, info.published_at
                                                        ),
                                                        None => format!(
                                                            "WePost Desktop · {current_ver}"
                                                        ),
                                                    }),
                                            ),
                                    ),
                            )
                            .when(!is_busy, |d| {
                                d.child(
                                    div()
                                        .id("btn-close-update-modal")
                                        .w(px(26.0))
                                        .h(px(26.0))
                                        .rounded(px(6.5))
                                        .flex_shrink_0()
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .child(icon_svg("icons/x.svg", px(13.5), theme.text_muted))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.update_modal_open = false;
                                                cx.notify();
                                            }),
                                        ),
                                )
                            }),
                    )
                    // Clean Content Area
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .px(px(20.0))
                            .pb(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .when_some(self.update_available.clone(), |d, info| {
                                let notes = if info.body.trim().is_empty() {
                                    "本次发布包含性能优化与体验改进。".to_string()
                                } else {
                                    info.body.clone()
                                };
                                let rel_title = if info.name.trim().is_empty() {
                                    info.tag.clone()
                                } else {
                                    info.name.clone()
                                };
                                d.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text_secondary)
                                                .child(format!(
                                                    "{} · {rel_title}",
                                                    tr(lang, "版本说明", "Release Notes")
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id("update-notes-scroll")
                                                .max_h(px(230.0))
                                                .p(px(12.0))
                                                .rounded(px(10.0))
                                                .bg(theme.bg_subtle)
                                                .border_1()
                                                .border_color(theme.border_hairline)
                                                .overflow_y_scroll()
                                                .child(render_markdown(&notes, theme)),
                                        ),
                                )
                            })
                            .when(is_busy, |d| {
                                let progress_label = if self.update_installing {
                                    "正在替换并重启…".to_string()
                                } else if tot_val > 0 {
                                    format!(
                                        "{pct}% · {} / {}",
                                        format_bytes(dl_val as usize),
                                        format_bytes(tot_val as usize)
                                    )
                                } else {
                                    format!("已下载 {}", format_bytes(dl_val as usize))
                                };
                                let fname = self
                                    .update_available
                                    .as_ref()
                                    .and_then(|i| i.asset_name.clone())
                                    .unwrap_or_else(|| "WePost 更新包".to_string());
                                d.child(
                                    div()
                                        .p(px(12.0))
                                        .rounded(px(10.0))
                                        .bg(theme.bg_subtle)
                                        .border_1()
                                        .border_color(theme.border_hairline)
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(px(12.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(theme.text_primary)
                                                        .child(if self.update_installing {
                                                            "正在自动安装更新".to_string()
                                                        } else {
                                                            format!("正在下载 {fname}")
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .font_family(FONT_MONO)
                                                        .text_size(px(11.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme.accent)
                                                        .child(progress_label),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .h(px(6.0))
                                                .w_full()
                                                .rounded_full()
                                                .bg(theme.bg_active)
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .rounded_full()
                                                        .bg(theme.accent)
                                                        .w(gpui::relative(ratio.max(0.03))),
                                                ),
                                        ),
                                )
                            })
                            .when(!is_busy && !has_update, |d| {
                                d.child(
                                    div()
                                        .px(px(14.0))
                                        .py(px(12.0))
                                        .rounded(px(10.0))
                                        .bg(if is_error { err_bg } else { theme.bg_subtle })
                                        .border_1()
                                        .border_color(if is_error {
                                            theme.status_err
                                        } else {
                                            theme.border_hairline
                                        })
                                        .flex()
                                        .items_center()
                                        .gap(px(11.0))
                                        .when(is_checking, |d2| {
                                            d2.child(
                                                div()
                                                    .w(px(26.0))
                                                    .h(px(26.0))
                                                    .rounded_full()
                                                    .bg(theme.accent_soft)
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(render_loading_dots(
                                                        "upd-chk-dots",
                                                        theme.accent,
                                                        3.5,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(1.5))
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(theme.text_primary)
                                                            .child("正在检查最新版本…"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(theme.text_muted)
                                                            .child("正在连接 GitHub Releases"),
                                                    ),
                                            )
                                        })
                                        .when(is_error, |d2| {
                                            d2.child(
                                                div()
                                                    .w(px(24.0))
                                                    .h(px(24.0))
                                                    .rounded_full()
                                                    .bg(theme.status_err)
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(icon_svg(
                                                        "icons/x.svg",
                                                        px(12.0),
                                                        gpui::white(),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(12.0))
                                                    .text_color(theme.status_err)
                                                    .child(status_msg.clone()),
                                            )
                                        })
                                        .when(!is_checking && !is_error, |d2| {
                                            d2.child(
                                                div()
                                                    .w(px(24.0))
                                                    .h(px(24.0))
                                                    .rounded_full()
                                                    .bg(ok_bg)
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(icon_svg(
                                                        "icons/check.svg",
                                                        px(13.0),
                                                        theme.status_ok,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(1.5))
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(theme.text_primary)
                                                            .child(status_msg.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(theme.text_muted)
                                                            .child(
                                                                "已是 GitHub Releases 最新稳定版",
                                                            ),
                                                    ),
                                            )
                                        }),
                                )
                            }),
                    )
                    // Inset Hairline + Seamless Unified Footer (0% square corner bleed!)
                    .child(div().mx(px(20.0)).h(px(1.0)).bg(theme.border_hairline))
                    .child(
                        div()
                            .px(px(20.0))
                            .py(px(13.0))
                            .rounded_b(px(13.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .id("btn-upd-recheck")
                                    .h(px(29.0))
                                    .px(px(10.0))
                                    .rounded(px(6.5))
                                    .when(!is_busy && !is_checking, |d| {
                                        d.hover(|s| s.bg(theme.bg_hover))
                                    })
                                    .opacity(if is_busy || is_checking { 0.45 } else { 1.0 })
                                    .flex()
                                    .items_center()
                                    .gap(px(5.5))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_secondary)
                                    .child(icon_svg(
                                        "icons/refresh.svg",
                                        px(12.5),
                                        theme.text_muted,
                                    ))
                                    .child(tr(lang, "重新检查", "Recheck"))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if !this.update_downloading
                                                && !this.update_installing
                                                && !is_checking
                                            {
                                                this.check_for_updates(cx);
                                            }
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .when(!is_busy && has_update, |d| {
                                        let skip_ver = self
                                            .update_available
                                            .as_ref()
                                            .map(|u| u.tag.clone())
                                            .unwrap_or_default();
                                        d.child(
                                            div()
                                                .id("btn-upd-skip-ver")
                                                .h(px(29.0))
                                                .px(px(11.0))
                                                .rounded(px(6.5))
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_muted)
                                                .child(tr(lang, "跳过此版本", "Skip Version"))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.data.skipped_update_version =
                                                            Some(skip_ver.clone());
                                                        this.update_modal_open = false;
                                                        this.persist();
                                                        this.show_toast(
                                                            format!("已跳过 v{skip_ver}"),
                                                            cx,
                                                        );
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                    })
                                    .when(!is_busy, |d| {
                                        d.child(
                                            div()
                                                .id("btn-upd-later")
                                                .h(px(29.0))
                                                .px(px(14.0))
                                                .rounded(px(6.5))
                                                .bg(theme.bg_subtle)
                                                .border_1()
                                                .border_color(theme.border_subtle)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_primary)
                                                .child(if has_update {
                                                    tr(lang, "稍后", "Later")
                                                } else {
                                                    tr(lang, "完成", "Done")
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.update_modal_open = false;
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                    })
                                    .when_some(self.update_available.clone(), |d, info| {
                                        d.child(
                                            div()
                                                .id("btn-upd-install-now")
                                                .h(px(29.0))
                                                .px(px(15.0))
                                                .rounded(px(6.5))
                                                .bg(theme.accent)
                                                .when(!is_busy, |x| {
                                                    x.hover(|s| s.bg(theme.accent_hover))
                                                })
                                                .shadow(shadow_accent(theme))
                                                .opacity(if is_busy { 0.72 } else { 1.0 })
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .cursor_pointer()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.accent_fg)
                                                .child(if self.update_installing {
                                                    "正在自动重启…".to_string()
                                                } else if self.update_downloading {
                                                    format!("下载中 {pct}%")
                                                } else {
                                                    format!(
                                                        "{} ({})",
                                                        tr(
                                                            lang,
                                                            "一键更新并重启",
                                                            "Update & Relaunch"
                                                        ),
                                                        info.tag
                                                    )
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        if !this.update_downloading
                                                            && !this.update_installing
                                                        {
                                                            this.download_and_install_update(cx);
                                                        }
                                                    }),
                                                ),
                                        )
                                    }),
                            ),
                    ),
            ))
    }

    pub(crate) fn render_prod_confirm_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let env_name = self
            .active_env()
            .map(|e| e.name.clone())
            .unwrap_or_else(|| "PROD".to_string());
        let (method, url) = self
            .active_request()
            .map(|r| (r.method_str().to_string(), r.url_str().to_string()))
            .unwrap_or_default();

        div()
            .id("prod-guard-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.prod_confirm_open = false;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-prod-guard",
                div()
                    .w(px(440.0))
                    .p(px(18.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.status_err)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon_svg("icons/shield.svg", px(18.0), theme.status_err))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.status_err)
                                    .child(format!("生产环境写操作确认 ({env_name})")),
                            ),
                    )
                    .child(
                        div()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(theme.bg_subtle)
                            .font_family(FONT_MONO)
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
                            .child(format!("{method} {url}")),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.text_secondary)
                            .child("当前处于生产环境，继续发送可能修改线上真实数据。请确认无误后再执行。"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("btn-prod-cancel")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_primary)
                                    .child("取消")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.prod_confirm_open = false;
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-prod-confirm")
                                    .h(px(30.0))
                                    .px(px(14.0))
                                    .rounded(px(7.0))
                                    .bg(theme.status_err)
                                    .hover(|s| s.opacity(0.9))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_fg)
                                    .child("确认发送到生产")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.execute_active_request_now(cx);
                                        }),
                                    ),
                            ),
                    ),
            ))
    }

    pub(crate) fn render_toolbox_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let focused = self.active_field == ActiveField::ToolboxInput;
        let out_copy = self.toolbox_output.clone();

        div()
            .id("toolbox-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.toolbox_open = false;
                    this.active_field = ActiveField::None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-toolbox-card",
                div()
                    .w(px(580.0))
                    .max_h(px(500.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(px(42.0))
                            .px(px(16.0))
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
                                    .child(icon_svg("icons/shield.svg", px(15.0), theme.accent))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child(format!("开发者工具箱 · JWT / Base64 / JSON 反转义 ({MOD_KEY}T)")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-close-toolbox")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(6.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg("icons/x.svg", px(13.0), theme.text_muted))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.toolbox_open = false;
                                            this.active_field = ActiveField::None;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .p(px(14.0))
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("toolbox-input-box")
                                    .min_h(px(74.0))
                                    .max_h(px(120.0))
                                    .p(px(9.0))
                                    .rounded(px(8.0))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if focused {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .overflow_y_scroll()
                                    .cursor_text()
                                    .font_family(FONT_MONO)
                                    .text_size(px(11.5))
                                    .text_color(if self.toolbox_input.is_empty() && !focused {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .child(if self.toolbox_input.is_empty() && !focused {
                                        div()
                                            .child("粘贴 JWT Token、Base64 字符串或转义 JSON...")
                                            .into_any_element()
                                    } else {
                                        self.render_with_caret_el(&self.toolbox_input, focused, cx)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.set_active_field(ActiveField::ToolboxInput);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("tb-jwt")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.accent)
                                            .hover(|s| s.bg(theme.accent_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.accent_fg)
                                            .child("解码 JWT")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    match decode_jwt(&this.toolbox_input) {
                                                        Ok((h, p)) => {
                                                            this.toolbox_output = format!(
                                                                "// Header\n{h}\n\n// Payload\n{p}"
                                                            );
                                                        }
                                                        Err(e) => this.toolbox_output = e,
                                                    }
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("tb-b64-enc")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("Base64 编码")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toolbox_output =
                                                        base64_encode(this.toolbox_input.as_bytes());
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("tb-b64-dec")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("Base64 解码")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toolbox_output =
                                                        match base64_decode(&this.toolbox_input) {
                                                            Ok(b) => String::from_utf8_lossy(&b)
                                                                .to_string(),
                                                            Err(e) => e,
                                                        };
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("tb-unescape")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("JSON 反转义")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toolbox_output =
                                                        match unescape_json_string(&this.toolbox_input) {
                                                            Ok(s) => s,
                                                            Err(e) => e,
                                                        };
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("tb-url-enc")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("URL 编码")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toolbox_output =
                                                        url_encode(&this.toolbox_input);
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("tb-url-dec")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("URL 解码")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toolbox_output =
                                                        match url_decode(&this.toolbox_input) {
                                                            Ok(s) => s,
                                                            Err(e) => e,
                                                        };
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("tb-strip-json5")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("去 JSON5 注释")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toolbox_output =
                                                        strip_json_comments(&this.toolbox_input);
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .when(!self.toolbox_output.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .id("tb-copy-out")
                                                .h(px(26.0))
                                                .px(px(10.0))
                                                .rounded(px(6.0))
                                                .bg(theme.accent_soft)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .text_color(theme.accent)
                                                .child("复制结果")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(
                                                                out_copy.clone(),
                                                            ),
                                                        );
                                                        this.show_toast("已复制工具箱结果", cx);
                                                    }),
                                                ),
                                        )
                                    }),
                            )
                            .when(!self.toolbox_output.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("toolbox-output-scroll")
                                        .max_h(px(210.0))
                                        .p(px(10.0))
                                        .rounded(px(8.0))
                                        .bg(theme.bg_subtle)
                                        .overflow_y_scroll()
                                        .font_family(FONT_MONO)
                                        .text_size(px(11.5))
                                        .line_height(px(18.0))
                                        .text_color(theme.text_primary)
                                        .child(self.toolbox_output.clone()),
                                )
                            }),
                    ),
            ))
    }

    pub(crate) fn render_save_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let name_focused = self.active_field == ActiveField::SaveReqName;
        let search_focused = self.active_field == ActiveField::SaveFolderSearch;
        let new_folder_focused = self.active_field == ActiveField::SaveNewFolderName;

        // Build breadcrumb path from root -> save_target_parent
        let mut breadcrumb: Vec<(Option<String>, String)> = vec![(None, "全部集合".to_string())];
        if let (Some(ws), Some(mut cur_id)) =
            (self.active_workspace(), self.save_target_parent.clone())
        {
            let mut chain: Vec<(Option<String>, String)> = Vec::new();
            let mut guard = 0;
            while guard < 16 {
                guard += 1;
                if let Some(node) = ws.nodes.iter().find(|n| n.id == cur_id) {
                    chain.push((Some(node.id.clone()), node.name.clone()));
                    if let Some(pid) = node.parent_id.clone() {
                        cur_id = pid;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            chain.reverse();
            breadcrumb.extend(chain);
        }
        let bc_total = breadcrumb.len();

        // Collect folders to display: either search matches across workspace or direct children of current dir
        let q = self.save_folder_search.trim().to_lowercase();
        let mut visible_dirs: Vec<(String, String)> = Vec::new();
        if let Some(ws) = self.active_workspace() {
            if !q.is_empty() {
                for n in &ws.nodes {
                    if !n.is_request() && n.name.to_lowercase().contains(&q) {
                        visible_dirs.push((n.id.clone(), n.name.clone()));
                    }
                }
            } else {
                for n in &ws.nodes {
                    if !n.is_request() && n.parent_id == self.save_target_parent {
                        visible_dirs.push((n.id.clone(), n.name.clone()));
                    }
                }
            }
        }

        div()
            .id("save-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.save_modal_open = false;
                    this.save_new_folder_open = false;
                    this.active_field = ActiveField::None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-save-modal",
                div()
                    .w(px(460.0))
                    .max_h(px(520.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(px(44.0))
                            .px(px(18.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child("保存请求"),
                            )
                            .child(
                                div()
                                    .id("btn-close-save-modal")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(6.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg("icons/x.svg", px(13.0), theme.text_muted))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.save_modal_open = false;
                                            this.save_new_folder_open = false;
                                            this.active_field = ActiveField::None;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(18.0))
                            .pb(px(16.0))
                            .pt(px(2.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_secondary)
                                            .child("请求名称"),
                                    )
                                    .child(
                                        div()
                                            .id("save-req-name-input")
                                            .h(px(34.0))
                                            .px(px(10.0))
                                            .rounded(px(7.0))
                                            .bg(theme.bg_input)
                                            .border_1()
                                            .border_color(if name_focused {
                                                theme.border_focus
                                            } else {
                                                theme.border_subtle
                                            })
                                            .flex()
                                            .items_center()
                                            .cursor_text()
                                            .text_size(px(12.5))
                                            .text_color(theme.text_primary)
                                            .child(self.render_with_caret_el(
                                                &self.save_req_name,
                                                name_focused,
                                                cx,
                                            ))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.set_active_field(ActiveField::SaveReqName);
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(7.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_secondary)
                                            .child("保存到集合目录"),
                                    )
                                    .child(
                                        // Clickable breadcrumb bar
                                        div()
                                            .flex()
                                            .items_center()
                                            .flex_wrap()
                                            .gap(px(4.0))
                                            .children(
                                                breadcrumb
                                                    .into_iter()
                                                    .enumerate()
                                                    .map(|(i, (target_id, label))| {
                                                        let is_last = i + 1 == bc_total;
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(4.0))
                                                            .when(i > 0, |d| {
                                                                d.child(
                                                                    div()
                                                                        .text_size(px(11.0))
                                                                        .text_color(theme.text_muted)
                                                                        .child(">"),
                                                                )
                                                            })
                                                            .child(
                                                                div()
                                                                    .id(SharedString::from(format!(
                                                                        "save-bc-{i}"
                                                                    )))
                                                                    .px(px(3.0))
                                                                    .rounded(px(4.0))
                                                                    .hover(|s| s.bg(theme.bg_hover))
                                                                    .cursor_pointer()
                                                                    .text_size(px(11.5))
                                                                    .font_weight(if is_last {
                                                                        FontWeight::SEMIBOLD
                                                                    } else {
                                                                        FontWeight::NORMAL
                                                                    })
                                                                    .text_color(if is_last {
                                                                        theme.text_primary
                                                                    } else {
                                                                        theme.text_muted
                                                                    })
                                                                    .child(label)
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        cx.listener(move |this, _, _, cx| {
                                                                            cx.stop_propagation();
                                                                            this.save_target_parent =
                                                                                target_id.clone();
                                                                            this.save_folder_search.clear();
                                                                            cx.notify();
                                                                        }),
                                                                    ),
                                                            )
                                                    })
                                                    .collect::<Vec<_>>(),
                                            ),
                                    )
                                    .child(
                                        // Search folders input
                                        div()
                                            .id("save-folder-search")
                                            .h(px(30.0))
                                            .px(px(9.0))
                                            .rounded(px(7.0))
                                            .bg(theme.bg_subtle)
                                            .border_1()
                                            .border_color(if search_focused {
                                                theme.border_focus
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_text()
                                            .child(icon_svg(
                                                "icons/search.svg",
                                                px(12.0),
                                                theme.text_muted,
                                            ))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_primary)
                                                    .child(self.render_with_caret_or_placeholder(
                                                        &self.save_folder_search,
                                                        "搜索集合或文件夹...",
                                                        search_focused,
                                                        theme,
                                                        cx,
                                                    )),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    window.focus(&this.focus_handle, cx);
                                                    this.set_active_field(
                                                        ActiveField::SaveFolderSearch,
                                                    );
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("save-folder-list")
                                            .h(px(195.0))
                                            .overflow_y_scroll()
                                            .p(px(4.0))
                                            .rounded(px(8.0))
                                            .bg(theme.bg_surface)
                                            .border_1()
                                            .border_color(theme.border_hairline)
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .when(visible_dirs.is_empty(), |d| {
                                                d.items_center().justify_center().child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(theme.text_muted)
                                                        .child(if !q.is_empty() {
                                                            "未找到匹配的集合或文件夹"
                                                        } else {
                                                            "当前目录下暂无子文件夹，可直接点击「保存」"
                                                        }),
                                                )
                                            })
                                            .children(visible_dirs.into_iter().map(
                                                |(fid, fname)| {
                                                    let fid_c = fid.clone();
                                                    let fid_ren = fid.clone();
                                                    let fid_rc = fid.clone();
                                                    let fname_ren = fname.clone();
                                                    let fname_rc = fname.clone();
                                                    let is_renaming =
                                                        self.save_rename_folder_id.as_deref()
                                                            == Some(fid.as_str());
                                                    let ren_focused = self.active_field
                                                        == ActiveField::SaveRenameFolder;
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "sdir-{fid}"
                                                        )))
                                                        .h(px(36.0))
                                                        .px(px(10.0))
                                                        .rounded(px(7.0))
                                                        .hover(|s| s.bg(theme.bg_hover))
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap(px(6.0))
                                                        .cursor_pointer()
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(8.0))
                                                                .flex_1()
                                                                .min_w_0()
                                                                .child(icon_svg(
                                                                    "icons/folder.svg",
                                                                    px(14.5),
                                                                    theme.text_muted,
                                                                ))
                                                                .child(if is_renaming {
                                                                    div()
                                                                        .flex_1()
                                                                        .h(px(26.0))
                                                                        .px(px(6.0))
                                                                        .rounded(px(5.0))
                                                                        .bg(theme.bg_input)
                                                                        .border_1()
                                                                        .border_color(theme.border_focus)
                                                                        .flex()
                                                                        .items_center()
                                                                        .text_size(px(13.0))
                                                                        .text_color(theme.text_primary)
                                                                        .child(self.render_with_caret_el(
                                                                            &self.save_rename_folder_name,
                                                                            ren_focused,
                                                                            cx,
                                                                        ))
                                                                        .into_any_element()
                                                                } else {
                                                                    div()
                                                                        .min_w_0()
                                                                        .text_size(px(13.0))
                                                                        .text_color(
                                                                            theme.text_primary,
                                                                        )
                                                                        .whitespace_nowrap()
                                                                        .truncate()
                                                                        .child(fname)
                                                                        .into_any_element()
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(4.0))
                                                                .child(
                                                                    div()
                                                                        .id(SharedString::from(
                                                                            format!("sdir-ren-{fid}"),
                                                                        ))
                                                                        .w(px(22.0))
                                                                        .h(px(22.0))
                                                                        .rounded(px(4.0))
                                                                        .hover(|s| {
                                                                            s.bg(theme.bg_subtle)
                                                                        })
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .child(icon_svg(
                                                                            "icons/edit.svg",
                                                                            px(11.5),
                                                                            theme.text_muted,
                                                                        ))
                                                                        .on_mouse_down(
                                                                            MouseButton::Left,
                                                                            cx.listener(
                                                                                move |this, _, _, cx| {
                                                                                    cx.stop_propagation();
                                                                                    this.save_rename_folder_id = Some(fid_ren.clone());
                                                                                    this.save_rename_folder_name = fname_ren.clone();
                                                                                    this.set_active_field(ActiveField::SaveRenameFolder);
                                                                                    cx.notify();
                                                                                },
                                                                            ),
                                                                        ),
                                                                )
                                                                .child(icon_svg(
                                                                    "icons/chevron-right.svg",
                                                                    px(12.5),
                                                                    theme.text_muted,
                                                                )),
                                                        )
                                                        .on_mouse_down(
                                                            MouseButton::Right,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.save_rename_folder_id =
                                                                    Some(fid_rc.clone());
                                                                this.save_rename_folder_name =
                                                                    fname_rc.clone();
                                                                this.set_active_field(
                                                                    ActiveField::SaveRenameFolder,
                                                                );
                                                                cx.notify();
                                                            }),
                                                        )
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                if this.save_rename_folder_id.is_some()
                                                                {
                                                                    return;
                                                                }
                                                                this.save_target_parent =
                                                                    Some(fid_c.clone());
                                                                this.save_folder_search.clear();
                                                                cx.notify();
                                                            }),
                                                        )
                                                },
                                            )),
                                    ),
                            )
                            .when(self.save_new_folder_open, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .id("save-new-folder-input")
                                                .flex_1()
                                                .h(px(28.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_input)
                                                .border_1()
                                                .border_color(if new_folder_focused {
                                                    theme.border_focus
                                                } else {
                                                    theme.border_subtle
                                                })
                                                .flex()
                                                .items_center()
                                                .cursor_text()
                                                .text_size(px(12.0))
                                                .text_color(
                                                    if self.save_new_folder_name.is_empty()
                                                        && !new_folder_focused
                                                    {
                                                        theme.text_muted
                                                    } else {
                                                        theme.text_primary
                                                    },
                                                )
                                                .child(
                                                    if self.save_new_folder_name.is_empty()
                                                        && !new_folder_focused
                                                    {
                                                        div()
                                                            .child(if self.save_target_parent.is_none() {
                                                                "输入新集合名称，回车创建..."
                                                            } else {
                                                                "输入新文件夹名称，回车创建..."
                                                            })
                                                            .into_any_element()
                                                    } else {
                                                        self.render_with_caret_el(
                                                            &self.save_new_folder_name,
                                                            new_folder_focused,
                                                            cx,
                                                        )
                                                    },
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.set_active_field(
                                                            ActiveField::SaveNewFolderName,
                                                        );
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("btn-save-new-folder-ok")
                                                .h(px(28.0))
                                                .px(px(10.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_subtle)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_primary)
                                                .child("创建")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.create_folder_in_save_modal(cx);
                                                    }),
                                                ),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .pt(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .id("btn-save-new-folder")
                                            .h(px(28.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child(icon_svg(
                                                "icons/folder.svg",
                                                px(12.5),
                                                theme.text_muted,
                                            ))
                                            .child(if self.save_target_parent.is_none() {
                                                "新建集合"
                                            } else {
                                                "新建文件夹"
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.save_new_folder_open =
                                                        !this.save_new_folder_open;
                                                    if this.save_new_folder_open {
                                                        this.save_new_folder_name.clear();
                                                        this.set_active_field(
                                                            ActiveField::SaveNewFolderName,
                                                        );
                                                    } else {
                                                        this.set_active_field(
                                                            ActiveField::SaveReqName,
                                                        );
                                                    }
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .id("btn-save-modal-cancel")
                                                    .h(px(30.0))
                                                    .px(px(12.0))
                                                    .rounded(px(7.0))
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_secondary)
                                                    .child("取消")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.save_modal_open = false;
                                                            this.save_new_folder_open = false;
                                                            this.active_field = ActiveField::None;
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("btn-save-modal-ok")
                                                    .h(px(30.0))
                                                    .px(px(16.0))
                                                    .rounded(px(7.0))
                                                    .bg(theme.accent)
                                                    .hover(|s| s.bg(theme.accent_hover))
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.accent_fg)
                                                    .child("保存")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.confirm_save_modal(cx);
                                                        }),
                                                    ),
                                            ),
                                    ),
                            ),
                    ),
            ))
    }

    pub(crate) fn render_delete_confirm_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(target_id) = self.pending_delete_id.clone() else {
            return div().into_any_element();
        };
        let (name, is_req) = self
            .active_workspace()
            .and_then(|w| w.nodes.iter().find(|n| n.id == target_id))
            .map(|n| (n.name.clone(), n.is_request()))
            .unwrap_or_else(|| ("未知项".to_string(), true));
        let desc_count = self
            .collect_descendant_ids(&target_id)
            .len()
            .saturating_sub(1);

        div()
            .id("del-confirm-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.pending_delete_id = None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-del-confirm",
                div()
                    .w(px(400.0))
                    .p(px(18.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon_svg("icons/trash.svg", px(16.0), theme.status_err))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_primary)
                                    .child(if is_req { "确认删除接口？" } else { "确认删除目录？" }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .text_color(theme.text_secondary)
                            .child(if !is_req && desc_count > 0 {
                                format!(
                                    "即将删除「{name}」及其包含的 {desc_count} 个子接口/子文件夹，此操作不可撤销。"
                                )
                            } else {
                                format!("即将永久删除「{name}」，此操作不可撤销。")
                            }),
                    )
                    .child(
                        div()
                            .pt(px(4.0))
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("btn-del-cancel")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_primary)
                                    .child("取消")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.pending_delete_id = None;
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-del-confirm")
                                    .h(px(30.0))
                                    .px(px(14.0))
                                    .rounded(px(7.0))
                                    .bg(theme.status_err)
                                    .hover(|s| s.opacity(0.9))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_fg)
                                    .child("确认删除")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.delete_request(&target_id, cx);
                                        }),
                                    ),
                            ),
                    ),
            ))
            .into_any_element()
    }

    pub(crate) fn render_close_tab_confirm_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(target_id) = self.pending_close_tab_id.clone() else {
            return div().into_any_element();
        };
        let node = self
            .active_workspace()
            .and_then(|w| w.nodes.iter().find(|n| n.id == target_id));
        let name = node
            .map(|n| n.name.clone())
            .unwrap_or_else(|| "未命名接口".to_string());
        let is_draft = node.is_some_and(|n| n.is_draft == Some(true));
        let lang = &self.data.language;
        let id_discard = target_id.clone();
        let id_save = target_id.clone();

        div()
            .id("close-tab-confirm-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.pending_close_tab_id = None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-close-tab-confirm",
                div()
                    .w(px(390.0))
                    .p(px(20.0))
                    .rounded(px(theme.radius_lg))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon_svg("icons/save.svg", px(16.0), theme.accent))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_primary)
                                    .child(tr(lang, "保存未保存的更改？", "Save unsaved changes?")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(19.0))
                            .text_color(theme.text_secondary)
                            .child(format!("「{name}」有尚未保存的修改，关闭前是否需要保存？")),
                    )
                    .child(
                        div()
                            .pt(px(4.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("btn-close-tab-discard")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(theme.radius_sm))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(theme.status_err)
                                    .child(tr(lang, "不保存", "Don't Save"))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.force_close_tab(&id_discard, cx);
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("btn-close-tab-cancel")
                                            .h(px(30.0))
                                            .px(px(12.0))
                                            .rounded(px(theme.radius_sm))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_primary)
                                            .child(tr(lang, "取消", "Cancel"))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.pending_close_tab_id = None;
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-close-tab-save")
                                            .h(px(30.0))
                                            .px(px(14.0))
                                            .rounded(px(theme.radius_sm))
                                            .bg(theme.accent)
                                            .hover(|s| s.bg(theme.accent_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.accent_fg)
                                            .child(if is_draft {
                                                tr(lang, "去保存...", "Save...")
                                            } else {
                                                tr(lang, "保存并关闭", "Save & Close")
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.pending_close_tab_id = None;
                                                    if is_draft {
                                                        this.select_request(id_save.clone(), cx);
                                                        this.handle_save_request(cx);
                                                    } else {
                                                        this.persist();
                                                        this.force_close_tab(&id_save, cx);
                                                        this.show_toast("已保存并关闭标签", cx);
                                                    }
                                                }),
                                            ),
                                    ),
                            ),
                    ),
            ))
            .into_any_element()
    }

    pub(crate) fn render_find_replace_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let f_foc = self.active_field == ActiveField::FindQuery;
        let r_foc = self.active_field == ActiveField::ReplaceQuery;
        div()
            .id("findrep-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.find_replace_open = false;
                    this.active_field = ActiveField::None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-findrep",
                div()
                    .w(px(460.0))
                    .p(px(18.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(format!("全局查找替换 ({MOD_KEY}{SHIFT_KEY}H)")),
                    )
                    .child(
                        div()
                            .id("fr-find-in")
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded(px(7.0))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(if f_foc {
                                theme.border_focus
                            } else {
                                theme.border_subtle
                            })
                            .flex()
                            .items_center()
                            .cursor_text()
                            .font_family(FONT_MONO)
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(self.render_with_caret_or_placeholder(
                                &self.find_query,
                                "查找内容（如 http://10.216.10.82:8088）...",
                                f_foc,
                                theme,
                                cx,
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    window.focus(&this.focus_handle, cx);
                                    this.set_active_field(ActiveField::FindQuery);
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("fr-rep-in")
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded(px(7.0))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(if r_foc {
                                theme.border_focus
                            } else {
                                theme.border_subtle
                            })
                            .flex()
                            .items_center()
                            .cursor_text()
                            .font_family(FONT_MONO)
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(self.render_with_caret_or_placeholder(
                                &self.replace_query,
                                "替换为（如 {{baseUrl}}）...",
                                r_foc,
                                theme,
                                cx,
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    window.focus(&this.focus_handle, cx);
                                    this.set_active_field(ActiveField::ReplaceQuery);
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("btn-fr-cancel")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_primary)
                                    .child("取消")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.find_replace_open = false;
                                            this.active_field = ActiveField::None;
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-fr-run")
                                    .h(px(30.0))
                                    .px(px(14.0))
                                    .rounded(px(7.0))
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_fg)
                                    .child("全部替换")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.run_global_find_replace(cx);
                                        }),
                                    ),
                            ),
                    ),
            ))
    }

    pub(crate) fn render_shortcuts_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let items = [
            (format!("{MOD_KEY}{ENTER_KEY} / F5"), "发送当前请求"),
            (format!("{MOD_KEY}K"), "全局命令面板 / 搜索接口"),
            (format!("{MOD_KEY}T"), "开发者工具箱 (JWT / Base64)"),
            (format!("{MOD_KEY}S"), "保存请求 / 弹出草稿保存框"),
            (format!("{MOD_KEY}N"), "新建空白请求"),
            (format!("{MOD_KEY}D"), "复制当前请求"),
            (format!("{MOD_KEY}W"), "关闭当前标签页"),
            (format!("{MOD_KEY}L"), "聚焦 URL 地址栏"),
            (format!("{MOD_KEY}F"), "聚焦侧边栏搜索"),
            (format!("{MOD_KEY}B"), "展开/收起侧边栏"),
            ("F2".to_string(), "重命名当前接口"),
            (
                format!("{MOD_KEY}{SHIFT_KEY}H"),
                "全局查找替换 URL / Header",
            ),
            (
                if cfg!(target_os = "macos") {
                    format!("{MOD_KEY}Z / {MOD_KEY}{SHIFT_KEY}Z")
                } else {
                    format!("{MOD_KEY}Z / {MOD_KEY}Y")
                },
                "撤销 / 重做编辑",
            ),
            (format!("{MOD_KEY}1 ~ {MOD_KEY}5"), "快速切换请求区 Tab"),
            (format!("{MOD_KEY},"), "打开设置面板"),
            (format!("{MOD_KEY}/"), "打开/关闭本快捷键速查表"),
        ];
        div()
            .id("shortcuts-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.shortcuts_open = false;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-shortcuts",
                div()
                    .w(px(460.0))
                    .p(px(18.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(format!("WePost 快捷键速查表 ({MOD_KEY}/)")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .children(items.into_iter().map(|(k, desc)| {
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .py(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child(desc),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(4.0))
                                            .bg(theme.bg_subtle)
                                            .font_family(FONT_MONO)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_primary)
                                            .child(k),
                                    )
                            })),
                    ),
            ))
    }

    pub(crate) fn render_field_note_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some((field_key, draft, shared)) = self.field_note_modal.clone() else {
            return div().into_any_element();
        };
        let input_focused = self.active_field == ActiveField::FieldNoteText;

        div()
            .id("field-note-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.field_note_modal = None;
                    this.active_field = ActiveField::None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-field-note-card",
                div()
                    .id("field-note-card")
                    .w(px(420.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(px(42.0))
                            .px(px(16.0))
                            .border_b_1()
                            .border_color(theme.border_hairline)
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
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child("字段注释"),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(4.0))
                                            .bg(theme.accent_soft)
                                            .font_family(FONT_MONO)
                                            .text_size(px(11.0))
                                            .text_color(theme.accent)
                                            .child(field_key),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-close-field-note")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(6.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg("icons/x.svg", px(13.0), theme.text_muted))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.field_note_modal = None;
                                            this.active_field = ActiveField::None;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .p(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(theme.text_muted)
                                    .child("填写备注后，每次请求响应中同名字段后将自动显示 // 注释；留空保存即清除注释。"),
                            )
                            .child(
                                div()
                                    .id("field-note-input")
                                    .h(px(34.0))
                                    .px(px(10.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if input_focused {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .cursor_text()
                                    .text_size(px(12.5))
                                    .text_color(if draft.is_empty() && !input_focused {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .child(if draft.is_empty() && !input_focused {
                                        div()
                                            .child("例如：用户唯一标识 / 订单状态 (0待付 1已付)")
                                            .into_any_element()
                                    } else {
                                        self.render_with_caret_el(&draft, input_focused, cx)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.set_active_field(ActiveField::FieldNoteText);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("field-note-share-toggle")
                                    .flex()
                                    .items_center()
                                    .gap(px(7.0))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some((_, _, sh)) = this.field_note_modal.as_mut()
                                            {
                                                *sh = !*sh;
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w(px(15.0))
                                            .h(px(15.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if shared {
                                                theme.accent
                                            } else {
                                                theme.border_subtle
                                            })
                                            .bg(if shared {
                                                theme.accent
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(shared, |d| {
                                                d.child(icon_svg(
                                                    "icons/check.svg",
                                                    px(10.0),
                                                    theme.accent_fg,
                                                ))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_secondary)
                                            .child("同步到工作区共享字段字典（其他接口同名字段自动复用）"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(16.0))
                            .py(px(10.0))
                            .rounded_b(px(13.0))
                            .bg(theme.bg_subtle)
                            .border_t_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("btn-cancel-field-note")
                                    .px(px(12.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_surface)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .child("取消")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.field_note_modal = None;
                                            this.active_field = ActiveField::None;
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-commit-field-note")
                                    .px(px(14.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.accent_fg)
                                    .child(format!("保存 ({})", ENTER_KEY))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.commit_field_note_modal(cx);
                                        }),
                                    ),
                            ),
                    ),
            ))
            .into_any_element()
    }

    pub(crate) fn render_codegen_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ui_lang = &self.data.language;
        let active_req = self.active_request();
        let req_method = active_req
            .map(|r| r.method_str().to_string())
            .unwrap_or_else(|| "GET".to_string());
        let req_name = active_req
            .map(|r| r.name.clone())
            .unwrap_or_else(|| tr(ui_lang, "未选择请求", "No Request Selected").to_string());
        let code = active_req
            .map(|r| generate_code(r, self.active_env(), self.codegen_lang))
            .unwrap_or_else(|| "// 请先选择一个请求".to_string());
        let code_copy = code.clone();

        let syntax_lang = match self.codegen_lang {
            CodeLang::Curl => "bash",
            CodeLang::JavaOkHttp | CodeLang::JavaHutool => "java",
            CodeLang::PythonRequests | CodeLang::PythonHttpx => "python",
            CodeLang::JsFetch | CodeLang::TsFetch => "ts",
            CodeLang::GoHttp => "go",
            CodeLang::RustReqwest => "rust",
            CodeLang::CSharpHttpClient => "csharp",
        };
        let lang_meta = |lang: CodeLang| -> (&'static str, gpui::Hsla) {
            match lang {
                CodeLang::Curl => ("SH", gpui::rgb(0x10b981).into()),
                CodeLang::JavaOkHttp | CodeLang::JavaHutool => ("JV", gpui::rgb(0xf59e0b).into()),
                CodeLang::PythonRequests | CodeLang::PythonHttpx => {
                    ("PY", gpui::rgb(0x3b82f6).into())
                }
                CodeLang::JsFetch => ("JS", gpui::rgb(0xeab308).into()),
                CodeLang::TsFetch => ("TS", gpui::rgb(0x0284c7).into()),
                CodeLang::GoHttp => ("GO", gpui::rgb(0x06b6d4).into()),
                CodeLang::RustReqwest => ("RS", gpui::rgb(0xf97316).into()),
                CodeLang::CSharpHttpClient => ("C#", gpui::rgb(0x8b5cf6).into()),
            }
        };

        let line_count = code.lines().count().max(1);
        let char_count = code.chars().count();
        let code_hl = highlight_code_block(&code, syntax_lang, theme);
        let code_blk_idx = self.push_selectable_block(code.clone());
        let selectable_code = self.render_selectable_ai_text(
            code_blk_idx,
            code,
            &code_hl,
            &[],
            12.2,
            1.66,
            theme.text_primary,
            FontWeight::NORMAL,
            true,
            theme,
            cx,
        );
        let gutter_nums: String = (1..=line_count)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let m_col = method_color(theme, &req_method);
        let m_bg = method_tint_bg(theme, &req_method);

        div()
            .id("codegen-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.codegen_modal_open = false;
                    this.clear_ai_selection();
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-codegen-modal",
                div()
                    .w(px(860.0))
                    .h(px(560.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    // Left: Sleek Language Rail
                    .child(
                        div()
                            .w(px(204.0))
                            .h_full()
                            .flex_shrink_0()
                            .rounded_l(px(13.0))
                            .bg(theme.bg_window)
                            .border_r_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(48.0))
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
                                            .gap(px(7.0))
                                            .child(icon_svg(
                                                "icons/code.svg",
                                                px(14.0),
                                                theme.accent,
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_primary)
                                                    .child(tr(ui_lang, "生成代码", "Code Snippet")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded_full()
                                            .bg(theme.bg_subtle)
                                            .font_family(FONT_MONO)
                                            .text_size(px(10.0))
                                            .text_color(theme.text_muted)
                                            .child("10"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("codegen-lang-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .p(px(8.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.5))
                                    .children(CodeLang::ALL.iter().copied().map(|lang| {
                                        let active = self.codegen_lang == lang;
                                        let (tag, tag_col) = lang_meta(lang);
                                        let mut tag_bg = tag_col;
                                        tag_bg.a = if theme.is_dark { 0.16 } else { 0.11 };
                                        div()
                                            .id(SharedString::from(format!("clang-{lang:?}")))
                                            .relative()
                                            .h(px(34.0))
                                            .px(px(10.0))
                                            .rounded(px(8.0))
                                            .bg(if active {
                                                theme.accent_soft
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(
                                                |s| {
                                                    if active { s } else { s.bg(theme.bg_hover) }
                                                },
                                            )
                                            .flex()
                                            .items_center()
                                            .gap(px(9.0))
                                            .cursor_pointer()
                                            .when(active, |d| {
                                                d.child(
                                                    div()
                                                        .w(px(2.5))
                                                        .h(px(14.0))
                                                        .rounded_full()
                                                        .bg(theme.accent)
                                                        .flex_shrink_0(),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .w(px(24.0))
                                                    .h(px(18.0))
                                                    .rounded(px(4.5))
                                                    .bg(tag_bg)
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(9.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(tag_col)
                                                    .child(tag),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(12.0))
                                                    .font_weight(if active {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .text_color(if active {
                                                        theme.text_primary
                                                    } else {
                                                        theme.text_secondary
                                                    })
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(lang.label()),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.codegen_lang = lang;
                                                    this.clear_ai_selection();
                                                    cx.notify();
                                                }),
                                            )
                                    })),
                            )
                            .child(
                                div()
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .border_t_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .text_size(px(10.5))
                                    .text_color(theme.text_muted)
                                    .child(tr(
                                        ui_lang,
                                        "↑↓ 切换语言 · Esc 关闭",
                                        "↑↓ Switch · Esc Close",
                                    )),
                            ),
                    )
                    // Right: Syntax-Highlighted Selectable Code Editor
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded_r(px(13.0))
                            .bg(theme.bg_surface)
                            .flex()
                            .flex_col()
                            // Editor Header
                            .child(
                                div()
                                    .h(px(48.0))
                                    .px(px(16.0))
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .px(px(6.5))
                                                    .py(px(2.0))
                                                    .rounded(px(5.0))
                                                    .bg(m_bg)
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(m_col)
                                                    .flex_shrink_0()
                                                    .child(method_short_label(&req_method)),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(req_name),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .id("btn-codegen-copy")
                                                    .h(px(28.0))
                                                    .px(px(12.0))
                                                    .rounded(px(7.0))
                                                    .bg(theme.accent)
                                                    .hover(|s| s.bg(theme.accent_hover))
                                                    .shadow(shadow_accent(theme))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .cursor_pointer()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.accent_fg)
                                                    .child(icon_svg(
                                                        "icons/copy.svg",
                                                        px(11.5),
                                                        theme.accent_fg,
                                                    ))
                                                    .child(tr(ui_lang, "复制代码", "Copy Code"))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            cx.write_to_clipboard(
                                                                ClipboardItem::new_string(
                                                                    code_copy.clone(),
                                                                ),
                                                            );
                                                            this.show_toast(
                                                                format!(
                                                                    "已复制 {} 代码",
                                                                    this.codegen_lang.label()
                                                                ),
                                                                cx,
                                                            );
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("btn-close-codegen")
                                                    .w(px(26.0))
                                                    .h(px(26.0))
                                                    .rounded(px(6.0))
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .child(icon_svg(
                                                        "icons/x.svg",
                                                        px(13.0),
                                                        theme.text_muted,
                                                    ))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            this.codegen_modal_open = false;
                                                            this.clear_ai_selection();
                                                            cx.notify();
                                                        }),
                                                    ),
                                            ),
                                    ),
                            )
                            // Editor Canvas with Gutter + Highlighted Selectable Code
                            .child(
                                div()
                                    .id("codegen-body-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .px(px(14.0))
                                    .py(px(14.0))
                                    .child(animate_reveal(
                                        SharedString::from(format!(
                                            "codegen-reveal-{:?}",
                                            self.codegen_lang
                                        )),
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_start()
                                            .gap(px(12.0))
                                            .child(
                                                div()
                                                    .min_w(px(26.0))
                                                    .flex_shrink_0()
                                                    .pr(px(6.0))
                                                    .border_r_1()
                                                    .border_color(theme.border_hairline)
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(11.5))
                                                    .line_height(px(12.2 * 1.66))
                                                    .text_color(theme.text_muted)
                                                    .opacity(0.55)
                                                    .text_right()
                                                    .child(gutter_nums),
                                            )
                                            .child(div().flex_1().min_w_0().child(selectable_code)),
                                    )),
                            )
                            // Editor Footer
                            .child(
                                div()
                                    .h(px(30.0))
                                    .px(px(16.0))
                                    .rounded_br(px(13.0))
                                    .bg(theme.bg_window)
                                    .border_t_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(10.5))
                                    .text_color(theme.text_muted)
                                    .child(div().font_family(FONT_MONO).child(format!(
                                        "{} · {} 行 · {} 字符",
                                        self.codegen_lang.label(),
                                        line_count,
                                        char_count
                                    )))
                                    .child(tr(
                                        ui_lang,
                                        "支持鼠标拖选部分代码 · ⌘C 复制",
                                        "Drag to select · ⌘C to copy",
                                    )),
                            ),
                    ),
            ))
    }

    pub(crate) fn render_cookies_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let dom_f = self.active_field == ActiveField::CookieDomain;
        let name_f = self.active_field == ActiveField::CookieName;
        let val_f = self.active_field == ActiveField::CookieValue;

        div()
            .id("cookies-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.cookies_modal_open = false;
                    this.active_field = ActiveField::None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-cookies-modal",
                div()
                    .w(px(620.0))
                    .max_h(px(520.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(px(44.0))
                            .px(px(16.0))
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(format!(
                                        "Cookie 管理器 ({} 条 · 自动捕获并随域名携带)",
                                        self.data.cookies.len()
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("btn-cookies-clear-all")
                                            .h(px(24.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.0))
                                            .text_color(theme.status_err)
                                            .child("清空全部")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.data.cookies.clear();
                                                    this.persist();
                                                    this.show_toast("已清空所有 Cookie", cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-close-cookies")
                                            .w(px(24.0))
                                            .h(px(24.0))
                                            .rounded(px(6.0))
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .child(icon_svg(
                                                "icons/x.svg",
                                                px(13.0),
                                                theme.text_muted,
                                            ))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.cookies_modal_open = false;
                                                    this.active_field = ActiveField::None;
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        // Quick add cookie row
                        div()
                            .px(px(14.0))
                            .py(px(10.0))
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("ck-in-domain")
                                    .w(px(160.0))
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if dom_f {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .cursor_text()
                                    .text_size(px(11.5))
                                    .text_color(if self.new_cookie_domain.is_empty() && !dom_f {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .child(if self.new_cookie_domain.is_empty() && !dom_f {
                                        div().child("域名 (example.com)").into_any_element()
                                    } else {
                                        self.render_with_caret_el(
                                            &self.new_cookie_domain,
                                            dom_f,
                                            cx,
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.set_active_field(ActiveField::CookieDomain);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("ck-in-name")
                                    .w(px(120.0))
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if name_f {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .cursor_text()
                                    .text_size(px(11.5))
                                    .text_color(if self.new_cookie_name.is_empty() && !name_f {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .child(if self.new_cookie_name.is_empty() && !name_f {
                                        div().child("Cookie 名").into_any_element()
                                    } else {
                                        self.render_with_caret_el(&self.new_cookie_name, name_f, cx)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.set_active_field(ActiveField::CookieName);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("ck-in-val")
                                    .flex_1()
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if val_f {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .cursor_text()
                                    .text_size(px(11.5))
                                    .text_color(if self.new_cookie_value.is_empty() && !val_f {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .child(if self.new_cookie_value.is_empty() && !val_f {
                                        div().child("值 (Value)").into_any_element()
                                    } else {
                                        self.render_with_caret_el(&self.new_cookie_value, val_f, cx)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.set_active_field(ActiveField::CookieValue);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-ck-add")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_fg)
                                    .child("添加")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            let d = this.new_cookie_domain.trim().to_string();
                                            let n = this.new_cookie_name.trim().to_string();
                                            let v = this.new_cookie_value.trim().to_string();
                                            if d.is_empty() || n.is_empty() {
                                                this.show_toast("请填写域名和 Cookie 名称", cx);
                                                return;
                                            }
                                            if let Some(ex) = this
                                                .data
                                                .cookies
                                                .iter_mut()
                                                .find(|c| c.domain == d && c.name == n)
                                            {
                                                ex.value = v;
                                            } else {
                                                this.data.cookies.push(CookieRecord {
                                                    id: new_id(),
                                                    domain: d,
                                                    name: n,
                                                    value: v,
                                                    path: "/".to_string(),
                                                    secure: false,
                                                    http_only: false,
                                                    same_site: None,
                                                    expires_at: None,
                                                    host_only: false,
                                                });
                                            }
                                            this.new_cookie_name.clear();
                                            this.new_cookie_value.clear();
                                            this.persist();
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("cookies-list-scroll")
                            .flex_1()
                            .min_h(px(220.0))
                            .max_h(px(340.0))
                            .overflow_y_scroll()
                            .p(px(10.0))
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .when(self.data.cookies.is_empty(), |d| {
                                d.items_center().justify_center().child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(theme.text_muted)
                                        .child("暂无 Cookie（请求返回 Set-Cookie 时将自动捕获）"),
                                )
                            })
                            .children(self.data.cookies.iter().enumerate().map(|(idx, ck)| {
                                let ck_id = ck.id.clone();
                                div()
                                    .id(SharedString::from(format!("ck-row-{idx}")))
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_window)
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .w(px(150.0))
                                                    .flex_shrink_0()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(11.0))
                                                    .text_color(theme.accent)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(ck.domain.clone()),
                                            )
                                            .child(
                                                div()
                                                    .w(px(120.0))
                                                    .flex_shrink_0()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(ck.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_secondary)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(ck.value.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("ck-del-{idx}")))
                                            .w(px(22.0))
                                            .h(px(22.0))
                                            .rounded(px(4.0))
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .child(icon_svg(
                                                "icons/trash.svg",
                                                px(12.0),
                                                theme.text_muted,
                                            ))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.data.cookies.retain(|c| c.id != ck_id);
                                                    this.persist();
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                            })),
                    ),
            ))
    }

    pub(crate) fn render_model_gen_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut merged_notes: HashMap<String, String> = self
            .active_workspace()
            .map(|w| w.shared_field_notes.clone())
            .unwrap_or_default();
        let req_name = self
            .active_request()
            .map(|r| {
                for (k, v) in &r.response_notes {
                    merged_notes.insert(k.clone(), v.clone());
                }
                r.name.clone()
            })
            .unwrap_or_else(|| "ResponseModel".to_string());
        let resp_body = self
            .active_req_id
            .as_deref()
            .and_then(|id| self.responses.get(id))
            .and_then(|st| match st {
                ResponseState::Success(r) => Some(r.body.as_str()),
                _ => None,
            })
            .or_else(|| {
                self.active_request()
                    .and_then(|r| r.saved_example.as_deref())
            })
            .unwrap_or("");
        let generated = if resp_body.trim().is_empty() {
            "// 当前暂无 JSON 响应或响应示例，请先发送一次请求".to_string()
        } else {
            generate_model(&req_name, resp_body, &merged_notes, self.model_gen_lang)
                .unwrap_or_else(|e| format!("// {e}"))
        };
        let gen_copy = generated.clone();

        div()
            .id("model-gen-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.model_gen_modal_open = false;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-model-gen",
                div()
                    .w(px(660.0))
                    .max_h(px(540.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(px(44.0))
                            .px(px(16.0))
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child("生成数据实体模型（自动附带字段注释）"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("btn-mg-copy")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.accent)
                                            .hover(|s| s.bg(theme.accent_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.accent_fg)
                                            .child("复制实体代码")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(gen_copy.clone()),
                                                    );
                                                    this.show_toast(
                                                        format!(
                                                            "已复制 {} 实体代码",
                                                            this.model_gen_lang.label()
                                                        ),
                                                        cx,
                                                    );
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-close-mg")
                                            .w(px(24.0))
                                            .h(px(24.0))
                                            .rounded(px(6.0))
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .child(icon_svg(
                                                "icons/x.svg",
                                                px(13.0),
                                                theme.text_muted,
                                            ))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.model_gen_modal_open = false;
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .children(ModelLang::ALL.iter().copied().map(|lang| {
                                let active = self.model_gen_lang == lang;
                                div()
                                    .id(SharedString::from(format!("mlang-{lang:?}")))
                                    .h(px(24.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(if active {
                                        theme.accent_soft
                                    } else {
                                        theme.bg_subtle
                                    })
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(if active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if active {
                                        theme.accent
                                    } else {
                                        theme.text_secondary
                                    })
                                    .child(lang.label())
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.model_gen_lang = lang;
                                            cx.notify();
                                        }),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .id("mg-body-scroll")
                            .flex_1()
                            .min_h(px(280.0))
                            .max_h(px(380.0))
                            .overflow_y_scroll()
                            .p(px(14.0))
                            .rounded_b(px(13.0))
                            .bg(theme.bg_window)
                            .font_family(FONT_MONO)
                            .text_size(px(12.0))
                            .line_height(px(19.0))
                            .text_color(theme.text_primary)
                            .child(generated),
                    ),
            ))
    }

    pub(crate) fn render_trash_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("trash-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.trash_modal_open = false;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-trash-modal",
                div()
                    .w(px(540.0))
                    .max_h(px(480.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(px(44.0))
                            .px(px(16.0))
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(format!("回收站 ({} 项)", self.data.trash.len())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .when(!self.data.trash.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .id("btn-trash-empty")
                                                .h(px(24.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_subtle)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .text_color(theme.status_err)
                                                .child("清空回收站")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.data.trash.clear();
                                                        this.persist();
                                                        this.show_toast("已清空回收站", cx);
                                                    }),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("btn-close-trash")
                                            .w(px(24.0))
                                            .h(px(24.0))
                                            .rounded(px(6.0))
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .child(icon_svg(
                                                "icons/x.svg",
                                                px(13.0),
                                                theme.text_muted,
                                            ))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.trash_modal_open = false;
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("trash-list-scroll")
                            .flex_1()
                            .min_h(px(200.0))
                            .max_h(px(360.0))
                            .overflow_y_scroll()
                            .p(px(10.0))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .when(self.data.trash.is_empty(), |d| {
                                d.items_center().justify_center().child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(theme.text_muted)
                                        .child("回收站为空"),
                                )
                            })
                            .children(self.data.trash.iter().enumerate().map(|(idx, item)| {
                                let name = item.name.clone();
                                let kind_lbl = if item.is_request() {
                                    item.method_str().to_string()
                                } else {
                                    "文件夹".to_string()
                                };
                                div()
                                    .id(SharedString::from(format!("tr-row-{idx}")))
                                    .px(px(10.0))
                                    .py(px(8.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_window)
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.accent)
                                                    .child(kind_lbl),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child(name),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("tr-restore-{idx}")))
                                            .h(px(24.0))
                                            .px(px(9.0))
                                            .rounded(px(5.0))
                                            .bg(theme.accent_soft)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.accent)
                                            .child("还原")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    if idx < this.data.trash.len() {
                                                        let mut entry = this.data.trash.remove(idx);
                                                        if let Some(ws) =
                                                            this.active_workspace_mut()
                                                        {
                                                            if let Some(pid) = &entry.parent_id
                                                                && !ws
                                                                    .nodes
                                                                    .iter()
                                                                    .any(|n| &n.id == pid)
                                                            {
                                                                entry.parent_id = ws
                                                                    .nodes
                                                                    .iter()
                                                                    .find(|n| !n.is_request())
                                                                    .map(|n| n.id.clone());
                                                            }
                                                            ws.nodes.push(entry);
                                                        }
                                                        this.persist();
                                                        this.show_toast("已从回收站还原", cx);
                                                    }
                                                }),
                                            ),
                                    )
                            })),
                    ),
            ))
    }
}

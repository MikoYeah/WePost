//! Extracted UI module `context_menus.rs` from `src/main.rs`.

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
    pub(crate) fn render_resp_context_menu(
        &self,
        theme: &AppTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some((line_idx, json_key, raw_x, raw_y)) = self.resp_ctx_menu.clone() else {
            return div().into_any_element();
        };
        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();
        let menu_w = 208.0_f32;
        let menu_h = if json_key.is_some() {
            320.0_f32
        } else {
            290.0_f32
        };
        let rx: f32 = raw_x.into();
        let ry: f32 = raw_y.into();
        let clamped_x = rx.min((vp_w - menu_w - 8.0).max(8.0)).max(8.0);
        let clamped_y = if ry + menu_h + 12.0 > vp_h {
            (ry - menu_h).max(44.0)
        } else {
            ry.max(44.0)
        };
        let has_sel = self
            .resp_sel_anchor
            .zip(self.resp_sel_end)
            .is_some_and(|(a, b)| a != b);

        div()
            .id("resp-ctx-menu-wrap")
            .occlude()
            .absolute()
            .left(px(clamped_x))
            .top(px(clamped_y))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(animate_popover(
                "anim-resp-ctx-menu",
                div()
                    .w(px(204.0))
                    .p(px(5.0))
                    .rounded(px(theme.radius_md))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_popover(theme))
                    .flex()
                    .flex_col()
                    .gap(px(1.5))
                    .when(has_sel, |d| {
                        d.child(
                            div()
                                .id("rctx-copy-sel")
                                .h(px(28.0))
                                .px(px(9.0))
                                .rounded(px(theme.radius_sm))
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(12.0))
                                .text_color(theme.text_primary)
                                .child(format!("复制选中内容 ({MOD_KEY}C)"))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.resp_ctx_menu = None;
                                        this.copy_selected_response_lines(cx);
                                    }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("rctx-copy-line")
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
                            .child("复制当前行")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.resp_ctx_menu = None;
                                    if let Some(lines) = this.active_response_lines()
                                        && let Some(l) = lines.get(line_idx)
                                    {
                                        cx.write_to_clipboard(ClipboardItem::new_string(l.clone()));
                                        this.show_toast(
                                            format!("已复制第 {} 行", line_idx + 1),
                                            cx,
                                        );
                                    }
                                }),
                            ),
                    )
                    .when_some(json_key, |d, k| {
                        let k_label = format!("为字段 \"{k}\" 填写备注");
                        d.child(div().h(px(1.0)).my(px(2.0)).bg(theme.border_hairline))
                            .child(
                                div()
                                    .id("rctx-edit-note")
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(theme.accent)
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(k_label)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.resp_ctx_menu = None;
                                            this.open_field_note_modal(k.clone(), cx);
                                        }),
                                    ),
                            )
                    })
                    .child(div().h(px(1.0)).my(px(3.0)).bg(theme.border_hairline))
                    .child(
                        div()
                            .id("rctx-wrap")
                            .h(px(28.0))
                            .px(px(9.0))
                            .rounded(px(theme.radius_sm))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child("自动换行")
                            .when(self.resp_wrap, |d| {
                                d.child(icon_svg("icons/check.svg", px(12.0), theme.accent))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.resp_ctx_menu = None;
                                    this.resp_wrap = !this.resp_wrap;
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("rctx-raw")
                            .h(px(28.0))
                            .px(px(9.0))
                            .rounded(px(theme.radius_sm))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(if self.resp_raw_mode {
                                "切换为美化视图"
                            } else {
                                "切换为原始视图"
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.resp_ctx_menu = None;
                                    this.resp_raw_mode = !this.resp_raw_mode;
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("rctx-unescape")
                            .h(px(28.0))
                            .px(px(9.0))
                            .rounded(px(theme.radius_sm))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child("反转义嵌套 JSON")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.resp_ctx_menu = None;
                                    if let Some(id) = this.active_req_id.clone()
                                        && let Some(ResponseState::Success(res)) =
                                            this.responses.get_mut(&id)
                                    {
                                        match unescape_json_string(&res.body) {
                                            Ok(u) => {
                                                res.formatted_body = u;
                                                this.resp_raw_mode = false;
                                                this.show_toast("已反转义嵌套 JSON", cx);
                                            }
                                            Err(e) => this.show_toast(e, cx),
                                        }
                                    }
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("rctx-jsonpath")
                            .h(px(28.0))
                            .px(px(9.0))
                            .rounded(px(theme.radius_sm))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child("JSONPath 筛选")
                            .when(self.resp_jsonpath_open, |d| {
                                d.child(icon_svg("icons/check.svg", px(12.0), theme.accent))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.resp_ctx_menu = None;
                                    this.resp_jsonpath_open = !this.resp_jsonpath_open;
                                    if this.resp_jsonpath_open {
                                        this.set_active_field(ActiveField::RespJsonPath);
                                    } else {
                                        this.resp_jsonpath.clear();
                                    }
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("rctx-model-gen")
                            .h(px(28.0))
                            .px(px(9.0))
                            .rounded(px(theme.radius_sm))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child("生成实体模型")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.resp_ctx_menu = None;
                                    this.model_gen_modal_open = true;
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("rctx-save-example")
                            .h(px(28.0))
                            .px(px(9.0))
                            .rounded(px(theme.radius_sm))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child("保存为响应示例")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.resp_ctx_menu = None;
                                    this.save_active_response_example(cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("rctx-open-example-tab")
                            .h(px(28.0))
                            .px(px(9.0))
                            .rounded(px(theme.radius_sm))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_secondary)
                            .child("打开左侧「响应示例」")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.resp_ctx_menu = None;
                                    this.req_tab = ReqTab::Example;
                                    cx.notify();
                                }),
                            ),
                    ),
            ))
            .into_any_element()
    }

    pub(crate) fn render_tab_context_menu(
        &self,
        theme: &AppTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some((tab_id, raw_x, raw_y)) = self.tab_ctx_menu.clone() else {
            return div().into_any_element();
        };
        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();
        let menu_w = 204.0_f32;
        let menu_h = 228.0_f32;
        let rx: f32 = raw_x.into();
        let ry: f32 = raw_y.into();
        let clamped_x = rx.min((vp_w - menu_w - 8.0).max(8.0)).max(8.0);
        let clamped_y = if ry + menu_h + 12.0 > vp_h {
            (ry - menu_h).max(44.0)
        } else {
            ry.max(44.0)
        };
        let id1 = tab_id.clone();
        let id2 = tab_id.clone();
        let id3 = tab_id.clone();
        let id4 = tab_id.clone();
        let id5 = tab_id.clone();
        let hover_bg = menu_item_hover(theme);
        let danger_bg = menu_danger_hover(theme);
        let row_h = px(25.0);
        let r_row = px(5.5);

        div()
            .id("tab-ctx-menu-wrap")
            .occlude()
            .absolute()
            .left(px(clamped_x))
            .top(px(clamped_y))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(animate_popover(
                "anim-tab-ctx-menu",
                div()
                    .w(px(menu_w))
                    .p(px(4.0))
                    .rounded(px(9.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_popover(theme))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .id("tctx-close")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .w(px(15.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icon_svg(
                                                "icons/x.svg",
                                                px(12.5),
                                                theme.text_muted,
                                            )),
                                    )
                                    .child("关闭当前标签"),
                            )
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .child(format!("{MOD_KEY}W")),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.tab_ctx_menu = None;
                                    this.close_tab(&id1, cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("tctx-close-others")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(div().w(px(15.0)).flex_shrink_0())
                            .child("关闭其他标签")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.tab_ctx_menu = None;
                                    this.close_other_tabs_except(&id2, cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("tctx-close-right")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(div().w(px(15.0)).flex_shrink_0())
                            .child("关闭右侧标签")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.tab_ctx_menu = None;
                                    this.close_tabs_to_right(&id3, cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("tctx-close-all")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(danger_bg))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.status_err)
                            .child(
                                div()
                                    .w(px(15.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_svg("icons/trash.svg", px(12.5), theme.status_err)),
                            )
                            .child("关闭全部标签")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.tab_ctx_menu = None;
                                    this.close_all_tabs(cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .mx(px(8.0))
                            .my(px(3.5))
                            .h(px(1.0))
                            .bg(theme.border_hairline),
                    )
                    .child(
                        div()
                            .id("tctx-locate")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(
                                div()
                                    .w(px(15.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_svg(
                                        "icons/locate.svg",
                                        px(12.5),
                                        theme.text_muted,
                                    )),
                            )
                            .child("在左侧树中定位")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener({
                                    let id_loc = tab_id.clone();
                                    move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.tab_ctx_menu = None;
                                        this.locate_request_in_sidebar(&id_loc, cx);
                                    }
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("tctx-rename")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .w(px(15.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icon_svg(
                                                "icons/pencil.svg",
                                                px(12.5),
                                                theme.text_muted,
                                            )),
                                    )
                                    .child("重命名接口"),
                            )
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .child("F2"),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.tab_ctx_menu = None;
                                    window.focus(&this.focus_handle, cx);
                                    this.select_request(tab_id.clone(), cx);
                                    this.start_inline_rename(tab_id.clone(), true, cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("tctx-dup")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .w(px(15.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icon_svg(
                                                "icons/copy.svg",
                                                px(12.5),
                                                theme.text_muted,
                                            )),
                                    )
                                    .child("复制请求"),
                            )
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .child(format!("{MOD_KEY}D")),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.tab_ctx_menu = None;
                                    this.select_request(id4.clone(), cx);
                                    this.duplicate_active_request(cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("tctx-curl")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(
                                div()
                                    .w(px(15.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_svg(
                                        "icons/terminal.svg",
                                        px(12.5),
                                        theme.text_muted,
                                    )),
                            )
                            .child("复制为 cURL")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.tab_ctx_menu = None;
                                    if let Some(node) = this
                                        .active_workspace()
                                        .and_then(|w| w.nodes.iter().find(|n| n.id == id5))
                                        .cloned()
                                    {
                                        let env = this.active_env();
                                        let curl = build_curl_command(&node, env);
                                        cx.write_to_clipboard(ClipboardItem::new_string(curl));
                                        this.show_toast("已复制 cURL 命令", cx);
                                    }
                                }),
                            ),
                    ),
            ))
            .into_any_element()
    }

    pub(crate) fn render_sidebar_blank_menu(
        &self,
        theme: &AppTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some((raw_x, raw_y)) = self.sidebar_blank_ctx_menu else {
            return div().into_any_element();
        };
        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();
        let menu_w = 192.0_f32;
        let menu_h = 156.0_f32;
        let rx: f32 = raw_x.into();
        let ry: f32 = raw_y.into();
        let clamped_x = rx.min((vp_w - menu_w - 8.0).max(8.0)).max(8.0);
        let clamped_y = if ry + menu_h + 12.0 > vp_h {
            (ry - menu_h).max(44.0)
        } else {
            ry.max(44.0)
        };
        let hover_bg = menu_item_hover(theme);
        let row_h = px(25.0);
        let r_row = px(5.5);

        div()
            .id("sidebar-blank-ctx-wrap")
            .occlude()
            .absolute()
            .left(px(clamped_x))
            .top(px(clamped_y))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(animate_popover(
                "anim-sb-blank-ctx",
                div()
                    .w(px(menu_w))
                    .p(px(4.0))
                    .rounded(px(9.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_popover(theme))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .id("sbctx-new-req")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .w(px(15.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icon_svg(
                                                "icons/plus.svg",
                                                px(12.5),
                                                theme.accent,
                                            )),
                                    )
                                    .child("新建接口"),
                            )
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .child(format!("{MOD_KEY}N")),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.sidebar_blank_ctx_menu = None;
                                    this.create_new_request(cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("sbctx-new-col")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(
                                div()
                                    .w(px(15.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_svg(
                                        "icons/folder.svg",
                                        px(12.5),
                                        theme.text_muted,
                                    )),
                            )
                            .child("新建集合")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.sidebar_blank_ctx_menu = None;
                                    this.create_new_collection(cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .mx(px(8.0))
                            .my(px(3.5))
                            .h(px(1.0))
                            .bg(theme.border_hairline),
                    )
                    .child(
                        div()
                            .id("sbctx-refresh")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(
                                div()
                                    .w(px(15.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_svg(
                                        "icons/refresh.svg",
                                        px(12.5),
                                        theme.text_muted,
                                    )),
                            )
                            .child("刷新列表")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.sidebar_blank_ctx_menu = None;
                                    this.refresh_sidebar(None, cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("sbctx-expand-all")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(
                                div()
                                    .w(px(15.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_svg(
                                        "icons/folder-open.svg",
                                        px(12.5),
                                        theme.text_muted,
                                    )),
                            )
                            .child("展开全部目录")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.sidebar_blank_ctx_menu = None;
                                    this.expand_all_folders(cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("sbctx-collapse-all")
                            .h(row_h)
                            .px(px(8.0))
                            .rounded(r_row)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(
                                div()
                                    .w(px(15.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_svg(
                                        "icons/collapse.svg",
                                        px(12.5),
                                        theme.text_muted,
                                    )),
                            )
                            .child("折叠全部目录")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.sidebar_blank_ctx_menu = None;
                                    this.collapse_all_folders(cx);
                                }),
                            ),
                    ),
            ))
            .into_any_element()
    }
}

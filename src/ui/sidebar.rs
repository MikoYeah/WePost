//! Extracted UI module `sidebar.rs` from `src/main.rs`.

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
    parse_markdown_blocks, render_markdown, render_markdown_source_line, word_byte_bounds_at,
};
use crate::model::TreeDropMode;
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
    pub(crate) fn render_sidebar(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let rows = self.visible_tree_rows();
        let req_count = self
            .active_workspace()
            .map(|w| {
                w.nodes
                    .iter()
                    .filter(|n| n.is_request() && n.is_draft != Some(true))
                    .count()
            })
            .unwrap_or(0);
        let search_focused = self.active_field == ActiveField::Search;

        let sb_width = self.data.sidebar_width.clamp(180.0, 480.0);
        let hist_count = self.data.history.len();
        let r_sm = px(theme.radius_sm);
        let is_dragging_tree = cx.has_active_drag();
        let sb_drop_accent = theme.accent;
        let sb_drop_soft = theme.accent_soft;

        div()
            .w(px(sb_width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(if theme.is_soft_style {
                theme.bg_window
            } else {
                theme.bg_sidebar
            })
            .when(!theme.is_soft_style, |d| {
                d.border_r_1().border_color(theme.border_hairline)
            })
            .child(
                div()
                    .id("sb-header-root-drop")
                    .h(px(40.0))
                    .px(px(10.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .when(!theme.is_soft_style, |d| {
                        d.border_b_1().border_color(theme.border_hairline)
                    })
                    .drag_over::<DragTreeNode>(move |s, _, _, _| {
                        s.bg(sb_drop_soft).border_b_2().border_color(sb_drop_accent)
                    })
                    .on_drop(cx.listener(|this, dragged: &DragTreeNode, _, cx| {
                        this.move_tree_node_to_root(&dragged.id, true, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .p(px(2.5))
                            .rounded(r_sm)
                            .bg(theme.bg_subtle)
                            .child(
                                div()
                                    .id("sb-tab-collections")
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .rounded(px((theme.radius_sm - 1.5).max(3.5)))
                                    .bg(if self.sidebar_tab == SidebarTab::Collections {
                                        theme.bg_surface
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .when(self.sidebar_tab == SidebarTab::Collections, |d| {
                                        d.shadow(shadow_sm(theme))
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(if self.sidebar_tab == SidebarTab::Collections {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if self.sidebar_tab == SidebarTab::Collections {
                                        theme.text_primary
                                    } else {
                                        theme.text_muted
                                    })
                                    .child(format!(
                                        "{} {req_count}",
                                        tr(&self.data.language, "集合", "Collections")
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.sidebar_tab = SidebarTab::Collections;
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sb-tab-history")
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .rounded(px((theme.radius_sm - 1.5).max(3.5)))
                                    .bg(if self.sidebar_tab == SidebarTab::History {
                                        theme.bg_surface
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .when(self.sidebar_tab == SidebarTab::History, |d| {
                                        d.shadow(shadow_sm(theme))
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(if self.sidebar_tab == SidebarTab::History {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if self.sidebar_tab == SidebarTab::History {
                                        theme.text_primary
                                    } else {
                                        theme.text_muted
                                    })
                                    .child(if hist_count > 0 {
                                        format!(
                                            "{} {hist_count}",
                                            tr(&self.data.language, "历史", "History")
                                        )
                                    } else {
                                        tr(&self.data.language, "历史", "History").to_string()
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.sidebar_tab = SidebarTab::History;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .when(self.active_req_id.is_some(), |d| {
                                d.child(
                                    div()
                                        .id("btn-locate-active-req")
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .rounded(r_sm)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .tooltip(tip_fn(
                                            "定位当前接口",
                                            Some(format!("{MOD_KEY}⇧L")),
                                            theme.is_dark,
                                        ))
                                        .child(icon_svg(
                                            "icons/crosshair.svg",
                                            px(13.0),
                                            theme.text_muted,
                                        ))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                if let Some(id) = this.active_req_id.clone() {
                                                    this.locate_request_in_sidebar(&id, cx);
                                                }
                                            }),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id("btn-collapse-all")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(r_sm)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .tooltip(tip_fn(
                                        if self.expanded.is_empty() {
                                            "展开顶层集合"
                                        } else {
                                            "折叠全部目录"
                                        },
                                        None,
                                        theme.is_dark,
                                    ))
                                    .child(icon_svg(
                                        "icons/collapse.svg",
                                        px(13.5),
                                        theme.text_muted,
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            if this.expanded.is_empty() {
                                                if let Some(ws) = this.active_workspace() {
                                                    let top_ids: Vec<String> = ws
                                                        .nodes
                                                        .iter()
                                                        .filter(|n| {
                                                            !n.is_request() && n.parent_id.is_none()
                                                        })
                                                        .map(|n| n.id.clone())
                                                        .collect();
                                                    for id in top_ids {
                                                        this.expanded.insert(id);
                                                    }
                                                }
                                                this.show_toast("已展开顶层集合", cx);
                                            } else {
                                                this.expanded.clear();
                                                this.show_toast("已折叠全部目录", cx);
                                            }
                                        }),
                                    ),
                            )
                            .child({
                                let add_open = self.popup_menu == PopupMenu::SidebarAdd;
                                let add_pos_cell = self.sidebar_add_btn_pos.clone();
                                div()
                                    .id("btn-new-req")
                                    .relative()
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(r_sm)
                                    .bg(if add_open {
                                        theme.bg_hover
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .tooltip(tip_fn("新建 / 导入 / 导出", None, theme.is_dark))
                                    .child(
                                        canvas(
                                            move |bounds, _, _| {
                                                let bx: f32 = bounds.origin.x.into();
                                                let by: f32 =
                                                    (bounds.origin.y + bounds.size.height).into();
                                                add_pos_cell.set((bx, by + 4.0));
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .inset_0(),
                                    )
                                    .child(icon_svg(
                                        "icons/plus.svg",
                                        px(14.0),
                                        theme.text_secondary,
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.popup_menu =
                                                if this.popup_menu == PopupMenu::SidebarAdd {
                                                    PopupMenu::None
                                                } else {
                                                    PopupMenu::SidebarAdd
                                                };
                                            cx.notify();
                                        }),
                                    )
                            }),
                    ),
            )
            .child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .flex_shrink_0()
                    .when(!theme.is_soft_style, |d| {
                        d.border_b_1().border_color(theme.border_hairline)
                    })
                    .child(
                        div()
                            .id("sidebar-search")
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded(px(theme.radius_md - 1.0))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(if search_focused {
                                theme.border_focus
                            } else {
                                theme.border_hairline
                            })
                            .when(search_focused, |d| d.shadow(shadow_focus_ring(theme)))
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .cursor_text()
                            .min_w_0()
                            .overflow_hidden()
                            .child(icon_svg("icons/search.svg", px(13.5), theme.text_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.5))
                                    .text_color(theme.text_primary)
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(self.render_with_caret_or_placeholder(
                                        &self.search_query,
                                        tr(
                                            &self.data.language,
                                            "搜索接口名或 URL...",
                                            "Search requests or URL...",
                                        ),
                                        search_focused,
                                        theme,
                                        cx,
                                    )),
                            )
                            .when(!self.search_query.is_empty(), |d| {
                                d.child(
                                    div()
                                        .font_family(FONT_MONO)
                                        .text_size(px(10.5))
                                        .text_color(theme.text_muted)
                                        .flex_shrink_0()
                                        .child(format!("{}", rows.len())),
                                )
                                .child(
                                    div()
                                        .id("btn-clear-search")
                                        .w(px(18.0))
                                        .h(px(18.0))
                                        .rounded(px(4.0))
                                        .flex_shrink_0()
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .child(icon_svg("icons/x.svg", px(11.0), theme.text_muted))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                cx.stop_propagation();
                                                window.focus(&this.focus_handle, cx);
                                                this.search_query.clear();
                                                this.cursor_pos = 0;
                                                this.body_sel_anchor = None;
                                                this.body_sel_end = None;
                                                this.set_active_field(ActiveField::Search);
                                                cx.notify();
                                            }),
                                        ),
                                )
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    window.focus(&this.focus_handle, cx);
                                    this.set_active_field(ActiveField::Search);
                                    cx.notify();
                                }),
                            ),
                    ),
            )
            .child(if self.sidebar_tab == SidebarTab::History {
                div()
                    .id("sidebar-history-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(6.0))
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .when(!self.data.history.is_empty(), |d| {
                        d.child(
                            div()
                                .px(px(6.0))
                                .py(px(2.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(theme.text_muted)
                                        .child("最近 100 条请求记录"),
                                )
                                .child(
                                    div()
                                        .id("btn-clear-history")
                                        .px(px(6.0))
                                        .py(px(1.5))
                                        .rounded(px(4.0))
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .cursor_pointer()
                                        .text_size(px(10.5))
                                        .text_color(theme.text_muted)
                                        .child("清空")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.data.history.clear();
                                                this.persist();
                                                this.show_toast("已清空历史记录", cx);
                                            }),
                                        ),
                                ),
                        )
                    })
                    .when(self.data.history.is_empty(), |d| {
                        d.child(
                            div()
                                .p(px(18.0))
                                .text_size(px(11.5))
                                .text_color(theme.text_muted)
                                .child("暂无历史记录，发送请求后会自动保存。"),
                        )
                    })
                    .children(self.data.history.iter().take(200).map(|h| {
                        let m_col = method_color(theme, &h.method);
                        let m_bg = method_tint_bg(theme, &h.method);
                        let st_col = if (200..300).contains(&h.status) {
                            theme.status_ok
                        } else if (300..400).contains(&h.status) {
                            theme.status_warn
                        } else {
                            theme.status_err
                        };
                        let target_req_id = h.req_id.clone();
                        let h_url = h.url.clone();
                        let h_method = h.method.clone();
                        let h_name = h.name.clone();
                        div()
                            .id(SharedString::from(format!("hist-{}", h.id)))
                            .p(px(7.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .px(px(4.5))
                                                    .py(px(1.0))
                                                    .rounded(px(3.5))
                                                    .bg(m_bg)
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(9.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(m_col)
                                                    .child(method_short_label(&h.method)),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(h.name.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .font_family(FONT_MONO)
                                            .text_size(px(10.0))
                                            .text_color(st_col)
                                            .child(format!(
                                                "{} · {}ms",
                                                if h.status == 0 {
                                                    "ERR".to_string()
                                                } else {
                                                    h.status.to_string()
                                                },
                                                h.duration_ms
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(h.url.clone()),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if let Some(rid) = &target_req_id {
                                        let exists = this
                                            .active_workspace()
                                            .is_some_and(|w| w.nodes.iter().any(|n| &n.id == rid));
                                        if exists {
                                            this.select_request(rid.clone(), cx);
                                            return;
                                        }
                                    }
                                    // Replay deleted request as a new request
                                    let new_rid = new_id();
                                    let parent_id = this
                                        .active_workspace()
                                        .and_then(|w| {
                                            w.nodes.iter().find(|n| n.node_type == "collection")
                                        })
                                        .map(|n| n.id.clone());
                                    if let Some(ws) = this.active_workspace_mut() {
                                        ws.nodes.push(TreeNode {
                                            id: new_rid.clone(),
                                            name: h_name.clone(),
                                            node_type: "request".to_string(),
                                            parent_id,
                                            method: Some(h_method.clone()),
                                            url: Some(h_url.clone()),
                                            headers: vec![],
                                            params: vec![],
                                            body: None,
                                            body_type: Some("none".to_string()),
                                            form_params: vec![],
                                            auth: None,
                                            plugin_protocol: None,
                                            plugin_payload: None,
                                            pre_script: None,
                                            post_script: None,
                                            docs: None,
                                            saved_example: None,
                                            response_notes: HashMap::new(),
                                            is_draft: None,
                                        });
                                    }
                                    this.persist();
                                    this.select_request(new_rid, cx);
                                }),
                            )
                    }))
                    .into_any_element()
            } else {
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("sidebar-tree-scroll")
                            .track_scroll(&self.sidebar_scroll)
                            .on_scroll(
                                cx.listener(|this, _, _, cx| this.touch_scrollbar("sidebar", cx)),
                            )
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .on_drop(cx.listener(|this, dragged: &DragTreeNode, _, cx| {
                                this.move_tree_node_to_root(&dragged.id, false, cx);
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.popup_menu = PopupMenu::None;
                                    this.ctx_menu = None;
                                    this.tab_ctx_menu = None;
                                    this.resp_ctx_menu = None;
                                    this.sidebar_blank_ctx_menu =
                                        Some((ev.position.x, ev.position.y));
                                    cx.notify();
                                }),
                            )
                            .when(rows.is_empty(), |d| {
                                let lang = &self.data.language;
                                let is_searching = !self.search_query.trim().is_empty();
                                d.child(
                                    div()
                                        .py(px(36.0))
                                        .px(px(14.0))
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(theme.text_muted)
                                                .child(if is_searching {
                                                    tr(lang, "暂无匹配接口", "No matching requests")
                                                } else {
                                                    tr(lang, "新建集合", "New Collection")
                                                }),
                                        )
                                        .when(is_searching, |dd| {
                                            dd.child(
                                                div()
                                                    .id("btn-empty-clear-search")
                                                    .h(px(24.0))
                                                    .px(px(10.0))
                                                    .rounded(px(theme.radius_sm))
                                                    .bg(theme.accent_soft)
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.accent)
                                                    .child(tr(lang, "清空搜索", "Clear Search"))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.search_query.clear();
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                        }),
                                )
                            })
                            .when(rows.len() > 80, |d| {
                                let scroll_y: f32 = (-self.sidebar_scroll.offset().y).into();
                                let row_h = 28.0_f32;
                                let start_idx =
                                    ((scroll_y / row_h).floor() as isize - 12).max(0) as usize;
                                let top_h = (start_idx as f32) * row_h;
                                d.when(top_h > 0.5, |dd| {
                                    dd.child(div().h(px(top_h)).flex_shrink_0())
                                })
                            })
                            .children(
                                {
                                    let total_rows = rows.len();
                                    let (win_start, win_end) = if total_rows > 80 {
                                        let scroll_y: f32 =
                                            (-self.sidebar_scroll.offset().y).into();
                                        let row_h = 28.0_f32;
                                        let s = ((scroll_y / row_h).floor() as isize - 12).max(0)
                                            as usize;
                                        let e = (s + 72).min(total_rows);
                                        (s.min(total_rows), e)
                                    } else {
                                        (0, total_rows)
                                    };
                                    rows.into_iter()
                                        .skip(win_start)
                                        .take(win_end.saturating_sub(win_start))
                                }
                                .map(|(node, depth)| {
                                    let is_req = node.is_request();
                                    let is_active = if is_req {
                                        self.active_folder_id.is_none()
                                            && self.active_req_id.as_deref() == Some(&node.id)
                                    } else {
                                        self.active_folder_id.as_deref() == Some(&node.id)
                                    };
                                    let is_expanded = self.expanded.contains(&node.id);
                                    let node_id = node.id.clone();
                                    let chev_id = node.id.clone();
                                    let ctx_id = node.id.clone();
                                    let del_id = node.id.clone();
                                    let capped_depth = depth.min(5);
                                    let base_indent = 6.0 + (capped_depth as f32) * 12.0;
                                    let indent = px(if is_req && capped_depth > 0 {
                                        base_indent + 6.0
                                    } else {
                                        base_indent
                                    });

                                    let is_renaming_here = self.active_field
                                        == ActiveField::ReqName
                                        && self.renaming_node.as_ref().is_some_and(
                                            |(nid, _, in_tab)| nid == &node.id && !*in_tab,
                                        );
                                    let is_col_row = !is_req && node.node_type == "collection";
                                    let drag_node_id = node.id.clone();
                                    let drag_node_label = node.name.clone();
                                    let drop_target_id = node.id.clone();
                                    let drop_before_id = node.id.clone();
                                    let accent_drop = theme.accent;
                                    let into_drop_bg = theme.accent_soft;
                                    let row = div()
                                        .id(SharedString::from(format!("tree-{}", node.id)))
                                        .group("tree-row")
                                        .h(if is_col_row || is_renaming_here {
                                            px(30.0)
                                        } else {
                                            px(27.0)
                                        })
                                        .when(is_col_row && depth == 0, |d| d.mt(px(3.0)))
                                        .w_full()
                                        .flex_shrink_0()
                                        .pl(indent)
                                        .pr(px(6.0))
                                        .rounded(r_sm)
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .when(!is_renaming_here, |d| {
                                            d.on_drag(
                                                DragTreeNode {
                                                    id: drag_node_id,
                                                    label: drag_node_label,
                                                },
                                                |drag, _, _, cx| {
                                                    cx.new(|_| DragPreview {
                                                        label: drag.label.clone().into(),
                                                    })
                                                },
                                            )
                                        })
                                        .when(is_req, |d| {
                                            let target_req_id = drop_target_id.clone();
                                            d.drag_over::<DragTreeNode>(move |s, _, _, _| {
                                                s.border_t_2().border_color(accent_drop)
                                            })
                                            .on_drop(
                                                cx.listener(
                                                    move |this, dragged: &DragTreeNode, _, cx| {
                                                        this.move_tree_node_with_mode(
                                                            &dragged.id,
                                                            Some(&target_req_id),
                                                            TreeDropMode::Before,
                                                            cx,
                                                        );
                                                    },
                                                ),
                                            )
                                        })
                                        .when(!is_req, |d| {
                                            let target_dir_id = drop_target_id.clone();
                                            d.drag_over::<DragTreeNode>(move |s, _, _, _| {
                                                s.bg(into_drop_bg)
                                                    .border_1()
                                                    .border_color(accent_drop)
                                            })
                                            .on_drop(
                                                cx.listener(
                                                    move |this, dragged: &DragTreeNode, _, cx| {
                                                        this.move_tree_node_with_mode(
                                                            &dragged.id,
                                                            Some(&target_dir_id),
                                                            TreeDropMode::Into,
                                                            cx,
                                                        );
                                                    },
                                                ),
                                            )
                                        })
                                        .bg(if is_active {
                                            if theme.is_soft_style {
                                                theme.bg_active
                                            } else {
                                                theme.accent_soft
                                            }
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .relative()
                                        .children((0..capped_depth).map(|lvl| {
                                            let gx = 6.0 + (lvl as f32) * 12.0 + 5.0;
                                            let mut guide_col = theme.border_hairline;
                                            guide_col.a *= 0.38;
                                            div()
                                                .absolute()
                                                .left(px(gx))
                                                .top(px(0.0))
                                                .bottom(px(0.0))
                                                .w(px(1.0))
                                                .bg(guide_col)
                                        }))
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(
                                                move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                                    cx.stop_propagation();
                                                    this.popup_menu = PopupMenu::None;
                                                    this.ctx_menu = Some((
                                                        ctx_id.clone(),
                                                        ev.position.x,
                                                        ev.position.y,
                                                    ));
                                                    cx.notify();
                                                },
                                            ),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.ctx_menu = None;
                                                if is_renaming_here {
                                                    return;
                                                }
                                                if is_req {
                                                    this.select_request(node_id.clone(), cx);
                                                } else {
                                                    let changed = this.active_folder_id.as_deref()
                                                        != Some(node_id.as_str());
                                                    this.active_folder_id = Some(node_id.clone());
                                                    this.active_field = ActiveField::None;
                                                    if this.popup_menu == PopupMenu::FolderPlugins {
                                                        this.popup_menu = PopupMenu::None;
                                                    }
                                                    if changed {
                                                        this.docs_mode = DocsMode::Preview;
                                                        this.folder_docs_scroll
                                                            .set_offset(point(px(0.0), px(0.0)));
                                                    }
                                                    cx.notify();
                                                }
                                            }),
                                        );

                                    if is_req {
                                        let raw_m = node.method_str();
                                        let short_m = method_short_label(raw_m);
                                        let m_col = method_color(theme, raw_m);
                                        if is_renaming_here {
                                            row.child(
                                                div()
                                                    .w(px(32.0))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_start()
                                                    .text_size(px(10.0))
                                                    .font_family(FONT_MONO)
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(m_col)
                                                    .whitespace_nowrap()
                                                    .child(short_m),
                                            )
                                            .child(
                                                div()
                                                    .id("sb-inline-rename-input")
                                                    .flex_1()
                                                    .min_w_0()
                                                    .h(px(24.0))
                                                    .px(px(6.0))
                                                    .rounded(px(5.0))
                                                    .bg(theme.bg_input)
                                                    .border_1()
                                                    .border_color(theme.border_focus)
                                                    .flex()
                                                    .items_center()
                                                    .overflow_x_scroll()
                                                    .cursor_text()
                                                    .text_size(px(12.5))
                                                    .text_color(theme.text_primary)
                                                    .whitespace_nowrap()
                                                    .child(
                                                        self.render_with_caret_el(
                                                            &node.name, true, cx,
                                                        ),
                                                    )
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            window.focus(&this.focus_handle, cx);
                                                            this.set_active_field(
                                                                ActiveField::ReqName,
                                                            );
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("sb-inline-rename-ok")
                                                    .w(px(24.0))
                                                    .h(px(24.0))
                                                    .rounded(px(5.0))
                                                    .flex_shrink_0()
                                                    .hover(|s| s.bg(theme.bg_subtle))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .tooltip(tip_fn(
                                                        "确认重命名",
                                                        Some(ENTER_KEY.into()),
                                                        theme.is_dark,
                                                    ))
                                                    .child(icon_svg(
                                                        "icons/check.svg",
                                                        px(14.5),
                                                        theme.status_ok,
                                                    ))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.commit_inline_rename(cx);
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("sb-inline-rename-cancel")
                                                    .w(px(24.0))
                                                    .h(px(24.0))
                                                    .rounded(px(5.0))
                                                    .flex_shrink_0()
                                                    .hover(|s| s.bg(theme.bg_subtle))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .tooltip(tip_fn(
                                                        "取消",
                                                        Some("Esc".into()),
                                                        theme.is_dark,
                                                    ))
                                                    .child(icon_svg(
                                                        "icons/x.svg",
                                                        px(14.0),
                                                        theme.text_secondary,
                                                    ))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.cancel_inline_rename(cx);
                                                        }),
                                                    ),
                                            )
                                        } else {
                                            row.child(
                                                div()
                                                    .w(px(32.0))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_start()
                                                    .text_size(px(10.0))
                                                    .font_family(FONT_MONO)
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(m_col)
                                                    .whitespace_nowrap()
                                                    .child(short_m),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(13.0))
                                                    .font_weight(if is_active {
                                                        FontWeight::MEDIUM
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .text_color(if is_active {
                                                        theme.text_primary
                                                    } else {
                                                        theme.text_secondary
                                                    })
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(node.name),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "del-{}",
                                                        del_id
                                                    )))
                                                    .w(px(18.0))
                                                    .h(px(18.0))
                                                    .rounded(px(4.0))
                                                    .flex_shrink_0()
                                                    .opacity(0.0)
                                                    .group_hover("tree-row", |s| s.opacity(1.0))
                                                    .hover(|s| s.bg(theme.bg_subtle))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(icon_svg(
                                                        "icons/trash.svg",
                                                        px(11.0),
                                                        theme.text_muted,
                                                    ))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.request_delete_node(
                                                                del_id.clone(),
                                                                cx,
                                                            );
                                                        }),
                                                    ),
                                            )
                                        }
                                    } else {
                                        let is_collection = node.node_type == "collection";
                                        row.child(
                                            div()
                                                .id(SharedString::from(format!("chev-{}", chev_id)))
                                                .w(px(18.0))
                                                .h(px(20.0))
                                                .rounded(px(4.0))
                                                .flex_shrink_0()
                                                .hover(|s| s.bg(theme.bg_subtle))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .child(icon_svg(
                                                    if is_expanded {
                                                        "icons/chevron-down.svg"
                                                    } else {
                                                        "icons/chevron-right.svg"
                                                    },
                                                    px(13.0),
                                                    theme.text_muted,
                                                ))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.ctx_menu = None;
                                                        if this.expanded.contains(&chev_id) {
                                                            this.expanded.remove(&chev_id);
                                                        } else {
                                                            this.expanded.insert(chev_id.clone());
                                                        }
                                                        this.persist_ui_state();
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                        .when(!is_collection, |r| {
                                            r.child(icon_svg(
                                                if is_expanded {
                                                    "icons/folder-open.svg"
                                                } else {
                                                    "icons/folder.svg"
                                                },
                                                px(13.5),
                                                theme.text_muted,
                                            ))
                                        })
                                        .when(is_renaming_here, |r| {
                                            r.child(
                                                div()
                                                    .id("sb-dir-inline-rename-input")
                                                    .flex_1()
                                                    .min_w_0()
                                                    .h(px(24.0))
                                                    .px(px(6.0))
                                                    .rounded(px(5.0))
                                                    .bg(theme.bg_input)
                                                    .border_1()
                                                    .border_color(theme.border_focus)
                                                    .flex()
                                                    .items_center()
                                                    .overflow_x_scroll()
                                                    .cursor_text()
                                                    .text_size(px(12.5))
                                                    .text_color(theme.text_primary)
                                                    .whitespace_nowrap()
                                                    .child(
                                                        self.render_with_caret_el(
                                                            &node.name, true, cx,
                                                        ),
                                                    )
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            window.focus(&this.focus_handle, cx);
                                                            this.set_active_field(
                                                                ActiveField::ReqName,
                                                            );
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("sb-dir-inline-rename-ok")
                                                    .w(px(22.0))
                                                    .h(px(22.0))
                                                    .rounded(px(5.0))
                                                    .flex_shrink_0()
                                                    .hover(|s| s.bg(theme.bg_subtle))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .tooltip(tip_fn(
                                                        "确认重命名",
                                                        Some(ENTER_KEY.into()),
                                                        theme.is_dark,
                                                    ))
                                                    .child(icon_svg(
                                                        "icons/check.svg",
                                                        px(13.5),
                                                        theme.status_ok,
                                                    ))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.commit_inline_rename(cx);
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("sb-dir-inline-rename-cancel")
                                                    .w(px(22.0))
                                                    .h(px(22.0))
                                                    .rounded(px(5.0))
                                                    .flex_shrink_0()
                                                    .hover(|s| s.bg(theme.bg_subtle))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .tooltip(tip_fn(
                                                        "取消",
                                                        Some("Esc".into()),
                                                        theme.is_dark,
                                                    ))
                                                    .child(icon_svg(
                                                        "icons/x.svg",
                                                        px(13.0),
                                                        theme.text_secondary,
                                                    ))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.cancel_inline_rename(cx);
                                                        }),
                                                    ),
                                            )
                                        })
                                        .when(!is_renaming_here, |r| {
                                            r.child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(13.0))
                                                    .font_weight(if is_collection || is_active {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .text_color(if is_collection || is_active {
                                                        theme.text_primary
                                                    } else {
                                                        theme.text_secondary
                                                    })
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(node.name),
                                            )
                                        })
                                        .when(
                                            is_dragging_tree,
                                            |r| {
                                                r.child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "tree-before-{drop_before_id}"
                                                    )))
                                                    .absolute()
                                                    .top_0()
                                                    .left_0()
                                                    .right_0()
                                                    .h(px(8.0))
                                                    .block_mouse_except_scroll()
                                                    .drag_over::<DragTreeNode>(move |s, _, _, _| {
                                                        s.border_t_2().border_color(accent_drop)
                                                    })
                                                    .on_drop(cx.listener(
                                                        move |this,
                                                              dragged: &DragTreeNode,
                                                              _,
                                                              cx| {
                                                            this.move_tree_node_with_mode(
                                                                &dragged.id,
                                                                Some(&drop_before_id),
                                                                TreeDropMode::Before,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            },
                                        )
                                    }
                                }),
                            )
                            .child({
                                let root_accent = theme.accent;
                                let root_soft = theme.accent_soft;
                                let lang = &self.data.language;
                                div()
                                    .id("sidebar-root-drop-zone")
                                    .flex_1()
                                    .min_h(px(56.0))
                                    .w_full()
                                    .pt(px(8.0))
                                    .pb(px(12.0))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_start()
                                    .drag_over::<DragTreeNode>(move |s, _, _, _| {
                                        s.rounded(r_sm)
                                            .bg(root_soft)
                                            .border_1()
                                            .border_color(root_accent)
                                    })
                                    .on_drop(cx.listener(|this, dragged: &DragTreeNode, _, cx| {
                                        this.move_tree_node_to_root(&dragged.id, false, cx);
                                    }))
                                    .when(is_dragging_tree, |d| {
                                        d.child(
                                            div()
                                                .w_full()
                                                .h(px(30.0))
                                                .px(px(10.0))
                                                .rounded(r_sm)
                                                .border_1()
                                                .border_color(theme.border_subtle)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .gap(px(5.0))
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child(icon_svg(
                                                    "icons/arrow-up.svg",
                                                    px(11.0),
                                                    theme.text_muted,
                                                ))
                                                .child(tr(
                                                    lang,
                                                    "拖到此处移至顶层",
                                                    "Drop here to move to top level",
                                                )),
                                        )
                                    })
                            }),
                    )
                    .child(self.render_v_scrollbar("sidebar", &self.sidebar_scroll, theme, cx))
                    .into_any_element()
            })
    }
}

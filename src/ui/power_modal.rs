//! Extracted UI module `power_modal.rs` from `src/main.rs`.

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
    pub(crate) fn render_power_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab = self.power_tab;
        let wsdl_focused = self.active_field == ActiveField::WsdlUrl;

        div()
            .id("power-modal-backdrop")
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
                    this.power_modal_open = false;
                    this.active_field = ActiveField::None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-power-modal",
                div()
                    .w(px(880.0))
                    .max_h(px(620.0))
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
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .children(
                                        [
                                            (PowerTab::Bench, "并发压测"),
                                            (PowerTab::Runner, "集合运行"),
                                            (PowerTab::Flow, "流程编排"),
                                            (PowerTab::Mock, "Mock 服务"),
                                            (PowerTab::Wsdl, "WSDL 导入"),
                                            (PowerTab::McpClient, "MCP 客户端"),
                                            (PowerTab::AiEval, "AI 评测矩阵"),
                                        ]
                                        .into_iter()
                                        .map(|(pt, label)| {
                                            let active = tab == pt;
                                            div()
                                                .id(SharedString::from(format!("ptab-{pt:?}")))
                                                .h(px(28.0))
                                                .px(px(10.0))
                                                .rounded(px(6.0))
                                                .bg(if active {
                                                    theme.accent_soft
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(12.0))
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
                                                .child(label)
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.power_tab = pt;
                                                        cx.notify();
                                                    }),
                                                )
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-close-power")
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
                                            this.power_modal_open = false;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(match tab {
                        PowerTab::Bench => div()
                            .p(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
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
                                                    .text_size(px(11.5))
                                                    .text_color(theme.text_secondary)
                                                    .child("并发数:"),
                                            )
                                            .children([5usize, 10, 25, 50].into_iter().map(|c| {
                                                let sel = self.bench_concurrency == c;
                                                div()
                                                    .id(SharedString::from(format!("bc-{c}")))
                                                    .px(px(8.0))
                                                    .py(px(3.0))
                                                    .rounded(px(5.0))
                                                    .bg(if sel {
                                                        theme.accent_soft
                                                    } else {
                                                        theme.bg_subtle
                                                    })
                                                    .cursor_pointer()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(11.0))
                                                    .text_color(if sel {
                                                        theme.accent
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .child(format!("{c}"))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.bench_concurrency = c;
                                                            cx.notify();
                                                        }),
                                                    )
                                            }))
                                            .child(
                                                div()
                                                    .ml(px(8.0))
                                                    .text_size(px(11.5))
                                                    .text_color(theme.text_secondary)
                                                    .child("总请求:"),
                                            )
                                            .children([20usize, 50, 100, 300].into_iter().map(|t| {
                                                let sel = self.bench_total == t;
                                                div()
                                                    .id(SharedString::from(format!("bt-{t}")))
                                                    .px(px(8.0))
                                                    .py(px(3.0))
                                                    .rounded(px(5.0))
                                                    .bg(if sel {
                                                        theme.accent_soft
                                                    } else {
                                                        theme.bg_subtle
                                                    })
                                                    .cursor_pointer()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(11.0))
                                                    .text_color(if sel {
                                                        theme.accent
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .child(format!("{t}"))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.bench_total = t;
                                                            cx.notify();
                                                        }),
                                                    )
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("btn-start-bench")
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
                                            .child(if self.bench_running {
                                                "压测中..."
                                            } else {
                                                "开始压测"
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    if !this.bench_running {
                                                        this.start_benchmark(cx);
                                                    }
                                                }),
                                            ),
                                    ),
                            )
                            .when_some(self.bench_report.clone(), |d, rep| {
                                d.child(
                                    div()
                                        .p(px(14.0))
                                        .rounded(px(10.0))
                                        .bg(theme.bg_window)
                                        .border_1()
                                        .border_color(theme.border_hairline)
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .font_family(FONT_MONO)
                                        .text_size(px(12.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(theme.accent)
                                                        .child(format!("QPS: {:.1} req/s", rep.qps)),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(theme.status_ok)
                                                        .child(format!(
                                                            "成功 {}/{} · 失败 {} · 总耗时 {} ms",
                                                            rep.ok, rep.total, rep.fail, rep.total_ms
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_color(theme.text_secondary)
                                                .child(format!(
                                                    "Min: {}ms  |  Avg: {}ms  |  P50: {}ms  |  P95: {}ms  |  P99: {}ms  |  Max: {}ms",
                                                    rep.min_ms, rep.avg_ms, rep.p50_ms, rep.p95_ms, rep.p99_ms, rep.max_ms
                                                )),
                                        ),
                                )
                            })
                            .into_any_element(),

                        PowerTab::Runner => {
                            let ok_n = self.runner_results.iter().filter(|r| r.4).count();
                            let total_n = self.runner_results.len();
                            div()
                                .p(px(16.0))
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(theme.text_secondary)
                                                .child(if total_n > 0 {
                                                    format!("批量运行完成: 通过 {ok_n} / {total_n}")
                                                } else {
                                                    "按顺序批量执行当前工作区前 50 个 HTTP 接口".to_string()
                                                }),
                                        )
                                        .child(
                                            div()
                                                .id("btn-start-runner")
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
                                                .child(if self.runner_running {
                                                    "运行中..."
                                                } else {
                                                    "开始批量运行"
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        if !this.runner_running {
                                                            this.start_collection_runner(cx);
                                                        }
                                                    }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("runner-results-scroll")
                                        .max_h(px(280.0))
                                        .overflow_y_scroll()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .children(self.runner_results.iter().map(
                                            |(name, method, status, ms, ok)| {
                                                let col = if *ok {
                                                    theme.status_ok
                                                } else {
                                                    theme.status_err
                                                };
                                                div()
                                                    .px(px(10.0))
                                                    .py(px(5.0))
                                                    .rounded(px(6.0))
                                                    .bg(theme.bg_window)
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(8.0))
                                                            .min_w_0()
                                                            .child(
                                                                div()
                                                                    .font_family(FONT_MONO)
                                                                    .text_size(px(10.5))
                                                                    .font_weight(FontWeight::BOLD)
                                                                    .text_color(method_color(
                                                                        theme, method,
                                                                    ))
                                                                    .child(method.clone()),
                                                            )
                                                            .child(
                                                                div()
                                                                    .min_w_0()
                                                                    .text_size(px(11.5))
                                                                    .text_color(theme.text_primary)
                                                                    .whitespace_nowrap()
                                                                    .truncate()
                                                                    .child(name.clone()),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .font_family(FONT_MONO)
                                                            .text_size(px(11.0))
                                                            .text_color(col)
                                                            .child(format!("{status} · {ms} ms")),
                                                    )
                                            },
                                        )),
                                )
                                .into_any_element()
                        }

                        PowerTab::Flow => self.render_flow_tab(theme, cx).into_any_element(),
                        PowerTab::Mock => self.render_mock_tab(theme, cx).into_any_element(),
                        PowerTab::Wsdl => div()
                            .p(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .child("输入远程 WSDL 地址（如 http://host/service?wsdl），自动解析所有 SOAP Operation 并生成完整 XML 报文："),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("wsdl-url-input")
                                            .flex_1()
                                            .min_w_0()
                                            .h(px(32.0))
                                            .px(px(10.0))
                                            .rounded(px(7.0))
                                            .bg(theme.bg_input)
                                            .border_1()
                                            .border_color(if wsdl_focused {
                                                theme.border_focus
                                            } else {
                                                theme.border_subtle
                                            })
                                            .flex()
                                            .items_center()
                                            .cursor_text()
                                            .font_family(FONT_MONO)
                                            .text_size(px(11.5))
                                            .text_color(
                                                if self.wsdl_url_input.is_empty() && !wsdl_focused {
                                                    theme.text_muted
                                                } else {
                                                    theme.text_primary
                                                },
                                            )
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(
                                                if self.wsdl_url_input.is_empty() && !wsdl_focused {
                                                    div()
                                                        .child("http://example.com/service.asmx?wsdl")
                                                        .into_any_element()
                                                } else {
                                                    self.render_with_caret_el(
                                                        &self.wsdl_url_input,
                                                        wsdl_focused,
                                                        cx,
                                                    )
                                                },
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.set_active_field(ActiveField::WsdlUrl);
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-import-wsdl")
                                            .h(px(32.0))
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
                                            .child(if self.wsdl_loading {
                                                "解析中..."
                                            } else {
                                                "解析并导入"
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    if !this.wsdl_loading {
                                                        this.start_wsdl_import(cx);
                                                    }
                                                }),
                                            ),
                                    ),
                            )
                            .into_any_element(),
                        PowerTab::McpClient => self
                            .render_mcp_client_tab(theme, cx)
                            .into_any_element(),
                        PowerTab::AiEval => self
                            .render_ai_eval_tab(theme, cx)
                            .into_any_element(),
                    }),
            ))
    }

    pub(crate) fn render_flow_tab(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let all_nodes = self
            .active_workspace()
            .map(|w| w.nodes.as_slice())
            .unwrap_or(&[]);
        let steps_len = self.flow_steps.len();

        div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.text_muted)
                            .child("跨接口链路编排：支持条件分支、单步循环、前置/后置 Rhai 脚本变量自动串联到下一步"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id("btn-flow-add-active")
                                    .px(px(9.0))
                                    .py(px(4.5))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_subtle)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .cursor_pointer()
                                    .text_size(px(11.0))
                                    .text_color(theme.text_primary)
                                    .whitespace_nowrap()
                                    .child("+ 添加当前接口")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.add_active_to_flow(cx);
                                        }),
                                    ),
                            )
                            .when(steps_len > 0, |d| {
                                d.child(
                                    div()
                                        .id("btn-flow-clear")
                                        .px(px(8.0))
                                        .py(px(4.5))
                                        .rounded(px(6.0))
                                        .bg(theme.bg_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_muted)
                                        .whitespace_nowrap()
                                        .child("清空")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.flow_steps.clear();
                                                this.flow_results.clear();
                                                cx.notify();
                                            }),
                                        ),
                                )
                            })
                            .when(!self.flow_results.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("btn-flow-export-junit")
                                        .px(px(8.0))
                                        .py(px(4.5))
                                        .rounded(px(6.0))
                                        .bg(theme.bg_subtle)
                                        .border_1()
                                        .border_color(theme.border_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_primary)
                                        .whitespace_nowrap()
                                        .child("导出 JUnit XML")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.export_flow_results_junit(cx);
                                            }),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id("btn-flow-run")
                                    .px(px(12.0))
                                    .py(px(4.5))
                                    .rounded(px(6.0))
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_fg)
                                    .whitespace_nowrap()
                                    .child(if self.flow_running {
                                        "执行中..."
                                    } else {
                                        "▶ 运行编排"
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.run_flow_steps(cx);
                                        }),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .h(px(380.0))
                    // Left: Steps editor
                    .child(
                        div()
                            .id("flow-steps-scroll")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .p(px(8.0))
                            .rounded(px(8.0))
                            .bg(theme.bg_subtle)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .when(self.flow_steps.is_empty(), |d| {
                                d.child(
                                    div()
                                        .p(px(16.0))
                                        .text_size(px(11.5))
                                        .text_color(theme.text_muted)
                                        .child("暂无步骤。选中任意接口后点右上角「+ 添加当前接口」，可跨集合串行编排（如：登录取 token → 查订单 → 提交审批）。"),
                                )
                            })
                            .children(self.flow_steps.iter().enumerate().map(|(idx, step)| {
                                let node = all_nodes.iter().find(|n| n.id == step.req_id);
                                let name = node
                                    .map(|n| n.name.clone())
                                    .unwrap_or_else(|| "(已删除)".to_string());
                                let method = node
                                    .map(|n| n.method_str().to_uppercase())
                                    .unwrap_or_else(|| "GET".to_string());
                                let m_col = method_color(theme, &method);
                                let m_bg = method_tint_bg(theme, &method);
                                let cond_focused =
                                    self.active_field == ActiveField::FlowCondition(idx);
                                let cond_val = step.condition.clone();
                                div()
                                    .id(SharedString::from(format!("flow-step-{idx}")))
                                    .flex_shrink_0()
                                    .p(px(8.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_surface)
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .child(
                                                        div()
                                                            .font_family(FONT_MONO)
                                                            .text_size(px(10.0))
                                                            .text_color(theme.text_muted)
                                                            .child(format!("#{}", idx + 1)),
                                                    )
                                                    .child(
                                                        div()
                                                            .px(px(4.0))
                                                            .py(px(1.0))
                                                            .rounded(px(3.5))
                                                            .bg(m_bg)
                                                            .font_family(FONT_MONO)
                                                            .text_size(px(9.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(m_col)
                                                            .child(method_short_label(&method)),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .text_size(px(11.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(theme.text_primary)
                                                            .whitespace_nowrap()
                                                            .truncate()
                                                            .child(name),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(3.0))
                                                    .flex_shrink_0()
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "fs-rep-{idx}"
                                                            )))
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(theme.bg_subtle)
                                                            .hover(|s| s.bg(theme.bg_hover))
                                                            .cursor_pointer()
                                                            .font_family(FONT_MONO)
                                                            .text_size(px(10.0))
                                                            .text_color(theme.text_secondary)
                                                            .child(format!("×{}", step.repeat))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    if let Some(s) =
                                                                        this.flow_steps.get_mut(idx)
                                                                    {
                                                                        s.repeat = match s.repeat {
                                                                            1 => 2,
                                                                            2 => 3,
                                                                            3 => 5,
                                                                            _ => 1,
                                                                        };
                                                                    }
                                                                    cx.notify();
                                                                }),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "fs-stop-{idx}"
                                                            )))
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(if step.stop_on_fail {
                                                                theme.accent_soft
                                                            } else {
                                                                theme.bg_subtle
                                                            })
                                                            .hover(|s| s.bg(theme.bg_hover))
                                                            .cursor_pointer()
                                                            .text_size(px(10.0))
                                                            .text_color(if step.stop_on_fail {
                                                                theme.accent
                                                            } else {
                                                                theme.text_muted
                                                            })
                                                            .child(if step.stop_on_fail {
                                                                "错停"
                                                            } else {
                                                                "续跑"
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    if let Some(s) =
                                                                        this.flow_steps.get_mut(idx)
                                                                    {
                                                                        s.stop_on_fail =
                                                                            !s.stop_on_fail;
                                                                    }
                                                                    cx.notify();
                                                                }),
                                                            ),
                                                    )
                                                    .when(idx > 0, |d| {
                                                        d.child(
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "fs-up-{idx}"
                                                                )))
                                                                .w(px(18.0))
                                                                .h(px(18.0))
                                                                .rounded(px(4.0))
                                                                .hover(|s| s.bg(theme.bg_hover))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .cursor_pointer()
                                                                .text_size(px(10.0))
                                                                .text_color(theme.text_muted)
                                                                .child("↑")
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    cx.listener(
                                                                        move |this, _, _, cx| {
                                                                            cx.stop_propagation();
                                                                            if idx > 0
                                                                                && idx
                                                                                    < this
                                                                                        .flow_steps
                                                                                        .len()
                                                                            {
                                                                                this.flow_steps
                                                                                    .swap(
                                                                                        idx - 1,
                                                                                        idx,
                                                                                    );
                                                                            }
                                                                            cx.notify();
                                                                        },
                                                                    ),
                                                                ),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "fs-del-{idx}"
                                                            )))
                                                            .w(px(18.0))
                                                            .h(px(18.0))
                                                            .rounded(px(4.0))
                                                            .hover(|s| s.bg(theme.bg_hover))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .cursor_pointer()
                                                            .child(icon_svg(
                                                                "icons/x.svg",
                                                                px(10.0),
                                                                theme.text_muted,
                                                            ))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    if idx < this.flow_steps.len() {
                                                                        this.flow_steps.remove(idx);
                                                                    }
                                                                    cx.notify();
                                                                }),
                                                            ),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("fs-cond-{idx}")))
                                            .h(px(22.0))
                                            .px(px(6.0))
                                            .rounded(px(4.0))
                                            .bg(theme.bg_input)
                                            .border_1()
                                            .border_color(if cond_focused {
                                                theme.border_focus
                                            } else {
                                                theme.border_hairline
                                            })
                                            .flex()
                                            .items_center()
                                            .cursor_text()
                                            .font_family(FONT_MONO)
                                            .text_size(px(10.5))
                                            .text_color(if cond_val.is_empty() && !cond_focused {
                                                theme.text_muted
                                            } else {
                                                theme.text_primary
                                            })
                                            .child(if cond_val.is_empty() && !cond_focused {
                                                div()
                                                    .child("分支条件 (可选，如 {{token}} != \"\")")
                                                    .into_any_element()
                                            } else {
                                                self.render_with_caret_el(&cond_val, cond_focused, cx)
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.set_active_field(
                                                        ActiveField::FlowCondition(idx),
                                                    );
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                            })),
                    )
                    // Right: Execution Results Timeline
                    .child(
                        div()
                            .id("flow-results-scroll")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .p(px(8.0))
                            .rounded(px(8.0))
                            .bg(theme.bg_subtle)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .when(self.flow_results.is_empty(), |d| {
                                d.child(
                                    div()
                                        .p(px(16.0))
                                        .text_size(px(11.5))
                                        .text_color(theme.text_muted)
                                        .child("点击「▶ 运行编排」后，这里将按顺序展示每一步的状态码、耗时、断言结果及提取出的串联变量。"),
                                )
                            })
                            .children(self.flow_results.iter().enumerate().map(|(i, r)| {
                                let badge_col = if r.skipped {
                                    theme.text_muted
                                } else if r.passed {
                                    theme.status_ok
                                } else {
                                    theme.status_err
                                };
                                let badge_txt = if r.skipped {
                                    "SKIP"
                                } else if r.passed {
                                    "PASS"
                                } else {
                                    "FAIL"
                                };
                                div()
                                    .id(SharedString::from(format!("fres-{i}")))
                                    .flex_shrink_0()
                                    .p(px(8.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_surface)
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .child(
                                                        div()
                                                            .font_family(FONT_MONO)
                                                            .text_size(px(10.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(badge_col)
                                                            .child(badge_txt),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .text_size(px(11.5))
                                                            .text_color(theme.text_primary)
                                                            .whitespace_nowrap()
                                                            .truncate()
                                                            .child(format!(
                                                                "#{} {} (第{}次)",
                                                                r.step_index + 1,
                                                                r.req_name,
                                                                r.iteration
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_muted)
                                                    .child(format!(
                                                        "{} · {}ms",
                                                        r.status, r.duration_ms
                                                    )),
                                            ),
                                    )
                                    .when(r.assertions_total > 0, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(if r.assertions_passed == r.assertions_total {
                                                    theme.status_ok
                                                } else {
                                                    theme.status_err
                                                })
                                                .child(format!(
                                                    "断言 {}/{} 通过",
                                                    r.assertions_passed, r.assertions_total
                                                )),
                                        )
                                    })
                                    .when(!r.extracted_vars.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .font_family(FONT_MONO)
                                                .text_size(px(10.0))
                                                .text_color(theme.accent)
                                                .child(
                                                    r.extracted_vars
                                                        .iter()
                                                        .map(|(k, v)| format!("→ {k}={v}"))
                                                        .collect::<Vec<_>>()
                                                        .join("  "),
                                                ),
                                        )
                                    })
                                    .when_some(r.error.clone(), |d, err| {
                                        d.child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(if r.skipped {
                                                    theme.text_muted
                                                } else {
                                                    theme.status_err
                                                })
                                                .child(err),
                                        )
                                    })
                            })),
                    ),
            )
    }

    pub(crate) fn render_mock_tab(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_running = self.mock_running.is_some();
        let port = self.mock_port;
        let routes: Vec<MockRoute> = self
            .active_workspace()
            .map(|w| build_mock_routes(&w.nodes))
            .unwrap_or_default();
        let with_example_count = routes.iter().filter(|r| r.body.is_some()).count();
        let logs: Vec<MockHitLog> = self.mock_logs.lock().map(|g| g.clone()).unwrap_or_default();

        div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(theme.bg_subtle)
                    .border_1()
                    .border_color(theme.border_hairline)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child(format!("本地 Mock 服务 — http://127.0.0.1:{port}")),
                                    )
                                    .when(is_running, |d| {
                                        d.child(render_pulse_dot("mock-run-dot", theme.status_ok, 6.0))
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child(format!(
                                        "自动将当前工作区 {} 个接口（其中 {} 个已保存响应示例）映射为本地 Mock 路由，自带 CORS 支持",
                                        routes.len(),
                                        with_example_count
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-toggle-mock-srv")
                            .px(px(12.0))
                            .py(px(5.0))
                            .rounded(px(7.0))
                            .bg(if is_running {
                                theme.status_err
                            } else {
                                theme.accent
                            })
                            .hover(|s| s.opacity(0.9))
                            .cursor_pointer()
                            .flex_shrink_0()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.accent_fg)
                            .whitespace_nowrap()
                            .child(if is_running { "停止 Mock" } else { "启动 Mock" })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_mock_server(cx);
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .h(px(350.0))
                    // Left: Mock routes
                    .child(
                        div()
                            .id("mock-routes-scroll")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .p(px(8.0))
                            .rounded(px(8.0))
                            .bg(theme.bg_subtle)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_secondary)
                                    .pb(px(4.0))
                                    .child("已注册 Mock 路由（点击复制地址）"),
                            )
                            .children(routes.into_iter().take(60).enumerate().map(|(i, r)| {
                                let m_col = method_color(theme, &r.method);
                                let m_bg = method_tint_bg(theme, &r.method);
                                let full_mock_url = format!("http://127.0.0.1:{port}{}", r.path);
                                let has_ex = r.body.is_some();
                                div()
                                    .id(SharedString::from(format!("mroute-{i}")))
                                    .flex_shrink_0()
                                    .px(px(7.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_surface)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                full_mock_url.clone(),
                                            ));
                                            this.show_toast(
                                                format!("已复制 Mock 地址: {full_mock_url}"),
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px(px(4.0))
                                                    .py(px(1.0))
                                                    .rounded(px(3.5))
                                                    .bg(m_bg)
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(9.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(m_col)
                                                    .child(method_short_label(&r.method)),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_primary)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(r.path),
                                            ),
                                    )
                                    .when(has_ex, |d| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .px(px(4.5))
                                                .py(px(1.0))
                                                .rounded(px(3.5))
                                                .bg(theme.accent_soft)
                                                .text_size(px(9.5))
                                                .text_color(theme.accent)
                                                .child("示例"),
                                        )
                                    })
                            })),
                    )
                    // Right: Live hit logs
                    .child(
                        div()
                            .id("mock-logs-scroll")
                            .w(px(280.0))
                            .flex_shrink_0()
                            .h_full()
                            .overflow_y_scroll()
                            .p(px(8.0))
                            .rounded(px(8.0))
                            .bg(theme.bg_subtle)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .pb(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_secondary)
                                            .child(format!("命中日志 ({})", logs.len())),
                                    )
                                    .child(
                                        div()
                                            .id("btn-refresh-mock-logs")
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(4.0))
                                            .bg(theme.bg_surface)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .cursor_pointer()
                                            .text_size(px(10.0))
                                            .text_color(theme.text_secondary)
                                            .child("刷新")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|_, _, _, cx| {
                                                    cx.stop_propagation();
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                            )
                            .when(logs.is_empty(), |d| {
                                d.child(
                                    div()
                                        .p(px(12.0))
                                        .text_size(px(11.0))
                                        .text_color(theme.text_muted)
                                        .child("启动后向 http://127.0.0.1:4525 发请求，命中记录将显示在此处。"),
                                )
                            })
                            .children(logs.into_iter().enumerate().map(|(i, l)| {
                                let st_col = if l.status < 400 {
                                    theme.status_ok
                                } else {
                                    theme.status_err
                                };
                                div()
                                    .id(SharedString::from(format!("mlog-{i}")))
                                    .flex_shrink_0()
                                    .p(px(6.0))
                                    .rounded(px(5.0))
                                    .bg(theme.bg_surface)
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .font_family(FONT_MONO)
                                            .text_size(px(10.0))
                                            .child(
                                                div()
                                                    .text_color(st_col)
                                                    .font_weight(FontWeight::BOLD)
                                                    .child(format!("{} {}", l.status, l.method)),
                                            )
                                            .child(
                                                div()
                                                    .text_color(theme.text_muted)
                                                    .child(l.time),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .font_family(FONT_MONO)
                                            .text_size(px(10.0))
                                            .text_color(theme.text_primary)
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(l.path),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(theme.text_muted)
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(l.matched_name),
                                    )
                            })),
                    ),
            )
    }
}

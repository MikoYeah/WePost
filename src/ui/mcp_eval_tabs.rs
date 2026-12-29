//! First-class GPUI panels for:
//! - MCP Client Debugger (`PowerTab::McpClient`): probe HTTP MCP servers, browse Tools/Resources/Prompts, call tools live
//! - AI Multi-Model Eval Matrix (`PowerTab::AiEval`): run the same prompt across multiple LLM endpoints in parallel and compare TTFT, TPS, tokens & USD cost
//! - Flow Runner JUnit XML export helper

use crate::WePostApp;
use crate::icons::icon_svg;
use crate::theme::{AppTheme, FONT_MONO};
use crate::ui::state::ActiveField;
use gpui::{ClipboardItem, Context, FontWeight, MouseButton, SharedString, div, prelude::*, px};
use std::sync::Arc;
use wepost::ai_stream::{EvalMatrixTarget, format_ms_compact, run_eval_matrix};
use wepost::flow_runner::export_flow_junit_xml;
use wepost::mcp_client::{call_http_mcp_tool, probe_http_mcp_server};
use wepost::mcp_server::mcp_auth_token;

impl WePostApp {
    pub(crate) fn start_mcp_client_probe(&mut self, cx: &mut Context<Self>) {
        let url = self.mcp_client_url.trim().to_string();
        if url.is_empty() {
            self.show_toast("请先输入 MCP Server 地址（例如 http://127.0.0.1:4524）", cx);
            return;
        }
        let token = {
            let t = self.mcp_client_token.trim().to_string();
            if t.is_empty() { None } else { Some(t) }
        };
        let rt = Arc::clone(&self.rt);
        self.mcp_client_probing = true;
        self.mcp_client_error = None;
        self.mcp_client_result = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { rt.block_on(probe_http_mcp_server(&url, token.as_deref())) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.mcp_client_probing = false;
                match res {
                    Ok(probe) => {
                        let first_tool = probe.tools.first().map(|t| t.name.clone());
                        let tn = probe.tools.len();
                        let rn = probe.resources.len();
                        let pn = probe.prompts.len();
                        app.mcp_client_selected_tool = first_tool;
                        app.mcp_client_probe = Some(probe);
                        app.show_toast(
                            format!("探测成功：{tn} 个工具 · {rn} 个资源 · {pn} 个 Prompt"),
                            cx,
                        );
                    }
                    Err(e) => {
                        app.mcp_client_error = Some(e.clone());
                        app.show_toast(format!("MCP 探测失败: {e}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn start_mcp_client_call(&mut self, cx: &mut Context<Self>) {
        let Some(tool_name) = self.mcp_client_selected_tool.clone() else {
            self.show_toast("请先从左侧列表选择一个 MCP 工具", cx);
            return;
        };
        let args_val: serde_json::Value =
            match serde_json::from_str(self.mcp_client_tool_args.trim()) {
                Ok(v) => v,
                Err(e) => {
                    self.show_toast(format!("参数不是合法 JSON: {e}"), cx);
                    return;
                }
            };
        let url = self.mcp_client_url.trim().to_string();
        let token = {
            let t = self.mcp_client_token.trim().to_string();
            if t.is_empty() { None } else { Some(t) }
        };
        let rt = Arc::clone(&self.rt);
        self.mcp_client_calling = true;
        self.mcp_client_error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(call_http_mcp_tool(
                        &url,
                        token.as_deref(),
                        &tool_name,
                        args_val,
                    ))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.mcp_client_calling = false;
                match res {
                    Ok(call_res) => {
                        app.mcp_client_result = Some(call_res);
                    }
                    Err(e) => {
                        app.mcp_client_error = Some(e.clone());
                        app.show_toast(format!("MCP 工具调用失败: {e}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn export_flow_results_junit(&mut self, cx: &mut Context<Self>) {
        if self.flow_results.is_empty() {
            self.show_toast("请先运行流程编排后再导出 JUnit XML", cx);
            return;
        }
        let ws_name = self
            .active_workspace()
            .map(|w| w.name.clone())
            .unwrap_or_else(|| "WePost Flow".to_string());
        let xml = export_flow_junit_xml(&ws_name, &self.flow_results);
        cx.write_to_clipboard(ClipboardItem::new_string(xml.clone()));
        let out_dir = dirs::download_dir().unwrap_or_else(wepost::storage::app_data_dir);
        let rx = cx.prompt_for_new_path(&out_dir, Some("wepost-flow-junit.xml"));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let res = std::fs::write(&path, xml);
                cx.update(|cx| {
                    let _ = this.update(cx, |app, cx| match res {
                        Ok(()) => app.show_toast("已导出 JUnit XML（同时已复制到剪贴板）", cx),
                        Err(e) => app.show_toast(format!("写入 JUnit XML 失败: {e}"), cx),
                    });
                });
            } else {
                cx.update(|cx| {
                    let _ = this.update(cx, |app, cx| {
                        app.show_toast("已复制 JUnit XML 报告到剪贴板", cx);
                    });
                });
            }
        })
        .detach();
    }

    pub(crate) fn import_active_to_ai_eval(&mut self, cx: &mut Context<Self>) {
        let Some(req) = self.active_request() else {
            self.show_toast("请先选择一个 AI 请求标签页", cx);
            return;
        };
        let vars = self
            .active_env()
            .map(|e| e.vars.clone())
            .unwrap_or_default();
        let url = wepost::http_engine::resolve_template(req.url_str(), &vars);
        let key = req
            .auth
            .as_ref()
            .and_then(|a| a.token.as_deref())
            .map(|t| wepost::http_engine::resolve_template(t, &vars))
            .unwrap_or_default();
        let model = wepost::ai_stream::extract_requested_model(Some(req.body_str()))
            .unwrap_or_else(|| "gpt-4o-mini".to_string());
        let label = format!("{} ({model})", req.name);
        self.ai_eval_targets.push((label, url, key, model));
        self.show_toast("已将当前请求加入 AI 评测矩阵", cx);
    }

    pub(crate) fn start_ai_eval_matrix(&mut self, cx: &mut Context<Self>) {
        let prompt = self.ai_eval_prompt.trim().to_string();
        if prompt.is_empty() {
            self.show_toast("请输入评测 Prompt", cx);
            return;
        }
        let targets: Vec<EvalMatrixTarget> = self
            .ai_eval_targets
            .iter()
            .filter(|(_, url, _, model)| !url.trim().is_empty() && !model.trim().is_empty())
            .map(|(label, url, key, model)| {
                let mut node = wepost::model::TreeNode::new_request(
                    wepost::model::new_id(),
                    label.trim().to_string(),
                    None,
                );
                node.method = Some("POST".to_string());
                node.url = Some(url.trim().to_string());
                node.body_type = Some("json".to_string());
                let url_lower = url.trim().to_ascii_lowercase();
                if url_lower.contains("/v1/messages") || url_lower.contains("anthropic") {
                    node.body = Some(
                        serde_json::json!({
                            "model": model.trim(),
                            "max_tokens": 2048,
                            "messages": [{ "role": "user", "content": prompt }],
                            "stream": true
                        })
                        .to_string(),
                    );
                    if !key.trim().is_empty() {
                        node.headers.push(wepost::model::KVItem {
                            id: wepost::model::new_id(),
                            key: "x-api-key".to_string(),
                            value: key.trim().to_string(),
                            enabled: true,
                            description: None,
                        });
                        node.headers.push(wepost::model::KVItem {
                            id: wepost::model::new_id(),
                            key: "anthropic-version".to_string(),
                            value: "2023-06-01".to_string(),
                            enabled: true,
                            description: None,
                        });
                    }
                } else {
                    node.body = Some(
                        serde_json::json!({
                            "model": model.trim(),
                            "messages": [{ "role": "user", "content": prompt }],
                            "stream": true,
                            "stream_options": { "include_usage": true }
                        })
                        .to_string(),
                    );
                    if !key.trim().is_empty() {
                        node.auth = Some(wepost::model::AuthConfig {
                            auth_type: "bearer".to_string(),
                            token: Some(key.trim().to_string()),
                            ..Default::default()
                        });
                    }
                }
                EvalMatrixTarget {
                    label: if label.trim().is_empty() {
                        model.trim().to_string()
                    } else {
                        label.trim().to_string()
                    },
                    model_name: model.trim().to_string(),
                    node,
                }
            })
            .collect();
        if targets.is_empty() {
            self.show_toast("请至少填写一个有效的目标模型（URL 与 Model 不能为空）", cx);
            return;
        }
        let env = self.active_env().cloned();
        let proxy_mode = self.data.proxy_mode.clone();
        let proxy_config = self.data.proxy_config.clone();
        let cookies = self.data.cookies.clone();
        let timeout_secs = self.data.timeout_secs;
        let verify_ssl = self.data.verify_ssl;
        let rt = Arc::clone(&self.rt);
        self.ai_eval_running = true;
        self.ai_eval_rows.clear();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let rows = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(run_eval_matrix(
                        targets,
                        env,
                        proxy_mode,
                        proxy_config,
                        cookies,
                        timeout_secs,
                        verify_ssl,
                    ))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.ai_eval_running = false;
                let n = rows.len();
                app.ai_eval_rows = rows;
                app.show_toast(format!("AI 多模型评测完成（共 {n} 个目标）"), cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_mcp_client_tab(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let url_focused = self.active_field == ActiveField::McpClientUrl;
        let tok_focused = self.active_field == ActiveField::McpClientToken;
        let args_focused = self.active_field == ActiveField::McpClientToolArgs;
        let selected_tool = self.mcp_client_selected_tool.clone();

        div()
            .id("mcp-client-tab-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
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
                            .child("原生 MCP Client 调试器：连接外部 HTTP MCP Server，发现 Tools / Resources / Prompts 并实时调用。"),
                    )
                    .child(
                        div()
                            .id("btn-mcp-fill-local")
                            .px(px(9.0))
                            .py(px(4.0))
                            .rounded(px(6.0))
                            .bg(theme.bg_subtle)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .hover(|s| s.bg(theme.bg_hover))
                            .cursor_pointer()
                            .text_size(px(11.0))
                            .text_color(theme.accent)
                            .whitespace_nowrap()
                            .child("填入本机 WePost MCP")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    let port = if this.data.mcp_port == 0 {
                                        4524
                                    } else {
                                        this.data.mcp_port
                                    };
                                    this.mcp_client_url = format!("http://127.0.0.1:{port}");
                                    this.mcp_client_token = mcp_auth_token();
                                    this.show_toast("已填入本机 WePost MCP 地址与 Bearer 令牌", cx);
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("input-mcp-client-url")
                            .flex_1()
                            .min_w_0()
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded(px(7.0))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(if url_focused {
                                theme.border_focus
                            } else {
                                theme.border_subtle
                            })
                            .flex()
                            .items_center()
                            .cursor_text()
                            .font_family(FONT_MONO)
                            .text_size(px(11.5))
                            .text_color(if self.mcp_client_url.is_empty() && !url_focused {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .whitespace_nowrap()
                            .truncate()
                            .child(if self.mcp_client_url.is_empty() && !url_focused {
                                div().child("http://127.0.0.1:4524").into_any_element()
                            } else {
                                self.render_with_caret_el(&self.mcp_client_url, url_focused, cx)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.set_active_field(ActiveField::McpClientUrl);
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("input-mcp-client-token")
                            .w(px(210.0))
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded(px(7.0))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(if tok_focused {
                                theme.border_focus
                            } else {
                                theme.border_subtle
                            })
                            .flex()
                            .items_center()
                            .cursor_text()
                            .font_family(FONT_MONO)
                            .text_size(px(11.5))
                            .text_color(if self.mcp_client_token.is_empty() && !tok_focused {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .whitespace_nowrap()
                            .truncate()
                            .child(if self.mcp_client_token.is_empty() && !tok_focused {
                                div().child("Bearer Token (可选)").into_any_element()
                            } else if !tok_focused && !self.mcp_client_token.trim().starts_with("{{") {
                                let masked = "•".repeat(self.mcp_client_token.chars().count().clamp(6, 18));
                                self.render_with_caret_el(&masked, false, cx)
                            } else {
                                self.render_with_caret_el(&self.mcp_client_token, tok_focused, cx)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.set_active_field(ActiveField::McpClientToken);
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-mcp-probe")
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
                            .whitespace_nowrap()
                            .child(if self.mcp_client_probing {
                                "探测中..."
                            } else {
                                "探测服务器"
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    if !this.mcp_client_probing {
                                        this.start_mcp_client_probe(cx);
                                    }
                                }),
                            ),
                    ),
            )
            .when_some(self.mcp_client_error.clone(), |d, err| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(7.0))
                        .bg(theme.bg_subtle)
                        .border_1()
                        .border_color(theme.status_err)
                        .text_size(px(11.5))
                        .text_color(theme.status_err)
                        .child(err),
                )
            })
            .when_some(self.mcp_client_probe.clone(), |d, probe| {
                let active_tool_desc = probe
                    .tools
                    .iter()
                    .find(|t| selected_tool.as_deref() == Some(t.name.as_str()))
                    .map(|t| t.description.clone())
                    .unwrap_or_default();
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(11.5))
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(2.5))
                                .rounded(px(5.0))
                                .bg(theme.accent_soft)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.accent)
                                .child(format!("{} v{}", probe.server_name, probe.server_version)),
                        )
                        .child(
                            div()
                                .font_family(FONT_MONO)
                                .text_color(theme.text_muted)
                                .child(format!(
                                    "协议 {} · {}ms · {} Tools · {} Resources · {} Prompts",
                                    probe.protocol_version,
                                    probe.latency_ms,
                                    probe.tools.len(),
                                    probe.resources.len(),
                                    probe.prompts.len()
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(10.0))
                        .min_h(px(240.0))
                        .child(
                            div()
                                .w(px(250.0))
                                .p(px(8.0))
                                .rounded(px(8.0))
                                .bg(theme.bg_window)
                                .border_1()
                                .border_color(theme.border_hairline)
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .pb(px(3.0))
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_muted)
                                        .child("可用工具 (Tools)"),
                                )
                                .children(probe.tools.into_iter().enumerate().map(|(i, t)| {
                                    let is_sel = selected_tool.as_deref() == Some(t.name.as_str());
                                    let tname = t.name.clone();
                                    div()
                                        .id(SharedString::from(format!("mcp-tool-{i}")))
                                        .px(px(8.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(if is_sel {
                                            theme.accent_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .cursor_pointer()
                                        .font_family(FONT_MONO)
                                        .text_size(px(11.0))
                                        .font_weight(if is_sel {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if is_sel {
                                            theme.accent
                                        } else {
                                            theme.text_primary
                                        })
                                        .truncate()
                                        .child(t.name)
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.mcp_client_selected_tool = Some(tname.clone());
                                                this.mcp_client_result = None;
                                                cx.notify();
                                            }),
                                        )
                                })),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(theme.bg_window)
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
                                        .child(
                                            div()
                                                .font_family(FONT_MONO)
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(theme.text_primary)
                                                .child(
                                                    selected_tool
                                                        .clone()
                                                        .unwrap_or_else(|| "请选择工具".to_string()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("btn-mcp-call-tool")
                                                .h(px(26.0))
                                                .px(px(12.0))
                                                .rounded(px(6.0))
                                                .bg(theme.accent)
                                                .hover(|s| s.bg(theme.accent_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.accent_fg)
                                                .child(if self.mcp_client_calling {
                                                    "调用中..."
                                                } else {
                                                    "调用工具"
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        if !this.mcp_client_calling {
                                                            this.start_mcp_client_call(cx);
                                                        }
                                                    }),
                                                ),
                                        ),
                                )
                                .when(!active_tool_desc.is_empty(), |dd| {
                                    dd.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.text_muted)
                                            .child(active_tool_desc),
                                    )
                                })
                                .child(
                                    div()
                                        .id("input-mcp-tool-args")
                                        .min_h(px(74.0))
                                        .max_h(px(140.0))
                                        .overflow_y_scroll()
                                        .p(px(8.0))
                                        .rounded(px(6.0))
                                        .bg(theme.bg_input)
                                        .border_1()
                                        .border_color(if args_focused {
                                            theme.border_focus
                                        } else {
                                            theme.border_subtle
                                        })
                                        .cursor_text()
                                        .font_family(FONT_MONO)
                                        .text_size(px(11.0))
                                        .text_color(theme.text_primary)
                                        .child(self.render_with_caret_el(
                                            &self.mcp_client_tool_args,
                                            args_focused,
                                            cx,
                                        ))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.set_active_field(ActiveField::McpClientToolArgs);
                                                cx.notify();
                                            }),
                                        ),
                                )
                                .when_some(self.mcp_client_result.clone(), |dd, r| {
                                    let copy_txt = r.text.clone();
                                    dd.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .font_family(FONT_MONO)
                                                            .text_size(px(11.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(if r.ok {
                                                                theme.status_ok
                                                            } else {
                                                                theme.status_err
                                                            })
                                                            .child(format!(
                                                                "{} · {}ms",
                                                                if r.ok { "调用成功" } else { "返回错误" },
                                                                r.duration_ms
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("btn-copy-mcp-res")
                                                            .px(px(6.0))
                                                            .py(px(2.0))
                                                            .rounded(px(4.0))
                                                            .bg(theme.bg_subtle)
                                                            .hover(|s| s.bg(theme.bg_hover))
                                                            .cursor_pointer()
                                                            .text_size(px(10.5))
                                                            .text_color(theme.text_secondary)
                                                            .child("复制结果")
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    cx.write_to_clipboard(
                                                                        ClipboardItem::new_string(
                                                                            copy_txt.clone(),
                                                                        ),
                                                                    );
                                                                    this.show_toast("已复制 MCP 调用结果", cx);
                                                                }),
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("mcp-result-pre")
                                                    .max_h(px(170.0))
                                                    .overflow_y_scroll()
                                                    .p(px(8.0))
                                                    .rounded(px(6.0))
                                                    .bg(theme.bg_canvas)
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_primary)
                                                    .child(r.text),
                                            ),
                                    )
                                }),
                        ),
                )
            })
    }

    pub(crate) fn render_ai_eval_tab(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let prompt_focused = self.active_field == ActiveField::AiEvalPrompt;

        div()
            .id("ai-eval-tab-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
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
                            .child("AI 多模型并发评测矩阵：同一 Prompt 并发压测多个模型，横向对比 TTFT / 总耗时 / TPS / Token 用量与预估费用。"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("btn-eval-import-active")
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
                                    .child("从当前请求导入")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.import_active_to_ai_eval(cx);
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-eval-add-target")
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
                                    .child("+ 添加模型")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            let idx = this.ai_eval_targets.len() + 1;
                                            this.ai_eval_targets.push((
                                                format!("Model {idx}"),
                                                "https://api.openai.com/v1/chat/completions".to_string(),
                                                String::new(),
                                                "gpt-4o-mini".to_string(),
                                            ));
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-eval-run")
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
                                    .child(if self.ai_eval_running {
                                        "评测中..."
                                    } else {
                                        "开始并发评测"
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            if !this.ai_eval_running {
                                                this.start_ai_eval_matrix(cx);
                                            }
                                        }),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_secondary)
                            .child("评测 Prompt"),
                    )
                    .child(
                        div()
                            .id("input-ai-eval-prompt")
                            .min_h(px(64.0))
                            .max_h(px(120.0))
                            .overflow_y_scroll()
                            .p(px(9.0))
                            .rounded(px(7.0))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(if prompt_focused {
                                theme.border_focus
                            } else {
                                theme.border_subtle
                            })
                            .cursor_text()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(self.render_with_caret_el(
                                &self.ai_eval_prompt,
                                prompt_focused,
                                cx,
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.set_active_field(ActiveField::AiEvalPrompt);
                                    cx.notify();
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(self.ai_eval_targets.iter().enumerate().map(
                        |(i, (label, url, key, model))| {
                            let f_lbl = ActiveField::AiEvalTargetLabel(i);
                            let f_url = ActiveField::AiEvalTargetUrl(i);
                            let f_key = ActiveField::AiEvalTargetKey(i);
                            let f_mdl = ActiveField::AiEvalTargetModel(i);
                            let mini_in = |id: String,
                                           w: Option<f32>,
                                           val: &str,
                                           ph: &'static str,
                                           field: ActiveField,
                                           cx: &mut Context<Self>| {
                                let foc = self.active_field == field;
                                let mut el = div()
                                    .id(SharedString::from(id))
                                    .h(px(28.0))
                                    .px(px(7.0))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if foc {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .cursor_text()
                                    .font_family(FONT_MONO)
                                    .text_size(px(10.5))
                                    .text_color(if val.is_empty() && !foc {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(if val.is_empty() && !foc {
                                        div().child(ph.to_string()).into_any_element()
                                    } else if matches!(field, ActiveField::AiEvalTargetKey(_))
                                        && !foc
                                        && !val.trim().starts_with("{{")
                                    {
                                        let masked = "•".repeat(val.chars().count().clamp(6, 16));
                                        self.render_with_caret_el(&masked, false, cx)
                                    } else {
                                        self.render_with_caret_el(val, foc, cx)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.set_active_field(field.clone());
                                            cx.notify();
                                        }),
                                    );
                                if let Some(px_w) = w {
                                    el = el.w(px(px_w)).flex_shrink_0();
                                } else {
                                    el = el.flex_1().min_w_0();
                                }
                                el
                            };
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(mini_in(format!("ev-lbl-{i}"), Some(110.0), label, "标签", f_lbl, cx))
                                .child(mini_in(format!("ev-url-{i}"), None, url, "https://.../v1/chat/completions", f_url, cx))
                                .child(mini_in(format!("ev-mdl-{i}"), Some(130.0), model, "gpt-4o-mini", f_mdl, cx))
                                .child(mini_in(format!("ev-key-{i}"), Some(130.0), key, "API Key", f_key, cx))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("ev-del-{i}")))
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .rounded(px(5.0))
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .child(icon_svg("icons/x.svg", px(11.0), theme.text_muted))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                if i < this.ai_eval_targets.len() {
                                                    this.ai_eval_targets.remove(i);
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                )
                        },
                    )),
            )
            .when(!self.ai_eval_rows.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .children(self.ai_eval_rows.iter().enumerate().map(|(i, row)| {
                            let ok = row.error.is_none() && (200..300).contains(&row.status);
                            let ttft_s = row
                                .ttft_ms
                                .map(format_ms_compact)
                                .unwrap_or_else(|| "-".to_string());
                            let total_s = format_ms_compact(row.duration_ms);
                            let tps_s = row
                                .tokens_per_sec
                                .map(|v| format!("{v:.1} tok/s"))
                                .unwrap_or_else(|| "-".to_string());
                            let cost_s = row
                                .estimated_cost_usd
                                .map(|c| format!("${c:.5}"))
                                .unwrap_or_else(|| "-".to_string());
                            let copy_preview = row.content.clone();
                            div()
                                .id(SharedString::from(format!("ev-res-{i}")))
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(theme.bg_window)
                                .border_1()
                                .border_color(if ok {
                                    theme.border_hairline
                                } else {
                                    theme.status_err
                                })
                                .flex()
                                .flex_col()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(theme.text_primary)
                                                        .child(format!("{} ({})", row.label, row.model)),
                                                )
                                                .child(
                                                    div()
                                                        .font_family(FONT_MONO)
                                                        .text_size(px(10.5))
                                                        .text_color(if ok {
                                                            theme.status_ok
                                                        } else {
                                                            theme.status_err
                                                        })
                                                        .child(format!("HTTP {}", row.status)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(10.0))
                                                .font_family(FONT_MONO)
                                                .text_size(px(10.5))
                                                .text_color(theme.text_secondary)
                                                .child(format!("TTFT {ttft_s}"))
                                                .child(format!("总计 {total_s}"))
                                                .child(tps_s)
                                                .child(format!(
                                                    "Tokens {}",
                                                    row.total_tokens.unwrap_or(0)
                                                ))
                                                .child(cost_s)
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!("ev-copy-{i}")))
                                                        .px(px(6.0))
                                                        .py(px(1.5))
                                                        .rounded(px(4.0))
                                                        .bg(theme.bg_subtle)
                                                        .hover(|s| s.bg(theme.bg_hover))
                                                        .cursor_pointer()
                                                        .text_color(theme.text_primary)
                                                        .child("复制")
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                cx.write_to_clipboard(
                                                                    ClipboardItem::new_string(
                                                                        copy_preview.clone(),
                                                                    ),
                                                                );
                                                                this.show_toast("已复制模型输出预览", cx);
                                                            }),
                                                        ),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(if row.error.is_some() {
                                            theme.status_err
                                        } else {
                                            theme.text_secondary
                                        })
                                        .child(
                                            row.error
                                                .clone()
                                                .unwrap_or_else(|| row.content.clone()),
                                        ),
                                )
                        })),
                )
            })
    }
}

use crate::icons::icon_svg;
use crate::motion::{SPRING_GENTLE, is_reduce_motion};
use crate::theme::{AppTheme, FONT_MONO, shadow_sm};
use crate::ui::state::ActiveField;
use crate::{WePostApp, tip_fn};
use gpui::{
    AnimationExt, Context, FontWeight, MouseButton, SharedString, SpringAnimation, div, prelude::*,
    px,
};
use wepost::model::{RequestProxyOverride, SavedProxyPreset, new_id};
use wepost::ssh_tunnel::{
    active_ssh_tunnel_port, ensure_ssh_socks5_tunnel, resolve_live_proxy_override,
};

impl WePostApp {
    pub(crate) fn active_req_proxy_override(&self) -> RequestProxyOverride {
        self.active_req_id
            .as_deref()
            .and_then(|rid| self.data.request_proxy_overrides.get(rid))
            .map(|ov| resolve_live_proxy_override(ov, &self.data.saved_proxy_presets))
            .unwrap_or_default()
    }

    pub(crate) fn update_active_req_proxy_override(
        &mut self,
        f: impl FnOnce(&mut RequestProxyOverride),
    ) {
        let Some(rid) = self.active_req_id.clone() else {
            return;
        };
        let entry = self
            .data
            .request_proxy_overrides
            .entry(rid.clone())
            .or_default();
        f(entry);
        if !entry.is_overridden() {
            self.data.request_proxy_overrides.remove(&rid);
        }
        self.persist_sync();
    }

    pub(crate) fn open_new_proxy_preset_form(&mut self, kind: &str, cx: &mut Context<Self>) {
        self.req_proxy_editing_id = None;
        self.req_proxy_show_pass = false;
        self.req_proxy_draft = SavedProxyPreset {
            id: String::new(),
            name: String::new(),
            kind: kind.to_string(),
            scheme: "http".to_string(),
            host: String::new(),
            port: if kind == "ssh" {
                "22".to_string()
            } else {
                "7890".to_string()
            },
            username: if kind == "ssh" {
                "root".to_string()
            } else {
                String::new()
            },
            password: String::new(),
        };
        if !self.req_proxy_form_open {
            self.req_proxy_form_anim_seq = self.req_proxy_form_anim_seq.wrapping_add(1);
        }
        self.req_proxy_form_open = true;
        self.set_active_field(ActiveField::ReqProxyPresetName);
        cx.notify();
    }

    pub(crate) fn open_edit_proxy_preset_form(
        &mut self,
        preset: SavedProxyPreset,
        cx: &mut Context<Self>,
    ) {
        self.req_proxy_editing_id = Some(preset.id.clone());
        self.req_proxy_show_pass = false;
        self.req_proxy_draft = preset;
        if !self.req_proxy_form_open {
            self.req_proxy_form_anim_seq = self.req_proxy_form_anim_seq.wrapping_add(1);
        }
        self.req_proxy_form_open = true;
        self.set_active_field(ActiveField::ReqProxyPresetName);
        cx.notify();
    }

    pub(crate) fn close_proxy_preset_form(&mut self, cx: &mut Context<Self>) {
        if self.req_proxy_form_open {
            self.req_proxy_form_open = false;
            self.req_proxy_form_anim_seq = self.req_proxy_form_anim_seq.wrapping_add(1);
        }
        self.req_proxy_editing_id = None;
        self.active_field = ActiveField::None;
        cx.notify();
    }

    pub(crate) fn save_draft_proxy_preset_and_apply(&mut self, cx: &mut Context<Self>) {
        let host = self.req_proxy_draft.host.trim().to_string();
        if host.is_empty() {
            self.show_toast("请填写服务器 IP 或主机地址", cx);
            return;
        }
        let is_ssh = self.req_proxy_draft.kind == "ssh";
        let port = if self.req_proxy_draft.port.trim().is_empty() {
            if is_ssh { "22" } else { "8080" }.to_string()
        } else {
            self.req_proxy_draft.port.trim().to_string()
        };
        let name = if self.req_proxy_draft.name.trim().is_empty() {
            if is_ssh {
                format!("SSH · {host}")
            } else {
                format!(
                    "{} · {host}:{port}",
                    self.req_proxy_draft.scheme.to_uppercase()
                )
            }
        } else {
            self.req_proxy_draft.name.trim().to_string()
        };

        let saved = if let Some(edit_id) = self.req_proxy_editing_id.clone()
            && let Some(existing) = self
                .data
                .saved_proxy_presets
                .iter_mut()
                .find(|p| p.id == edit_id)
        {
            let old_kind = existing.kind.clone();
            let old_host = existing.host.clone();
            let old_port = existing.port.clone();
            let old_user = existing.username.clone();
            existing.name = name.clone();
            existing.kind = self.req_proxy_draft.kind.clone();
            existing.scheme = self.req_proxy_draft.scheme.clone();
            existing.host = host;
            existing.port = port;
            existing.username = self.req_proxy_draft.username.trim().to_string();
            existing.password = self.req_proxy_draft.password.clone();
            let updated = existing.clone();
            // Propagate edits to all requests bound to this preset so disk snapshots stay in sync.
            for ov in self.data.request_proxy_overrides.values_mut() {
                let bound_by_id = ov.profile_id.as_deref() == Some(updated.id.as_str());
                let bound_legacy = ov.profile_id.is_none()
                    && ((old_kind == "ssh"
                        && ov.mode == "ssh"
                        && ov.ssh_host.trim() == old_host.trim()
                        && ov.ssh_port.trim() == old_port.trim()
                        && ov.ssh_username.trim() == old_user.trim())
                        || (old_kind != "ssh"
                            && ov.mode == "proxy"
                            && ov.proxy_host.trim() == old_host.trim()
                            && ov.proxy_port.trim() == old_port.trim()));
                if bound_by_id || bound_legacy {
                    ov.profile_id = Some(updated.id.clone());
                    if updated.kind == "ssh" {
                        ov.mode = "ssh".to_string();
                        ov.ssh_host = updated.host.clone();
                        ov.ssh_port = updated.port.clone();
                        ov.ssh_username = updated.username.clone();
                        ov.ssh_password = updated.password.clone();
                    } else {
                        ov.mode = "proxy".to_string();
                        ov.proxy_scheme = updated.scheme.clone();
                        ov.proxy_host = updated.host.clone();
                        ov.proxy_port = updated.port.clone();
                        ov.proxy_username = updated.username.clone();
                        ov.proxy_password = updated.password.clone();
                    }
                }
            }
            updated
        } else {
            let item = SavedProxyPreset {
                id: new_id(),
                name: name.clone(),
                kind: self.req_proxy_draft.kind.clone(),
                scheme: self.req_proxy_draft.scheme.clone(),
                host,
                port,
                username: self.req_proxy_draft.username.trim().to_string(),
                password: self.req_proxy_draft.password.clone(),
            };
            self.data.saved_proxy_presets.push(item.clone());
            item
        };

        if self.req_proxy_form_open {
            self.req_proxy_form_open = false;
            self.req_proxy_form_anim_seq = self.req_proxy_form_anim_seq.wrapping_add(1);
        }
        self.req_proxy_editing_id = None;
        self.active_field = ActiveField::None;
        // Always flush saved_proxy_presets synchronously even if no request is active
        self.persist_sync();
        self.apply_saved_proxy_preset(&saved, cx);
    }

    pub(crate) fn apply_saved_proxy_preset(
        &mut self,
        preset: &SavedProxyPreset,
        cx: &mut Context<Self>,
    ) {
        let p = preset.clone();
        self.update_active_req_proxy_override(|o| {
            o.profile_id = Some(p.id.clone());
            if p.kind == "ssh" {
                o.mode = "ssh".to_string();
                o.ssh_host = p.host.clone();
                o.ssh_port = p.port.clone();
                o.ssh_username = p.username.clone();
                o.ssh_password = p.password.clone();
            } else {
                o.mode = "proxy".to_string();
                o.proxy_scheme = p.scheme.clone();
                o.proxy_host = p.host.clone();
                o.proxy_port = p.port.clone();
                o.proxy_username = p.username.clone();
                o.proxy_password = p.password.clone();
            }
        });
        self.show_toast(format!("已为本接口启用「{}」", preset.name), cx);
        cx.notify();
    }

    pub(crate) fn render_req_proxy_pane(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let ov = self.active_req_proxy_override();
        let mode = ov.mode.as_str();
        let global_label = match self.data.proxy_mode.as_str() {
            "direct" => "直连",
            "manual" => "手动代理",
            _ => "系统代理",
        };
        let presets = self.data.saved_proxy_presets.clone();

        // Check if current request has an unsaved legacy/ad-hoc SSH or Proxy config not yet in saved_proxy_presets
        let matched_preset_by_id = ov
            .profile_id
            .as_deref()
            .is_some_and(|pid| presets.iter().any(|p| p.id == pid));
        let has_adhoc_ssh = mode == "ssh"
            && !matched_preset_by_id
            && !ov.ssh_host.trim().is_empty()
            && !presets.iter().any(|p| {
                p.kind == "ssh"
                    && p.host.trim() == ov.ssh_host.trim()
                    && p.username.trim() == ov.ssh_username.trim()
            });
        let has_adhoc_proxy = mode == "proxy"
            && !matched_preset_by_id
            && !ov.proxy_host.trim().is_empty()
            && !presets.iter().any(|p| {
                p.kind != "ssh"
                    && p.host.trim() == ov.proxy_host.trim()
                    && p.port.trim() == ov.proxy_port.trim()
            });

        let render_radio = |selected: bool| {
            div()
                .w(px(15.0))
                .h(px(15.0))
                .rounded_full()
                .flex_shrink_0()
                .border_1()
                .border_color(if selected {
                    theme.accent
                } else {
                    theme.border_subtle
                })
                .bg(if selected {
                    theme.accent
                } else {
                    gpui::transparent_black()
                })
                .flex()
                .items_center()
                .justify_center()
                .when(selected, |d| {
                    d.child(
                        div()
                            .w(px(5.5))
                            .h(px(5.5))
                            .rounded_full()
                            .bg(theme.accent_fg),
                    )
                })
        };

        let render_route_row = |id: SharedString,
                                selected: bool,
                                title: String,
                                badge: Option<String>,
                                subtitle: String,
                                trailing: Option<gpui::AnyElement>,
                                on_select: Box<
            dyn Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
        >| {
            div()
                .id(id)
                .w_full()
                .min_w_0()
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(theme.radius_md - 1.0))
                .bg(if selected {
                    theme.accent_soft
                } else {
                    theme.bg_surface
                })
                .border_1()
                .border_color(if selected {
                    theme.accent
                } else {
                    theme.border_hairline
                })
                .hover(|s| if selected { s } else { s.bg(theme.bg_hover) })
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, on_select)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(render_radio(selected))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.5))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(if selected {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::MEDIUM
                                                })
                                                .text_color(theme.text_primary)
                                                .truncate()
                                                .child(title),
                                        )
                                        .when_some(badge, |d, b| {
                                            d.child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(if selected {
                                                        theme.accent
                                                    } else {
                                                        theme.bg_subtle
                                                    })
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(9.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(if selected {
                                                        theme.accent_fg
                                                    } else {
                                                        theme.text_muted
                                                    })
                                                    .child(b),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .font_family(FONT_MONO)
                                        .text_size(px(10.5))
                                        .text_color(theme.text_muted)
                                        .truncate()
                                        .child(subtitle),
                                ),
                        ),
                )
                .when_some(trailing, |d, el| d.child(el))
        };

        let mut root = div()
            .id("req-proxy-pane-scroll")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(16.0))
            .py(px(14.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            // Minimal, calm section header
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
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
                                    .child("接口网络通道"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child("仅作用于当前接口，不影响其他接口的全局网络设置"),
                            ),
                    )
                    .child({
                        let is_new_open =
                            self.req_proxy_form_open && self.req_proxy_editing_id.is_none();
                        div()
                            .id("btn-req-proxy-add-new")
                            .h(px(28.0))
                            .px(px(10.0))
                            .rounded(px(theme.radius_sm))
                            .bg(if is_new_open {
                                theme.bg_subtle
                            } else {
                                theme.accent
                            })
                            .border_1()
                            .border_color(if is_new_open {
                                theme.border_subtle
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| {
                                if is_new_open {
                                    s.bg(theme.bg_hover)
                                } else {
                                    s.bg(theme.accent_hover)
                                }
                            })
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if is_new_open {
                                theme.text_secondary
                            } else {
                                theme.accent_fg
                            })
                            .child(icon_svg(
                                if is_new_open {
                                    "icons/x.svg"
                                } else {
                                    "icons/plus.svg"
                                },
                                px(12.0),
                                if is_new_open {
                                    theme.text_secondary
                                } else {
                                    theme.accent_fg
                                },
                            ))
                            .child(if is_new_open {
                                "收起"
                            } else {
                                "新增跳板机 / 代理"
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    if this.req_proxy_form_open
                                        && this.req_proxy_editing_id.is_none()
                                    {
                                        this.close_proxy_preset_form(cx);
                                    } else {
                                        this.open_new_proxy_preset_form("ssh", cx);
                                    }
                                }),
                            )
                    }),
            );

        // Bidirectional spring-animated Add / Edit Accordion Drawer (smooth open AND close!)
        if self.req_proxy_form_open || self.req_proxy_form_anim_seq > 0 {
            let is_open = self.req_proxy_form_open;
            let is_ssh = self.req_proxy_draft.kind == "ssh";
            let is_editing = self.req_proxy_editing_id.is_some();
            let draft_host = self.req_proxy_draft.host.clone();
            let draft_port = self.req_proxy_draft.port.clone();
            let draft_user = self.req_proxy_draft.username.clone();
            let draft_pass = self.req_proxy_draft.password.clone();

            let render_input = |id: &'static str,
                                label: &'static str,
                                value: &str,
                                placeholder: &'static str,
                                field: ActiveField,
                                masked: bool,
                                cx: &mut Context<Self>| {
                let focused = self.active_field == field;
                let display_val = if masked && !value.is_empty() && !self.req_proxy_show_pass {
                    "•".repeat(value.chars().count())
                } else {
                    value.to_string()
                };
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_muted)
                            .child(label),
                    )
                    .child(
                        div()
                            .id(id)
                            .h(px(30.0))
                            .px(px(9.0))
                            .rounded(px(theme.radius_sm))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(if focused {
                                theme.border_focus
                            } else {
                                theme.border_subtle
                            })
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_text()
                            .font_family(FONT_MONO)
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(self.render_with_caret_or_placeholder(
                                        &display_val,
                                        placeholder,
                                        focused,
                                        theme,
                                        cx,
                                    )),
                            )
                            .when(masked, |d| {
                                d.child(
                                    div()
                                        .id("btn-draft-toggle-pass")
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
                                            "icons/eye.svg",
                                            px(12.0),
                                            if self.req_proxy_show_pass {
                                                theme.accent
                                            } else {
                                                theme.text_muted
                                            },
                                        ))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.req_proxy_show_pass =
                                                    !this.req_proxy_show_pass;
                                                cx.notify();
                                            }),
                                        ),
                                )
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    window.focus(&this.focus_handle, cx);
                                    this.set_active_field(field.clone());
                                    cx.notify();
                                }),
                            ),
                    )
            };

            let schemes = [("http", "HTTP"), ("https", "HTTPS"), ("socks5", "SOCKS5")];
            let drawer_card = div()
                .w_full()
                .min_w_0()
                .p(px(14.0))
                .rounded(px(theme.radius_md))
                .bg(theme.bg_subtle)
                .border_1()
                .border_color(theme.border_subtle)
                .shadow(shadow_sm(theme))
                .flex()
                .flex_col()
                .gap(px(11.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(3.0))
                                .p(px(2.5))
                                .rounded(px(theme.radius_sm + 1.0))
                                .bg(theme.bg_surface)
                                .border_1()
                                .border_color(theme.border_hairline)
                                .children(
                                    [("ssh", "SSH 跳板机"), ("proxy", "代理服务器")]
                                        .into_iter()
                                        .map(|(k, lbl)| {
                                            let active = self.req_proxy_draft.kind == k;
                                            div()
                                                .id(SharedString::from(format!("draft-kind-{k}")))
                                                .h(px(24.0))
                                                .px(px(10.0))
                                                .rounded(px(theme.radius_sm - 1.5))
                                                .bg(if active {
                                                    theme.accent_soft
                                                } else {
                                                    gpui::transparent_black()
                                                })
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
                                                    theme.text_muted
                                                })
                                                .child(lbl)
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.req_proxy_draft.kind = k.to_string();
                                                        if k == "ssh"
                                                            && (this.req_proxy_draft.port == "7890"
                                                                || this.req_proxy_draft.port
                                                                    == "8080")
                                                        {
                                                            this.req_proxy_draft.port =
                                                                "22".to_string();
                                                        } else if k == "proxy"
                                                            && this.req_proxy_draft.port == "22"
                                                        {
                                                            this.req_proxy_draft.port =
                                                                "7890".to_string();
                                                        }
                                                        cx.notify();
                                                    }),
                                                )
                                        }),
                                ),
                        )
                        .when(!is_ssh, |d| {
                            d.child(div().flex().items_center().gap(px(4.0)).children(
                                schemes.into_iter().map(|(sid, slbl)| {
                                    let sel = self.req_proxy_draft.scheme == sid;
                                    div()
                                        .id(SharedString::from(format!("draft-scheme-{sid}")))
                                        .h(px(22.0))
                                        .px(px(7.0))
                                        .rounded(px(4.5))
                                        .bg(if sel {
                                            theme.accent_soft
                                        } else {
                                            theme.bg_surface
                                        })
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .font_family(FONT_MONO)
                                        .text_size(px(10.5))
                                        .text_color(if sel {
                                            theme.accent
                                        } else {
                                            theme.text_muted
                                        })
                                        .child(slbl)
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.req_proxy_draft.scheme = sid.to_string();
                                                cx.notify();
                                            }),
                                        )
                                }),
                            ))
                        }),
                )
                .child(render_input(
                    "draft-proxy-name",
                    "名称",
                    &self.req_proxy_draft.name,
                    if is_ssh {
                        "例如：生产白名单跳板机"
                    } else {
                        "例如：公司出口代理"
                    },
                    ActiveField::ReqProxyPresetName,
                    false,
                    cx,
                ))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(render_input(
                            "draft-proxy-host",
                            if is_ssh {
                                "服务器 IP / 主机"
                            } else {
                                "代理 IP / 主机"
                            },
                            &self.req_proxy_draft.host,
                            if is_ssh { "10.216.10.83" } else { "127.0.0.1" },
                            ActiveField::ReqSshHost,
                            false,
                            cx,
                        ))
                        .child(div().w(px(86.0)).flex_shrink_0().child(render_input(
                            "draft-proxy-port",
                            "端口",
                            &self.req_proxy_draft.port,
                            if is_ssh { "22" } else { "7890" },
                            ActiveField::ReqSshPort,
                            false,
                            cx,
                        ))),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(render_input(
                            "draft-proxy-user",
                            if is_ssh {
                                "用户名"
                            } else {
                                "用户名（可选）"
                            },
                            &self.req_proxy_draft.username,
                            if is_ssh { "root" } else { "留空免认证" },
                            ActiveField::ReqSshUser,
                            false,
                            cx,
                        ))
                        .child(render_input(
                            "draft-proxy-pass",
                            if is_ssh {
                                "密码"
                            } else {
                                "密码（可选）"
                            },
                            &self.req_proxy_draft.password,
                            if is_ssh {
                                "SSH 登录密码"
                            } else {
                                "留空免认证"
                            },
                            ActiveField::ReqSshPass,
                            true,
                            cx,
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .pt(px(2.0))
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("btn-draft-cancel")
                                .h(px(28.0))
                                .px(px(11.0))
                                .rounded(px(theme.radius_sm))
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_secondary)
                                .child("取消")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.close_proxy_preset_form(cx);
                                    }),
                                ),
                        )
                        .child({
                            let draft_scheme = self.req_proxy_draft.scheme.clone();
                            div()
                                .id("btn-draft-test-route")
                                .h(px(28.0))
                                .px(px(11.0))
                                .rounded(px(theme.radius_sm))
                                .bg(theme.bg_surface)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child("测试连通")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        let h = draft_host.clone();
                                        let p = draft_port.clone();
                                        let u = draft_user.clone();
                                        let pw = draft_pass.clone();
                                        let sch = draft_scheme.clone();
                                        let rt = std::sync::Arc::clone(&this.rt);
                                        if is_ssh {
                                            this.show_toast("正在测试 SSH 连通性...", cx);
                                            cx.spawn(async move |this, cx| {
                                                let res = rt
                                                    .spawn_blocking(move || {
                                                        ensure_ssh_socks5_tunnel(&h, &p, &u, &pw)
                                                    })
                                                    .await
                                                    .unwrap_or_else(|e| {
                                                        Err(format!("任务异常: {e}"))
                                                    });
                                                cx.update(|cx| {
                                                    let _ = this.update(cx, |app, cx| match res {
                                                        Ok((lp, _)) => {
                                                            app.show_toast(
                                                                format!("✓ SSH 连接成功 (:{lp})"),
                                                                cx,
                                                            );
                                                            cx.notify();
                                                        }
                                                        Err(err) => {
                                                            app.show_toast(err, cx);
                                                            cx.notify();
                                                        }
                                                    });
                                                });
                                            })
                                            .detach();
                                        } else {
                                            let cfg = wepost::model::ProxyConfig {
                                                scheme: sch,
                                                host: h,
                                                port: p,
                                                username: u,
                                                password: pw,
                                                no_proxy: String::new(),
                                            };
                                            this.show_toast("正在测试代理连通性...", cx);
                                            cx.spawn(async move |this, cx| {
                                                let res = rt
                                                    .spawn(async move {
                                                        wepost::http_engine::test_proxy_connection(
                                                            cfg,
                                                        )
                                                        .await
                                                    })
                                                    .await
                                                    .unwrap_or_else(|e| {
                                                        Err(format!("任务异常: {e}"))
                                                    });
                                                cx.update(|cx| {
                                                    let _ = this.update(cx, |app, cx| match res {
                                                        Ok(msg) => {
                                                            app.show_toast(format!("✓ {msg}"), cx);
                                                            cx.notify();
                                                        }
                                                        Err(err) => {
                                                            app.show_toast(err, cx);
                                                            cx.notify();
                                                        }
                                                    });
                                                });
                                            })
                                            .detach();
                                        }
                                    }),
                                )
                        })
                        .child(
                            div()
                                .id("btn-draft-save-apply")
                                .h(px(28.0))
                                .px(px(13.0))
                                .rounded(px(theme.radius_sm))
                                .bg(theme.accent)
                                .hover(|s| s.bg(theme.accent_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.accent_fg)
                                .child(if is_editing {
                                    "保存更新"
                                } else {
                                    "保存并使用"
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.save_draft_proxy_preset_and_apply(cx);
                                    }),
                                ),
                        ),
                );

            let drawer_h = 340.0_f32;
            let anim_id = SharedString::from(format!(
                "proxy-drawer-spring-{}",
                self.req_proxy_form_anim_seq
            ));
            let animated_drawer: gpui::AnyElement = if is_reduce_motion() {
                if is_open {
                    drawer_card.flex_shrink_0().into_any_element()
                } else {
                    div().h(px(0.0)).flex_shrink_0().into_any_element()
                }
            } else {
                let (from_v, to_v) = if is_open {
                    (0.0_f32, 1.0_f32)
                } else {
                    (1.0_f32, 0.0_f32)
                };
                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(drawer_card)
                    .with_spring(
                        anim_id,
                        SpringAnimation::new(SPRING_GENTLE).to(to_v).from(from_v),
                        move |el, v| {
                            let t = v.clamp(0.0, 1.0);
                            el.max_h(px(drawer_h * t)).opacity(t)
                        },
                    )
                    .into_any_element()
            };
            root = root.child(animated_drawer);
        }

        // Unified Route List (Built-in + Saved Presets — single clean vertical rhythm)
        let mut route_list = div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .pb(px(12.0))
            .flex()
            .flex_col()
            .gap(px(7.0));

        // Built-in 1: Follow Global
        route_list = route_list.child(render_route_row(
            SharedString::from("route-inherit"),
            mode == "inherit",
            format!("跟随全局（{global_label}）"),
            None,
            "使用「设置 → 网络」中的全局代理策略".to_string(),
            None,
            Box::new(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.update_active_req_proxy_override(|o| {
                    o.mode = "inherit".to_string();
                    o.profile_id = None;
                });
                cx.notify();
            })),
        ));

        // Built-in 2: Direct
        route_list = route_list.child(render_route_row(
            SharedString::from("route-direct"),
            mode == "direct",
            "强制直连".to_string(),
            Some("DIRECT".to_string()),
            "绕过所有全局代理，直接请求目标地址".to_string(),
            None,
            Box::new(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.update_active_req_proxy_override(|o| {
                    o.mode = "direct".to_string();
                    o.profile_id = None;
                });
                cx.notify();
            })),
        ));

        // Unsaved ad-hoc config (if user previously typed one before saving)
        if has_adhoc_ssh {
            let adhoc_preset = SavedProxyPreset {
                id: String::new(),
                name: format!("SSH · {}", ov.ssh_host.trim()),
                kind: "ssh".to_string(),
                scheme: "ssh".to_string(),
                host: ov.ssh_host.clone(),
                port: ov.ssh_port.clone(),
                username: ov.ssh_username.clone(),
                password: ov.ssh_password.clone(),
            };
            let adhoc_edit = adhoc_preset.clone();
            let live_port = active_ssh_tunnel_port(
                &ov.ssh_host,
                &ov.ssh_port,
                &ov.ssh_username,
                &ov.ssh_password,
            );
            let trailing = div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .flex_shrink_0()
                .when_some(live_port, |d, lp| {
                    d.child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(px(10.0))
                            .text_color(theme.accent)
                            .child(format!("● :{lp}")),
                    )
                })
                .child(
                    div()
                        .id("btn-save-adhoc-ssh")
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .bg(theme.bg_surface)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .hover(|s| s.bg(theme.bg_hover))
                        .cursor_pointer()
                        .text_size(px(10.5))
                        .text_color(theme.text_primary)
                        .child("存为预设")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.req_proxy_editing_id = None;
                                this.req_proxy_draft = adhoc_edit.clone();
                                this.req_proxy_form_open = true;
                                this.set_active_field(ActiveField::ReqProxyPresetName);
                                cx.notify();
                            }),
                        ),
                )
                .into_any_element();

            route_list = route_list.child(render_route_row(
                SharedString::from("route-adhoc-ssh"),
                true,
                format!("临时跳板机（{}）", ov.ssh_host.trim()),
                Some("SSH".to_string()),
                format!("{}@{}:{}", ov.ssh_username, ov.ssh_host, ov.ssh_port),
                Some(trailing),
                Box::new(|_, _, cx| cx.stop_propagation()),
            ));
        } else if has_adhoc_proxy {
            let adhoc_edit = SavedProxyPreset {
                id: String::new(),
                name: format!(
                    "{} · {}",
                    ov.proxy_scheme.to_uppercase(),
                    ov.proxy_host.trim()
                ),
                kind: "proxy".to_string(),
                scheme: ov.proxy_scheme.clone(),
                host: ov.proxy_host.clone(),
                port: ov.proxy_port.clone(),
                username: ov.proxy_username.clone(),
                password: ov.proxy_password.clone(),
            };
            let trailing = div()
                .id("btn-save-adhoc-proxy")
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.border_subtle)
                .hover(|s| s.bg(theme.bg_hover))
                .cursor_pointer()
                .text_size(px(10.5))
                .text_color(theme.text_primary)
                .child("存为预设")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.req_proxy_editing_id = None;
                        this.req_proxy_draft = adhoc_edit.clone();
                        this.req_proxy_form_open = true;
                        this.set_active_field(ActiveField::ReqProxyPresetName);
                        cx.notify();
                    }),
                )
                .into_any_element();

            route_list = route_list.child(render_route_row(
                SharedString::from("route-adhoc-proxy"),
                true,
                format!("临时代理（{}）", ov.proxy_host.trim()),
                Some(ov.proxy_scheme.to_uppercase()),
                format!("{}:{}", ov.proxy_host, ov.proxy_port),
                Some(trailing),
                Box::new(|_, _, cx| cx.stop_propagation()),
            ));
        }

        // Saved reusable SSH Jumpboxes & Proxy Presets
        fn norm_port<'a>(p: &'a str, default_p: &'a str) -> &'a str {
            let t = p.trim();
            if t.is_empty() { default_p } else { t }
        }
        for preset in presets {
            let by_id = ov.profile_id.as_deref() == Some(preset.id.as_str())
                && ((preset.kind == "ssh" && mode == "ssh")
                    || (preset.kind != "ssh" && mode == "proxy"));
            let is_used = by_id
                || (preset.kind == "ssh"
                    && mode == "ssh"
                    && ov.ssh_host.trim() == preset.host.trim()
                    && norm_port(&ov.ssh_port, "22") == norm_port(&preset.port, "22")
                    && ov.ssh_username.trim() == preset.username.trim())
                || (preset.kind != "ssh"
                    && mode == "proxy"
                    && ov.proxy_scheme.eq_ignore_ascii_case(preset.scheme.trim())
                    && ov.proxy_host.trim() == preset.host.trim()
                    && norm_port(&ov.proxy_port, "8080") == norm_port(&preset.port, "8080"));
            let tag_lbl = if preset.kind == "ssh" {
                "SSH".to_string()
            } else {
                preset.scheme.to_uppercase()
            };
            let addr_lbl = if preset.username.is_empty() {
                format!("{}:{}", preset.host, preset.port)
            } else {
                format!("{}@{}:{}", preset.username, preset.host, preset.port)
            };
            let live_port = if preset.kind == "ssh" {
                active_ssh_tunnel_port(
                    &preset.host,
                    &preset.port,
                    &preset.username,
                    &preset.password,
                )
            } else {
                None
            };
            let p_apply = preset.clone();
            let p_edit = preset.clone();
            let p_disc = preset.clone();
            let pid_del = preset.id.clone();
            let pname_del = preset.name.clone();

            let trailing = div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .flex_shrink_0()
                .when_some(live_port, |d, lp| {
                    let disc_host = p_disc.host.clone();
                    let disc_port = p_disc.port.clone();
                    let disc_user = p_disc.username.clone();
                    let disc_pass = p_disc.password.clone();
                    let disc_name = p_disc.name.clone();
                    d.child(
                        div()
                            .id(SharedString::from(format!("btn-disc-{}", preset.id)))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded_full()
                            .bg(theme.bg_surface)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .hover(|s| s.bg(theme.bg_hover))
                            .cursor_pointer()
                            .font_family(FONT_MONO)
                            .text_size(px(10.0))
                            .text_color(theme.accent)
                            .tooltip(tip_fn("点击断开当前 SSH 隧道", None, theme.is_dark))
                            .child(format!("● :{lp}"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    wepost::ssh_tunnel::disconnect_ssh_tunnel(
                                        &disc_host, &disc_port, &disc_user, &disc_pass,
                                    );
                                    this.show_toast(format!("已断开隧道「{disc_name}」"), cx);
                                    cx.notify();
                                }),
                            ),
                    )
                })
                .child(
                    div()
                        .id(SharedString::from(format!("btn-edit-preset-{}", preset.id)))
                        .w(px(24.0))
                        .h(px(24.0))
                        .rounded(px(5.0))
                        .hover(|s| s.bg(theme.bg_hover))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .tooltip(tip_fn("编辑预设", None, theme.is_dark))
                        .child(icon_svg("icons/pencil.svg", px(12.0), theme.text_muted))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_edit_proxy_preset_form(p_edit.clone(), cx);
                            }),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("btn-del-preset-{}", preset.id)))
                        .w(px(24.0))
                        .h(px(24.0))
                        .rounded(px(5.0))
                        .hover(|s| s.bg(theme.bg_hover))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .tooltip(tip_fn("删除预设", None, theme.is_dark))
                        .child(icon_svg("icons/trash.svg", px(12.0), theme.text_muted))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.data.saved_proxy_presets.retain(|x| x.id != pid_del);
                                for ov in this.data.request_proxy_overrides.values_mut() {
                                    if ov.profile_id.as_deref() == Some(pid_del.as_str()) {
                                        ov.profile_id = None;
                                    }
                                }
                                if this.req_proxy_editing_id.as_deref() == Some(pid_del.as_str()) {
                                    this.req_proxy_editing_id = None;
                                    this.req_proxy_form_open = false;
                                }
                                this.persist_sync();
                                this.show_toast(format!("已删除预设「{pname_del}」"), cx);
                                cx.notify();
                            }),
                        ),
                )
                .into_any_element();

            route_list = route_list.child(render_route_row(
                SharedString::from(format!("saved-proxy-{}", preset.id)),
                is_used,
                preset.name,
                Some(tag_lbl),
                addr_lbl,
                Some(trailing),
                Box::new(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.apply_saved_proxy_preset(&p_apply, cx);
                })),
            ));
        }

        root.child(route_list).into_any_element()
    }
}

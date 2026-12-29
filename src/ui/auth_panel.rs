//! Authentication (Bearer / Basic / API Key / OAuth2 + PKCE S256 / AWS SigV4)
//! and Plugin configuration panel extracted from `main.rs`.

use crate::WePostApp;
use crate::theme::{AppTheme, FONT_MONO};
use crate::ui::state::{AUTH_TYPES, ActiveField};
use gpui::{ClipboardItem, Context, FontWeight, MouseButton, SharedString, div, prelude::*, px};
use wepost::http_engine::generate_pkce_pair;
use wepost::model::{AuthConfig, TreeNode};
use wepost::security;

impl WePostApp {
    pub(crate) fn render_auth_panel(
        &self,
        theme: &AppTheme,
        req: &TreeNode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let auth = req.auth.clone().unwrap_or_default();
        let cur_type = auth.auth_type.as_str();

        let render_input = |id: &'static str,
                            label: &'static str,
                            val: String,
                            placeholder: &'static str,
                            field: ActiveField,
                            cx: &mut Context<Self>| {
            let focused = self.active_field == field;
            let is_secret_field = matches!(
                field,
                ActiveField::AuthPass
                    | ActiveField::AuthToken
                    | ActiveField::AuthApiKeyVal
                    | ActiveField::AuthOAuth2ClientSecret
                    | ActiveField::AuthAwsSecretKey
                    | ActiveField::AuthAwsSessionToken
            );
            let display_val = if is_secret_field
                && !focused
                && !val.is_empty()
                && !val.trim().starts_with("{{")
            {
                let count = val.chars().count().clamp(6, 18);
                "•".repeat(count)
            } else {
                val.clone()
            };
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child(label),
                )
                .child(
                    div()
                        .id(id)
                        .h(px(32.0))
                        .px(px(10.0))
                        .rounded(px(7.0))
                        .bg(theme.bg_input)
                        .border_1()
                        .border_color(if focused {
                            theme.border_focus
                        } else {
                            theme.border_subtle
                        })
                        .flex()
                        .items_center()
                        .cursor_text()
                        .text_size(px(12.5))
                        .text_color(if val.is_empty() && !focused {
                            theme.text_muted
                        } else {
                            theme.text_primary
                        })
                        .whitespace_nowrap()
                        .truncate()
                        .child(if val.is_empty() && !focused {
                            div().child(placeholder.to_string()).into_any_element()
                        } else {
                            self.render_with_caret_el(&display_val, focused, cx)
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

        div()
            .id("req-auth-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .children(AUTH_TYPES.into_iter().map(|(tid, label)| {
                        let sel = cur_type == tid;
                        div()
                            .id(SharedString::from(format!("auth-type-{tid}")))
                            .h(px(26.0))
                            .px(px(10.0))
                            .rounded(px(6.0))
                            .bg(if sel { theme.bg_active } else { theme.bg_subtle })
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .font_weight(if sel {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if sel {
                                theme.text_primary
                            } else {
                                theme.text_secondary
                            })
                            .child(label)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if let Some(r) = this.active_request_mut() {
                                        let a = r.auth.get_or_insert_with(AuthConfig::default);
                                        a.auth_type = tid.to_string();
                                        this.mark_active_dirty();
                                    }
                                    cx.notify();
                                }),
                            )
                    })),
            )
            .child(match cur_type {
                "bearer" => {
                    let tok_val = auth.token.unwrap_or_default();
                    let jwt_status = security::check_jwt_expiry(&tok_val);
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(render_input(
                            "auth-token",
                            "Bearer Token（支持 {{token}} 变量）",
                            tok_val,
                            "{{token}}",
                            ActiveField::AuthToken,
                            cx,
                        ))
                        .when_some(jwt_status, |d, st| {
                            let (txt, col) = match st {
                                security::JwtExpiryStatus::ValidMinutes(m) => {
                                    (format!("JWT 有效 · 剩余约 {m} 分钟"), theme.status_ok)
                                }
                                security::JwtExpiryStatus::ExpiredMinutes(m) => (
                                    format!("⚠️ JWT 已过期 {m} 分钟，请刷新 Token"),
                                    theme.status_err,
                                ),
                            };
                            d.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_subtle)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(col)
                                    .child(txt),
                            )
                        })
                        .into_any_element()
                }
                "basic" => div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(render_input(
                        "auth-user",
                        "Username",
                        auth.username.unwrap_or_default(),
                        "admin",
                        ActiveField::AuthUser,
                        cx,
                    ))
                    .child(render_input(
                        "auth-pass",
                        "Password",
                        auth.password.unwrap_or_default(),
                        "••••••••",
                        ActiveField::AuthPass,
                        cx,
                    ))
                    .into_any_element(),
                "apikey" => {
                    let cur_in = auth.api_key_in.as_deref().unwrap_or("header");
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(theme.text_muted)
                                        .child("Add to"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .p(px(2.0))
                                        .rounded(px(6.0))
                                        .bg(theme.bg_subtle)
                                        .children([("header", "Header"), ("query", "Query Params")].into_iter().map(
                                            |(val, lbl)| {
                                                let sel = cur_in.eq_ignore_ascii_case(val);
                                                div()
                                                    .id(SharedString::from(format!("auth-ak-in-{val}")))
                                                    .px(px(9.0))
                                                    .py(px(3.0))
                                                    .rounded(px(4.5))
                                                    .bg(if sel {
                                                        theme.bg_surface
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .cursor_pointer()
                                                    .text_size(px(11.5))
                                                    .font_weight(if sel {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .text_color(if sel {
                                                        theme.accent
                                                    } else {
                                                        theme.text_muted
                                                    })
                                                    .child(lbl)
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            if let Some(r) =
                                                                this.active_request_mut()
                                                            {
                                                                let a = r.auth.get_or_insert_with(
                                                                    AuthConfig::default,
                                                                );
                                                                a.auth_type = "apikey".to_string();
                                                                a.api_key_in =
                                                                    Some(val.to_string());
                                                                this.mark_active_dirty();
                                                            }
                                                            cx.notify();
                                                        }),
                                                    )
                                            },
                                        )),
                                ),
                        )
                        .child(render_input(
                            "auth-ak-name",
                            "Key Name",
                            auth.api_key_name.unwrap_or_else(|| "X-API-Key".to_string()),
                            "X-API-Key",
                            ActiveField::AuthApiKeyName,
                            cx,
                        ))
                        .child(render_input(
                            "auth-ak-val",
                            "Value",
                            auth.api_key_value.unwrap_or_default(),
                            "{{apiKey}}",
                            ActiveField::AuthApiKeyVal,
                            cx,
                        ))
                        .into_any_element()
                }
                "oauth2" => {
                    let verifier = auth.oauth2_pkce_verifier.unwrap_or_default();
                    let challenge = auth.oauth2_pkce_challenge.unwrap_or_default();
                    let v_copy = verifier.clone();
                    let c_copy = challenge.clone();
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(render_input(
                            "auth-oauth2-url",
                            "Access Token URL (Client Credentials / PKCE)",
                            auth.oauth2_token_url.unwrap_or_default(),
                            "https://auth.example.com/oauth/token",
                            ActiveField::AuthOAuth2Url,
                            cx,
                        ))
                        .child(render_input(
                            "auth-oauth2-cid",
                            "Client ID",
                            auth.oauth2_client_id.unwrap_or_default(),
                            "{{clientId}}",
                            ActiveField::AuthOAuth2ClientId,
                            cx,
                        ))
                        .child(render_input(
                            "auth-oauth2-csec",
                            "Client Secret",
                            auth.oauth2_client_secret.unwrap_or_default(),
                            "{{clientSecret}}",
                            ActiveField::AuthOAuth2ClientSecret,
                            cx,
                        ))
                        .child(render_input(
                            "auth-oauth2-scope",
                            "Scope (可选)",
                            auth.oauth2_scope.unwrap_or_default(),
                            "read write",
                            ActiveField::AuthOAuth2Scope,
                            cx,
                        ))
                        .child(
                            div()
                                .mt(px(4.0))
                                .p(px(10.0))
                                .rounded(px(8.0))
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
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text_primary)
                                                .child("RFC 7636 PKCE (S256)"),
                                        )
                                        .child(
                                            div()
                                                .id("btn-gen-pkce")
                                                .h(px(24.0))
                                                .px(px(10.0))
                                                .rounded(px(6.0))
                                                .bg(theme.accent)
                                                .hover(|s| s.bg(theme.accent_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.accent_fg)
                                                .child("一键生成 PKCE (S256)")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        let (ver, chal) = generate_pkce_pair();
                                                        if let Some(r) = this.active_request_mut() {
                                                            let a = r
                                                                .auth
                                                                .get_or_insert_with(AuthConfig::default);
                                                            a.oauth2_pkce_verifier = Some(ver);
                                                            a.oauth2_pkce_challenge = Some(chal);
                                                            this.mark_active_dirty();
                                                        }
                                                        this.show_toast(
                                                            "已生成 PKCE code_verifier 与 S256 challenge",
                                                            cx,
                                                        );
                                                    }),
                                                ),
                                        ),
                                )
                                .when(!verifier.is_empty() || !challenge.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_secondary)
                                                    .truncate()
                                                    .child(format!("code_verifier: {verifier}")),
                                            )
                                            .child(
                                                div()
                                                    .id("btn-copy-pkce-ver")
                                                    .px(px(7.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(theme.bg_canvas)
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .cursor_pointer()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_primary)
                                                    .child("复制")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            cx.write_to_clipboard(
                                                                ClipboardItem::new_string(
                                                                    v_copy.clone(),
                                                                ),
                                                            );
                                                            this.show_toast("已复制 code_verifier", cx);
                                                        }),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(10.5))
                                                    .text_color(theme.accent)
                                                    .truncate()
                                                    .child(format!("code_challenge: {challenge}")),
                                            )
                                            .child(
                                                div()
                                                    .id("btn-copy-pkce-chal")
                                                    .px(px(7.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(theme.bg_canvas)
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .cursor_pointer()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_primary)
                                                    .child("复制")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            cx.write_to_clipboard(
                                                                ClipboardItem::new_string(
                                                                    c_copy.clone(),
                                                                ),
                                                            );
                                                            this.show_toast("已复制 code_challenge", cx);
                                                        }),
                                                    ),
                                            ),
                                    )
                                }),
                        )
                        .into_any_element()
                }
                "awsv4" => div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(render_input(
                        "auth-aws-ak",
                        "Access Key ID（支持 {{awsAccessKey}}）",
                        auth.aws_access_key.unwrap_or_default(),
                        "AKIA...",
                        ActiveField::AuthAwsAccessKey,
                        cx,
                    ))
                    .child(render_input(
                        "auth-aws-sk",
                        "Secret Access Key（本地 enc:v2 加密存储）",
                        auth.aws_secret_key.unwrap_or_default(),
                        "{{awsSecretKey}}",
                        ActiveField::AuthAwsSecretKey,
                        cx,
                    ))
                    .child(render_input(
                        "auth-aws-st",
                        "Session Token（可选，用于 STS 临时凭证）",
                        auth.aws_session_token.unwrap_or_default(),
                        "{{awsSessionToken}}",
                        ActiveField::AuthAwsSessionToken,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div().flex_1().min_w_0().child(render_input(
                                    "auth-aws-region",
                                    "Region",
                                    auth.aws_region.unwrap_or_else(|| "us-east-1".to_string()),
                                    "us-east-1",
                                    ActiveField::AuthAwsRegion,
                                    cx,
                                )),
                            )
                            .child(
                                div().flex_1().min_w_0().child(render_input(
                                    "auth-aws-service",
                                    "Service",
                                    auth.aws_service.unwrap_or_else(|| "execute-api".to_string()),
                                    "s3 / execute-api",
                                    ActiveField::AuthAwsService,
                                    cx,
                                )),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child("发送时自动对最终 URL 与请求体计算 AWS4-HMAC-SHA256 签名并注入 Authorization / x-amz-date / x-amz-content-sha256。"),
                    )
                    .into_any_element(),
                "inherit" => {
                    let inherited = self.active_workspace().and_then(|ws| {
                        wepost::http_engine::resolve_effective_auth(req, &ws.nodes)
                    });
                    let desc = match inherited {
                        Some((eff, Some(parent_name))) => format!(
                            "继承自上级目录「{parent_name}」的 {} 认证",
                            eff.auth_type.to_uppercase()
                        ),
                        _ => "当前上级集合/目录尚未配置认证，发送时将按 No Auth 处理".to_string(),
                    };
                    div()
                        .p(px(10.0))
                        .rounded(px(7.0))
                        .bg(theme.bg_subtle)
                        .border_1()
                        .border_color(theme.border_hairline)
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child(desc)
                        .into_any_element()
                }
                _ => div()
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child("当前请求未配置独立认证（可在上方选择 Inherit / Bearer / Basic / API Key / OAuth 2.0 / AWS SigV4）")
                    .into_any_element(),
            })
    }
}

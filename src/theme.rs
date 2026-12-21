use gpui::{rgba, Hsla};

#[derive(Clone, Copy)]
pub struct AppTheme {
    pub is_dark: bool,
    pub bg_window: Hsla,
    pub bg_sidebar: Hsla,
    pub bg_surface: Hsla,
    pub bg_subtle: Hsla,
    pub bg_hover: Hsla,
    pub bg_active: Hsla,
    pub bg_input: Hsla,
    pub border_hairline: Hsla,
    pub border_subtle: Hsla,
    pub border_focus: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub accent_fg: Hsla,
    pub badge_get: Hsla,
    pub badge_post: Hsla,
    pub badge_put: Hsla,
    pub badge_delete: Hsla,
    pub badge_patch: Hsla,
    pub status_ok: Hsla,
    pub status_warn: Hsla,
    pub status_err: Hsla,
}

fn c(hex: u32) -> Hsla {
    rgba(hex).into()
}

pub fn theme_for(dark: bool) -> AppTheme {
    if dark {
        AppTheme {
            is_dark: true,
            bg_window: c(0x111318ff),
            bg_sidebar: c(0x14171eff),
            bg_surface: c(0x181b23ff),
            bg_subtle: c(0x20242fff),
            bg_hover: c(0x272c38ff),
            bg_active: c(0x2e3545ff),
            bg_input: c(0x14171eff),
            border_hairline: c(0x232834ff),
            border_subtle: c(0x2f3545ff),
            border_focus: c(0x60a5faff),
            text_primary: c(0xf1f5f9ff),
            text_secondary: c(0xa1aab8ff),
            text_muted: c(0x6b7280ff),
            accent: c(0xe2e8f0ff),
            accent_fg: c(0x0f172aff),
            badge_get: c(0x34d399ff),
            badge_post: c(0x60a5faff),
            badge_put: c(0xfbbf24ff),
            badge_delete: c(0xf87171ff),
            badge_patch: c(0xc084fcff),
            status_ok: c(0x34d399ff),
            status_warn: c(0xfbbf24ff),
            status_err: c(0xf87171ff),
        }
    } else {
        AppTheme {
            is_dark: false,
            bg_window: c(0xfafafbff),
            bg_sidebar: c(0xf5f6f8ff),
            bg_surface: c(0xffffffff),
            bg_subtle: c(0xf1f3f6ff),
            bg_hover: c(0xe8ebf0ff),
            bg_active: c(0xe2e6eeff),
            bg_input: c(0xffffffff),
            border_hairline: c(0xe7e9eeff),
            border_subtle: c(0xd8dce4ff),
            border_focus: c(0x2563ebff),
            text_primary: c(0x111827ff),
            text_secondary: c(0x4b5563ff),
            text_muted: c(0x8a92a1ff),
            accent: c(0x111827ff),
            accent_fg: c(0xffffffff),
            badge_get: c(0x059669ff),
            badge_post: c(0x2563ebff),
            badge_put: c(0xd97706ff),
            badge_delete: c(0xdc2626ff),
            badge_patch: c(0x7c3aedff),
            status_ok: c(0x059669ff),
            status_warn: c(0xd97706ff),
            status_err: c(0xdc2626ff),
        }
    }
}

pub fn method_color(theme: &AppTheme, method: &str) -> Hsla {
    match method.to_uppercase().as_str() {
        "GET" => theme.badge_get,
        "POST" => theme.badge_post,
        "PUT" => theme.badge_put,
        "DELETE" => theme.badge_delete,
        "PATCH" => theme.badge_patch,
        _ => theme.text_secondary,
    }
}

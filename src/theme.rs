use gpui::{point, px, rgba, BoxShadow, Hsla};

#[derive(Clone, Copy)]
pub struct AppTheme {
    pub is_dark: bool,
    #[allow(dead_code)]
    pub preset_name: &'static str,
    // Surface elevation hierarchy
    pub bg_window: Hsla,
    pub bg_sidebar: Hsla,
    pub bg_surface: Hsla,
    pub bg_elevated: Hsla,
    pub bg_subtle: Hsla,
    pub bg_hover: Hsla,
    pub bg_active: Hsla,
    pub bg_input: Hsla,
    // Borders
    pub border_hairline: Hsla,
    pub border_subtle: Hsla,
    pub border_focus: Hsla,
    // Typography
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    // Brand accent system
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_soft: Hsla,
    pub accent_ring: Hsla,
    pub accent_fg: Hsla,
    // Overlay scrim
    pub scrim: Hsla,
    // Method semantics
    pub badge_get: Hsla,
    pub badge_post: Hsla,
    pub badge_put: Hsla,
    pub badge_delete: Hsla,
    pub badge_patch: Hsla,
    pub badge_plugin: Hsla,
    pub badge_grpc: Hsla,
    // Response status semantics
    pub status_ok: Hsla,
    pub status_warn: Hsla,
    pub status_err: Hsla,
}

pub const THEME_PRESETS: &[(&str, &str, &str)] = &[
    ("studio", "Studio 默认", "雪花石膏 / 黑曜石 · 靛蓝点缀"),
    ("nordic", "Nordic 冰川", "北欧清透雾蓝 · 冷静克制"),
    ("warm", "Warm 暖纸", "护眼暖白纸感 · 陶土琥珀"),
];

fn c(hex: u32) -> Hsla {
    rgba(hex).into()
}

pub fn theme_for(dark: bool, preset: &str) -> AppTheme {
    match preset {
        "nordic" => nordic_theme(dark),
        "warm" => warm_theme(dark),
        _ => studio_theme(dark),
    }
}

/// Default "Studio" theme — Alabaster Light / Obsidian Dark with Indigo-Cobalt accent.
/// Crafted for long engineering sessions: crisp typographic hierarchy, tactile surface elevation,
/// and calm, high-contrast color semantics.
fn studio_theme(dark: bool) -> AppTheme {
    if dark {
        AppTheme {
            is_dark: true,
            preset_name: "Studio",
            bg_window: c(0x0c0f15ff),
            bg_sidebar: c(0x10141cff),
            bg_surface: c(0x151923ff),
            bg_elevated: c(0x1c2230ff),
            bg_subtle: c(0x1b202cff),
            bg_hover: c(0x232a3aff),
            bg_active: c(0x283045ff),
            bg_input: c(0x10131bff),
            border_hairline: c(0x202635ff),
            border_subtle: c(0x2d3548ff),
            border_focus: c(0x818cf8ff),
            text_primary: c(0xf3f6fcff),
            text_secondary: c(0xa3afc2ff),
            text_muted: c(0x69758cff),
            accent: c(0x6366f1ff),
            accent_hover: c(0x818cf8ff),
            accent_soft: c(0x6366f124),
            accent_ring: c(0x6366f145),
            accent_fg: c(0xffffffff),
            scrim: c(0x04060a99),
            badge_get: c(0x34d399ff),
            badge_post: c(0x60a5faff),
            badge_put: c(0xfbbf24ff),
            badge_delete: c(0xfb7185ff),
            badge_patch: c(0xc084fcff),
            badge_plugin: c(0xa78bfaff),
            badge_grpc: c(0x2dd4bfff),
            status_ok: c(0x34d399ff),
            status_warn: c(0xfbbf24ff),
            status_err: c(0xfb7185ff),
        }
    } else {
        AppTheme {
            is_dark: false,
            preset_name: "Studio",
            bg_window: c(0xf6f7faff),
            bg_sidebar: c(0xf1f3f8ff),
            bg_surface: c(0xffffffff),
            bg_elevated: c(0xffffffff),
            bg_subtle: c(0xf1f4f9ff),
            bg_hover: c(0xe8ecf4ff),
            bg_active: c(0xe5eaf7ff),
            bg_input: c(0xffffffff),
            border_hairline: c(0xe6e9f0ff),
            border_subtle: c(0xd5dbe7ff),
            border_focus: c(0x4f46e5ff),
            text_primary: c(0x0f172aff),
            text_secondary: c(0x475569ff),
            text_muted: c(0x8592a6ff),
            accent: c(0x4f46e5ff),
            accent_hover: c(0x4338caff),
            accent_soft: c(0x4f46e517),
            accent_ring: c(0x4f46e533),
            accent_fg: c(0xffffffff),
            scrim: c(0x0f172a4a),
            badge_get: c(0x059669ff),
            badge_post: c(0x2563ebff),
            badge_put: c(0xd97706ff),
            badge_delete: c(0xe11d48ff),
            badge_patch: c(0x7c3aedff),
            badge_plugin: c(0x6d28d9ff),
            badge_grpc: c(0x0d9488ff),
            status_ok: c(0x059669ff),
            status_warn: c(0xd97706ff),
            status_err: c(0xe11d48ff),
        }
    }
}

/// "Nordic" theme — Crisp glacier mist & ocean slate with sky-cobalt accent.
fn nordic_theme(dark: bool) -> AppTheme {
    if dark {
        AppTheme {
            is_dark: true,
            preset_name: "Nordic",
            bg_window: c(0x0a1017ff),
            bg_sidebar: c(0x0e1620ff),
            bg_surface: c(0x131d29ff),
            bg_elevated: c(0x1a2736ff),
            bg_subtle: c(0x172330ff),
            bg_hover: c(0x1f2f40ff),
            bg_active: c(0x23384dff),
            bg_input: c(0x0d151eff),
            border_hairline: c(0x1d2b3aff),
            border_subtle: c(0x293b4eff),
            border_focus: c(0x38bdf8ff),
            text_primary: c(0xf0f6fcff),
            text_secondary: c(0x9ab0c6ff),
            text_muted: c(0x61788eff),
            accent: c(0x0ea5e9ff),
            accent_hover: c(0x38bdf8ff),
            accent_soft: c(0x0ea5e924),
            accent_ring: c(0x38bdf844),
            accent_fg: c(0xffffffff),
            scrim: c(0x04090faa),
            badge_get: c(0x2dd4bfff),
            badge_post: c(0x38bdf8ff),
            badge_put: c(0xfbbf24ff),
            badge_delete: c(0xfb7185ff),
            badge_patch: c(0xa78bfaff),
            badge_plugin: c(0x818cf8ff),
            badge_grpc: c(0x22d3eeff),
            status_ok: c(0x2dd4bfff),
            status_warn: c(0xfbbf24ff),
            status_err: c(0xfb7185ff),
        }
    } else {
        AppTheme {
            is_dark: false,
            preset_name: "Nordic",
            bg_window: c(0xf4f8fbff),
            bg_sidebar: c(0xedf3f8ff),
            bg_surface: c(0xffffffff),
            bg_elevated: c(0xffffffff),
            bg_subtle: c(0xeef4f9ff),
            bg_hover: c(0xe2ecf4ff),
            bg_active: c(0xdcebf7ff),
            bg_input: c(0xffffffff),
            border_hairline: c(0xe1eaf1ff),
            border_subtle: c(0xcddce8ff),
            border_focus: c(0x0284c7ff),
            text_primary: c(0x0c1926ff),
            text_secondary: c(0x415a72ff),
            text_muted: c(0x7c93a8ff),
            accent: c(0x0284c7ff),
            accent_hover: c(0x0369a1ff),
            accent_soft: c(0x0284c717),
            accent_ring: c(0x0284c733),
            accent_fg: c(0xffffffff),
            scrim: c(0x0c19264a),
            badge_get: c(0x0d9488ff),
            badge_post: c(0x0284c7ff),
            badge_put: c(0xd97706ff),
            badge_delete: c(0xe11d48ff),
            badge_patch: c(0x7c3aedff),
            badge_plugin: c(0x4f46e5ff),
            badge_grpc: c(0x0891b2ff),
            status_ok: c(0x0d9488ff),
            status_warn: c(0xd97706ff),
            status_err: c(0xe11d48ff),
        }
    }
}

/// "Warm" theme — Editorial ivory paper & warm espresso dark with terracotta accent.
fn warm_theme(dark: bool) -> AppTheme {
    if dark {
        AppTheme {
            is_dark: true,
            preset_name: "Warm",
            bg_window: c(0x13110fff),
            bg_sidebar: c(0x181512ff),
            bg_surface: c(0x1e1b18ff),
            bg_elevated: c(0x27231fff),
            bg_subtle: c(0x24201cff),
            bg_hover: c(0x2e2924ff),
            bg_active: c(0x362f29ff),
            bg_input: c(0x161311ff),
            border_hairline: c(0x2b2622ff),
            border_subtle: c(0x3a332dff),
            border_focus: c(0xfb923cff),
            text_primary: c(0xf7f4efff),
            text_secondary: c(0xb5aba0ff),
            text_muted: c(0x7d746aff),
            accent: c(0xea580cff),
            accent_hover: c(0xf97316ff),
            accent_soft: c(0xea580c26),
            accent_ring: c(0xfb923c44),
            accent_fg: c(0xffffffff),
            scrim: c(0x090705aa),
            badge_get: c(0x4ade80ff),
            badge_post: c(0x60a5faff),
            badge_put: c(0xfbbf24ff),
            badge_delete: c(0xf87171ff),
            badge_patch: c(0xd8b4feff),
            badge_plugin: c(0xc084fcff),
            badge_grpc: c(0x2dd4bfff),
            status_ok: c(0x4ade80ff),
            status_warn: c(0xfbbf24ff),
            status_err: c(0xf87171ff),
        }
    } else {
        AppTheme {
            is_dark: false,
            preset_name: "Warm",
            bg_window: c(0xf9f7f3ff),
            bg_sidebar: c(0xf3f0eaff),
            bg_surface: c(0xfffefcff),
            bg_elevated: c(0xfffefcff),
            bg_subtle: c(0xf2eee7ff),
            bg_hover: c(0xeae4daff),
            bg_active: c(0xefe6dbff),
            bg_input: c(0xffffffff),
            border_hairline: c(0xe8e2d8ff),
            border_subtle: c(0xd9d0c3ff),
            border_focus: c(0xc2410cff),
            text_primary: c(0x1c1917ff),
            text_secondary: c(0x57534eff),
            text_muted: c(0x8c847aff),
            accent: c(0xc2410cff),
            accent_hover: c(0x9a3412ff),
            accent_soft: c(0xc2410c17),
            accent_ring: c(0xc2410c33),
            accent_fg: c(0xffffffff),
            scrim: c(0x1c19174a),
            badge_get: c(0x15803dff),
            badge_post: c(0x2563ebff),
            badge_put: c(0xb45309ff),
            badge_delete: c(0xdc2626ff),
            badge_patch: c(0x7c3aedff),
            badge_plugin: c(0x6d28d9ff),
            badge_grpc: c(0x0f766eff),
            status_ok: c(0x15803dff),
            status_warn: c(0xb45309ff),
            status_err: c(0xdc2626ff),
        }
    }
}

/// Subtle card / button elevation shadow.
pub fn shadow_sm(theme: &AppTheme) -> Vec<BoxShadow> {
    let alpha = if theme.is_dark { 0.32 } else { 0.06 };
    let mut color = rgba(0x000000ff).into();
    let c_hsla: &mut Hsla = &mut color;
    c_hsla.a = alpha;
    vec![BoxShadow {
        color,
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(2.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

/// Layered Apple-style popover / dropdown elevation shadow.
pub fn shadow_popover(theme: &AppTheme) -> Vec<BoxShadow> {
    let (a1, a2) = if theme.is_dark {
        (0.45, 0.25)
    } else {
        (0.10, 0.05)
    };
    let mut c1: Hsla = rgba(0x000000ff).into();
    c1.a = a1;
    let mut c2: Hsla = rgba(0x000000ff).into();
    c2.a = a2;
    vec![
        BoxShadow {
            color: c1,
            offset: point(px(0.0), px(8.0)),
            blur_radius: px(24.0),
            spread_radius: px(-4.0),
            inset: false,
        },
        BoxShadow {
            color: c2,
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(6.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

/// Deep modal elevation shadow.
pub fn shadow_modal(theme: &AppTheme) -> Vec<BoxShadow> {
    let (a1, a2) = if theme.is_dark {
        (0.60, 0.35)
    } else {
        (0.18, 0.08)
    };
    let mut c1: Hsla = rgba(0x000000ff).into();
    c1.a = a1;
    let mut c2: Hsla = rgba(0x000000ff).into();
    c2.a = a2;
    vec![
        BoxShadow {
            color: c1,
            offset: point(px(0.0), px(20.0)),
            blur_radius: px(48.0),
            spread_radius: px(-8.0),
            inset: false,
        },
        BoxShadow {
            color: c2,
            offset: point(px(0.0), px(4.0)),
            blur_radius: px(12.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

/// Accent glow shadow for the primary Send button.
pub fn shadow_accent(theme: &AppTheme) -> Vec<BoxShadow> {
    let mut glow = theme.accent;
    glow.a = if theme.is_dark { 0.34 } else { 0.26 };
    vec![BoxShadow {
        color: glow,
        offset: point(px(0.0), px(2.0)),
        blur_radius: px(10.0),
        spread_radius: px(-1.0),
        inset: false,
    }]
}

pub fn method_short_label(method: &str) -> &'static str {
    match method.to_uppercase().as_str() {
        "GET" => "GET",
        "POST" => "POST",
        "PUT" => "PUT",
        "DELETE" => "DEL",
        "PATCH" => "PAT",
        "GRPC" => "GRPC",
        "WS" => "WS",
        "PLUGIN" => "JRPC",
        _ => "REQ",
    }
}

pub fn method_color(theme: &AppTheme, method: &str) -> Hsla {
    match method.to_uppercase().as_str() {
        "GET" => theme.badge_get,
        "POST" => theme.badge_post,
        "PUT" => theme.badge_put,
        "DELETE" => theme.badge_delete,
        "PATCH" => theme.badge_patch,
        "PLUGIN" => theme.badge_plugin,
        "GRPC" | "WS" => theme.badge_grpc,
        _ => theme.text_secondary,
    }
}

pub fn method_tint_bg(theme: &AppTheme, method: &str) -> Hsla {
    let mut base = method_color(theme, method);
    base.a = if theme.is_dark { 0.16 } else { 0.11 };
    base
}

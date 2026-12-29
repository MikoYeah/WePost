use gpui::{BoxShadow, Hsla, point, px, rgba};

/// Crisp native UI font per OS:
/// - macOS: SF Pro Text (pairs cleanly with PingFang SC for CJK)
/// - Windows: Segoe UI (pairs with Microsoft YaHei)
/// - Linux: Noto Sans
#[cfg(target_os = "macos")]
pub const FONT_UI: &str = "SF Pro Text";
#[cfg(target_os = "windows")]
pub const FONT_UI: &str = "Segoe UI";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const FONT_UI: &str = "Noto Sans";

/// Sleek system monospace font per OS:
/// - macOS: SF Mono (crisp, tall, never flat/wide like Menlo)
/// - Windows: Consolas (universally installed)
/// - Linux: DejaVu Sans Mono
#[cfg(target_os = "macos")]
pub const FONT_MONO: &str = ".AppleSystemUIFontMonospaced";
#[cfg(target_os = "windows")]
pub const FONT_MONO: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const FONT_MONO: &str = "DejaVu Sans Mono";

/// Primary modifier key label for shortcut badges.
#[cfg(target_os = "macos")]
pub const MOD_KEY: &str = "⌘";
#[cfg(not(target_os = "macos"))]
pub const MOD_KEY: &str = "Ctrl+";

/// Shift modifier key label for shortcut badges.
#[cfg(target_os = "macos")]
pub const SHIFT_KEY: &str = "⇧";
#[cfg(not(target_os = "macos"))]
pub const SHIFT_KEY: &str = "Shift+";

/// Enter / Return key label (Segoe UI renders `Enter` far crisper than `↵` on Windows).
#[cfg(target_os = "macos")]
pub const ENTER_KEY: &str = "↵";
#[cfg(not(target_os = "macos"))]
pub const ENTER_KEY: &str = "Enter";

#[derive(Clone, Copy)]
pub struct AppTheme {
    pub is_dark: bool,
    /// True for Bruno / Arc & Warm (softer radii, floating framed canvas, pill tabs);
    /// False for Linear / Yaak & Nordic (crisp architectural hairlines, attached editor tabs).
    pub is_soft_style: bool,
    pub radius_sm: f32,
    pub radius_md: f32,
    pub radius_lg: f32,
    #[allow(dead_code)]
    pub preset_name: &'static str,
    // Surface elevation hierarchy
    pub bg_window: Hsla,
    pub bg_sidebar: Hsla,
    pub bg_surface: Hsla,
    /// Distinct secondary canvas for Response pane & recessed code regions.
    pub bg_canvas: Hsla,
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
    (
        "antigravity",
        "Antigravity · 极简通透",
        "默认推荐 · 纯白画布、冷灰侧栏与克制科技蓝",
    ),
    (
        "fluent",
        "Fluent · Windows 11 云母",
        "Windows 11 Fluent Design · 云母灰层与微软曜石蓝",
    ),
    (
        "linear",
        "Linear · 极简冷峻",
        "Yaak / Linear 风格 · 深邃石墨与贴底标签",
    ),
    (
        "bruno",
        "Bruno · 温润克制",
        "Bruno / Arc 风格 · 暖炭琥珀与浮层圆角",
    ),
    (
        "nordic",
        "Nordic · 冰川清透",
        "北欧清透雾蓝 · 冷静克制高对比",
    ),
    ("warm", "Warm · 暖纸陶土", "护眼暖白纸感 · 陶土琥珀温润质感"),
    (
        "matcha",
        "Matcha · 青绿护眼",
        "豆沙青绿护眼画布 · 森林翡翠低疲劳配色",
    ),
    (
        "high_contrast",
        "High Contrast · 高对比无障碍",
        "WCAG AAA 级高对比度配色 · 清晰边框，适合低视力与投影演示",
    ),
];

fn c(hex: u32) -> Hsla {
    rgba(hex).into()
}

pub fn theme_for(dark: bool, preset: &str) -> AppTheme {
    match preset {
        "fluent" => fluent_theme(dark),
        "linear" => linear_theme(dark),
        "bruno" => bruno_theme(dark),
        "nordic" => nordic_theme(dark),
        "warm" => warm_theme(dark),
        "matcha" => matcha_theme(dark),
        "high_contrast" => high_contrast_theme(dark),
        // "antigravity", legacy "studio", or empty default to Antigravity
        _ => antigravity_theme(dark),
    }
}

/// Windows 11 Fluent Design / WinUI 3 Mica theme:
/// - Light: Cool Mica Alt smoke chrome (#F3F3F3), crisp white cards (#FFFFFF),
///   clean 1px Fluent stroke elevation, Microsoft Blue (#0067C0) accent.
/// - Dark: Authentic WinUI 3 Mica Dark (#202020 chrome, #2B2B2B surface, #3A3A3A strokes),
///   luminous Windows 11 Dark Accent (#60CDFF) with crisp dark ink foreground.
fn fluent_theme(dark: bool) -> AppTheme {
    if dark {
        AppTheme {
            is_dark: true,
            is_soft_style: true,
            radius_sm: 5.0,
            radius_md: 8.0,
            radius_lg: 10.0,
            preset_name: "Fluent",
            bg_window: c(0x202020ff),
            bg_sidebar: c(0x242424ff),
            bg_surface: c(0x2b2b2bff),
            bg_canvas: c(0x262626ff),
            bg_elevated: c(0x323232ff),
            bg_subtle: c(0x333333ff),
            bg_hover: c(0x3c3c3cff),
            bg_active: c(0x454545ff),
            bg_input: c(0x1f1f1fff),
            border_hairline: c(0x383838ff),
            border_subtle: c(0x4a4a4aff),
            border_focus: c(0x60cdffff),
            text_primary: c(0xffffffff),
            text_secondary: c(0xcfcfcfff),
            text_muted: c(0x9a9a9aff),
            accent: c(0x60cdffff),
            accent_hover: c(0x7cd6ffff),
            accent_soft: c(0x60cdff24),
            accent_ring: c(0x60cdff44),
            accent_fg: c(0x001a2cff),
            scrim: c(0x00000080),
            badge_get: c(0x6ccb5fff),
            badge_post: c(0x60cdffff),
            badge_put: c(0xf5b942ff),
            badge_delete: c(0xff99a4ff),
            badge_patch: c(0xd8b4feff),
            badge_plugin: c(0xc792eaff),
            badge_grpc: c(0x4cc2ffff),
            status_ok: c(0x6ccb5fff),
            status_warn: c(0xf5b942ff),
            status_err: c(0xff99a4ff),
        }
    } else {
        AppTheme {
            is_dark: false,
            is_soft_style: true,
            radius_sm: 5.0,
            radius_md: 8.0,
            radius_lg: 10.0,
            preset_name: "Fluent",
            bg_window: c(0xf3f3f3ff),
            bg_sidebar: c(0xf3f3f3ff),
            bg_surface: c(0xffffffff),
            bg_canvas: c(0xfafafaff),
            bg_elevated: c(0xffffffff),
            bg_subtle: c(0xedededff),
            bg_hover: c(0xe6e6e6ff),
            bg_active: c(0xe0eefaff),
            bg_input: c(0xffffffff),
            border_hairline: c(0xe5e5e5ff),
            border_subtle: c(0xd1d1d1ff),
            border_focus: c(0x0067c0ff),
            text_primary: c(0x1b1b1bff),
            text_secondary: c(0x5d5d5dff),
            text_muted: c(0x767676ff),
            accent: c(0x0067c0ff),
            accent_hover: c(0x005fb8ff),
            accent_soft: c(0x0067c016),
            accent_ring: c(0x0067c036),
            accent_fg: c(0xffffffff),
            scrim: c(0x00000042),
            badge_get: c(0x0f7b0fff),
            badge_post: c(0x0067c0ff),
            badge_put: c(0x9d5d00ff),
            badge_delete: c(0xc42b1cff),
            badge_patch: c(0x744da9ff),
            badge_plugin: c(0x6b2fa0ff),
            badge_grpc: c(0x00787aff),
            status_ok: c(0x0f7b0fff),
            status_warn: c(0x9d5d00ff),
            status_err: c(0xc42b1cff),
        }
    }
}

/// "Antigravity" default theme — ultra-clean mist-gray sidebar, crisp pure-white canvas,
/// distinct cool-tinted secondary canvas, WCAG AA text contrast, and restrained tech-blue accent.
fn antigravity_theme(dark: bool) -> AppTheme {
    if dark {
        AppTheme {
            is_dark: true,
            is_soft_style: true,
            radius_sm: 6.0,
            radius_md: 9.0,
            radius_lg: 12.0,
            preset_name: "Antigravity",
            bg_window: c(0x131519ff),
            bg_sidebar: c(0x181a1fff),
            bg_surface: c(0x1e2027ff),
            bg_canvas: c(0x1a1c22ff),
            bg_elevated: c(0x252831ff),
            bg_input: c(0x16181eff),
            bg_subtle: c(0x252932ff),
            bg_hover: c(0x2c313dff),
            bg_active: c(0x333948ff),
            border_hairline: c(0x2a2e39ff),
            border_subtle: c(0x373d4bff),
            border_focus: c(0x58a6ffff),
            text_primary: c(0xf0f3f8ff),
            text_secondary: c(0xb0b9c8ff),
            text_muted: c(0x8d97a8ff), // WCAG AA >= 5.5:1 on bg_surface
            accent: c(0x2f6febff),     // WCAG AA >= 4.65:1 with #FFFFFF
            accent_hover: c(0x3b82f6ff),
            accent_soft: c(0x3b82f626),
            accent_ring: c(0x58a6ff48),
            accent_fg: c(0xffffffff),
            scrim: c(0x00000084),
            badge_get: c(0x34d399ff),
            badge_post: c(0x60a5faff),
            badge_put: c(0xfbbf24ff),
            badge_delete: c(0xf87171ff),
            badge_patch: c(0xc084fcff),
            badge_plugin: c(0x818cf8ff),
            badge_grpc: c(0x2dd4bfff),
            status_ok: c(0x34d399ff),
            status_warn: c(0xfbbf24ff),
            status_err: c(0xf87171ff),
        }
    } else {
        AppTheme {
            is_dark: false,
            is_soft_style: true,
            radius_sm: 6.0,
            radius_md: 9.0,
            radius_lg: 12.0,
            preset_name: "Antigravity",
            bg_window: c(0xf2f4f7ff),
            bg_sidebar: c(0xf4f6f9ff),
            bg_surface: c(0xffffffff),
            bg_canvas: c(0xf7f9fcff),
            bg_elevated: c(0xffffffff),
            bg_input: c(0xffffffff),
            bg_subtle: c(0xedf0f5ff),
            bg_hover: c(0xe5eaf1ff),
            bg_active: c(0xdde6f4ff),
            border_hairline: c(0xe2e6ecff),
            border_subtle: c(0xd3dae4ff),
            border_focus: c(0x2563ebff),
            text_primary: c(0x1b1f24ff),
            text_secondary: c(0x4b5563ff),
            text_muted: c(0x646d78ff), // WCAG AA >= 5.0:1 on white
            accent: c(0x2563ebff),
            accent_hover: c(0x1d4ed8ff),
            accent_soft: c(0x2563eb16),
            accent_ring: c(0x2563eb38),
            accent_fg: c(0xffffffff),
            scrim: c(0x0f172a42),
            badge_get: c(0x059669ff),
            badge_post: c(0x2563ebff),
            badge_put: c(0xd97706ff),
            badge_delete: c(0xdc2626ff),
            badge_patch: c(0x7c3aedff),
            badge_plugin: c(0x4f46e5ff),
            badge_grpc: c(0x0d9488ff),
            status_ok: c(0x059669ff),
            status_warn: c(0xd97706ff),
            status_err: c(0xdc2626ff),
        }
    }
}

/// "Linear" theme — Yaak / Linear inspired minimalist architectural precision.
/// Deep neutral graphite dark & crisp snow light, subtle surface separation, sharp radii.
fn linear_theme(dark: bool) -> AppTheme {
    if dark {
        AppTheme {
            is_dark: true,
            is_soft_style: false,
            radius_sm: 5.0,
            radius_md: 7.0,
            radius_lg: 10.0,
            preset_name: "Linear",
            bg_window: c(0x1c1e24ff),
            bg_sidebar: c(0x202229ff),
            bg_surface: c(0x262932ff),
            bg_canvas: c(0x23262eff),
            bg_elevated: c(0x2d313bff),
            bg_subtle: c(0x2c303aff),
            bg_hover: c(0x343946ff),
            bg_active: c(0x3c4356ff),
            bg_input: c(0x1e2027ff),
            border_hairline: c(0x333744ff),
            border_subtle: c(0x434859ff),
            border_focus: c(0x818cf8ff),
            text_primary: c(0xedf0f6ff),
            text_secondary: c(0xb0b7c7ff),
            text_muted: c(0x7c8496ff),
            accent: c(0x5e6ad2ff),
            accent_hover: c(0x6f7bf0ff),
            accent_soft: c(0x5e6ad228),
            accent_ring: c(0x5e6ad244),
            accent_fg: c(0xffffffff),
            scrim: c(0x07080b96),
            badge_get: c(0x34d399ff),
            badge_post: c(0x60a5faff),
            badge_put: c(0xfbbf24ff),
            badge_delete: c(0xf87171ff),
            badge_patch: c(0xc084fcff),
            badge_plugin: c(0xa78bfaff),
            badge_grpc: c(0x2dd4bfff),
            status_ok: c(0x34d399ff),
            status_warn: c(0xfbbf24ff),
            status_err: c(0xf87171ff),
        }
    } else {
        AppTheme {
            is_dark: false,
            is_soft_style: false,
            radius_sm: 5.0,
            radius_md: 7.0,
            radius_lg: 10.0,
            preset_name: "Linear",
            bg_window: c(0xedeff3ff),
            bg_sidebar: c(0xf2f4f7ff),
            bg_surface: c(0xffffffff),
            bg_canvas: c(0xf7f8faff),
            bg_elevated: c(0xffffffff),
            bg_subtle: c(0xedf0f4ff),
            bg_hover: c(0xe5e8eeff),
            bg_active: c(0xe0e5f5ff),
            bg_input: c(0xffffffff),
            border_hairline: c(0xe2e5ecff),
            border_subtle: c(0xd0d5e0ff),
            border_focus: c(0x5e6ad2ff),
            text_primary: c(0x111318ff),
            text_secondary: c(0x4b5563ff),
            text_muted: c(0x5c6473ff), // WCAG AA >= 5.5:1 on light canvas
            accent: c(0x505bd6ff),
            accent_hover: c(0x434dc4ff),
            accent_soft: c(0x505bd616),
            accent_ring: c(0x505bd630),
            accent_fg: c(0xffffffff),
            scrim: c(0x0f111a44),
            badge_get: c(0x059669ff),
            badge_post: c(0x2563ebff),
            badge_put: c(0xd97706ff),
            badge_delete: c(0xdc2626ff),
            badge_patch: c(0x7c3aedff),
            badge_plugin: c(0x6d28d9ff),
            badge_grpc: c(0x0d9488ff),
            status_ok: c(0x059669ff),
            status_warn: c(0xd97706ff),
            status_err: c(0xdc2626ff),
        }
    }
}

/// "Bruno" theme — Bruno / Arc inspired warm restrained craftsmanship.
/// Espresso charcoal dark & soft ivory paper light, warm amber-gold accent, framed floating canvas.
fn bruno_theme(dark: bool) -> AppTheme {
    if dark {
        AppTheme {
            is_dark: true,
            is_soft_style: true,
            radius_sm: 7.0,
            radius_md: 10.0,
            radius_lg: 13.0,
            preset_name: "Bruno",
            bg_window: c(0x1f1e1cff),
            bg_sidebar: c(0x242220ff),
            bg_surface: c(0x2a2825ff),
            bg_canvas: c(0x262421ff),
            bg_elevated: c(0x33302cff),
            bg_subtle: c(0x312e2aff),
            bg_hover: c(0x3b3732ff),
            bg_active: c(0x474139ff),
            bg_input: c(0x211f1dff),
            border_hairline: c(0x38342fff),
            border_subtle: c(0x4a453eff),
            border_focus: c(0xeba12aff),
            text_primary: c(0xf2eee8ff),
            text_secondary: c(0xbfb8aeff),
            text_muted: c(0x8a8379ff),
            accent: c(0xd98a18ff),
            accent_hover: c(0xea9b28ff),
            accent_soft: c(0xd98a1829),
            accent_ring: c(0xe5992244),
            accent_fg: c(0xffffffff),
            scrim: c(0x0d0c0a94),
            badge_get: c(0x4ade80ff),
            badge_post: c(0xfbbf24ff),
            badge_put: c(0x60a5faff),
            badge_delete: c(0xf87171ff),
            badge_patch: c(0xc084fcff),
            badge_plugin: c(0xa78bfaff),
            badge_grpc: c(0x2dd4bfff),
            status_ok: c(0x4ade80ff),
            status_warn: c(0xfbbf24ff),
            status_err: c(0xf87171ff),
        }
    } else {
        AppTheme {
            is_dark: false,
            is_soft_style: true,
            radius_sm: 7.0,
            radius_md: 10.0,
            radius_lg: 13.0,
            preset_name: "Bruno",
            bg_window: c(0xede9e1ff),
            bg_sidebar: c(0xede9e1ff),
            bg_surface: c(0xfffefcff),
            bg_canvas: c(0xf7f4eeff),
            bg_elevated: c(0xffffffff),
            bg_subtle: c(0xe8e3d9ff),
            bg_hover: c(0xe0d9cdff),
            bg_active: c(0xf0e1c9ff),
            bg_input: c(0xffffffff),
            border_hairline: c(0xe0d9cdff),
            border_subtle: c(0xcfc6b6ff),
            border_focus: c(0xc97a10ff),
            text_primary: c(0x1d1b18ff),
            text_secondary: c(0x57524bff),
            text_muted: c(0x635d55ff), // WCAG AA >= 5.5:1 on light canvas
            accent: c(0xc97a10ff),
            accent_hover: c(0xb0680aff),
            accent_soft: c(0xc97a1019),
            accent_ring: c(0xc97a1033),
            accent_fg: c(0xffffffff),
            scrim: c(0x1c191748),
            badge_get: c(0x16803cff),
            badge_post: c(0xc26d0cff),
            badge_put: c(0x2563ebff),
            badge_delete: c(0xdc2626ff),
            badge_patch: c(0x7c3aedff),
            badge_plugin: c(0x6d28d9ff),
            badge_grpc: c(0x0f766eff),
            status_ok: c(0x16803cff),
            status_warn: c(0xb45309ff),
            status_err: c(0xdc2626ff),
        }
    }
}

/// "Nordic" theme — Crisp glacier mist & ocean slate with sky-cobalt accent.
fn nordic_theme(dark: bool) -> AppTheme {
    if dark {
        AppTheme {
            is_dark: true,
            is_soft_style: false,
            radius_sm: 5.0,
            radius_md: 7.0,
            radius_lg: 10.0,
            preset_name: "Nordic",
            bg_window: c(0x1a212aff),
            bg_sidebar: c(0x1e2732ff),
            bg_surface: c(0x242e3bff),
            bg_canvas: c(0x202a36ff),
            bg_elevated: c(0x2c3848ff),
            bg_subtle: c(0x2a3645ff),
            bg_hover: c(0x334153ff),
            bg_active: c(0x394b61ff),
            bg_input: c(0x1c242eff),
            border_hairline: c(0x314052ff),
            border_subtle: c(0x41546bff),
            border_focus: c(0x38bdf8ff),
            text_primary: c(0xe6eff8ff),
            text_secondary: c(0x9fb5cbff),
            text_muted: c(0x6f869dff),
            accent: c(0x0ea5e9ff),
            accent_hover: c(0x38bdf8ff),
            accent_soft: c(0x0ea5e92b),
            accent_ring: c(0x38bdf844),
            accent_fg: c(0xffffffff),
            scrim: c(0x0b101688),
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
            is_soft_style: false,
            radius_sm: 5.0,
            radius_md: 7.0,
            radius_lg: 10.0,
            preset_name: "Nordic",
            bg_window: c(0xf2f6faff),
            bg_sidebar: c(0xedf3f8ff),
            bg_surface: c(0xffffffff),
            bg_canvas: c(0xf8fbfdff),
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
            text_muted: c(0x4c657dff), // WCAG AA >= 5.5:1 on light canvas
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
            is_soft_style: true,
            radius_sm: 7.0,
            radius_md: 10.0,
            radius_lg: 13.0,
            preset_name: "Warm",
            bg_window: c(0x211d1aff),
            bg_sidebar: c(0x26221eff),
            bg_surface: c(0x2d2824ff),
            bg_canvas: c(0x282420ff),
            bg_elevated: c(0x36302bff),
            bg_subtle: c(0x342e29ff),
            bg_hover: c(0x3e3731ff),
            bg_active: c(0x494038ff),
            bg_input: c(0x231f1cff),
            border_hairline: c(0x3c3630ff),
            border_subtle: c(0x4f4740ff),
            border_focus: c(0xfb923cff),
            text_primary: c(0xefeae3ff),
            text_secondary: c(0xb9afa4ff),
            text_muted: c(0x887f75ff),
            accent: c(0xea580cff),
            accent_hover: c(0xf97316ff),
            accent_soft: c(0xea580c2b),
            accent_ring: c(0xfb923c44),
            accent_fg: c(0xffffffff),
            scrim: c(0x100d0b88),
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
            is_soft_style: true,
            radius_sm: 7.0,
            radius_md: 10.0,
            radius_lg: 13.0,
            preset_name: "Warm",
            bg_window: c(0xf6f3ecff),
            bg_sidebar: c(0xf3efe6ff),
            bg_surface: c(0xfffefcff),
            bg_canvas: c(0xfcfaf6ff),
            bg_elevated: c(0xfffefcff),
            bg_subtle: c(0xf0ebe2ff),
            bg_hover: c(0xe7e0d5ff),
            bg_active: c(0xefe4d6ff),
            bg_input: c(0xffffffff),
            border_hairline: c(0xe7e0d5ff),
            border_subtle: c(0xd8cfc1ff),
            border_focus: c(0xc2410cff),
            text_primary: c(0x1c1917ff),
            text_secondary: c(0x57534eff),
            text_muted: c(0x635c54ff), // WCAG AA >= 5.5:1 on light canvas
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

/// Matcha Eye-Care Green theme:
/// - Light: Soft botanical celadon-sage canvas (#EEF5EF / #F6FAF7) engineered to reduce glare & eye strain,
///   paired with deep pine ink (#172920) and crisp forest emerald accent (#1F7A52).
/// - Dark: Calm deep pine-forest night (#0E1512 / #15201B) with soothing jade-mint accent (#2EB87B).
fn matcha_theme(dark: bool) -> AppTheme {
    if dark {
        AppTheme {
            is_dark: true,
            is_soft_style: true,
            radius_sm: 7.0,
            radius_md: 10.0,
            radius_lg: 13.0,
            preset_name: "Matcha",
            bg_window: c(0x0e1512ff),
            bg_sidebar: c(0x111a16ff),
            bg_surface: c(0x15201bff),
            bg_canvas: c(0x121b17ff),
            bg_elevated: c(0x1b2922ff),
            bg_subtle: c(0x1c2b24ff),
            bg_hover: c(0x23362dff),
            bg_active: c(0x1d3a2dff),
            bg_input: c(0x0f1814ff),
            border_hairline: c(0x22332bff),
            border_subtle: c(0x2b4036ff),
            border_focus: c(0x34d399ff),
            text_primary: c(0xe6f2ecff),
            text_secondary: c(0xa5bfb2ff),
            text_muted: c(0x6e8c7dff),
            accent: c(0x2eb87bff),
            accent_hover: c(0x249c67ff),
            accent_soft: c(0x2eb87b26),
            accent_ring: c(0x34d39944),
            accent_fg: c(0xffffffff),
            scrim: c(0x070d0a88),
            badge_get: c(0x4ade80ff),
            badge_post: c(0x60a5faff),
            badge_put: c(0xfbbf24ff),
            badge_delete: c(0xf87171ff),
            badge_patch: c(0xc084fcff),
            badge_plugin: c(0xa78bfaff),
            badge_grpc: c(0x2dd4bfff),
            status_ok: c(0x4ade80ff),
            status_warn: c(0xfbbf24ff),
            status_err: c(0xf87171ff),
        }
    } else {
        AppTheme {
            is_dark: false,
            is_soft_style: true,
            radius_sm: 7.0,
            radius_md: 10.0,
            radius_lg: 13.0,
            preset_name: "Matcha",
            bg_window: c(0xeaf3ecff),
            bg_sidebar: c(0xe4efe6ff),
            bg_surface: c(0xf6fbf7ff),
            bg_canvas: c(0xf0f7f1ff),
            bg_elevated: c(0xf9fdfaff),
            bg_subtle: c(0xe2eee4ff),
            bg_hover: c(0xd5e6d8ff),
            bg_active: c(0xcce4d2ff),
            bg_input: c(0xfbfefcff),
            border_hairline: c(0xd5e4d8ff),
            border_subtle: c(0xc0d6c5ff),
            border_focus: c(0x1f7a52ff),
            text_primary: c(0x162920ff),
            text_secondary: c(0x415c4fff),
            text_muted: c(0x486356ff), // WCAG AA >= 5.5:1 on matcha light canvas
            accent: c(0x1f7a52ff),
            accent_hover: c(0x176241ff),
            accent_soft: c(0x1f7a521a),
            accent_ring: c(0x1f7a5236),
            accent_fg: c(0xffffffff),
            scrim: c(0x10221848),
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

/// WCAG AAA High Contrast accessibility theme (≥ 7:1 text contrast, crisp high-visibility borders).
fn high_contrast_theme(dark: bool) -> AppTheme {
    if dark {
        AppTheme {
            is_dark: true,
            is_soft_style: false,
            radius_sm: 4.0,
            radius_md: 6.0,
            radius_lg: 8.0,
            preset_name: "High Contrast",
            bg_window: c(0x000000ff),
            bg_sidebar: c(0x0a0a0aff),
            bg_surface: c(0x121212ff),
            bg_canvas: c(0x080808ff),
            bg_elevated: c(0x1a1a1aff),
            bg_subtle: c(0x222222ff),
            bg_hover: c(0x2e2e2eff),
            bg_active: c(0x003366ff),
            bg_input: c(0x000000ff),
            border_hairline: c(0x666666ff),
            border_subtle: c(0x999999ff),
            border_focus: c(0xffff00ff),
            text_primary: c(0xffffffff),
            text_secondary: c(0xe8e8e8ff),
            text_muted: c(0xc8c8c8ff),
            accent: c(0x55c2ffff),
            accent_hover: c(0x88d8ffff),
            accent_soft: c(0x55c2ff30),
            accent_ring: c(0xffff0088),
            accent_fg: c(0x000000ff),
            scrim: c(0x000000aa),
            badge_get: c(0x4dff88ff),
            badge_post: c(0x55c2ffff),
            badge_put: c(0xffdd44ff),
            badge_delete: c(0xff6b81ff),
            badge_patch: c(0xd8a8ffff),
            badge_plugin: c(0xd8a8ffff),
            badge_grpc: c(0x4de8ffff),
            status_ok: c(0x4dff88ff),
            status_warn: c(0xffdd44ff),
            status_err: c(0xff6b81ff),
        }
    } else {
        AppTheme {
            is_dark: false,
            is_soft_style: false,
            radius_sm: 4.0,
            radius_md: 6.0,
            radius_lg: 8.0,
            preset_name: "High Contrast",
            bg_window: c(0xffffffff),
            bg_sidebar: c(0xf5f5f5ff),
            bg_surface: c(0xffffffff),
            bg_canvas: c(0xffffffff),
            bg_elevated: c(0xffffffff),
            bg_subtle: c(0xebebebff),
            bg_hover: c(0xdcdcdcff),
            bg_active: c(0xd0e4ffff),
            bg_input: c(0xffffffff),
            border_hairline: c(0x555555ff),
            border_subtle: c(0x222222ff),
            border_focus: c(0x003399ff),
            text_primary: c(0x000000ff),
            text_secondary: c(0x1a1a1aff),
            text_muted: c(0x333333ff),
            accent: c(0x003399ff),
            accent_hover: c(0x002266ff),
            accent_soft: c(0x00339922),
            accent_ring: c(0x00339966),
            accent_fg: c(0xffffffff),
            scrim: c(0x00000070),
            badge_get: c(0x005a1eff),
            badge_post: c(0x003399ff),
            badge_put: c(0x7a3e00ff),
            badge_delete: c(0xa30000ff),
            badge_patch: c(0x4b1280ff),
            badge_plugin: c(0x4b1280ff),
            badge_grpc: c(0x005566ff),
            status_ok: c(0x005a1eff),
            status_warn: c(0x7a3e00ff),
            status_err: c(0xa30000ff),
        }
    }
}

/// Subtle card / button elevation shadow.
pub fn shadow_sm(theme: &AppTheme) -> Vec<BoxShadow> {
    let alpha = if theme.is_dark { 0.30 } else { 0.055 };
    let mut color = rgba(0x000000ff).into();
    let c_hsla: &mut Hsla = &mut color;
    c_hsla.a = alpha;
    vec![BoxShadow {
        color,
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(2.5),
        spread_radius: px(0.0),
        inset: false,
    }]
}

/// Soft frame shadow for Bruno / Arc floating workspace canvas.
pub fn shadow_canvas(theme: &AppTheme) -> Vec<BoxShadow> {
    let (a1, a2) = if theme.is_dark {
        (0.38, 0.20)
    } else {
        (0.06, 0.03)
    };
    let mut c1: Hsla = rgba(0x000000ff).into();
    c1.a = a1;
    let mut c2: Hsla = rgba(0x000000ff).into();
    c2.a = a2;
    vec![
        BoxShadow {
            color: c1,
            offset: point(px(0.0), px(4.0)),
            blur_radius: px(16.0),
            spread_radius: px(-2.0),
            inset: false,
        },
        BoxShadow {
            color: c2,
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(3.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

/// Layered Apple-style popover / dropdown elevation shadow.
pub fn shadow_popover(theme: &AppTheme) -> Vec<BoxShadow> {
    let (a1, a2, a3) = if theme.is_dark {
        (0.56, 0.30, 0.22)
    } else {
        (0.14, 0.06, 0.04)
    };
    let mut c1: Hsla = rgba(0x000000ff).into();
    c1.a = a1;
    let mut c2: Hsla = rgba(0x000000ff).into();
    c2.a = a2;
    let mut c3: Hsla = rgba(0x000000ff).into();
    c3.a = a3;
    vec![
        BoxShadow {
            color: c1,
            offset: point(px(0.0), px(12.0)),
            blur_radius: px(28.0),
            spread_radius: px(-6.0),
            inset: false,
        },
        BoxShadow {
            color: c2,
            offset: point(px(0.0), px(3.0)),
            blur_radius: px(8.0),
            spread_radius: px(-1.0),
            inset: false,
        },
        BoxShadow {
            color: c3,
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(1.0),
            spread_radius: px(0.5),
            inset: false,
        },
    ]
}

/// Native desktop menu item hover fill (subtle accent tint rather than dull flat web gray).
pub fn menu_item_hover(theme: &AppTheme) -> Hsla {
    let mut c = theme.accent;
    c.a = if theme.is_dark { 0.22 } else { 0.11 };
    c
}

/// Native desktop menu destructive item hover fill (soft crimson tint).
pub fn menu_danger_hover(theme: &AppTheme) -> Hsla {
    let mut c = theme.status_err;
    c.a = if theme.is_dark { 0.20 } else { 0.11 };
    c
}

/// Deep modal elevation shadow.
pub fn shadow_modal(theme: &AppTheme) -> Vec<BoxShadow> {
    let (a1, a2) = if theme.is_dark {
        (0.62, 0.35)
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
            offset: point(px(0.0), px(22.0)),
            blur_radius: px(52.0),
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

/// Crisp focus ring shadow using `theme.accent_ring` for focused inputs.
pub fn shadow_focus_ring(theme: &AppTheme) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: theme.accent_ring,
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(2.5),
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
        "HEAD" => "HEAD",
        "OPTIONS" => "OPT",
        "GQL" => "GQL",
        "SSE" => "SSE",
        "GRPC" => "GRPC",
        "WS" => "WS",
        "PLUGIN" => "JRPC",
        _ => "REQ",
    }
}

pub fn method_color(theme: &AppTheme, method: &str) -> Hsla {
    match method.to_uppercase().as_str() {
        "GET" | "HEAD" => theme.badge_get,
        "POST" => theme.badge_post,
        "PUT" => theme.badge_put,
        "DELETE" => theme.badge_delete,
        "PATCH" | "OPTIONS" => theme.badge_patch,
        "GQL" => theme.badge_patch,
        "PLUGIN" => theme.badge_plugin,
        "GRPC" | "WS" | "SSE" => theme.badge_grpc,
        _ => theme.text_secondary,
    }
}

pub fn method_tint_bg(theme: &AppTheme, method: &str) -> Hsla {
    let mut base = method_color(theme, method);
    base.a = if theme.is_dark { 0.16 } else { 0.11 };
    base
}

/// High-contrast `:focus-visible` border color helper for keyboard navigation (#479).
pub fn focus_ring_border(theme: &AppTheme, focused: bool) -> Hsla {
    if focused {
        theme.border_focus
    } else {
        theme.border_subtle
    }
}

/// UI density preset & type scale tokens (#107, #487).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiDensity {
    Compact,
    Default,
    Comfortable,
}

impl UiDensity {
    pub fn row_height_px(self) -> f32 {
        match self {
            Self::Compact => 24.0,
            Self::Default => 28.0,
            Self::Comfortable => 34.0,
        }
    }

    pub fn font_scale(self) -> f32 {
        match self {
            Self::Compact => 0.92,
            Self::Default => 1.0,
            Self::Comfortable => 1.08,
        }
    }
}

/// Platform font fallback chain for CJK & Latin mixed rendering (#487).
pub fn font_fallback_chain() -> &'static [&'static str] {
    #[cfg(target_os = "macos")]
    {
        &[
            "SF Pro Text",
            "PingFang SC",
            "Hiragino Sans",
            "Apple SD Gothic Neo",
        ]
    }
    #[cfg(target_os = "windows")]
    {
        &[
            "Segoe UI",
            "Microsoft YaHei UI",
            "Yu Gothic UI",
            "Malgun Gothic",
        ]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        &[
            "Noto Sans",
            "Noto Sans CJK SC",
            "DejaVu Sans",
            "Liberation Sans",
        ]
    }
}

/// Keymap conflict detector for customizable cross-platform shortcuts (#489).
pub fn detect_keymap_conflicts(bindings: &[(String, String)]) -> Vec<(String, String, String)> {
    let mut seen: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut conflicts = Vec::new();
    for (action, chord) in bindings {
        let norm = chord.trim().to_ascii_lowercase();
        if norm.is_empty() {
            continue;
        }
        if let Some(prev) = seen.get(&norm) {
            conflicts.push((norm, prev.clone(), action.clone()));
        } else {
            seen.insert(norm, action.clone());
        }
    }
    conflicts
}

/// Apply a custom brand accent hex color (`0xRRGGBB`) onto an `AppTheme` (#113).
pub fn apply_custom_accent_override(theme: &mut AppTheme, rgb: u32) {
    let base: Hsla = rgba((rgb << 8) | 0xff).into();
    theme.accent = base;
    let mut soft = base;
    soft.a = if theme.is_dark { 0.18 } else { 0.12 };
    theme.accent_soft = soft;
    let mut ring = base;
    ring.a = 0.35;
    theme.accent_ring = ring;
    theme.border_focus = base;
}

/// Clamp global UI zoom scale within accessible 80%..=175% range (#494).
pub fn clamp_ui_zoom(scale: f32) -> f32 {
    scale.clamp(0.80, 1.75)
}

/// Serializable custom theme JSON schema for community sharing (#122).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CustomThemeSchema {
    pub name: String,
    pub is_dark: bool,
    pub bg_canvas: String,
    pub bg_surface: String,
    pub accent: String,
    pub text_primary: String,
    pub text_muted: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fluent_windows_theme_preset_exists_and_uses_capital_windows() {
        let fluent = THEME_PRESETS
            .iter()
            .find(|(id, _, _)| *id == "fluent")
            .expect("fluent theme preset should be registered");
        assert!(fluent.1.contains("Windows 11"));
        assert!(fluent.2.contains("Windows 11"));

        let light = theme_for(false, "fluent");
        let dark = theme_for(true, "fluent");
        assert!(!light.is_dark);
        assert!(dark.is_dark);
        assert_eq!(light.preset_name, "Fluent");
        assert_eq!(dark.preset_name, "Fluent");
        assert!(light.is_soft_style);
        assert!(dark.is_soft_style);
        assert!(light.radius_sm >= 4.0 && light.radius_lg >= 8.0);
    }
}

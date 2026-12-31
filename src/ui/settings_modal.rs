//! Extracted UI module `settings_modal.rs` from `src/main.rs`.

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
    pub(crate) fn builtin_watermark_plugins()
    -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
        vec![
            (
                "builtin-sheep-2027",
                "2027 羊年 · 元气铃铛羊",
                "2027 Year of the Sheep",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="220" viewBox="0 0 320 220"><g transform="rotate({{angle}} 160 110)" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round"><path d="M126 94 C118 82, 132 70, 144 74 C150 62, 170 62, 176 74 C188 70, 202 82, 194 94 C205 104, 198 122, 184 124 C178 134, 142 134, 136 124 C122 122, 115 104, 126 94 Z" stroke-width="1.8"/><path d="M128 84 C112 78, 108 92, 118 96 M192 84 C208 78, 212 92, 202 96" stroke-width="1.7"/><path d="M140 72 C134 62, 124 66, 128 74 M180 72 C186 62, 196 66, 192 74" stroke-width="1.6"/><circle cx="148" cy="100" r="2.6" fill="black"/><circle cx="172" cy="100" r="2.6" fill="black"/><path d="M156 108 Q160 113 164 108" stroke-width="1.6"/><path d="M146 128 Q160 135 174 128" stroke-width="1.8"/><circle cx="160" cy="137" r="5.5" stroke-width="1.6"/><circle cx="160" cy="139" r="1.4" fill="black"/><path d="M98 78 L101 84 L107 85 L102 89 L103 95 L98 92 L93 95 L94 89 L89 85 L95 84 Z" stroke-width="1.1" stroke-opacity="0.7"/><circle cx="224" cy="84" r="3" stroke-width="1.2" stroke-opacity="0.65"/><text x="160" y="166" text-anchor="middle" font-family="SF Pro Display, PingFang SC, sans-serif" font-size="13.5" font-weight="600" letter-spacing="2.2" fill="black" stroke="none">2027 丁未羊年 · {{text}}</text></g></svg>"#,
            ),
            (
                "builtin-sleepy-cat",
                "摸鱼小猫",
                "Cozy Coding Cat",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="210" viewBox="0 0 320 210"><g transform="rotate({{angle}} 160 105)" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round"><path d="M126 118 C124 94, 142 84, 160 84 C178 84, 196 94, 194 118 C194 134, 178 140, 160 140 C142 140, 126 134, 126 118 Z" stroke-width="1.8"/><path d="M132 92 L126 70 L146 84 M188 92 L194 70 L174 84" stroke-width="1.8"/><path d="M144 108 Q149 104 154 108 M166 108 Q171 104 176 108" stroke-width="1.6"/><path d="M156 116 Q160 120 164 116" stroke-width="1.5"/><path d="M114 112 L128 114 M114 120 L128 119 M192 114 L206 112 M192 119 L206 120" stroke-width="1.2" stroke-opacity="0.7"/><path d="M194 126 C214 124, 218 106, 206 102" stroke-width="1.7"/><text x="160" y="166" text-anchor="middle" font-family="SF Pro Display, PingFang SC, sans-serif" font-size="13" font-weight="500" letter-spacing="2.0" fill="black" stroke="none">{{text}}</text></g></svg>"#,
            ),
            (
                "builtin-forest-fox",
                "林间小狐",
                "Forest Fox",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="210" viewBox="0 0 320 210"><g transform="rotate({{angle}} 160 105)" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round"><polygon points="160,136 126,96 136,68 152,88 168,88 184,68 194,96" stroke-width="1.8"/><path d="M136 96 L152 108 M184 96 L168 108" stroke-width="1.3" stroke-opacity="0.6"/><circle cx="148" cy="104" r="2.2" fill="black"/><circle cx="172" cy="104" r="2.2" fill="black"/><circle cx="160" cy="133" r="2.6" fill="black"/><text x="160" y="164" text-anchor="middle" font-family="SF Pro Display, PingFang SC, sans-serif" font-size="13" font-weight="500" letter-spacing="2.0" fill="black" stroke="none">{{text}}</text></g></svg>"#,
            ),
            (
                "builtin-bamboo-breeze",
                "青竹护眼纹",
                "Bamboo Breeze",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="210" viewBox="0 0 320 210"><g transform="rotate({{angle}} 160 105)" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round"><path d="M148 54 L148 152 M168 64 L168 152" stroke-width="1.8"/><path d="M144 82 L152 82 M144 116 L152 116 M164 96 L172 96 M164 130 L172 130" stroke-width="1.4"/><path d="M148 82 Q128 70 118 82 Q134 86 148 82 Z M168 96 Q190 82 200 94 Q182 100 168 96 Z M148 116 Q126 108 116 120 Q134 122 148 116 Z" stroke-width="1.4"/><text x="160" y="176" text-anchor="middle" font-family="SF Pro Display, PingFang SC, sans-serif" font-size="12.5" font-weight="500" letter-spacing="2.4" fill="black" stroke="none">{{text}}</text></g></svg>"#,
            ),
            (
                "builtin-minimal-corner",
                "极简双行角标",
                "Minimal Corner Tag",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="190" viewBox="0 0 320 190"><g transform="rotate({{angle}} 160 95)"><line x1="64" y1="62" x2="256" y2="62" stroke="black" stroke-width="0.9" stroke-opacity="0.45"/><text x="160" y="90" text-anchor="middle" font-family="SF Pro Display, PingFang SC, sans-serif" font-size="18" font-weight="600" letter-spacing="2.2" fill="black">{{lines_svg}}</text><text x="160" y="122" text-anchor="middle" font-family="SF Mono, Menlo, monospace" font-size="10.5" letter-spacing="2.8" fill="black" fill-opacity="0.72">{{env}} · {{date}}</text><line x1="92" y1="136" x2="228" y2="136" stroke="black" stroke-width="0.7" stroke-opacity="0.35"/></g></svg>"#,
            ),
            (
                "builtin-confidential-seal",
                "机密双圈印鉴",
                "Confidential Seal",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200" viewBox="0 0 320 200"><g transform="rotate({{angle}} 160 100)"><rect x="44" y="48" width="232" height="104" rx="10" fill="none" stroke="black" stroke-width="1.8"/><rect x="50" y="54" width="220" height="92" rx="7" fill="none" stroke="black" stroke-width="0.8" stroke-dasharray="4 3"/><text x="160" y="92" text-anchor="middle" font-family="SF Pro Display, PingFang SC, sans-serif" font-size="18" font-weight="700" letter-spacing="2.4" fill="black">{{lines_svg}}</text><text x="160" y="126" text-anchor="middle" font-family="Didot, Georgia, serif" font-size="11" letter-spacing="3.5" fill="black" fill-opacity="0.78">{{subtitle}} · {{date}}</text></g></svg>"#,
            ),
            (
                "builtin-cyber-grid",
                "极客网格水印",
                "Cyber Tech Grid",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="330" height="195" viewBox="0 0 330 195"><g transform="rotate({{angle}} 165 98)"><path d="M52 54 L66 54 M52 54 L52 68 M278 54 L264 54 M278 54 L278 68 M52 142 L66 142 M52 142 L52 128 M278 142 L264 142 M278 142 L278 128" stroke="black" stroke-width="1.4" fill="none"/><text x="165" y="92" text-anchor="middle" font-family="SF Mono, Menlo, Consolas, monospace" font-size="16.5" font-weight="600" letter-spacing="2.6" fill="black">{{lines_svg}}</text><text x="165" y="124" text-anchor="middle" font-family="SF Mono, Menlo, monospace" font-size="10" letter-spacing="2.0" fill="black" fill-opacity="0.72">[{{workspace}} // {{env}} // {{date}}]</text></g></svg>"#,
            ),
            (
                "builtin-editorial-crest",
                "高定装饰框线",
                "Editorial Crest",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="340" height="200" viewBox="0 0 340 200"><g transform="rotate({{angle}} 170 100)"><polygon points="170,40 176,46 170,52 164,46" fill="black" fill-opacity="0.65"/><text x="170" y="92" text-anchor="middle" font-family="Georgia, Songti SC, serif" font-size="19" font-style="italic" font-weight="500" letter-spacing="2.5" fill="black">{{lines_svg}}</text><text x="170" y="124" text-anchor="middle" font-family="Didot, Bodoni 72, Georgia, serif" font-size="11.5" letter-spacing="4.2" fill="black" fill-opacity="0.80">{{subtitle}}</text><line x1="110" y1="142" x2="230" y2="142" stroke="black" stroke-width="0.9" stroke-opacity="0.5"/></g></svg>"#,
            ),
        ]
    }

    pub(crate) fn sanitize_custom_watermark_svg(raw: &str) -> Result<String, &'static str> {
        sanitize_custom_watermark_svg(raw)
    }

    pub(crate) fn build_watermark_svg(
        &self,
        main_raw: &str,
        sub_raw: &str,
        wm_style: &str,
        sub_font: &str,
        show_divider: bool,
        angle: i32,
        size_preset: &str,
        wm_mode: &str,
        custom_svg_raw: &str,
    ) -> (SharedString, Vec<u8>, f32, f32) {
        let env_name = self
            .active_env()
            .map(|e| e.name.as_str())
            .unwrap_or("No Env");
        let ws_name = self
            .active_workspace()
            .map(|w| w.name.as_str())
            .unwrap_or("Workspace");
        let (today_str, time_str) = {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64 + 8 * 3600)
                .unwrap_or(0);
            let days = secs.div_euclid(86400);
            let day_secs = secs.rem_euclid(86400);
            let hh = day_secs / 3600;
            let mm = (day_secs % 3600) / 60;
            let z = days + 719468;
            let era = if z >= 0 { z } else { z - 146096 } / 146097;
            let doe = (z - era * 146097) as u64;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
            let y = yoe as i64 + era * 400;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let day = doy - (153 * mp + 2) / 5 + 1;
            let month = if mp < 10 { mp + 3 } else { mp - 9 };
            let year = if month <= 2 { y + 1 } else { y };
            (
                format!("{year:04}-{month:02}-{day:02}"),
                format!("{hh:02}:{mm:02}"),
            )
        };
        let resolve = |raw: &str| -> String {
            raw.trim()
                .replace("{{env}}", env_name)
                .replace("{{date}}", &today_str)
                .replace("{{time}}", &time_str)
                .replace("{{workspace}}", ws_name)
                .replace("{{version}}", env!("CARGO_PKG_VERSION"))
        };
        let escape_xml = |s: &str| -> String {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
        };

        let main_txt = resolve(main_raw);
        let sub_txt = resolve(sub_raw);
        let main_lines: Vec<String> = main_txt
            .split('\n')
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        let has_sub = !sub_txt.is_empty();
        let sub_esc = escape_xml(&sub_txt);
        let angle = angle.clamp(-45, 45);

        // Custom SVG / AI Style Plugin Mode
        if wm_mode == "custom_svg"
            && let Ok(safe_tpl) = Self::sanitize_custom_watermark_svg(custom_svg_raw)
        {
            let lines_svg = if main_lines.len() <= 1 {
                escape_xml(main_lines.first().map(String::as_str).unwrap_or("WePost"))
            } else {
                main_lines
                    .iter()
                    .enumerate()
                    .map(|(i, l)| {
                        let dy = if i == 0 { "0" } else { "1.28em" };
                        format!(r#"<tspan x="50%" dy="{dy}">{}</tspan>"#, escape_xml(l))
                    })
                    .collect::<Vec<_>>()
                    .join("")
            };
            let single_main = escape_xml(&main_lines.join(" · "));
            let rendered = safe_tpl
                .replace("{{lines_svg}}", &lines_svg)
                .replace(
                    "{{text}}",
                    if single_main.is_empty() {
                        "WePost"
                    } else {
                        &single_main
                    },
                )
                .replace(
                    "{{subtitle}}",
                    if sub_esc.is_empty() {
                        env_name
                    } else {
                        &sub_esc
                    },
                )
                .replace("{{env}}", &escape_xml(env_name))
                .replace("{{date}}", &today_str)
                .replace("{{time}}", &time_str)
                .replace("{{workspace}}", &escape_xml(ws_name))
                .replace("{{version}}", env!("CARGO_PKG_VERSION"))
                .replace("{{angle}}", &angle.to_string());

            let parse_attr_f32 = |attr: &str, default_val: f32| -> f32 {
                let pat = format!("{attr}=\"");
                rendered
                    .find(&pat)
                    .and_then(|pos| {
                        let rest = &rendered[pos + pat.len()..];
                        let end = rest.find('"')?;
                        rest[..end].trim_end_matches("px").parse::<f32>().ok()
                    })
                    .map(|v| v.clamp(120.0, 640.0))
                    .unwrap_or(default_val)
            };
            let tile_w = parse_attr_f32("width", 320.0);
            let tile_h = parse_attr_f32("height", 195.0);
            let key = SharedString::from(format!(
                "wm-custom://{angle}/{tile_w:.0}x{tile_h:.0}/{}",
                rendered.len()
                    ^ (rendered
                        .bytes()
                        .fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize)))
            ));
            return (key, rendered.into_bytes(), tile_w, tile_h);
        }

        let font_px: f32 = match size_preset {
            "sm" => 21.0,
            "lg" => 35.0,
            _ => 27.0,
        };
        let line_step = font_px * 1.28;
        let sub_px: f32 = match sub_font {
            // Cursive / script fonts have small x-height, so boost significantly for crisp legibility
            "editorial" => (font_px * 0.78).clamp(16.0, 28.0),
            "editorial_italic" | "didone" => (font_px * 0.64).clamp(14.0, 23.0),
            _ => (font_px * 0.52).clamp(12.0, 19.0),
        };

        let (font_family, font_weight, font_style, letter_spacing, is_stamp) = match wm_style {
            "kaiti" => (
                "Kaiti SC, KaiTi, STKaiti, FangSong, BiauKai, Georgia, serif",
                "500",
                "normal",
                "3.0",
                false,
            ),
            "handwriting" => (
                "Xingkai SC, STXingkai, HanziPen SC, KaiTi, Segoe Script, Brush Script MT, cursive",
                "500",
                "normal",
                "2.6",
                false,
            ),
            "weibei" => (
                "Weibei SC, STZhongsong, SimSun, Songti SC, STSong, Georgia, serif",
                "600",
                "normal",
                "3.2",
                false,
            ),
            "yuanti" => (
                "Yuanti SC, YouYuan, Microsoft YaHei UI, Hiragino Maru Gothic ProN, PingFang SC, sans-serif",
                "600",
                "normal",
                "2.2",
                false,
            ),
            "minimal" => (
                "SF Pro Display, Segoe UI, Microsoft YaHei UI, PingFang SC, Helvetica Neue, sans-serif",
                "600",
                "normal",
                "1.6",
                false,
            ),
            "serif" => (
                "Didot, Bodoni 72, Songti SC, STZhongsong, SimSun, Georgia, serif",
                "500",
                "normal",
                "2.4",
                false,
            ),
            "mono" => (
                "SF Mono, Cascadia Mono, Consolas, Menlo, monospace",
                "600",
                "normal",
                "2.8",
                false,
            ),
            "stamp" => (
                "Weibei SC, STZhongsong, SimSun, Songti SC, Segoe UI, serif",
                "700",
                "normal",
                "2.2",
                true,
            ),
            _ => (
                // "editorial" — bold italic display serif inspired by luxury editorial watermarks
                "Georgia, Baskerville, Didot, Songti SC, STZhongsong, SimSun, Times New Roman, serif",
                "700",
                "italic",
                "1.4",
                false,
            ),
        };

        let (sub_family, sub_weight, sub_style_attr, sub_spacing, uppercase_sub, sub_opacity) =
            match sub_font {
                "editorial_italic" => (
                    "Georgia, Baskerville, Didot, Songti SC, STZhongsong, Times New Roman, serif",
                    "600",
                    "italic",
                    "1.8",
                    false,
                    "0.88",
                ),
                "didone" => (
                    "Didot, Bodoni 72, Georgia, Cambria, Times New Roman, serif",
                    "600",
                    "normal",
                    "3.2",
                    false,
                    "0.88",
                ),
                "editorial" => (
                    "Snell Roundhand, Segoe Script, Lucida Handwriting, Brush Script MT, Georgia, serif",
                    "600",
                    "italic",
                    "1.2",
                    false,
                    "0.92",
                ),
                "geometric" => (
                    "Futura, Century Gothic, Segoe UI, Avenir Next, Helvetica Neue, sans-serif",
                    "600",
                    "normal",
                    "4.0",
                    true,
                    "0.86",
                ),
                "tech_mono" => (
                    "SF Mono, Cascadia Mono, Consolas, Menlo, monospace",
                    "600",
                    "normal",
                    "2.8",
                    true,
                    "0.86",
                ),
                _ => (
                    // "tracked_sans" — refined wide-tracked uppercase sans right beneath the divider hairline
                    "SF Pro Text, Segoe UI, Microsoft YaHei UI, Helvetica Neue, PingFang SC, sans-serif",
                    "600",
                    "normal",
                    "3.8",
                    true,
                    "0.86",
                ),
            };
        let sub_display = if uppercase_sub {
            sub_txt.to_uppercase()
        } else {
            sub_txt.clone()
        };
        let sub_esc = escape_xml(&sub_display);

        let raw_main_w = main_lines
            .iter()
            .map(|l| {
                l.chars().fold(0.0_f32, |acc, c| {
                    acc + if c.is_ascii() {
                        font_px * 0.56
                    } else {
                        font_px * 1.02
                    }
                })
            })
            .fold(0.0_f32, f32::max);
        let raw_sub_w = if has_sub {
            sub_display.chars().fold(0.0_f32, |acc, c| {
                acc + if c.is_ascii() {
                    if sub_font == "editorial" {
                        sub_px * 0.48
                    } else {
                        sub_px * 0.68
                    }
                } else {
                    sub_px * 1.05
                }
            })
        } else {
            0.0
        };
        let est_main_w = raw_main_w + 28.0;
        let est_sub_w = if has_sub { raw_sub_w + 32.0 } else { 0.0 };
        let line_count = main_lines.len().max(1);
        let main_block_h = font_px + (line_count.saturating_sub(1) as f32) * line_step;
        let content_w = est_main_w.max(est_sub_w).clamp(150.0, 480.0);
        let divider_gap = if show_divider && (has_sub || !main_lines.is_empty()) {
            11.0
        } else {
            5.0
        };
        let content_h = if has_sub {
            main_block_h + divider_gap + sub_px + 12.0
        } else {
            main_block_h + if show_divider { 16.0 } else { 10.0 }
        };
        let tile_w = (content_w + 100.0).max(310.0);
        let tile_h = (content_w * 0.54 + content_h + 54.0).max(200.0);
        let cx_t = tile_w * 0.5;
        let cy_t = tile_h * 0.5;

        let total_block_h = if has_sub {
            main_block_h + divider_gap + sub_px
        } else {
            main_block_h
        };
        let first_line_y = cy_t - total_block_h * 0.5 + font_px * 0.5;
        let last_main_bottom =
            first_line_y + (line_count.saturating_sub(1) as f32) * line_step + font_px * 0.56;
        let divider_y = last_main_bottom + 5.0;
        let sub_y = divider_y + divider_gap * 0.65 + sub_px * 0.55;

        let stamp_rect = if is_stamp {
            let rw = content_w + 26.0;
            let rh = content_h + 22.0;
            let rx = cx_t - rw * 0.5;
            let ry = cy_t - rh * 0.5;
            format!(
                r#"<rect x="{rx:.1}" y="{ry:.1}" width="{rw:.1}" height="{rh:.1}" rx="6" fill="none" stroke="black" stroke-width="1.6"/><rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="4" fill="none" stroke="black" stroke-width="0.7" stroke-dasharray="3 2"/>"#,
                rx + 3.5,
                ry + 3.5,
                rw - 7.0,
                rh - 7.0
            )
        } else {
            String::new()
        };

        let divider_el = if show_divider && !is_stamp {
            let visual_w = if has_sub && raw_sub_w > 0.0 {
                (raw_main_w * 0.68 + raw_sub_w * 0.32).min(raw_main_w.max(raw_sub_w))
            } else {
                raw_main_w
            };
            let line_half = (visual_w * 0.38).clamp(28.0, 92.0);
            let lx1 = cx_t - line_half;
            let lx2 = cx_t + line_half;
            format!(
                r#"<line x1="{lx1:.1}" y1="{divider_y:.1}" x2="{lx2:.1}" y2="{divider_y:.1}" stroke="black" stroke-width="1.0" stroke-opacity="0.50"/>"#
            )
        } else {
            String::new()
        };

        let main_tspans = main_lines
            .iter()
            .enumerate()
            .map(|(idx, line)| {
                let ly = first_line_y + (idx as f32) * line_step;
                format!(
                    r#"<tspan x="{cx_t:.1}" y="{ly:.1}">{}</tspan>"#,
                    escape_xml(line)
                )
            })
            .collect::<Vec<_>>()
            .join("");

        let sub_el = if has_sub {
            format!(
                r#"<text x="{cx_t:.1}" y="{sub_y:.1}" text-anchor="middle" dominant-baseline="central" font-family="{sub_family}" font-size="{sub_px:.1}" font-weight="{sub_weight}" font-style="{sub_style_attr}" letter-spacing="{sub_spacing}" fill="black" fill-opacity="{sub_opacity}">{sub_esc}</text>"#
            )
        } else {
            String::new()
        };

        let svg_markup = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{tile_w:.0}" height="{tile_h:.0}" viewBox="0 0 {tile_w:.0} {tile_h:.0}"><g transform="rotate({angle} {cx_t:.1} {cy_t:.1})">{stamp_rect}<text x="{cx_t:.1}" y="{first_line_y:.1}" text-anchor="middle" dominant-baseline="central" font-family="{font_family}" font-size="{font_px:.1}" font-weight="{font_weight}" font-style="{font_style}" letter-spacing="{letter_spacing}" fill="black">{main_tspans}</text>{divider_el}{sub_el}</g></svg>"#
        );
        let key = SharedString::from(format!(
            "wm://{wm_style}/{sub_font}/{show_divider}/{angle}/{font_px:.1}/{main_txt}|{sub_txt}"
        ));
        (key, svg_markup.into_bytes(), tile_w, tile_h)
    }

    pub(crate) fn is_watermark_active(&self) -> bool {
        if self.data.watermark_mode == "custom_svg" {
            !self.data.watermark_custom_svg.trim().is_empty()
        } else {
            !self.data.watermark_text.trim().is_empty()
                || !self.data.watermark_subtitle.trim().is_empty()
        }
    }

    pub(crate) fn render_watermark_overlay(&self, theme: &AppTheme) -> gpui::AnyElement {
        let env_name = self
            .active_env()
            .map(|e| e.name.as_str())
            .unwrap_or("No Env");
        let ws_name = self
            .active_workspace()
            .map(|w| w.name.as_str())
            .unwrap_or("Workspace");
        let minute_bucket = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() / 60)
            .unwrap_or(0);
        let cache_key = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.data.watermark_text,
            self.data.watermark_subtitle,
            self.data.watermark_style,
            self.data.watermark_sub_font,
            self.data.watermark_divider,
            self.data.watermark_angle,
            self.data.watermark_size,
            self.data.watermark_mode,
            self.data.watermark_custom_svg.len(),
            env_name,
            ws_name,
            minute_bucket,
        );
        let (svg_key, svg_bytes, tile_w, tile_h) = {
            let mut cache = self.watermark_svg_cache.borrow_mut();
            if let Some((ref k, ref sk, ref bytes, tw, th)) = *cache
                && k == &cache_key
            {
                (sk.clone(), bytes.clone(), tw, th)
            } else {
                let built = self.build_watermark_svg(
                    &self.data.watermark_text,
                    &self.data.watermark_subtitle,
                    &self.data.watermark_style,
                    &self.data.watermark_sub_font,
                    self.data.watermark_divider,
                    self.data.watermark_angle,
                    &self.data.watermark_size,
                    &self.data.watermark_mode,
                    &self.data.watermark_custom_svg,
                );
                *cache = Some((
                    cache_key,
                    built.0.clone(),
                    built.1.clone(),
                    built.2,
                    built.3,
                ));
                built
            }
        };
        let (base_x, base_y, scale): (f32, f32, f32) = match self.data.watermark_density.as_str() {
            "sparse" => (420.0, 265.0, 1.32),
            "dense" => (265.0, 180.0, 0.96),
            _ => (340.0, 220.0, 1.12),
        };
        let step_x = (tile_w * scale).max(base_x);
        let step_y = (tile_h * scale).max(base_y);
        let mut wm_col = theme.text_primary;
        wm_col.a = match self.data.watermark_opacity.as_str() {
            "low" => {
                if theme.is_dark {
                    0.036
                } else {
                    0.045
                }
            }
            "high" => {
                if theme.is_dark {
                    0.105
                } else {
                    0.125
                }
            }
            _ => {
                if theme.is_dark {
                    0.062
                } else {
                    0.078
                }
            }
        };
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let bw: f32 = bounds.size.width.into();
                let bh: f32 = bounds.size.height.into();
                let cols = ((bw / step_x).ceil() as usize).clamp(1, 28) + 1;
                let rows = ((bh / step_y).ceil() as usize).clamp(1, 28) + 1;
                for r in 0..rows {
                    let row_shift = if r % 2 == 1 { step_x * 0.5 } else { 0.0 };
                    for c in 0..cols {
                        let ox = (c as f32) * step_x + row_shift - tile_w * 0.25;
                        let oy = (r as f32) * step_y - tile_h * 0.15;
                        let tile_bounds = gpui::Bounds::new(
                            gpui::Point::new(bounds.origin.x + px(ox), bounds.origin.y + px(oy)),
                            gpui::Size::new(px(tile_w), px(tile_h)),
                        );
                        let _ = window.paint_svg(
                            tile_bounds,
                            svg_key.clone(),
                            Some(&svg_bytes),
                            gpui::TransformationMatrix::unit(),
                            wm_col,
                            cx,
                        );
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    pub(crate) fn wm_dropdown_options(
        &self,
        dd_key: &str,
    ) -> (Vec<(&'static str, &'static str)>, String) {
        let lang = &self.data.language;
        match dd_key {
            "style" => (
                vec![
                    ("kaiti", tr(lang, "楷书书法 Kaiti", "Calligraphy Kaiti")),
                    (
                        "handwriting",
                        tr(lang, "行楷手写 Calligraphy", "Handwriting Script"),
                    ),
                    ("weibei", tr(lang, "魏碑金石 Weibei", "Weibei Stone Serif")),
                    (
                        "editorial",
                        tr(lang, "杂志雅宋 Editorial", "Editorial Italic"),
                    ),
                    ("yuanti", tr(lang, "现代圆体 Rounded", "Rounded Sans")),
                    ("minimal", tr(lang, "极简无衬线 Minimal", "Minimal Sans")),
                    ("serif", tr(lang, "雅致衬线 Serif", "Classic Serif")),
                    ("mono", tr(lang, "极客等宽 Mono", "Geek Mono")),
                    ("stamp", tr(lang, "双线印章 Stamp", "Double Stamp")),
                ],
                self.wm_draft_style.clone(),
            ),
            "sub_font" => (
                vec![
                    (
                        "tracked_sans",
                        tr(lang, "宽距无衬线 Tracked", "Tracked Uppercase"),
                    ),
                    (
                        "editorial_italic",
                        tr(lang, "杂志斜体衬线 Italic", "Editorial Serif Italic"),
                    ),
                    ("didone", tr(lang, "奢华衬线 Didot", "Didot")),
                    ("editorial", tr(lang, "艺术花体 Script", "Script")),
                    ("geometric", tr(lang, "现代几何 Futura", "Futura")),
                    ("tech_mono", tr(lang, "工程等宽 Mono", "Mono")),
                ],
                self.wm_draft_sub_font.clone(),
            ),
            "angle" => (
                vec![
                    ("-30", "-30°"),
                    ("-24", "-24°"),
                    ("-15", "-15°"),
                    ("0", "0°"),
                ],
                self.wm_draft_angle.to_string(),
            ),
            "size" => (
                vec![
                    ("sm", tr(lang, "小", "S")),
                    ("md", tr(lang, "中", "M")),
                    ("lg", tr(lang, "大", "L")),
                ],
                self.wm_draft_size.clone(),
            ),
            "opacity" => (
                vec![
                    ("low", tr(lang, "极淡", "Low")),
                    ("medium", tr(lang, "适中", "Med")),
                    ("high", tr(lang, "清晰", "High")),
                ],
                self.wm_draft_opacity.clone(),
            ),
            "density" => (
                vec![
                    ("sparse", tr(lang, "稀疏", "Sparse")),
                    ("medium", tr(lang, "适中", "Med")),
                    ("dense", tr(lang, "紧凑", "Dense")),
                ],
                self.wm_draft_density.clone(),
            ),
            _ => (Vec::new(), String::new()),
        }
    }

    pub(crate) fn apply_wm_dropdown_choice(&mut self, dd_key: &str, val_key: &str) {
        match dd_key {
            "style" => self.wm_draft_style = val_key.to_string(),
            "sub_font" => self.wm_draft_sub_font = val_key.to_string(),
            "angle" => {
                if let Ok(a) = val_key.parse::<i32>() {
                    self.wm_draft_angle = a;
                }
            }
            "size" => self.wm_draft_size = val_key.to_string(),
            "opacity" => self.wm_draft_opacity = val_key.to_string(),
            "density" => self.wm_draft_density = val_key.to_string(),
            _ => {}
        }
    }

    pub(crate) fn render_wm_dropdown(
        &self,
        theme: &AppTheme,
        dd_key: &'static str,
        label: &'static str,
        current_label: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let is_open = self.wm_open_dropdown == Some(dd_key);
        let anchor_cell = std::rc::Rc::new(std::cell::Cell::new((0.0_f32, 0.0_f32, 220.0_f32)));
        let anchor_measure = std::rc::Rc::clone(&anchor_cell);
        let anchor_click = std::rc::Rc::clone(&anchor_cell);
        div()
            .flex_1()
            .min_w_0()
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
                    .id(SharedString::from(format!("wm-dd-{dd_key}")))
                    .relative()
                    .h(px(32.0))
                    .px(px(10.0))
                    .rounded(px(theme.radius_sm))
                    .bg(theme.bg_input)
                    .border_1()
                    .border_color(if is_open {
                        theme.border_focus
                    } else {
                        theme.border_subtle
                    })
                    .when(is_open, |d| d.shadow(shadow_focus_ring(theme)))
                    .hover(|s| s.bg(theme.bg_hover))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                let bx: f32 = bounds.origin.x.into();
                                let by: f32 = (bounds.origin.y + bounds.size.height).into();
                                let bw: f32 = bounds.size.width.into();
                                anchor_measure.set((bx, by, bw));
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .whitespace_nowrap()
                            .truncate()
                            .child(current_label),
                    )
                    .child(icon_svg(
                        "icons/chevron-down.svg",
                        px(12.0),
                        theme.text_muted,
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if this.wm_open_dropdown == Some(dd_key) {
                                this.wm_open_dropdown = None;
                            } else {
                                this.lang_dropdown_open = false;
                                this.settings_dd_anchor.set(anchor_click.get());
                                this.wm_open_dropdown = Some(dd_key);
                            }
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_watermark_settings_tab(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let lang = &self.data.language;
        let is_custom = self.wm_draft_mode == "custom_svg";
        let has_changes = self.wm_draft_text != self.data.watermark_text
            || self.wm_draft_subtitle != self.data.watermark_subtitle
            || self.wm_draft_style != self.data.watermark_style
            || self.wm_draft_sub_font != self.data.watermark_sub_font
            || self.wm_draft_divider != self.data.watermark_divider
            || self.wm_draft_angle != self.data.watermark_angle
            || self.wm_draft_opacity != self.data.watermark_opacity
            || self.wm_draft_density != self.data.watermark_density
            || self.wm_draft_size != self.data.watermark_size
            || self.wm_draft_mode != self.data.watermark_mode
            || self.wm_draft_custom_svg != self.data.watermark_custom_svg
            || self.wm_draft_over_modals != self.data.watermark_over_modals;

        let is_empty_draft = if is_custom {
            self.wm_draft_custom_svg.trim().is_empty()
        } else {
            self.wm_draft_text.trim().is_empty() && self.wm_draft_subtitle.trim().is_empty()
        };

        let preview_main =
            if self.wm_draft_text.trim().is_empty() && self.wm_draft_subtitle.trim().is_empty() {
                "Production"
            } else {
                self.wm_draft_text.as_str()
            };
        let preview_sub =
            if self.wm_draft_text.trim().is_empty() && self.wm_draft_subtitle.trim().is_empty() {
                "HANDLE WITH CARE · {{env}}"
            } else {
                self.wm_draft_subtitle.as_str()
            };
        let preview_custom_svg = if is_custom && self.wm_draft_custom_svg.trim().is_empty() {
            Self::builtin_watermark_plugins()[0].3
        } else {
            self.wm_draft_custom_svg.as_str()
        };
        let custom_svg_err = if is_custom && !self.wm_draft_custom_svg.trim().is_empty() {
            Self::sanitize_custom_watermark_svg(&self.wm_draft_custom_svg).err()
        } else {
            None
        };

        let (prev_key, prev_bytes, prev_w, prev_h) = self.build_watermark_svg(
            preview_main,
            preview_sub,
            &self.wm_draft_style,
            &self.wm_draft_sub_font,
            self.wm_draft_divider,
            self.wm_draft_angle,
            &self.wm_draft_size,
            &self.wm_draft_mode,
            preview_custom_svg,
        );
        let mut prev_col = theme.text_primary;
        prev_col.a = match self.wm_draft_opacity.as_str() {
            "low" => 0.16,
            "high" => 0.36,
            _ => 0.25,
        };
        let main_foc = self.active_field == ActiveField::WatermarkText;
        let sub_foc = self.active_field == ActiveField::WatermarkSubtitle;
        let svg_foc = self.active_field == ActiveField::WatermarkCustomSvg;
        let pname_foc = self.active_field == ActiveField::WatermarkPluginName;

        let cur_dd_label = |key: &str| -> &'static str {
            let (opts, cur) = self.wm_dropdown_options(key);
            opts.iter()
                .find(|(k, _)| *k == cur)
                .map(|(_, l)| *l)
                .or_else(|| opts.first().map(|(_, l)| *l))
                .unwrap_or("")
        };
        let style_cur_lbl = cur_dd_label("style");
        let subf_cur_lbl = cur_dd_label("sub_font");
        let angle_cur_lbl = cur_dd_label("angle");
        let size_cur_lbl = cur_dd_label("size");
        let opacity_cur_lbl = cur_dd_label("opacity");
        let density_cur_lbl = cur_dd_label("density");

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            // 1. Gallery Preview Card — spacious, crisp centered editorial specimen
            .child(
                div()
                    .relative()
                    .h(px(158.0))
                    .w_full()
                    .rounded(px(theme.radius_md + 1.0))
                    .bg(theme.bg_surface)
                    .border_1()
                    .border_color(if has_changes {
                        theme.accent
                    } else {
                        theme.border_hairline
                    })
                    .shadow(shadow_sm(theme))
                    .overflow_hidden()
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, cx| {
                                let bw: f32 = bounds.size.width.into();
                                let bh: f32 = bounds.size.height.into();
                                let scale = (bh * 0.86 / prev_h.max(1.0)).clamp(0.55, 0.88);
                                let tw = prev_w * scale;
                                let th = prev_h * scale;
                                let positions = [
                                    ((bw - tw) * 0.5, (bh - th) * 0.5),
                                    ((bw - tw) * 0.5 - tw * 0.92, (bh - th) * 0.5 - th * 0.30),
                                    ((bw - tw) * 0.5 + tw * 0.92, (bh - th) * 0.5 + th * 0.30),
                                ];
                                for (ox, oy) in positions {
                                    let tile_bounds = gpui::Bounds::new(
                                        gpui::Point::new(
                                            bounds.origin.x + px(ox),
                                            bounds.origin.y + px(oy),
                                        ),
                                        gpui::Size::new(px(tw), px(th)),
                                    );
                                    let _ = window.paint_svg(
                                        tile_bounds,
                                        prev_key.clone(),
                                        Some(&prev_bytes),
                                        gpui::TransformationMatrix::unit(),
                                        prev_col,
                                        cx,
                                    );
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(10.0))
                            .right(px(10.0))
                            .px(px(8.0))
                            .py(px(2.5))
                            .rounded_full()
                            .bg(if has_changes {
                                theme.accent_soft
                            } else {
                                theme.bg_subtle
                            })
                            .border_1()
                            .border_color(if has_changes {
                                theme.accent
                            } else {
                                theme.border_hairline
                            })
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if has_changes {
                                theme.accent
                            } else {
                                theme.text_secondary
                            })
                            .child(if is_empty_draft {
                                tr(
                                    lang,
                                    "效果示例（编辑后点击「应用水印」生效）",
                                    "Sample Preview (Click Apply Watermark to activate)",
                                )
                            } else if has_changes {
                                tr(lang, "实时预览 · 待应用", "Live Preview · Pending Apply")
                            } else {
                                tr(lang, "当前已生效", "Active")
                            }),
                    ),
            )
            // 2. Mode Switcher bar
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .p(px(3.0))
                            .rounded(px(8.0))
                            .bg(theme.bg_subtle)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .children(
                                [
                                    ("preset", tr(lang, "标准预设", "Preset Studio")),
                                    (
                                        "custom_svg",
                                        tr(lang, "自定义样式插件 (SVG)", "Custom Style Plugin (SVG)"),
                                    ),
                                ]
                                .into_iter()
                                .map(|(mode_id, lbl)| {
                                    let sel = self.wm_draft_mode == mode_id
                                        || (self.wm_draft_mode.is_empty() && mode_id == "preset");
                                    div()
                                        .id(SharedString::from(format!("wmd-mode-{mode_id}")))
                                        .h(px(26.0))
                                        .px(px(12.0))
                                        .rounded(px(6.0))
                                        .bg(if sel {
                                            theme.bg_surface
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .when(sel, |d| d.shadow(shadow_sm(theme)))
                                        .when(!sel, |d| d.hover(|s| s.bg(theme.bg_hover)))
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
                                            theme.text_muted
                                        })
                                        .child(lbl)
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.wm_draft_mode = mode_id.to_string();
                                                this.wm_open_dropdown = None;
                                                if mode_id == "custom_svg"
                                                    && this.wm_draft_custom_svg.trim().is_empty()
                                                {
                                                    this.wm_draft_custom_svg =
                                                        Self::builtin_watermark_plugins()[0]
                                                            .3
                                                            .to_string();
                                                }
                                                cx.notify();
                                            }),
                                        )
                                }),
                            ),
                    ),
            )
            // 3. Card 1: Text Content (Multiline Primary + Subtitle)
            .child(
                div()
                    .p(px(14.0))
                    .rounded(px(theme.radius_md + 1.0))
                    .bg(theme.bg_surface)
                    .border_1()
                    .border_color(theme.border_hairline)
                    .flex()
                    .items_start()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_secondary)
                                    .child(tr(
                                        lang,
                                        "主文案（支持回车换行）",
                                        "Primary Text (Multiline)",
                                    )),
                            )
                            .child(
                                div()
                                    .id("input-wm-main")
                                    .min_h(px(52.0))
                                    .max_h(px(84.0))
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded(px(theme.radius_sm))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if main_foc {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .when(main_foc, |d| d.shadow(shadow_focus_ring(theme)))
                                    .flex()
                                    .flex_col()
                                    .justify_start()
                                    .cursor_text()
                                    .text_size(px(12.5))
                                    .text_color(if self.wm_draft_text.is_empty() && !main_foc {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .overflow_y_scroll()
                                    .child(if self.wm_draft_text.is_empty() && !main_foc {
                                        div()
                                            .child("Production / {{workspace}}")
                                            .into_any_element()
                                    } else {
                                        self.render_with_caret_el(
                                            &self.wm_draft_text,
                                            main_foc,
                                            cx,
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.wm_open_dropdown = None;
                                            window.focus(&this.focus_handle, cx);
                                            this.set_active_field(ActiveField::WatermarkText);
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_secondary)
                                    .child(tr(
                                        lang,
                                        "副文案（英文艺术字 / 变量）",
                                        "Subtitle (Artistic / Vars)",
                                    )),
                            )
                            .child(
                                div()
                                    .id("input-wm-sub")
                                    .h(px(32.0))
                                    .px(px(10.0))
                                    .rounded(px(theme.radius_sm))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if sub_foc {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .when(sub_foc, |d| d.shadow(shadow_focus_ring(theme)))
                                    .flex()
                                    .items_center()
                                    .cursor_text()
                                    .text_size(px(12.5))
                                    .text_color(if self.wm_draft_subtitle.is_empty() && !sub_foc {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .overflow_x_scroll()
                                    .whitespace_nowrap()
                                    .child(if self.wm_draft_subtitle.is_empty() && !sub_foc {
                                        div()
                                            .child("HANDLE WITH CARE · {{env}}")
                                            .into_any_element()
                                    } else {
                                        self.render_with_caret_el(
                                            &self.wm_draft_subtitle,
                                            sub_foc,
                                            cx,
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.wm_open_dropdown = None;
                                            window.focus(&this.focus_handle, cx);
                                            this.set_active_field(ActiveField::WatermarkSubtitle);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .child("{{env}} {{date}} {{time}} {{workspace}} {{version}}"),
                            ),
                    ),
            )
            // 4. Custom SVG Plugin Studio (when in custom_svg mode)
            .when(is_custom, |d| {
                d.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(theme.radius_md))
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
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .child(tr(lang, "内置 AI 风格模板", "Built-in Style Plugins")),
                                )
                                .child(
                                    div()
                                        .id("btn-copy-wm-ai-prompt")
                                        .h(px(22.0))
                                        .px(px(8.0))
                                        .rounded(px(5.0))
                                        .bg(theme.accent_soft)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.accent)
                                        .child(tr(lang, "复制 AI 样式提示词", "Copy AI Style Prompt"))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                let prompt = r#"请为 WePost 桌面客户端设计一个自定义安全水印 SVG 插件模板：
要求：
1. 返回单个 <svg xmlns="http://www.w3.org/2000/svg" width="320" height="190" viewBox="0 0 320 190">...</svg> 代码片段；
2. 禁止 <script>、事件属性、外链 href 和 <foreignObject>；
3. 可使用内置动态变量：{{lines_svg}}（支持多行）、{{text}}、{{subtitle}}、{{env}}、{{date}}、{{time}}、{{workspace}}、{{version}}、{{angle}}；
4. 使用 fill="black" / stroke="black"（渲染引擎会自动按明暗主题与透明度着色）；
5. 风格要求：[在这里描述你想要的艺术/科技/印章/极简风格]。"#;
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    prompt.to_string(),
                                                ));
                                                this.show_toast("已复制 AI 水印插件提示词，可直接发给 AI 生成样式", cx);
                                            }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(5.0))
                                .children(Self::builtin_watermark_plugins().into_iter().map(
                                    |(pid, zh_name, en_name, tpl)| {
                                        let sel = self.wm_draft_custom_svg.trim() == tpl.trim();
                                        div()
                                            .id(SharedString::from(format!("wmp-{pid}")))
                                            .h(px(23.0))
                                            .px(px(8.0))
                                            .rounded(px(5.0))
                                            .bg(if sel {
                                                theme.accent_soft
                                            } else {
                                                theme.bg_surface
                                            })
                                            .border_1()
                                            .border_color(if sel {
                                                theme.accent
                                            } else {
                                                theme.border_hairline
                                            })
                                            .when(!sel, |d| d.hover(|s| s.bg(theme.bg_hover)))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.0))
                                            .text_color(if sel {
                                                theme.accent
                                            } else {
                                                theme.text_secondary
                                            })
                                            .child(tr(lang, zh_name, en_name))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.wm_draft_custom_svg = tpl.to_string();
                                                    this.wm_draft_active_plugin_id =
                                                        Some(pid.to_string());
                                                    cx.notify();
                                                }),
                                            )
                                    },
                                ))
                                .children(self.data.watermark_plugins.iter().map(|p| {
                                    let pid = p.id.clone();
                                    let pid_del = p.id.clone();
                                    let tpl = p.svg_template.clone();
                                    let sel = self.wm_draft_active_plugin_id.as_deref()
                                        == Some(p.id.as_str());
                                    div()
                                        .id(SharedString::from(format!("wmp-usr-{}", p.id)))
                                        .h(px(23.0))
                                        .px(px(8.0))
                                        .rounded(px(5.0))
                                        .bg(if sel {
                                            theme.accent_soft
                                        } else {
                                            theme.bg_surface
                                        })
                                        .border_1()
                                        .border_color(if sel {
                                            theme.accent
                                        } else {
                                            theme.border_hairline
                                        })
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(if sel {
                                            theme.accent
                                        } else {
                                            theme.text_primary
                                        })
                                        .child(p.name.clone())
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("wmp-del-{}", p.id)))
                                                .text_size(px(10.0))
                                                .text_color(theme.text_muted)
                                                .hover(|s| s.text_color(theme.status_err))
                                                .child("×")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.data
                                                            .watermark_plugins
                                                            .retain(|x| x.id != pid_del);
                                                        this.persist();
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.wm_draft_custom_svg = tpl.clone();
                                                this.wm_draft_active_plugin_id = Some(pid.clone());
                                                cx.notify();
                                            }),
                                        )
                                })),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme.text_secondary)
                                .child(tr(
                                    lang,
                                    "自定义 SVG 样式代码（可让 AI 编写并粘贴，类似博客园自定义样式插件）",
                                    "Custom SVG Style Template (AI-writable plugin snippet)",
                                )),
                        )
                        .child(
                            div()
                                .id("input-wm-custom-svg")
                                .h(px(96.0))
                                .p(px(8.0))
                                .rounded(px(theme.radius_sm))
                                .bg(theme.bg_input)
                                .border_1()
                                .border_color(if custom_svg_err.is_some() {
                                    theme.status_err
                                } else if svg_foc {
                                    theme.border_focus
                                } else {
                                    theme.border_subtle
                                })
                                .when(svg_foc, |d| d.shadow(shadow_focus_ring(theme)))
                                .overflow_y_scroll()
                                .cursor_text()
                                .font_family(FONT_MONO)
                                .text_size(px(11.0))
                                .text_color(theme.text_primary)
                                .child(self.render_with_caret_el(
                                    &self.wm_draft_custom_svg,
                                    svg_foc,
                                    cx,
                                ))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        window.focus(&this.focus_handle, cx);
                                        this.set_active_field(ActiveField::WatermarkCustomSvg);
                                        cx.notify();
                                    }),
                                ),
                        )
                        .when_some(custom_svg_err, |d, err_msg| {
                            d.child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme.status_err)
                                    .child(format!("SVG Error: {err_msg}")),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id("input-wm-plugin-name")
                                        .flex_1()
                                        .h(px(26.0))
                                        .px(px(8.0))
                                        .rounded(px(5.0))
                                        .bg(theme.bg_input)
                                        .border_1()
                                        .border_color(if pname_foc {
                                            theme.border_focus
                                        } else {
                                            theme.border_subtle
                                        })
                                        .flex()
                                        .items_center()
                                        .cursor_text()
                                        .text_size(px(11.5))
                                        .text_color(
                                            if self.wm_draft_plugin_name.is_empty() && !pname_foc {
                                                theme.text_muted
                                            } else {
                                                theme.text_primary
                                            },
                                        )
                                        .child(
                                            if self.wm_draft_plugin_name.is_empty() && !pname_foc {
                                                div()
                                                    .child(tr(
                                                        lang,
                                                        "输入自定义插件名称...",
                                                        "Custom style plugin name...",
                                                    ))
                                                    .into_any_element()
                                            } else {
                                                self.render_with_caret_el(
                                                    &self.wm_draft_plugin_name,
                                                    pname_foc,
                                                    cx,
                                                )
                                            },
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                cx.stop_propagation();
                                                window.focus(&this.focus_handle, cx);
                                                this.set_active_field(
                                                    ActiveField::WatermarkPluginName,
                                                );
                                                cx.notify();
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("btn-wm-save-plugin")
                                        .h(px(26.0))
                                        .px(px(10.0))
                                        .rounded(px(5.0))
                                        .bg(theme.bg_surface)
                                        .border_1()
                                        .border_color(theme.border_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_primary)
                                        .child(tr(lang, "保存为插件", "Save as Plugin"))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                if let Err(e) = Self::sanitize_custom_watermark_svg(
                                                    &this.wm_draft_custom_svg,
                                                ) {
                                                    this.show_toast(e, cx);
                                                    return;
                                                }
                                                let name = if this.wm_draft_plugin_name.trim().is_empty() {
                                                    format!(
                                                        "Custom Style #{}",
                                                        this.data.watermark_plugins.len() + 1
                                                    )
                                                } else {
                                                    this.wm_draft_plugin_name.trim().to_string()
                                                };
                                                let pid = new_id();
                                                this.data.watermark_plugins.push(
                                                    WatermarkPluginPreset {
                                                        id: pid.clone(),
                                                        name,
                                                        description: "Custom SVG Watermark Plugin"
                                                            .to_string(),
                                                        svg_template: this
                                                            .wm_draft_custom_svg
                                                            .clone(),
                                                    },
                                                );
                                                this.wm_draft_active_plugin_id = Some(pid);
                                                this.wm_draft_plugin_name.clear();
                                                this.persist();
                                                this.show_toast("已保存自定义水印样式插件", cx);
                                                cx.notify();
                                            }),
                                        ),
                                ),
                        ),
                )
            })
            // 5. Typography & Layout Dropdown Card (sleek 2-column macOS/Linear Dropdown Grid!)
            .child(
                div()
                    .p(px(14.0))
                    .rounded(px(theme.radius_md + 1.0))
                    .bg(theme.bg_surface)
                    .border_1()
                    .border_color(theme.border_hairline)
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .when(!is_custom, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(12.0))
                                .child(self.render_wm_dropdown(
                                    theme,
                                    "style",
                                    tr(lang, "主字风格", "Main Style"),
                                    style_cur_lbl,
                                    cx,
                                ))
                                .child(self.render_wm_dropdown(
                                    theme,
                                    "sub_font",
                                    tr(lang, "副字英文艺术体", "Subtitle Font"),
                                    subf_cur_lbl,
                                    cx,
                                )),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(12.0))
                            .child(self.render_wm_dropdown(
                                theme,
                                "angle",
                                tr(lang, "角度", "Angle"),
                                angle_cur_lbl,
                                cx,
                            ))
                            .child(self.render_wm_dropdown(
                                theme,
                                "size",
                                tr(lang, "字号", "Size"),
                                size_cur_lbl,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(12.0))
                            .child(self.render_wm_dropdown(
                                theme,
                                "opacity",
                                tr(lang, "浓度", "Opacity"),
                                opacity_cur_lbl,
                                cx,
                            ))
                            .child(self.render_wm_dropdown(
                                theme,
                                "density",
                                tr(lang, "密度", "Density"),
                                density_cur_lbl,
                                cx,
                            )),
                    ),
            )
            // 6. Display Switches Card (Divider hairline + Modal overlay)
            .child(
                div()
                    .rounded(px(theme.radius_md + 1.0))
                    .bg(theme.bg_surface)
                    .border_1()
                    .border_color(theme.border_hairline)
                    .flex()
                    .flex_col()
                    .when(!is_custom, |d| {
                        d.child(
                            div()
                                .id("toggle-wm-divider")
                                .px(px(14.0))
                                .py(px(10.0))
                                .border_b_1()
                                .border_color(theme.border_hairline)
                                .flex()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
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
                                                .child(tr(
                                                    lang,
                                                    "主副标题间分隔线",
                                                    "Divider Hairline",
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child(tr(
                                                    lang,
                                                    "在主文案与副文案之间绘制精致细线，提升高级杂志感",
                                                    "Draws a subtle hairline rule between primary text and subtitle",
                                                )),
                                        ),
                                )
                                .child(render_spring_switch(
                                    "sw-wm-divider",
                                    self.wm_draft_divider,
                                    theme.accent,
                                    theme.border_subtle,
                                    theme.accent_fg,
                                ))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.wm_draft_divider = !this.wm_draft_divider;
                                        cx.notify();
                                    }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("toggle-wm-over-modals")
                            .px(px(14.0))
                            .py(px(10.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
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
                                            .child(tr(lang, "弹窗也叠加水印", "Overlay on Modals")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.text_muted)
                                            .child(tr(
                                                lang,
                                                "默认仅覆盖工作区画布，保持设置与弹窗清晰易读",
                                                "Covers workspace canvas only by default so modals remain crisp",
                                            )),
                                    ),
                            )
                            .child(render_spring_switch(
                                "sw-wm-over-modals",
                                self.wm_draft_over_modals,
                                theme.accent,
                                theme.border_subtle,
                                theme.accent_fg,
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.wm_draft_over_modals = !this.wm_draft_over_modals;
                                    cx.notify();
                                }),
                            ),
                    ),
            )
            // 7. Explicit Apply / Discard / Disable action bar
            .child(
                div()
                    .pt(px(2.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("btn-wm-disable")
                            .h(px(32.0))
                            .px(px(13.0))
                            .rounded(px(theme.radius_sm))
                            .bg(theme.bg_surface)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.status_err)
                            .child(tr(lang, "关闭水印", "Disable Watermark"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.wm_draft_text.clear();
                                    this.wm_draft_subtitle.clear();
                                    this.wm_draft_custom_svg.clear();
                                    this.wm_draft_mode = "preset".to_string();
                                    this.wm_open_dropdown = None;
                                    this.data.watermark_text.clear();
                                    this.data.watermark_subtitle.clear();
                                    this.data.watermark_custom_svg.clear();
                                    this.data.watermark_mode = "preset".to_string();
                                    this.active_field = ActiveField::None;
                                    this.persist();
                                    this.show_toast("已关闭水印", cx);
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(has_changes, |d| {
                                d.child(
                                    div()
                                        .id("btn-wm-reset")
                                        .h(px(32.0))
                                        .px(px(13.0))
                                        .rounded(px(theme.radius_sm))
                                        .bg(theme.bg_surface)
                                        .border_1()
                                        .border_color(theme.border_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(theme.text_secondary)
                                        .child(tr(lang, "取消更改", "Discard"))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.sync_wm_draft_from_data();
                                                this.show_toast("已取消水印草稿更改", cx);
                                                cx.notify();
                                            }),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id("btn-wm-apply")
                                    .h(px(32.0))
                                    .px(px(18.0))
                                    .rounded(px(theme.radius_sm))
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .shadow(shadow_accent(theme))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_fg)
                                    .child(tr(lang, "应用水印", "Apply Watermark"))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            if this.wm_draft_mode == "custom_svg"
                                                && let Err(e) = Self::sanitize_custom_watermark_svg(
                                                    &this.wm_draft_custom_svg,
                                                )
                                            {
                                                this.show_toast(e, cx);
                                                return;
                                            }
                                            this.data.watermark_text = this.wm_draft_text.clone();
                                            this.data.watermark_subtitle =
                                                this.wm_draft_subtitle.clone();
                                            this.data.watermark_style = this.wm_draft_style.clone();
                                            this.data.watermark_sub_font =
                                                this.wm_draft_sub_font.clone();
                                            this.data.watermark_divider = this.wm_draft_divider;
                                            this.data.watermark_angle = this.wm_draft_angle;
                                            this.data.watermark_opacity =
                                                this.wm_draft_opacity.clone();
                                            this.data.watermark_density =
                                                this.wm_draft_density.clone();
                                            this.data.watermark_size = this.wm_draft_size.clone();
                                            this.data.watermark_mode = this.wm_draft_mode.clone();
                                            this.data.watermark_custom_svg =
                                                this.wm_draft_custom_svg.clone();
                                            this.data.watermark_over_modals =
                                                this.wm_draft_over_modals;
                                            this.data.watermark_active_plugin_id =
                                                this.wm_draft_active_plugin_id.clone();
                                            this.wm_open_dropdown = None;
                                            this.active_field = ActiveField::None;
                                            this.persist();
                                            this.show_toast("水印设置已应用", cx);
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_settings_modal(
        &self,
        theme: &AppTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = &self.data.language;
        let nav_items: [(SettingsTab, &'static str, &'static str); 6] = [
            (
                SettingsTab::General,
                tr(lang, "外观", "Appearance"),
                "icons/sun.svg",
            ),
            (
                SettingsTab::Watermark,
                tr(lang, "水印", "Watermark"),
                "icons/shield.svg",
            ),
            (
                SettingsTab::Network,
                tr(lang, "网络", "Network"),
                "icons/globe.svg",
            ),
            (
                SettingsTab::Plugins,
                tr(lang, "插件", "Plugins"),
                "icons/plug.svg",
            ),
            (
                SettingsTab::Migration,
                tr(lang, "数据迁移", "Data & Export"),
                "icons/download.svg",
            ),
            (
                SettingsTab::About,
                tr(lang, "关于", "About"),
                "icons/layers.svg",
            ),
        ];

        let right_content = match self.settings_tab {
            SettingsTab::General => div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                // Card 1: Theme Mode + Language Dropdown + Reduce Motion
                .child(
                    div()
                        .rounded(px(theme.radius_md + 1.0))
                        .bg(theme.bg_surface)
                        .border_1()
                        .border_color(theme.border_hairline)
                        .flex()
                        .flex_col()
                        // Row 1: Theme Mode
                        .child(
                            div()
                                .px(px(14.0))
                                .py(px(12.0))
                                .border_b_1()
                                .border_color(theme.border_hairline)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_primary)
                                                .child(tr(lang, "明暗模式", "Theme Mode")),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child(tr(
                                                    lang,
                                                    "切换浅色 / 深色原生 GPU 主题",
                                                    "Switch Light / Dark native GPU theme",
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(2.0))
                                        .p(px(2.5))
                                        .rounded(px(8.0))
                                        .bg(theme.bg_subtle)
                                        .border_1()
                                        .border_color(theme.border_hairline)
                                        .children(
                                            [
                                                ("system", tr(lang, "跟随系统", "System")),
                                                ("light", tr(lang, "浅色", "Light")),
                                                ("dark", tr(lang, "深色", "Dark")),
                                            ]
                                            .into_iter()
                                            .map(|(mode_id, label)| {
                                                let sel = self.data.theme_mode == mode_id
                                                    || (self.data.theme_mode.is_empty()
                                                        && mode_id == "system");
                                                let m_str = mode_id.to_string();
                                                div()
                                                    .id(SharedString::from(format!("tmode-{mode_id}")))
                                                    .h(px(24.0))
                                                    .px(px(10.0))
                                                    .rounded(px(6.0))
                                                    .bg(if sel {
                                                        theme.bg_surface
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .when(sel, |d| d.shadow(shadow_sm(theme)))
                                                    .when(!sel, |d| d.hover(|s| s.bg(theme.bg_hover)))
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
                                                        theme.text_muted
                                                    })
                                                    .child(label)
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.data.theme_mode = m_str.clone();
                                                            if m_str == "dark" {
                                                                this.data.dark_mode = true;
                                                            } else if m_str == "light" {
                                                                this.data.dark_mode = false;
                                                            }
                                                            this.persist();
                                                            cx.notify();
                                                        }),
                                                    )
                                            }),
                                        ),
                                ),
                        )
                        // Row 2: Language Dropdown (True Floating Popover)
                        .child({
                            let lang_anchor = std::rc::Rc::new(std::cell::Cell::new((0.0_f32, 0.0_f32, 180.0_f32)));
                            let lang_anchor_measure = std::rc::Rc::clone(&lang_anchor);
                            let lang_anchor_click = std::rc::Rc::clone(&lang_anchor);
                            div()
                                .px(px(14.0))
                                .py(px(12.0))
                                .border_b_1()
                                .border_color(theme.border_hairline)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_primary)
                                                .child(tr(lang, "界面语言", "Language")),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child(tr(
                                                    lang,
                                                    "选择界面显示语言（支持中/英/日/俄/韩等）",
                                                    "Choose display language (ZH / EN / JA / RU / KO)",
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("btn-lang-dropdown")
                                        .relative()
                                        .h(px(30.0))
                                        .min_w(px(164.0))
                                        .px(px(10.0))
                                        .rounded(px(theme.radius_sm))
                                        .bg(theme.bg_input)
                                        .border_1()
                                        .border_color(if self.lang_dropdown_open {
                                            theme.border_focus
                                        } else {
                                            theme.border_subtle
                                        })
                                        .when(self.lang_dropdown_open, |d| {
                                            d.shadow(shadow_focus_ring(theme))
                                        })
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .cursor_pointer()
                                        .child(
                                            canvas(
                                                move |bounds, _, _| {
                                                    let bx: f32 = bounds.origin.x.into();
                                                    let by: f32 =
                                                        (bounds.origin.y + bounds.size.height).into();
                                                    let bw: f32 = bounds.size.width.into();
                                                    lang_anchor_measure.set((bx, by, bw));
                                                },
                                                |_, _, _, _| {},
                                            )
                                            .absolute()
                                            .inset_0(),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(icon_svg(
                                                    "icons/globe.svg",
                                                    px(12.5),
                                                    theme.accent,
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(theme.text_primary)
                                                        .child(locale_display_name(lang)),
                                                ),
                                        )
                                        .child(icon_svg(
                                            "icons/chevron-down.svg",
                                            px(12.0),
                                            theme.text_muted,
                                        ))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                if this.lang_dropdown_open {
                                                    this.lang_dropdown_open = false;
                                                } else {
                                                    this.wm_open_dropdown = None;
                                                    this.settings_dd_anchor.set(lang_anchor_click.get());
                                                    this.lang_dropdown_open = true;
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                )
                        })
                        // Row 3: Reduce Motion
                        .child(
                            div()
                                .id("btn-toggle-reduce-motion")
                                .px(px(14.0))
                                .py(px(12.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_primary)
                                                .child(tr(lang, "减少界面动效", "Reduce Motion")),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child(tr(
                                                    lang,
                                                    "关闭弹簧与过渡动画，适合低功耗或偏好即时响应的用户",
                                                    "Disable spring & transition animations for instant UI response",
                                                )),
                                        ),
                                )
                                .child(render_spring_switch(
                                    "sw-reduce-motion",
                                    self.data.reduce_motion,
                                    theme.accent,
                                    theme.border_subtle,
                                    theme.accent_fg,
                                ))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.data.reduce_motion = !this.data.reduce_motion;
                                        set_reduce_motion(this.data.reduce_motion);
                                        this.persist();
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(div().h(px(1.0)).w_full().bg(theme.border_hairline))
                        .child(
                            div()
                                .id("settings-mermaid-flow-anim-row")
                                .px(px(14.0))
                                .py(px(12.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .cursor_pointer()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_primary)
                                                .child(tr(
                                                    lang,
                                                    "流程图流水动效",
                                                    "Flowchart Flow Animation",
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child(tr(
                                                    lang,
                                                    "在文档阅读模式下沿连线显示流光脉冲，直观呈现接口流转方向",
                                                    "Animate directional flow pulses along flowchart edges in Reading mode",
                                                )),
                                        ),
                                )
                                .child(render_spring_switch(
                                    "sw-mermaid-flow-anim",
                                    self.data.mermaid_flow_anim && !self.data.reduce_motion,
                                    theme.accent,
                                    theme.border_subtle,
                                    theme.accent_fg,
                                ))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.data.mermaid_flow_anim = !this.data.mermaid_flow_anim;
                                        this.persist();
                                        cx.notify();
                                    }),
                                ),
                        )
                        .when(
                            self.data.mermaid_flow_anim && !self.data.reduce_motion,
                            |card| {
                                let cur_spd = self.data.mermaid_flow_speed;
                                const SPEEDS: &[(f32, &str, &str)] = &[
                                    (0.5, "慢速 0.5x", "Slow 0.5x"),
                                    (1.0, "标准 1.0x", "Normal 1.0x"),
                                    (1.6, "快速 1.6x", "Fast 1.6x"),
                                    (2.4, "极速 2.4x", "Turbo 2.4x"),
                                ];
                                card.child(
                                    div()
                                        .px(px(14.0))
                                        .pb(px(12.0))
                                        .pt(px(2.0))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(12.0))
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_muted)
                                                .child(tr(lang, "流水速度", "Flow Speed")),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .p(px(2.0))
                                                .rounded(px(7.0))
                                                .bg(theme.bg_subtle)
                                                .border_1()
                                                .border_color(theme.border_hairline)
                                                .children(SPEEDS.iter().enumerate().map(
                                                    |(idx, &(spd, zh, en))| {
                                                        let active = (cur_spd - spd).abs() < 0.05;
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "settings-flow-spd-{idx}"
                                                            )))
                                                            .h(px(22.0))
                                                            .px(px(8.0))
                                                            .rounded(px(5.0))
                                                            .flex()
                                                            .items_center()
                                                            .cursor_pointer()
                                                            .text_size(px(11.0))
                                                            .font_weight(if active {
                                                                FontWeight::SEMIBOLD
                                                            } else {
                                                                FontWeight::NORMAL
                                                            })
                                                            .when(active, |d| {
                                                                d.bg(theme.accent_soft)
                                                                    .text_color(theme.accent)
                                                            })
                                                            .when(!active, |d| {
                                                                d.text_color(theme.text_secondary)
                                                                    .hover(|s| {
                                                                        s.bg(theme.bg_hover)
                                                                            .text_color(
                                                                                theme.text_primary,
                                                                            )
                                                                    })
                                                            })
                                                            .whitespace_nowrap()
                                                            .child(tr(lang, zh, en))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    this.data.mermaid_flow_speed =
                                                                        spd;
                                                                    this.persist();
                                                                    cx.notify();
                                                                }),
                                                            )
                                                    },
                                                )),
                                        ),
                                )
                            },
                        ),
                )
                // Card 2: Theme Presets (Crisp 2-Column Symmetrical Grid)
                .child(
                    div()
                        .p(px(14.0))
                        .rounded(px(theme.radius_md + 1.0))
                        .bg(theme.bg_surface)
                        .border_1()
                        .border_color(theme.border_hairline)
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
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(tr(lang, "界面风格与配色预设", "UI Style & Theme Preset")),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(theme.text_muted)
                                        .child(format!("{} 套精选主题", THEME_PRESETS.len())),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .children(THEME_PRESETS.chunks(2).enumerate().map(|(row_i, pair)| {
                                    let mut row_cards: Vec<gpui::AnyElement> =
                                        Vec::with_capacity(2);
                                    for &(id, _, _) in pair {
                                        let (loc_title, loc_desc) = theme_preset_label(lang, id);
                                        let is_default_ag = id == "antigravity";
                                        let sel = self.data.theme_preset == id
                                            || ((self.data.theme_preset.is_empty()
                                                || self.data.theme_preset == "studio")
                                                && id == "antigravity");
                                        let preview = theme_for(theme.is_dark, id);
                                        let preset_id = id.to_string();
                                        row_cards.push(
                                            div()
                                                .id(SharedString::from(format!("preset-{id}")))
                                                .flex_1()
                                                .min_w_0()
                                                .p(px(10.0))
                                                .rounded(px(theme.radius_md))
                                                .bg(if sel {
                                                    theme.accent_soft
                                                } else {
                                                    theme.bg_canvas
                                                })
                                                .border_1()
                                                .border_color(if sel {
                                                    theme.accent
                                                } else {
                                                    theme.border_hairline
                                                })
                                                .when(!sel, |d| d.hover(|s| s.bg(theme.bg_hover)))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(8.0))
                                                .cursor_pointer()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(9.0))
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(
                                                            div()
                                                                .w(px(36.0))
                                                                .h(px(26.0))
                                                                .rounded(px(preview.radius_sm))
                                                                .bg(preview.bg_sidebar)
                                                                .border_1()
                                                                .border_color(preview.border_subtle)
                                                                .overflow_hidden()
                                                                .flex()
                                                                .flex_shrink_0()
                                                                .child(
                                                                    div()
                                                                        .w(px(10.0))
                                                                        .h_full()
                                                                        .bg(preview.bg_sidebar)
                                                                        .border_r_1()
                                                                        .border_color(
                                                                            preview.border_hairline,
                                                                        ),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .flex_1()
                                                                        .h_full()
                                                                        .bg(preview.bg_surface)
                                                                        .p(px(3.5))
                                                                        .flex()
                                                                        .flex_col()
                                                                        .justify_between()
                                                                        .child(
                                                                            div()
                                                                                .h(px(4.0))
                                                                                .w(px(14.0))
                                                                                .rounded_full()
                                                                                .bg(preview.accent),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .h(px(3.0))
                                                                                .w(px(10.0))
                                                                                .rounded_full()
                                                                                .bg(
                                                                                    preview
                                                                                        .border_subtle,
                                                                                ),
                                                                        ),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_col()
                                                                .gap(px(2.0))
                                                                .min_w_0()
                                                                .flex_1()
                                                                .child(
                                                                    div()
                                                                        .flex()
                                                                        .items_center()
                                                                        .gap(px(4.0))
                                                                        .min_w_0()
                                                                        .child(
                                                                            div()
                                                                                .min_w_0()
                                                                                .text_size(px(11.5))
                                                                                .font_weight(
                                                                                    FontWeight::SEMIBOLD,
                                                                                )
                                                                                .text_color(
                                                                                    theme.text_primary,
                                                                                )
                                                                                .whitespace_nowrap()
                                                                                .truncate()
                                                                                .child(loc_title),
                                                                        )
                                                                        .when(is_default_ag, |d| {
                                                                            d.child(
                                                                                div()
                                                                                    .px(px(4.0))
                                                                                    .py(px(0.5))
                                                                                    .rounded(px(3.5))
                                                                                    .bg(theme.accent_soft)
                                                                                    .text_size(px(8.5))
                                                                                    .font_weight(
                                                                                        FontWeight::SEMIBOLD,
                                                                                    )
                                                                                    .text_color(
                                                                                        theme.accent,
                                                                                    )
                                                                                    .flex_shrink_0()
                                                                                    .child(tr(
                                                                                        lang,
                                                                                        "推荐",
                                                                                        "Default",
                                                                                    )),
                                                                            )
                                                                        }),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(px(10.0))
                                                                        .text_color(
                                                                            theme.text_muted,
                                                                        )
                                                                        .whitespace_nowrap()
                                                                        .truncate()
                                                                        .child(loc_desc),
                                                                ),
                                                        ),
                                                )
                                                .when(sel, |d| {
                                                    d.child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .child(icon_svg(
                                                                "icons/check.svg",
                                                                px(13.0),
                                                                theme.accent,
                                                            )),
                                                    )
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.data.theme_preset = preset_id.clone();
                                                        this.persist();
                                                        cx.notify();
                                                    }),
                                                )
                                                .into_any_element(),
                                        );
                                    }
                                    if pair.len() == 1 {
                                        row_cards.push(div().flex_1().min_w_0().into_any_element());
                                    }
                                    div()
                                        .id(SharedString::from(format!("preset-row-{row_i}")))
                                        .w_full()
                                        .flex()
                                        .items_stretch()
                                        .gap(px(8.0))
                                        .children(row_cards)
                                })),
                        ),
                )
                // Card 3: Workspace & Table Layout
                .child(
                    div()
                        .rounded(px(theme.radius_md + 1.0))
                        .bg(theme.bg_surface)
                        .border_1()
                        .border_color(theme.border_hairline)
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("kv-desc-toggle")
                                .px(px(14.0))
                                .py(px(12.0))
                                .border_b_1()
                                .border_color(theme.border_hairline)
                                .flex()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_primary)
                                                .child(tr(
                                                    lang,
                                                    "参数 / 请求头显示「备注」列",
                                                    "Show Description Column",
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child(tr(
                                                    lang,
                                                    "默认隐藏以保持表格简洁，开启后可为每条参数和请求头填写说明",
                                                    "Hidden by default; enable to add notes for each param/header",
                                                )),
                                        ),
                                )
                                .child(render_spring_switch(
                                    "sw-kv-desc",
                                    self.data.show_kv_description,
                                    theme.accent,
                                    theme.border_subtle,
                                    theme.accent_fg,
                                ))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.data.show_kv_description =
                                            !this.data.show_kv_description;
                                        this.persist();
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id("toggle-show-ws-switcher")
                                .px(px(14.0))
                                .py(px(12.0))
                                .border_b_1()
                                .border_color(theme.border_hairline)
                                .flex()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_primary)
                                                .child(tr(
                                                    lang,
                                                    "显示顶部工作区切换器",
                                                    "Show Workspace Switcher",
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child(tr(
                                                    lang,
                                                    "只使用单一工作区时可关闭，让顶栏更简洁",
                                                    "Hide the workspace dropdown when working in a single workspace",
                                                )),
                                        ),
                                )
                                .child(render_spring_switch(
                                    "sw-show-ws",
                                    self.data.show_workspace_switcher,
                                    theme.accent,
                                    theme.border_subtle,
                                    theme.accent_fg,
                                ))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.data.show_workspace_switcher =
                                            !this.data.show_workspace_switcher;
                                        this.persist();
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .px(px(14.0))
                                .py(px(12.0))
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_primary)
                                                .child(tr(
                                                    lang,
                                                    "请求区常驻标签页",
                                                    "Pinned Request Tabs",
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child(tr(
                                                    lang,
                                                    "勾选的标签常驻在请求栏，未勾选的自动收纳到「更多 ▾」（默认常驻：脚本）",
                                                    "Pinned tabs appear directly in the request bar; others stay inside 'More ▾' (Default: Scripts)",
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(8.0))
                                        .children(
                                            [
                                                ("scripts", tr(lang, "脚本", "Scripts")),
                                                ("auth", tr(lang, "认证", "Auth")),
                                                ("docs", tr(lang, "文档", "Docs")),
                                                ("example", tr(lang, "响应示例", "Example")),
                                            ]
                                            .into_iter()
                                            .map(|(key, label)| {
                                                let pinned = self
                                                    .data
                                                    .pinned_req_tabs
                                                    .iter()
                                                    .any(|k| k == key);
                                                let key_s = key.to_string();
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "pin-reqtab-{key}"
                                                    )))
                                                    .h(px(28.0))
                                                    .px(px(11.0))
                                                    .rounded(px(theme.radius_sm))
                                                    .bg(if pinned {
                                                        theme.accent_soft
                                                    } else {
                                                        theme.bg_canvas
                                                    })
                                                    .border_1()
                                                    .border_color(if pinned {
                                                        theme.accent
                                                    } else {
                                                        theme.border_hairline
                                                    })
                                                    .when(!pinned, |d| {
                                                        d.hover(|s| s.bg(theme.bg_hover))
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .cursor_pointer()
                                                    .text_size(px(11.5))
                                                    .font_weight(if pinned {
                                                        FontWeight::MEDIUM
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .text_color(if pinned {
                                                        theme.accent
                                                    } else {
                                                        theme.text_secondary
                                                    })
                                                    .when(pinned, |d| {
                                                        d.child(icon_svg(
                                                            "icons/check.svg",
                                                            px(11.5),
                                                            theme.accent,
                                                        ))
                                                    })
                                                    .child(label)
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.data.has_custom_pinned_tabs = true;
                                                            if let Some(pos) = this
                                                                .data
                                                                .pinned_req_tabs
                                                                .iter()
                                                                .position(|k| k == &key_s)
                                                            {
                                                                this.data
                                                                    .pinned_req_tabs
                                                                    .remove(pos);
                                                            } else {
                                                                this.data
                                                                    .pinned_req_tabs
                                                                    .push(key_s.clone());
                                                            }
                                                            this.persist();
                                                            cx.notify();
                                                        }),
                                                    )
                                            }),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),

            SettingsTab::Watermark => self.render_watermark_settings_tab(theme, cx),
            SettingsTab::Network => {
                let pcfg = &self.data.proxy_config;
                let is_manual = self.data.proxy_mode == "manual";
                let cur_timeout = self.data.timeout_secs;
                let pass_display = if self.proxy_pass_visible {
                    pcfg.password.clone()
                } else {
                    "•".repeat(pcfg.password.chars().count())
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    // Card 1: Request Timeout, TLS & Trace
                    .child(
                        div()
                            .rounded(px(theme.radius_md + 1.0))
                            .bg(theme.bg_surface)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(12.0))
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .flex_col()
                                    .gap(px(9.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(theme.text_primary)
                                                            .child("请求超时时间"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(theme.text_muted)
                                                            .child("适用于 HTTP 请求与 SSH 跳板机转发（AI 流式 / 生图自动至少保留 180s）"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .px(px(7.0))
                                                    .py(px(2.0))
                                                    .rounded(px(5.0))
                                                    .bg(theme.accent_soft)
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.accent)
                                                    .child(format!("{cur_timeout}s")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .p(px(2.5))
                                            .rounded(px(8.0))
                                            .bg(theme.bg_subtle)
                                            .border_1()
                                            .border_color(theme.border_hairline)
                                            .children(
                                                [15u64, 30, 60, 120, 300, 600]
                                                    .into_iter()
                                                    .map(|sec| {
                                                        let sel = cur_timeout == sec;
                                                        let label = if sec >= 60 {
                                                            format!("{}s ({}m)", sec, sec / 60)
                                                        } else {
                                                            format!("{sec}s")
                                                        };
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "net-timeout-{sec}"
                                                            )))
                                                            .flex_1()
                                                            .h(px(24.0))
                                                            .rounded(px(6.0))
                                                            .bg(if sel {
                                                                theme.bg_surface
                                                            } else {
                                                                gpui::transparent_black()
                                                            })
                                                            .when(sel, |d| {
                                                                d.shadow(shadow_sm(theme))
                                                            })
                                                            .hover(|s| {
                                                                if !sel {
                                                                    s.bg(theme.bg_hover)
                                                                } else {
                                                                    s
                                                                }
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .cursor_pointer()
                                                            .font_family(FONT_MONO)
                                                            .text_size(px(10.5))
                                                            .font_weight(if sel {
                                                                FontWeight::SEMIBOLD
                                                            } else {
                                                                FontWeight::NORMAL
                                                            })
                                                            .text_color(if sel {
                                                                theme.accent
                                                            } else {
                                                                theme.text_secondary
                                                            })
                                                            .whitespace_nowrap()
                                                            .child(label)
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    this.data.timeout_secs = sec;
                                                                    this.persist();
                                                                    cx.notify();
                                                                }),
                                                            )
                                                    }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-toggle-verify-ssl")
                                    .px(px(14.0))
                                    .py(px(12.0))
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child("TLS / SSL 证书安全校验"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child("开启后严格校验 HTTPS 证书；内网自签名证书联调时可关闭"),
                                            ),
                                    )
                                    .child(render_spring_switch(
                                        "sw-verify-ssl",
                                        self.data.verify_ssl,
                                        theme.accent,
                                        theme.border_subtle,
                                        theme.accent_fg,
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.data.verify_ssl = !this.data.verify_ssl;
                                            this.persist();
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-toggle-auto-trace")
                                    .px(px(14.0))
                                    .py(px(12.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child("自动注入 W3C TraceId"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child("发送请求时自动附带 traceparent 请求头，便于排查微服务链路日志"),
                                            ),
                                    )
                                    .child(render_spring_switch(
                                        "sw-auto-trace",
                                        self.data.auto_trace_header,
                                        theme.accent,
                                        theme.border_subtle,
                                        theme.accent_fg,
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.data.auto_trace_header =
                                                !this.data.auto_trace_header;
                                            this.persist();
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    // Card 2: Proxy Mode
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(12.0))
                            .rounded(px(theme.radius_md + 1.0))
                            .bg(theme.bg_surface)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_primary)
                                            .child("网络代理模式"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_muted)
                                            .child(match self.data.proxy_mode.as_str() {
                                                "direct" => "直连（绕过所有系统代理）",
                                                "manual" => "手动代理（所有 HTTP/HTTPS 请求走指定代理机）",
                                                _ => "自动（跟随操作系统代理设置）",
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .p(px(2.5))
                                    .rounded(px(8.0))
                                    .bg(theme.bg_subtle)
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .children(
                                        [
                                            ("auto", "系统代理"),
                                            ("direct", "直连"),
                                            ("manual", "手动代理"),
                                        ]
                                        .into_iter()
                                        .map(|(mid, label)| {
                                            let sel = self.data.proxy_mode == mid
                                                || (self.data.proxy_mode.is_empty() && mid == "auto");
                                            let m_str = mid.to_string();
                                            div()
                                                .id(SharedString::from(format!("pmode-{mid}")))
                                                .h(px(24.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(if sel {
                                                    theme.bg_surface
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .font_weight(if sel {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if sel {
                                                    theme.text_primary
                                                } else {
                                                    theme.text_muted
                                                })
                                                .child(label)
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.data.proxy_mode = m_str.clone();
                                                        this.persist();
                                                        cx.notify();
                                                    }),
                                                )
                                        }),
                                    ),
                            ),
                    )
                    .when(is_manual, |d| {
                        d.child(
                            div()
                                .p(px(12.0))
                                .rounded(px(10.0))
                                .bg(theme.bg_window)
                                .border_1()
                                .border_color(theme.border_hairline)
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
                                                .w(px(72.0))
                                                .flex_shrink_0()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_secondary)
                                                .child("代理协议"),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .children(
                                                    ["http", "https", "socks5"].into_iter().map(|sc| {
                                                        let sel = pcfg.scheme == sc;
                                                        let sc_s = sc.to_string();
                                                        div()
                                                            .id(SharedString::from(format!("psc-{sc}")))
                                                            .h(px(24.0))
                                                            .px(px(9.0))
                                                            .rounded(px(5.0))
                                                            .bg(if sel {
                                                                theme.accent_soft
                                                            } else {
                                                                theme.bg_subtle
                                                            })
                                                            .border_1()
                                                            .border_color(if sel {
                                                                theme.accent
                                                            } else {
                                                                gpui::transparent_black()
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .cursor_pointer()
                                                            .font_family(FONT_MONO)
                                                            .text_size(px(11.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(if sel {
                                                                theme.accent
                                                            } else {
                                                                theme.text_secondary
                                                            })
                                                            .child(sc.to_uppercase())
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    this.data.proxy_config.scheme =
                                                                        sc_s.clone();
                                                                    this.persist();
                                                                    cx.notify();
                                                                }),
                                                            )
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
                                                .w(px(72.0))
                                                .flex_shrink_0()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_secondary)
                                                .child("主机与端口"),
                                        )
                                        .child(
                                            div()
                                                .id("proxy-host-input")
                                                .flex_1()
                                                .min_w_0()
                                                .h(px(28.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_input)
                                                .border_1()
                                                .border_color(
                                                    if self.active_field == ActiveField::ProxyHost {
                                                        theme.border_focus
                                                    } else {
                                                        theme.border_subtle
                                                    },
                                                )
                                                .flex()
                                                .items_center()
                                                .cursor_text()
                                                .font_family(FONT_MONO)
                                                .text_size(px(11.5))
                                                .text_color(if pcfg.host.is_empty() {
                                                    theme.text_muted
                                                } else {
                                                    theme.text_primary
                                                })
                                                .whitespace_nowrap()
                                                .truncate()
                                                .child(
                                                    if pcfg.host.is_empty()
                                                        && self.active_field != ActiveField::ProxyHost
                                                    {
                                                        div().child("例如: 10.216.10.50").into_any_element()
                                                    } else {
                                                        self.render_with_caret_el(
                                                            &pcfg.host,
                                                            self.active_field
                                                                == ActiveField::ProxyHost,
                                                            cx,
                                                        )
                                                    },
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.set_active_field(ActiveField::ProxyHost);
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("proxy-port-input")
                                                .w(px(80.0))
                                                .h(px(28.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_input)
                                                .border_1()
                                                .border_color(
                                                    if self.active_field == ActiveField::ProxyPort {
                                                        theme.border_focus
                                                    } else {
                                                        theme.border_subtle
                                                    },
                                                )
                                                .flex()
                                                .items_center()
                                                .cursor_text()
                                                .font_family(FONT_MONO)
                                                .text_size(px(11.5))
                                                .text_color(if pcfg.port.is_empty() {
                                                    theme.text_muted
                                                } else {
                                                    theme.text_primary
                                                })
                                                .child(
                                                    if pcfg.port.is_empty()
                                                        && self.active_field != ActiveField::ProxyPort
                                                    {
                                                        div().child("8080").into_any_element()
                                                    } else {
                                                        self.render_with_caret_el(
                                                            &pcfg.port,
                                                            self.active_field
                                                                == ActiveField::ProxyPort,
                                                            cx,
                                                        )
                                                    },
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.set_active_field(ActiveField::ProxyPort);
                                                        cx.notify();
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
                                                .w(px(72.0))
                                                .flex_shrink_0()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_secondary)
                                                .child("用户名"),
                                        )
                                        .child(
                                            div()
                                                .id("proxy-user-input")
                                                .flex_1()
                                                .min_w_0()
                                                .h(px(28.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_input)
                                                .border_1()
                                                .border_color(
                                                    if self.active_field == ActiveField::ProxyUser {
                                                        theme.border_focus
                                                    } else {
                                                        theme.border_subtle
                                                    },
                                                )
                                                .flex()
                                                .items_center()
                                                .cursor_text()
                                                .font_family(FONT_MONO)
                                                .text_size(px(11.5))
                                                .text_color(if pcfg.username.is_empty() {
                                                    theme.text_muted
                                                } else {
                                                    theme.text_primary
                                                })
                                                .child(
                                                    if pcfg.username.is_empty()
                                                        && self.active_field != ActiveField::ProxyUser
                                                    {
                                                        div().child("可选（无需认证可留空）").into_any_element()
                                                    } else {
                                                        self.render_with_caret_el(
                                                            &pcfg.username,
                                                            self.active_field
                                                                == ActiveField::ProxyUser,
                                                            cx,
                                                        )
                                                    },
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.set_active_field(ActiveField::ProxyUser);
                                                        cx.notify();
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
                                                .w(px(72.0))
                                                .flex_shrink_0()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_secondary)
                                                .child("密码"),
                                        )
                                        .child(
                                            div()
                                                .id("proxy-pass-input")
                                                .flex_1()
                                                .min_w_0()
                                                .h(px(28.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_input)
                                                .border_1()
                                                .border_color(
                                                    if self.active_field == ActiveField::ProxyPass {
                                                        theme.border_focus
                                                    } else {
                                                        theme.border_subtle
                                                    },
                                                )
                                                .flex()
                                                .items_center()
                                                .cursor_text()
                                                .font_family(FONT_MONO)
                                                .text_size(px(11.5))
                                                .text_color(if pcfg.password.is_empty() {
                                                    theme.text_muted
                                                } else {
                                                    theme.text_primary
                                                })
                                                .child(
                                                    if pcfg.password.is_empty()
                                                        && self.active_field != ActiveField::ProxyPass
                                                    {
                                                        div().child("可选").into_any_element()
                                                    } else {
                                                        self.render_with_caret_el(
                                                            &pass_display,
                                                            self.active_field
                                                                == ActiveField::ProxyPass,
                                                            cx,
                                                        )
                                                    },
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.set_active_field(ActiveField::ProxyPass);
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("btn-proxy-pass-eye")
                                                .h(px(28.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_subtle)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_secondary)
                                                .child(if self.proxy_pass_visible {
                                                    "隐藏"
                                                } else {
                                                    "显示"
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.proxy_pass_visible =
                                                            !this.proxy_pass_visible;
                                                        cx.notify();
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
                                                .w(px(72.0))
                                                .flex_shrink_0()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_secondary)
                                                .child("绕过列表"),
                                        )
                                        .child(
                                            div()
                                                .id("proxy-noproxy-input")
                                                .flex_1()
                                                .min_w_0()
                                                .h(px(28.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_input)
                                                .border_1()
                                                .border_color(
                                                    if self.active_field == ActiveField::ProxyNoProxy {
                                                        theme.border_focus
                                                    } else {
                                                        theme.border_subtle
                                                    },
                                                )
                                                .flex()
                                                .items_center()
                                                .cursor_text()
                                                .font_family(FONT_MONO)
                                                .text_size(px(11.5))
                                                .text_color(if pcfg.no_proxy.is_empty() {
                                                    theme.text_muted
                                                } else {
                                                    theme.text_primary
                                                })
                                                .whitespace_nowrap()
                                                .truncate()
                                                .child(
                                                    if pcfg.no_proxy.is_empty()
                                                        && self.active_field
                                                            != ActiveField::ProxyNoProxy
                                                    {
                                                        div().child("localhost,127.0.0.1").into_any_element()
                                                    } else {
                                                        self.render_with_caret_el(
                                                            &pcfg.no_proxy,
                                                            self.active_field
                                                                == ActiveField::ProxyNoProxy,
                                                            cx,
                                                        )
                                                    },
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.set_active_field(
                                                            ActiveField::ProxyNoProxy,
                                                        );
                                                        cx.notify();
                                                    }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .pt(px(4.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id("btn-test-proxy")
                                                .h(px(28.0))
                                                .px(px(11.0))
                                                .rounded(px(6.0))
                                                .bg(theme.accent)
                                                .hover(|s| s.bg(theme.accent_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.accent_fg)
                                                .child("测试代理连通性")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.persist();
                                                        this.test_manual_proxy(cx);
                                                    }),
                                                ),
                                        )
                                        .when_some(self.proxy_test_status.clone(), |d, msg| {
                                            let is_ok = msg.contains("正常");
                                            d.child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(11.0))
                                                    .text_color(if is_ok {
                                                        theme.status_ok
                                                    } else {
                                                        theme.text_secondary
                                                    })
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(msg),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .child("已保存的代理机器方案"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .id("proxy-profile-name")
                                                .flex_1()
                                                .min_w_0()
                                                .h(px(28.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_input)
                                                .border_1()
                                                .border_color(
                                                    if self.active_field == ActiveField::ProxyProfileName {
                                                        theme.border_focus
                                                    } else {
                                                        theme.border_subtle
                                                    },
                                                )
                                                .flex()
                                                .items_center()
                                                .cursor_text()
                                                .text_size(px(11.5))
                                                .text_color(if self.proxy_profile_name.is_empty() {
                                                    theme.text_muted
                                                } else {
                                                    theme.text_primary
                                                })
                                                .child(
                                                    if self.proxy_profile_name.is_empty()
                                                        && self.active_field
                                                            != ActiveField::ProxyProfileName
                                                    {
                                                        div().child("方案名（如：上海跳板机A）...").into_any_element()
                                                    } else {
                                                        self.render_with_caret_el(
                                                            &self.proxy_profile_name,
                                                            self.active_field
                                                                == ActiveField::ProxyProfileName,
                                                            cx,
                                                        )
                                                    },
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.set_active_field(
                                                            ActiveField::ProxyProfileName,
                                                        );
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("btn-save-proxy-profile")
                                                .h(px(28.0))
                                                .px(px(10.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_subtle)
                                                .border_1()
                                                .border_color(theme.border_subtle)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_primary)
                                                .child("保存为方案")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        let name = if this.proxy_profile_name.trim().is_empty() {
                                                            format!(
                                                                "{}:{}",
                                                                this.data.proxy_config.host,
                                                                this.data.proxy_config.port
                                                            )
                                                        } else {
                                                            this.proxy_profile_name.trim().to_string()
                                                        };
                                                        if this.data.proxy_config.host.trim().is_empty() {
                                                            this.show_toast("请先填写代理主机地址", cx);
                                                            return;
                                                        }
                                                        this.data.proxy_profiles.push(ProxyProfile {
                                                            id: new_id(),
                                                            name: name.clone(),
                                                            config: this.data.proxy_config.clone(),
                                                        });
                                                        this.proxy_profile_name.clear();
                                                        this.persist();
                                                        this.show_toast(format!("已保存代理方案: {name}"), cx);
                                                    }),
                                                ),
                                        ),
                                )
                                .children(self.data.proxy_profiles.iter().map(|prof| {
                                    let pid = prof.id.clone();
                                    let cfg = prof.config.clone();
                                    let pname = prof.name.clone();
                                    div()
                                        .px(px(9.0))
                                        .py(px(6.0))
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
                                                .id(SharedString::from(format!("use-prof-{pid}")))
                                                .flex_1()
                                                .min_w_0()
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(theme.text_primary)
                                                        .child(prof.name.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .font_family(FONT_MONO)
                                                        .text_size(px(10.5))
                                                        .text_color(theme.text_muted)
                                                        .whitespace_nowrap()
                                                        .truncate()
                                                        .child(format!(
                                                            "{}://{}:{}",
                                                            prof.config.scheme,
                                                            prof.config.host,
                                                            prof.config.port
                                                        )),
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.data.proxy_config = cfg.clone();
                                                        this.data.proxy_mode = "manual".to_string();
                                                        this.persist();
                                                        this.show_toast(
                                                            format!("已切换到代理方案: {pname}"),
                                                            cx,
                                                        );
                                                    }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("del-prof-{pid}")))
                                                .w(px(18.0))
                                                .h(px(18.0))
                                                .rounded(px(4.0))
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .child(icon_svg("icons/x.svg", px(10.5), theme.text_muted))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.data.proxy_profiles.retain(|p| p.id != pid);
                                                        this.persist();
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                })),
                        )
                    })
                    .into_any_element()
            }

            SettingsTab::Plugins => div()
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
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(format!("已安装协议插件 ({})", self.plugins.len())),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id("btn-install-plugin")
                                        .h(px(24.0))
                                        .px(px(9.0))
                                        .rounded(px(5.0))
                                        .bg(theme.accent)
                                        .hover(|s| s.bg(theme.accent_hover))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.accent_fg)
                                        .child("+ 安装插件")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|_this, _, _, cx| {
                                                cx.stop_propagation();
                                                let rx = cx.prompt_for_paths(
                                                    gpui::PathPromptOptions {
                                                        files: true,
                                                        directories: true,
                                                        multiple: false,
                                                        prompt: Some(
                                                            "选择插件 .zip 压缩包或插件目录".into(),
                                                        ),
                                                    },
                                                );
                                                cx.spawn(async move |this, cx| {
                                                    if let Ok(Ok(Some(paths))) = rx.await
                                                        && let Some(p) = paths.first() {
                                                            let res = install_plugin_from_path(p);
                                                            cx.update(|cx| {
                                                                let _ = this.update(cx, |app, cx| {
                                                                    match res {
                                                                        Ok(label) => {
                                                                            app.plugins = list_plugins();
                                                                            app.show_toast(
                                                                                format!("已安装插件「{label}」"),
                                                                                cx,
                                                                            );
                                                                        }
                                                                        Err(e) => {
                                                                            app.show_toast(e, cx);
                                                                        }
                                                                    }
                                                                    cx.notify();
                                                                });
                                                            });
                                                        }
                                                })
                                                .detach();
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("btn-open-plugins-dir")
                                        .h(px(24.0))
                                        .px(px(8.0))
                                        .rounded(px(5.0))
                                        .bg(theme.bg_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_secondary)
                                        .child("打开插件目录")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                match open_plugins_dir() {
                                                    Ok(_) => this.show_toast("已在系统文件管理器打开插件目录", cx),
                                                    Err(e) => this.show_toast(e, cx),
                                                }
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("btn-reload-plugins")
                                        .h(px(24.0))
                                        .px(px(8.0))
                                        .rounded(px(5.0))
                                        .bg(theme.bg_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_secondary)
                                        .child("重新扫描")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.confirm_uninstall_plugin_id = None;
                                                this.plugins = list_plugins();
                                                this.show_toast(
                                                    format!("已加载 {} 个插件", this.plugins.len()),
                                                    cx,
                                                );
                                            }),
                                        ),
                                ),
                        ),
                )
                .child({
                    let mcp_port = if self.data.mcp_port == 0 {
                        4524
                    } else {
                        self.data.mcp_port
                    };
                    let mcp_on = self.data.mcp_enabled;
                    div()
                        .p(px(14.0))
                        .rounded(px(theme.radius_md + 1.0))
                        .bg(theme.bg_surface)
                        .border_1()
                        .border_color(if mcp_on {
                            theme.accent
                        } else {
                            theme.border_hairline
                        })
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
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.5))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(7.0))
                                                .child(
                                                    div()
                                                        .w(px(7.0))
                                                        .h(px(7.0))
                                                        .rounded_full()
                                                        .bg(if mcp_on {
                                                            theme.status_ok
                                                        } else {
                                                            theme.text_muted
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme.text_primary)
                                                        .child(format!(
                                                            "内置 MCP Server (127.0.0.1:{mcp_port})"
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(1.5))
                                                        .rounded_full()
                                                        .bg(theme.accent_soft)
                                                        .text_size(px(10.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(theme.accent)
                                                        .child("12 个 AI 工具 · Bearer 鉴权"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child("连接 Antigravity / Cursor / Claude / Cline，外部 AI 改动秒级实时同步到 WePost 界面"),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("toggle-mcp-server")
                                        .cursor_pointer()
                                        .child(render_spring_switch(
                                            "sw-mcp-server",
                                            mcp_on,
                                            theme.accent,
                                            theme.border_subtle,
                                            theme.accent_fg,
                                        ))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.toggle_mcp_server(cx);
                                            }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(5.0))
                                .children(
                                    [
                                        "get_last_response 排障",
                                        "update_field_notes 批量字段注释",
                                        "set_request_scripts Rhai 签名/断言",
                                        "upsert_request 文档一键建接口",
                                        "save_watermark_plugin AI 水印插件",
                                        "execute_request 实测接口",
                                    ]
                                    .into_iter()
                                    .map(|cap| {
                                        div()
                                            .px(px(7.0))
                                            .py(px(2.5))
                                            .rounded(px(5.0))
                                            .bg(theme.bg_canvas)
                                            .border_1()
                                            .border_color(theme.border_hairline)
                                            .font_family(FONT_MONO)
                                            .text_size(px(10.0))
                                            .text_color(theme.text_secondary)
                                            .child(cap)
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
                                        .id("btn-copy-mcp-config")
                                        .h(px(28.0))
                                        .px(px(11.0))
                                        .rounded(px(theme.radius_sm))
                                        .bg(theme.accent)
                                        .hover(|s| s.bg(theme.accent_hover))
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.accent_fg)
                                        .child(icon_svg("icons/copy.svg", px(12.0), theme.accent_fg))
                                        .child("复制 MCP 配置 JSON")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                let token = mcp_auth_token();
                                                let cfg = format!(
                                                    "{{\n  \"mcpServers\": {{\n    \"wepost\": {{\n      \"url\": \"http://127.0.0.1:{mcp_port}\",\n      \"headers\": {{\n        \"Authorization\": \"Bearer {token}\"\n      }}\n    }}\n  }}\n}}"
                                                );
                                                cx.write_to_clipboard(ClipboardItem::new_string(cfg));
                                                this.show_toast(
                                                    "已复制 MCP 配置（含本地 Bearer 令牌，可粘贴到 Antigravity / Cursor / Cline）",
                                                    cx,
                                                );
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("btn-copy-mcp-prompt")
                                        .h(px(28.0))
                                        .px(px(11.0))
                                        .rounded(px(theme.radius_sm))
                                        .bg(theme.bg_canvas)
                                        .border_1()
                                        .border_color(theme.border_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .text_size(px(11.5))
                                        .text_color(theme.text_primary)
                                        .child(icon_svg("icons/sparkles.svg", px(12.0), theme.accent))
                                        .child("复制示例 AI 指令")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    "请通过 wepost MCP 读取我当前打开的接口和最近一次响应（get_active_context + get_last_response），帮我批量补全所有 JSON 字段的中文注释（update_field_notes），并编写完整的 Rhai 断言脚本（set_request_scripts）。".to_string(),
                                                ));
                                                this.show_toast("已复制示例 AI 指令，去你的 AI 助手粘贴即可", cx);
                                            }),
                                        ),
                                ),
                        )
                })
                .when(self.plugins.is_empty(), |d| {
                    d.child(
                        div()
                            .p(px(16.0))
                            .rounded(px(8.0))
                            .bg(theme.bg_subtle)
                            .text_size(px(12.0))
                            .text_color(theme.text_muted)
                            .child("暂无已安装插件。如原 Vela 已安装 Java RPC 插件，请点「重新扫描」或前往「数据迁移」一键同步。"),
                    )
                })
                .children(self.plugins.iter().map(|p| {
                    let pid = p.manifest.id.clone();
                    let pid_del = p.manifest.id.clone();
                    let pname_del = p.manifest.name.clone();
                    let pdir_del = p.plugin_dir.clone();
                    let next_enabled = !p.enabled;
                    let is_confirming_del = self
                        .confirm_uninstall_plugin_id
                        .as_deref()
                        .is_some_and(|id| id == pid);
                    div()
                        .p(px(12.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(theme.border_hairline)
                        .bg(theme.bg_window)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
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
                                                .px(px(6.0))
                                                .py(px(1.5))
                                                .rounded(px(4.0))
                                                .bg(method_tint_bg(theme, "PLUGIN"))
                                                .font_family(FONT_MONO)
                                                .text_size(px(10.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(theme.badge_plugin)
                                                .child(
                                                    p.manifest
                                                        .protocol_badge
                                                        .clone()
                                                        .unwrap_or_else(|| "PLUGIN".into()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text_primary)
                                                .child(format!(
                                                    "{} v{}",
                                                    p.manifest.name, p.manifest.version
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "toggle-plg-{pid}"
                                                )))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(if p.enabled {
                                                            theme.accent
                                                        } else {
                                                            theme.text_muted
                                                        })
                                                        .child(if p.enabled {
                                                            "已启用"
                                                        } else {
                                                            "已禁用"
                                                        }),
                                                )
                                                .child(render_spring_switch(
                                                    SharedString::from(format!("sw-plg-{pid}")),
                                                    p.enabled,
                                                    theme.accent,
                                                    theme.border_subtle,
                                                    theme.accent_fg,
                                                ))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        let _ = toggle_plugin_enabled(
                                                            &pid,
                                                            next_enabled,
                                                        );
                                                        this.plugins = list_plugins();
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "del-plg-{pid_del}"
                                                )))
                                                .h(px(22.0))
                                                .px(px(6.0))
                                                .rounded(px(5.0))
                                                .bg(if is_confirming_del {
                                                    theme.status_err
                                                } else {
                                                    theme.bg_subtle
                                                })
                                                .hover(|s| {
                                                    if is_confirming_del {
                                                        s.opacity(0.9)
                                                    } else {
                                                        s.bg(theme.bg_hover)
                                                    }
                                                })
                                                .flex()
                                                .items_center()
                                                .gap(px(3.0))
                                                .cursor_pointer()
                                                .text_size(px(10.5))
                                                .text_color(if is_confirming_del {
                                                    theme.accent_fg
                                                } else {
                                                    theme.status_err
                                                })
                                                .whitespace_nowrap()
                                                .child(if is_confirming_del {
                                                    "确认卸载?"
                                                } else {
                                                    "卸载"
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        if this
                                                            .confirm_uninstall_plugin_id
                                                            .as_deref()
                                                            == Some(pid_del.as_str())
                                                        {
                                                            this.confirm_uninstall_plugin_id = None;
                                                            match uninstall_plugin(
                                                                &pid_del, &pdir_del,
                                                            ) {
                                                                Ok(_) => {
                                                                    this.plugins = list_plugins();
                                                                    this.show_toast(
                                                                        format!(
                                                                            "已卸载插件「{pname_del}」"
                                                                        ),
                                                                        cx,
                                                                    );
                                                                }
                                                                Err(e) => {
                                                                    this.show_toast(e, cx);
                                                                }
                                                            }
                                                        } else {
                                                            this.confirm_uninstall_plugin_id =
                                                                Some(pid_del.clone());
                                                            cx.notify();
                                                        }
                                                    }),
                                                ),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(theme.text_secondary)
                                .child(p.manifest.description.clone()),
                        )
                        .child(
                            div()
                                .font_family(FONT_MONO)
                                .text_size(px(10.5))
                                .text_color(theme.text_muted)
                                .whitespace_nowrap()
                                .truncate()
                                .child(format!("目录: {}", p.plugin_dir.display())),
                        )
                        .when(!p.manifest.config_fields.is_empty(), |d| {
                            let pid_cfg = p.manifest.id.clone();
                            d.child(
                                div()
                                    .mt(px(4.0))
                                    .pt(px(6.0))
                                    .border_t_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .children(p.manifest.config_fields.iter().map(|cf| {
                                        let field = ActiveField::PluginConfig(
                                            pid_cfg.clone(),
                                            cf.key.clone(),
                                        );
                                        let focused = self.active_field == field;
                                        let val = p
                                            .config
                                            .get(&cf.key)
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("")
                                            .to_string();
                                        let placeholder = cf
                                            .placeholder
                                            .clone()
                                            .unwrap_or_else(|| format!("输入 {}", cf.label));
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .w(px(110.0))
                                                    .flex_shrink_0()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_secondary)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(cf.label.clone()),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "pcfg-{}-{}",
                                                        pid_cfg, cf.key
                                                    )))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .h(px(26.0))
                                                    .px(px(7.0))
                                                    .rounded(px(5.0))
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
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(11.0))
                                                    .text_color(if val.is_empty() && !focused {
                                                        theme.text_muted
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(if val.is_empty() && !focused {
                                                        div().child(placeholder).into_any_element()
                                                    } else {
                                                        self.render_with_caret_el(&val, focused, cx)
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.set_active_field(field.clone());
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                    })),
                            )
                        })
                }))
                .into_any_element(),

            SettingsTab::Migration => {
                let latest_backup = list_backups().into_iter().next();
                let trash_count = self.data.trash.len();
                let cookie_count = self.data.cookies.len();
                let format_badges = [
                    "Postman v2.1",
                    "Apifox",
                    "Bruno (.bru / JSON)",
                    "OpenAPI 3.x",
                    "Swagger 2.0",
                    "Insomnia v4",
                    "cURL",
                    "WePost",
                ];

                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    // Card 1: Unified Drag & Drop + File/Clipboard Import (Postman / Apifox / Bruno pattern)
                    .child(
                        div()
                            .rounded(px(theme.radius_md + 1.0))
                            .bg(theme.bg_surface)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .flex_col()
                            // Unified Dropzone
                            .child(
                                div()
                                    .p(px(14.0))
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .child(
                                        div()
                                            .id("migration-dropzone")
                                            .w_full()
                                            .px(px(16.0))
                                            .py(px(18.0))
                                            .rounded(px(theme.radius_md))
                                            .bg(theme.bg_canvas)
                                            .border_1()
                                            .border_dashed()
                                            .border_color(theme.border_subtle)
                                            .hover(|s| {
                                                s.border_color(theme.accent).bg(theme.bg_hover)
                                            })
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap(px(10.0))
                                            .on_drop(cx.listener(
                                                |this, paths: &ExternalPaths, _, cx| {
                                                    let mut total_reqs = 0usize;
                                                    let mut last_kind = "";
                                                    let mut last_err: Option<String> = None;
                                                    for p in paths.paths() {
                                                        match import_from_path(p) {
                                                            Ok((nodes, kind)) => {
                                                                total_reqs += nodes
                                                                    .iter()
                                                                    .filter(|n| n.is_request())
                                                                    .count();
                                                                last_kind = kind;
                                                                this.insert_imported_nodes(
                                                                    nodes, kind, cx,
                                                                );
                                                            }
                                                            Err(e) => last_err = Some(e),
                                                        }
                                                    }
                                                    if total_reqs > 0 && paths.paths().len() > 1 {
                                                        this.show_toast(
                                                            format!(
                                                                "已从 {last_kind} 等文件批量导入 {total_reqs} 个接口"
                                                            ),
                                                            cx,
                                                        );
                                                    } else if total_reqs == 0
                                                        && let Some(e) = last_err
                                                    {
                                                        this.show_toast(e, cx);
                                                    }
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .w(px(36.0))
                                                    .h(px(36.0))
                                                    .rounded(px(10.0))
                                                    .bg(theme.accent_soft)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(icon_svg(
                                                        "icons/download.svg",
                                                        px(17.0),
                                                        theme.accent,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .items_center()
                                                    .gap(px(3.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(theme.text_primary)
                                                            .child(tr(
                                                                lang,
                                                                "拖入文件 / 目录到此，或点击导入",
                                                                "Drop files or folders here, or choose to import",
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(theme.text_muted)
                                                            .child(tr(
                                                                lang,
                                                                "自动识别格式，无需手动区分来源，导入当前工作区且不覆盖已有接口",
                                                                "Auto-detects format safely without overwriting existing requests",
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .id("btn-mig-choose-file")
                                                            .h(px(30.0))
                                                            .px(px(14.0))
                                                            .rounded(px(theme.radius_sm))
                                                            .bg(theme.accent)
                                                            .hover(|s| s.bg(theme.accent_hover))
                                                            .shadow(shadow_accent(theme))
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(6.0))
                                                            .cursor_pointer()
                                                            .text_size(px(12.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(theme.accent_fg)
                                                            .child(icon_svg(
                                                                "icons/folder-open.svg",
                                                                px(13.0),
                                                                theme.accent_fg,
                                                            ))
                                                            .child(tr(
                                                                lang,
                                                                "选择文件或目录…",
                                                                "Choose File / Folder…",
                                                            ))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(|this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    this.prompt_import_file_or_dir(
                                                                        "选择 Postman / Apifox / Bruno / OpenAPI / Insomnia / WePost 文件或目录",
                                                                        true,
                                                                        true,
                                                                        cx,
                                                                    );
                                                                }),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("btn-mig-paste-clip")
                                                            .h(px(30.0))
                                                            .px(px(12.0))
                                                            .rounded(px(theme.radius_sm))
                                                            .bg(theme.bg_surface)
                                                            .border_1()
                                                            .border_color(theme.border_subtle)
                                                            .hover(|s| s.bg(theme.bg_hover))
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(6.0))
                                                            .cursor_pointer()
                                                            .text_size(px(12.0))
                                                            .text_color(theme.text_primary)
                                                            .child(icon_svg(
                                                                "icons/clipboard.svg",
                                                                px(12.5),
                                                                theme.text_secondary,
                                                            ))
                                                            .child(tr(
                                                                lang,
                                                                "从剪贴板导入",
                                                                "Import from Clipboard",
                                                            ))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(|this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    this.import_postman_or_openapi_from_clipboard(cx);
                                                                }),
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .pt(px(2.0))
                                                    .flex()
                                                    .flex_wrap()
                                                    .justify_center()
                                                    .gap(px(5.0))
                                                    .children(format_badges.into_iter().map(
                                                        |fmt_tag| {
                                                            div()
                                                                .px(px(7.0))
                                                                .py(px(2.0))
                                                                .rounded(px(4.0))
                                                                .bg(theme.bg_subtle)
                                                                .text_size(px(10.0))
                                                                .text_color(theme.text_muted)
                                                                .child(fmt_tag)
                                                        },
                                                    )),
                                            ),
                                    ),
                            )
                            // Secondary Row 1: Git Directory Import
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(11.0))
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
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
                                                    .child("导入 Git 协作目录"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child("从团队 Git 仓库导出的 WePost 目录同步集合"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-import-git-dir")
                                            .h(px(28.0))
                                            .px(px(11.0))
                                            .flex_shrink_0()
                                            .rounded(px(theme.radius_sm))
                                            .bg(theme.bg_canvas)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("选择目录…")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.prompt_import_git_dir(cx);
                                                }),
                                            ),
                                    ),
                            )
                            // Secondary Row 2: Legacy Vela / WePost v0.1 Migration
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(11.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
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
                                                    .child("从原 Vela / WePost v0.1 迁移"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child("自动读取本机旧版工作区、环境变量与插件（不改动原数据）"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("settings-import-vela")
                                            .h(px(28.0))
                                            .px(px(11.0))
                                            .flex_shrink_0()
                                            .rounded(px(theme.radius_sm))
                                            .bg(theme.bg_canvas)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("一键迁移")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.import_legacy_data(cx);
                                                }),
                                            ),
                                    ),
                            ),
                    )
                    // Card 2: Export Workspace (Full-Width macOS Settings Rows + Native Save As Dialog)
                    .child(
                        div()
                            .rounded(px(theme.radius_md + 1.0))
                            .bg(theme.bg_surface)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child(tr(lang, "导出当前工作区", "Export Workspace")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(theme.text_muted)
                                            .child("也可在左侧集合/文件夹上右键单独导出"),
                                    ),
                            )
                            .children(
                                [
                                    (
                                        "btn-export-postman",
                                        "postman",
                                        "Postman Collection v2.1",
                                        "通用标准格式，兼容 Postman / Apifox / Hoppscotch",
                                        "icons/upload.svg",
                                        "导出 .json",
                                    ),
                                    (
                                        "btn-export-openapi",
                                        "openapi",
                                        "OpenAPI 3.0 规范",
                                        "标准 Swagger / OpenAPI 文档，便于联调与代码生成",
                                        "icons/code.svg",
                                        "导出 .json",
                                    ),
                                    (
                                        "btn-export-md",
                                        "markdown",
                                        "Markdown 接口文档",
                                        "清晰易读的 API 文档，支持飞书 / Notion / GitHub",
                                        "icons/file-text.svg",
                                        "导出 .md",
                                    ),
                                    (
                                        "btn-export-wepost",
                                        "wepost",
                                        "WePost 原生完整备份",
                                        "无损保留 JRPC / gRPC / 脚本 / 响应字段备注",
                                        "icons/save.svg",
                                        "导出 .json",
                                    ),
                                ]
                                .into_iter()
                                .map(|(id, fmt, title, desc, icon, btn_lbl)| {
                                    div()
                                        .px(px(14.0))
                                        .py(px(10.0))
                                        .border_b_1()
                                        .border_color(theme.border_hairline)
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(12.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(10.0))
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .w(px(28.0))
                                                        .h(px(28.0))
                                                        .flex_shrink_0()
                                                        .rounded(px(7.0))
                                                        .bg(theme.bg_subtle)
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(icon_svg(icon, px(13.0), theme.accent)),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(1.5))
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .text_size(px(12.0))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(theme.text_primary)
                                                                .child(title),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(10.5))
                                                                .text_color(theme.text_muted)
                                                                .child(desc),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id(id)
                                                .h(px(28.0))
                                                .px(px(11.0))
                                                .flex_shrink_0()
                                                .rounded(px(theme.radius_sm))
                                                .bg(theme.bg_canvas)
                                                .border_1()
                                                .border_color(theme.border_subtle)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_primary)
                                                .child(btn_lbl)
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.export_workspace_format(fmt, cx);
                                                    }),
                                                ),
                                        )
                                }),
                            )
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .w(px(28.0))
                                                    .h(px(28.0))
                                                    .flex_shrink_0()
                                                    .rounded(px(7.0))
                                                    .bg(theme.bg_subtle)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(icon_svg(
                                                        "icons/folder.svg",
                                                        px(13.0),
                                                        theme.text_secondary,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(1.5))
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(theme.text_primary)
                                                            .child("Git 友好型目录"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(theme.text_muted)
                                                            .child("按接口拆分独立 JSON 文件，适合团队 Git Diff 协作"),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-export-git-dir")
                                            .h(px(28.0))
                                            .px(px(11.0))
                                            .flex_shrink_0()
                                            .rounded(px(theme.radius_sm))
                                            .bg(theme.bg_canvas)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("导出目录")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.export_git_folder(cx);
                                                }),
                                            ),
                                    ),
                            ),
                    )
                    // Card 3: Backups, Trash & Diagnostics (Full-Width macOS Settings Rows)
                    .child(
                        div()
                            .rounded(px(theme.radius_md + 1.0))
                            .bg(theme.bg_surface)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .flex_col()
                            .when_some(latest_backup, |d, (bname, bpath)| {
                                d.child(
                                    div()
                                        .px(px(14.0))
                                        .py(px(10.0))
                                        .border_b_1()
                                        .border_color(theme.border_hairline)
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(12.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(1.5))
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(theme.text_primary)
                                                        .child("自动快照备份"),
                                                )
                                                .child(
                                                    div()
                                                        .font_family(FONT_MONO)
                                                        .text_size(px(10.5))
                                                        .text_color(theme.text_muted)
                                                        .child(format!("最新快照：{bname}")),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("btn-restore-latest-backup")
                                                .h(px(28.0))
                                                .px(px(11.0))
                                                .flex_shrink_0()
                                                .rounded(px(theme.radius_sm))
                                                .bg(theme.bg_canvas)
                                                .border_1()
                                                .border_color(theme.border_subtle)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_primary)
                                                .child("恢复快照")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        match restore_backup(&bpath) {
                                                            Ok(restored) => {
                                                                this.data = restored;
                                                                this.show_toast("已从自动备份快照恢复", cx);
                                                            }
                                                            Err(e) => this.show_toast(e, cx),
                                                        }
                                                    }),
                                                ),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(1.5))
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child("回收站管理"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_muted)
                                                    .child(format!("当前保留 {trash_count} 项已删除的集合或接口")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .flex_shrink_0()
                                            .when(trash_count > 0, |d| {
                                                d.child(
                                                    div()
                                                        .id("btn-restore-trash")
                                                        .h(px(28.0))
                                                        .px(px(10.0))
                                                        .rounded(px(theme.radius_sm))
                                                        .bg(theme.accent_soft)
                                                        .hover(|s| s.bg(theme.bg_hover))
                                                        .flex()
                                                        .items_center()
                                                        .cursor_pointer()
                                                        .text_size(px(11.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(theme.accent)
                                                        .child("一键还原")
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(|this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                let items: Vec<TreeNode> =
                                                                    std::mem::take(&mut this.data.trash);
                                                                let n = items.len();
                                                                if let Some(ws) = this.active_workspace_mut() {
                                                                    ws.nodes.extend(items);
                                                                }
                                                                this.persist();
                                                                this.show_toast(
                                                                    format!("已从回收站还原 {n} 项"),
                                                                    cx,
                                                                );
                                                            }),
                                                        ),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id("btn-open-trash")
                                                    .h(px(28.0))
                                                    .px(px(10.0))
                                                    .rounded(px(theme.radius_sm))
                                                    .bg(theme.bg_canvas)
                                                    .border_1()
                                                    .border_color(theme.border_subtle)
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .text_size(px(11.5))
                                                    .text_color(theme.text_primary)
                                                    .child("打开回收站")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.trash_modal_open = true;
                                                            cx.notify();
                                                        }),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(1.5))
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child("敏感信息安全体检"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_muted)
                                                    .child("扫描当前工作区是否硬编码了 Token、密码或 API Key"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-secret-scan")
                                            .h(px(28.0))
                                            .px(px(11.0))
                                            .flex_shrink_0()
                                            .rounded(px(theme.radius_sm))
                                            .bg(theme.accent_soft)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.accent)
                                            .child(icon_svg("icons/shield.svg", px(12.0), theme.accent))
                                            .child("开始体检")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    if let Some(ws) = this.active_workspace() {
                                                        let hits = security::scan_workspace_secrets(ws);
                                                        if hits.is_empty() {
                                                            this.show_toast(
                                                                "安全体检通过：未发现硬编码 Token / 密码 / API Key",
                                                                cx,
                                                            );
                                                        } else {
                                                            let first = &hits[0];
                                                            this.show_toast(
                                                                format!(
                                                                    "⚠️ 发现 {} 处敏感信息（如「{}」的 {}），建议改用 {{{{变量}}}}",
                                                                    hits.len(),
                                                                    first.req_name,
                                                                    first.kind
                                                                ),
                                                                cx,
                                                            );
                                                        }
                                                    }
                                                }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(1.5))
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child("环境自检 & Cookie Jar"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_muted)
                                                    .child(format!("检查本地存储与插件健康状态 · 当前存储 {cookie_count} 条 Cookie")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .id("btn-doctor-check")
                                                    .h(px(28.0))
                                                    .px(px(10.0))
                                                    .rounded(px(theme.radius_sm))
                                                    .bg(theme.bg_canvas)
                                                    .border_1()
                                                    .border_color(theme.border_subtle)
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .text_size(px(11.5))
                                                    .text_color(theme.text_primary)
                                                    .child("环境自检")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            let report = security::run_doctor_check(
                                                                &storage::app_data_dir(),
                                                                this.plugins.len(),
                                                            );
                                                            this.show_toast(report, cx);
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("btn-clear-cookies")
                                                    .h(px(28.0))
                                                    .px(px(10.0))
                                                    .rounded(px(theme.radius_sm))
                                                    .bg(theme.bg_canvas)
                                                    .border_1()
                                                    .border_color(theme.border_subtle)
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .text_size(px(11.5))
                                                    .text_color(theme.text_secondary)
                                                    .child("清空 Cookie")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.data.cookies.clear();
                                                            this.persist();
                                                            this.show_toast("已清空全局 Cookie Jar", cx);
                                                        }),
                                                    ),
                                            ),
                                    ),
                            ),
                    )
                    .into_any_element()
            }

            SettingsTab::About => div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .p(px(14.0))
                        .rounded(px(10.0))
                        .bg(theme.bg_window)
                        .border_1()
                        .border_color(theme.border_hairline)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.text_primary)
                                        .child(format!("WePost v{}", env!("CARGO_PKG_VERSION"))),
                                )
                                .child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(2.0))
                                        .rounded_full()
                                        .bg(theme.accent_soft)
                                        .font_family(FONT_MONO)
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.accent)
                                        .child("Pure Rust · GPUI 0.3"),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_secondary)
                                .child("原生 GPU 加速、100% 本地优先、零云端绑架的企业级 API 客户端。"),
                        )
                        .child(
                            div()
                                .font_family(FONT_MONO)
                                .text_size(px(11.0))
                                .text_color(theme.text_muted)
                                .child("Repository: https://github.com/MikoYeah/WePost"),
                        )
                        .child(
                            div()
                                .font_family(FONT_MONO)
                                .text_size(px(11.0))
                                .text_color(theme.text_muted)
                                .child("License: GPL-3.0-only · © WePost Contributors"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("btn-check-updates")
                                .h(px(32.0))
                                .px(px(14.0))
                                .rounded(px(theme.radius_sm))
                                .bg(theme.accent)
                                .hover(|s| s.bg(theme.accent_hover))
                                .shadow(shadow_accent(theme))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.accent_fg)
                                .child(tr(lang, "检查更新", "Check for Updates"))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.update_modal_open = true;
                                        if !this.update_downloading && !this.update_installing {
                                            this.check_for_updates(cx);
                                        } else {
                                            cx.notify();
                                        }
                                    }),
                                ),
                        )
                        .when_some(self.update_available.clone(), |d, info| {
                            let downloading = self.update_downloading;
                            let btn_label = if downloading {
                                if let Some((ref dl, ref tot)) = self.update_progress {
                                    let d = dl.load(std::sync::atomic::Ordering::Relaxed);
                                    let t = tot.load(std::sync::atomic::Ordering::Relaxed);
                                    if t > 0 {
                                        format!("下载中 {}%", ((d as f64 / t as f64) * 100.0).min(100.0) as u32)
                                    } else {
                                        "下载中...".to_string()
                                    }
                                } else {
                                    "下载中...".to_string()
                                }
                            } else {
                                format!("{} ({})", tr(lang, "一键更新并重启", "Update & Relaunch"), info.tag)
                            };
                            d.child(
                                div()
                                    .id("btn-install-update")
                                    .h(px(32.0))
                                    .px(px(14.0))
                                    .rounded(px(theme.radius_sm))
                                    .bg(theme.status_ok)
                                    .hover(|s| s.opacity(0.9))
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(gpui::white())
                                    .child(btn_label)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.update_modal_open = true;
                                            this.download_and_install_update(cx);
                                        }),
                                    ),
                            )
                        }),
                )
                .when(self.update_downloading, |d| {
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
                    let ratio = if tot_val > 0 {
                        (dl_val as f32 / tot_val as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let pct = (ratio * 100.0).round() as u32;
                    let size_text = if tot_val > 0 {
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
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_primary)
                                            .child(format!("正在下载 {fname}")),
                                    )
                                    .child(
                                        div()
                                            .font_family(FONT_MONO)
                                            .text_size(px(11.0))
                                            .text_color(theme.accent)
                                            .child(size_text),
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
                                            .w(gpui::relative(ratio.max(0.02))),
                                    ),
                            ),
                    )
                })
                .when_some(
                    if self.update_downloading {
                        None
                    } else {
                        self.update_status.clone()
                    },
                    |d, status| {
                    d.child(
                        div()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(theme.bg_subtle)
                            .text_size(px(11.5))
                            .text_color(theme.text_secondary)
                            .child(status),
                    )
                })
                .into_any_element(),
        };

        let (page_title, page_subtitle) = match self.settings_tab {
            SettingsTab::General => (
                tr(lang, "外观", "Appearance"),
                tr(
                    lang,
                    "自定义明暗模式、多语言界面与配色预设",
                    "Customize theme mode, display language, and visual presets",
                ),
            ),
            SettingsTab::Watermark => (
                tr(lang, "水印", "Watermark"),
                tr(
                    lang,
                    "编辑安全水印文案、杂志级艺术字体或自定义 AI SVG 插件",
                    "Configure editorial watermarks, typography, or custom AI SVG plugins",
                ),
            ),
            SettingsTab::Network => (
                tr(lang, "网络", "Network"),
                tr(
                    lang,
                    "配置代理服务器、请求超时与 TLS 证书安全校验",
                    "Configure HTTP/SOCKS5 proxies, timeouts, and TLS verification",
                ),
            ),
            SettingsTab::Plugins => (
                tr(lang, "插件", "Plugins"),
                tr(
                    lang,
                    "管理本地私有协议插件（JRPC 等）与内置 MCP 服务",
                    "Manage protocol plugins (JRPC) and built-in MCP server",
                ),
            ),
            SettingsTab::Migration => (
                tr(lang, "数据迁移", "Data & Export"),
                tr(
                    lang,
                    "导入导出 Postman / OpenAPI / Git 目录与快照备份恢复",
                    "Import/export collections, Git sync, and backup snapshots",
                ),
            ),
            SettingsTab::About => (
                tr(lang, "关于", "About"),
                tr(
                    lang,
                    "查看 WePost 版本信息并检查软件更新",
                    "View WePost version details and check for software updates",
                ),
            ),
        };

        let (ax, ay, aw) = self.settings_dd_anchor.get();
        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();
        let modal_inner_r = theme.radius_lg + 1.0;

        div()
            .id("settings-backdrop")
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
                    if this.wm_open_dropdown.is_some() || this.lang_dropdown_open {
                        this.wm_open_dropdown = None;
                        this.lang_dropdown_open = false;
                        cx.notify();
                    } else {
                        this.close_settings();
                        cx.notify();
                    }
                }),
            )
            .child(animate_modal_card(
                "anim-settings-card",
                div()
                    .id("settings-card")
                    .w(px(840.0))
                    .max_w(gpui::relative(0.94))
                    .h(px(620.0))
                    .max_h(gpui::relative(0.90))
                    .rounded(px(theme.radius_lg + 2.0))
                    .bg(theme.bg_canvas)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            if this.wm_open_dropdown.is_some() || this.lang_dropdown_open {
                                this.wm_open_dropdown = None;
                                this.lang_dropdown_open = false;
                                cx.notify();
                            }
                        }),
                    )
                    // Left Sidebar Navigation (macOS System Settings × Linear aesthetic)
                    .child(
                        div()
                            .w(px(196.0))
                            .flex_shrink_0()
                            .rounded_l(px(modal_inner_r))
                            .bg(theme.bg_sidebar)
                            .border_r_1()
                            .border_color(theme.border_hairline)
                            .p(px(12.0))
                            .flex()
                            .flex_col()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .px(px(10.0))
                                            .pt(px(4.0))
                                            .pb(px(10.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(icon_svg(
                                                "icons/settings.svg",
                                                px(15.0),
                                                theme.accent,
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(13.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_primary)
                                                    .child(tr(lang, "偏好设置", "Preferences")),
                                            ),
                                    )
                                    .children(nav_items.into_iter().map(|(tab, label, icon)| {
                                        let active = self.settings_tab == tab;
                                        let show_fluent_pill = active
                                            && (self.data.theme_preset == "fluent"
                                                || cfg!(target_os = "windows"));
                                        div()
                                            .id(SharedString::from(format!("stab-{tab:?}")))
                                            .relative()
                                            .h(px(34.0))
                                            .px(px(10.0))
                                            .rounded(px(theme.radius_sm + 1.0))
                                            .bg(if active {
                                                theme.bg_surface
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .border_1()
                                            .border_color(if active {
                                                theme.border_hairline
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .when(active, |d| d.shadow(shadow_sm(theme)))
                                            .when(!active, |d| d.hover(|s| s.bg(theme.bg_hover)))
                                            .flex()
                                            .items_center()
                                            .gap(px(9.0))
                                            .cursor_pointer()
                                            .text_size(px(12.5))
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
                                            .when(show_fluent_pill, |d| {
                                                d.child(
                                                    div()
                                                        .absolute()
                                                        .left(px(0.0))
                                                        .top(px(8.0))
                                                        .bottom(px(8.0))
                                                        .w(px(3.0))
                                                        .rounded_full()
                                                        .bg(theme.accent),
                                                )
                                            })
                                            .child(icon_svg(
                                                icon,
                                                px(14.0),
                                                if active {
                                                    theme.accent
                                                } else {
                                                    theme.text_muted
                                                },
                                            ))
                                            .child(label)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.settings_tab = tab;
                                                    this.wm_open_dropdown = None;
                                                    this.lang_dropdown_open = false;
                                                    if tab == SettingsTab::Plugins {
                                                        this.plugins = list_plugins();
                                                    }
                                                    cx.notify();
                                                }),
                                            )
                                    })),
                            )
                            .child(
                                div()
                                    .id("btn-sidebar-check-update")
                                    .px(px(10.0))
                                    .py(px(8.0))
                                    .rounded(px(theme.radius_sm + 1.0))
                                    .bg(theme.bg_subtle)
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .font_family(FONT_MONO)
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_secondary)
                                            .child(format!(
                                                "WePost v{}",
                                                env!("CARGO_PKG_VERSION")
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(theme.accent)
                                            .child(tr(lang, "检查更新", "Update")),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.update_modal_open = true;
                                            if !this.update_downloading && !this.update_installing {
                                                this.check_for_updates(cx);
                                            } else {
                                                cx.notify();
                                            }
                                        }),
                                    ),
                            ),
                    )
                    // Right Content Column with crisp Page Header
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .px(px(22.0))
                                    .py(px(14.0))
                                    .flex_shrink_0()
                                    .rounded_tr(px(modal_inner_r))
                                    .bg(theme.bg_surface)
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(15.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_primary)
                                                    .child(page_title),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(theme.text_muted)
                                                    .child(page_subtitle),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-close-settings")
                                            .w(px(28.0))
                                            .h(px(28.0))
                                            .rounded(px(theme.radius_sm))
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .child(icon_svg(
                                                "icons/x.svg",
                                                px(14.0),
                                                theme.text_muted,
                                            ))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.close_settings();
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("settings-right-scroll")
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .px(px(22.0))
                                    .py(px(18.0))
                                    .overflow_y_scroll()
                                    .child(right_content),
                            ),
                    ),
            ))
            // Floating Popover: Language Dropdown (occluded overlay, zero layout shift)
            .when(self.lang_dropdown_open && aw > 1.0, |d| {
                let cur_norm = normalize_lang_code(lang);
                let pop_w = 228.0_f32.max(aw);
                let est_h = (SUPPORTED_LOCALES.len() as f32 * 36.0 + 12.0).min(320.0);
                let left = (ax + aw - pop_w)
                    .max(16.0)
                    .min((vp_w - pop_w - 16.0).max(16.0));
                let top = if ay + 4.0 + est_h > vp_h - 16.0 {
                    (ay - 30.0 - est_h - 4.0).max(16.0)
                } else {
                    ay + 4.0
                };
                d.child(
                    div()
                        .id("settings-lang-floating-dd")
                        .occlude()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(animate_popover(
                            "anim-settings-lang-dd",
                            div()
                                .id("settings-lang-dd-scroll")
                                .w(px(pop_w))
                                .max_h(px(320.0))
                                .p(px(5.0))
                                .rounded(px(theme.radius_md))
                                .bg(theme.bg_elevated)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .shadow(shadow_popover(theme))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .overflow_y_scroll()
                                .children(SUPPORTED_LOCALES.iter().map(
                                    |(code, native_name, en_hint)| {
                                        let sel = cur_norm == *code;
                                        let code_s = (*code).to_string();
                                        div()
                                            .id(SharedString::from(format!("lang-opt-{code}")))
                                            .h(px(34.0))
                                            .px(px(10.0))
                                            .rounded(px(theme.radius_sm))
                                            .bg(if sel {
                                                theme.accent_soft
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .when(!sel, |x| x.hover(|s| s.bg(theme.bg_hover)))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .cursor_pointer()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .font_weight(if sel {
                                                                FontWeight::SEMIBOLD
                                                            } else {
                                                                FontWeight::MEDIUM
                                                            })
                                                            .text_color(if sel {
                                                                theme.accent
                                                            } else {
                                                                theme.text_primary
                                                            })
                                                            .child(*native_name),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(10.0))
                                                            .text_color(theme.text_muted)
                                                            .child(*en_hint),
                                                    ),
                                            )
                                            .when(sel, |x| {
                                                x.child(icon_svg(
                                                    "icons/check.svg",
                                                    px(12.0),
                                                    theme.accent,
                                                ))
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.data.language = code_s.clone();
                                                    this.lang_dropdown_open = false;
                                                    this.refresh_native_menus(cx);
                                                    this.persist();
                                                    this.show_toast("已切换界面语言", cx);
                                                    cx.notify();
                                                }),
                                            )
                                    },
                                )),
                        )),
                )
            })
            // Floating Popover: Watermark Dropdowns (occluded overlay, zero layout shift)
            .when_some(self.wm_open_dropdown.filter(|_| aw > 1.0), |d, dd_key| {
                let (options, current_val) = self.wm_dropdown_options(dd_key);
                let pop_w = aw.max(180.0);
                let est_h = (options.len() as f32 * 30.0 + 10.0).min(260.0);
                let left = ax.max(16.0).min((vp_w - pop_w - 16.0).max(16.0));
                let top = if ay + 4.0 + est_h > vp_h - 16.0 {
                    (ay - 32.0 - est_h - 4.0).max(16.0)
                } else {
                    ay + 4.0
                };
                d.child(
                    div()
                        .id("settings-wm-floating-dd")
                        .occlude()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(animate_popover(
                            SharedString::from(format!("anim-settings-wm-dd-{dd_key}")),
                            div()
                                .id(SharedString::from(format!(
                                    "settings-wm-dd-scroll-{dd_key}"
                                )))
                                .w(px(pop_w))
                                .max_h(px(260.0))
                                .p(px(4.0))
                                .rounded(px(theme.radius_md))
                                .bg(theme.bg_elevated)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .shadow(shadow_popover(theme))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .overflow_y_scroll()
                                .children(options.into_iter().map(|(val_key, opt_lbl)| {
                                    let sel = current_val == val_key;
                                    div()
                                        .id(SharedString::from(format!("wm-dd-{dd_key}-{val_key}")))
                                        .h(px(28.0))
                                        .px(px(9.0))
                                        .rounded(px(5.0))
                                        .bg(if sel {
                                            theme.accent_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .when(!sel, |x| x.hover(|s| s.bg(theme.bg_hover)))
                                        .flex()
                                        .items_center()
                                        .justify_between()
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
                                            theme.text_primary
                                        })
                                        .child(opt_lbl)
                                        .when(sel, |x| {
                                            x.child(icon_svg(
                                                "icons/check.svg",
                                                px(11.5),
                                                theme.accent,
                                            ))
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.apply_wm_dropdown_choice(dd_key, val_key);
                                                this.wm_open_dropdown = None;
                                                cx.notify();
                                            }),
                                        )
                                })),
                        )),
                )
            })
    }
}

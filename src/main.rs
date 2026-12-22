#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod curl_import;
mod flow_runner;
mod highlight;
mod http_engine;
mod i18n;
mod icons;
mod ime;
mod importers;
mod json_tree;
mod markdown;
mod mcp_server;
mod mock_server;
mod model;
mod motion;
mod plugins;
mod script_engine;
mod storage;
mod theme;
mod toolbox;
mod wsdl;

use curl_import::{parse_curl_to_node, rebuild_url_with_params, split_url_query};
use flow_runner::{execute_flow, FlowStep, FlowStepResult};
use gpui::{
    canvas, div, point, prelude::*, px, size, uniform_list, AnimationExt, App, Bounds, BoxShadow,
    ClipboardItem, Context, EntityInputHandler, FocusHandle, FontWeight, KeyDownEvent, Menu,
    MenuItem, MouseButton, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, Render, ScrollHandle,
    SharedString, SpringAnimation, TitlebarOptions, TouchPhase, UTF16Selection, Window,
    WindowAppearance, WindowBounds, WindowOptions,
};
use gpui_platform::application;
use highlight::{
    detect_body_lang, extract_json_fields, extract_json_key, render_highlighted_line,
    render_highlighted_line_with_cursor, word_bounds_at, x_to_char_col_sized,
};
use http_engine::{
    build_curl_command, check_latest_release, execute_request, execute_request_with_options,
    extract_set_cookies, format_bytes, run_load_benchmark, test_proxy_connection, BenchReport,
};
use i18n::tr;
use icons::{icon_svg, WePostAssets};
use ime::{char_idx_to_utf16, utf16_to_utf8_offset, utf8_byte_to_char_idx, ImeBridge};
use importers::import_postman_or_openapi;
use json_tree::{flatten_json_tree, JsonNodeKind};
use markdown::{render_markdown, render_markdown_source_line};
use mcp_server::run_mcp_http_server;
use mock_server::{build_mock_routes, run_mock_http_server, MockHitLog, MockRoute};
use model::{
    new_id, AppData, AuthConfig, EnvConfig, HistoryEntry, KVItem, ProxyProfile, ResponseState,
    TreeNode, WorkspaceRecord,
};
use motion::{
    animate_modal_card, animate_popover, animate_reveal, animate_toast, render_loading_dots,
    render_loading_sweep_bar, render_pulse_dot, render_spring_switch, SPRING_GENTLE,
};
use plugins::{
    execute_plugin_node, install_plugin_from_path, list_plugins, open_plugins_dir,
    resolve_inherited_jar_paths, toggle_plugin_enabled, uninstall_plugin,
    update_plugin_config_field, InstalledPlugin,
};
use script_engine::{apply_added_headers, run_script, ScriptExecutionResult};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use storage::{
    export_workspace_git_dir, import_from_legacy_webview, import_workspace_git_dir, list_backups,
    load_app_data, restore_backup, save_app_data,
};
use theme::{
    method_color, method_short_label, method_tint_bg, shadow_accent, shadow_modal, shadow_popover,
    shadow_sm, theme_for, AppTheme, THEME_PRESETS,
};
use toolbox::{base64_decode, base64_encode, decode_jwt, unescape_json_string};
use wsdl::fetch_and_parse_wsdl;

const ALL_METHODS: [&str; 8] = ["GET", "POST", "PUT", "DELETE", "PATCH", "GRPC", "WS", "PLUGIN"];
const BODY_MODES: [(&str, &str); 6] = [
    ("none", "None"),
    ("json", "JSON"),
    ("xml", "XML"),
    ("text", "Text"),
    ("form-data", "Form-Data"),
    ("urlencoded", "URLEncoded"),
];
const AUTH_TYPES: [(&str, &str); 4] = [
    ("none", "No Auth"),
    ("bearer", "Bearer Token"),
    ("basic", "Basic Auth"),
    ("apikey", "API Key"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReqTab {
    Params,
    Auth,
    Headers,
    Body,
    Plugin,
    Scripts,
    Docs,
    Example,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RespTab {
    Body,
    Headers,
    Timeline,
    Scripts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsTab {
    General,
    Network,
    Plugins,
    Migration,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PopupMenu {
    None,
    Method,
    Env,
    Workspace,
    TabList,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PowerTab {
    Bench,
    Runner,
    Flow,
    Mock,
    Wsdl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarTab {
    Collections,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DocsMode {
    Preview,
    Edit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplitFocus {
    Both,
    RequestOnly,
    ResponseOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ActiveField {
    None,
    Search,
    RespSearch,
    CmdPalette,
    ReqName,
    Url,
    Body,
    Docs,
    DocsLine(usize),
    PluginService,
    PluginMethod,
    PluginParams,
    PluginConfig(String, String),
    AuthToken,
    AuthUser,
    AuthPass,
    AuthApiKeyName,
    AuthApiKeyVal,
    ParamKey(usize),
    ParamVal(usize),
    ParamDesc(usize),
    HeaderKey(usize),
    HeaderVal(usize),
    HeaderDesc(usize),
    KvBulk(bool),
    EnvVarVal(String),
    NewEnvKey,
    NewEnvVal,
    ProxyHost,
    ProxyPort,
    ProxyUser,
    ProxyPass,
    ProxyNoProxy,
    ProxyProfileName,
    PreScript,
    PostScript,
    ToolboxInput,
    SaveReqName,
    SaveFolderSearch,
    SaveNewFolderName,
    FormKey(usize),
    FormVal(usize),
    WsdlUrl,
    FindQuery,
    ReplaceQuery,
    FieldNoteText,
    FieldNoteInline(String),
    NewWorkspaceName,
    FlowCondition(usize),
}

struct WePostApp {
    focus_handle: FocusHandle,
    rt: Arc<tokio::runtime::Runtime>,
    data: AppData,
    plugins: Vec<InstalledPlugin>,
    sidebar_open: bool,
    sidebar_tab: SidebarTab,
    split_horizontal: bool,
    resizing_sidebar: bool,
    resizing_split: bool,
    split_bounds: std::rc::Rc<std::cell::Cell<(f32, f32, f32, f32)>>,
    topbar_drag_origin: Option<gpui::Point<Pixels>>,
    search_query: String,
    resp_search: String,
    resp_wrap: bool,
    resp_tree_mode: bool,
    resp_sel_anchor: Option<(usize, usize)>,
    resp_sel_end: Option<(usize, usize)>,
    resp_selecting: bool,
    resp_code_origin_x: std::rc::Rc<std::cell::Cell<f32>>,
    resp_ctx_menu: Option<(usize, Option<String>, Pixels, Pixels)>,
    sidebar_blank_ctx_menu: Option<(Pixels, Pixels)>,
    new_workspace_name: String,
    mock_running: Option<Arc<AtomicBool>>,
    mock_port: u16,
    mock_routes: Arc<std::sync::RwLock<Vec<MockRoute>>>,
    mock_logs: Arc<std::sync::Mutex<Vec<MockHitLog>>>,
    flow_steps: Vec<FlowStep>,
    flow_running: bool,
    flow_results: Vec<FlowStepResult>,
    confirm_uninstall_plugin_id: Option<String>,
    json_collapsed: HashSet<String>,
    expanded: HashSet<String>,
    open_tabs: Vec<String>,
    dirty_ids: HashSet<String>,
    active_req_id: Option<String>,
    req_tab: ReqTab,
    docs_mode: DocsMode,
    docs_expanded: bool,
    split_focus: SplitFocus,
    zoom_hud_visible: bool,
    zoom_hud_seq: u64,
    kv_bulk_params: bool,
    kv_bulk_headers: bool,
    kv_bulk_text: String,
    resp_tab: RespTab,
    resp_raw_mode: bool,
    active_field: ActiveField,
    cursor_pos: usize,
    marked_range: Option<std::ops::Range<usize>>,
    undo_stack: Vec<(ActiveField, String)>,
    redo_stack: Vec<(ActiveField, String)>,
    popup_menu: PopupMenu,
    ctx_menu: Option<(String, Pixels, Pixels)>,
    tab_ctx_menu: Option<(String, Pixels, Pixels)>,
    tabbar_scroll: ScrollHandle,
    sidebar_scroll: ScrollHandle,
    field_note_modal: Option<(String, String, bool)>,
    field_note_share_ws: bool,
    cmd_palette_open: bool,
    cmd_query: String,
    cmd_selected_idx: usize,
    settings_open: bool,
    settings_tab: SettingsTab,
    env_modal_open: bool,
    new_env_key: String,
    new_env_val: String,
    proxy_pass_visible: bool,
    proxy_test_status: Option<String>,
    proxy_profile_name: String,
    update_status: Option<String>,
    update_url: Option<String>,
    script_is_post: bool,
    script_results: HashMap<String, ScriptExecutionResult>,
    prod_confirm_open: bool,
    toolbox_open: bool,
    toolbox_input: String,
    toolbox_output: String,
    save_modal_open: bool,
    save_req_name: String,
    save_target_parent: Option<String>,
    save_folder_search: String,
    save_new_folder_open: bool,
    save_new_folder_name: String,
    pending_delete_id: Option<String>,
    power_modal_open: bool,
    power_tab: PowerTab,
    bench_concurrency: usize,
    bench_total: usize,
    bench_running: bool,
    bench_report: Option<BenchReport>,
    runner_running: bool,
    runner_results: Vec<(String, String, u16, u64, bool)>,
    wsdl_url_input: String,
    wsdl_loading: bool,
    mcp_running_flag: Arc<AtomicBool>,
    in_flight_tasks: HashMap<String, gpui::Task<()>>,
    find_replace_open: bool,
    find_query: String,
    replace_query: String,
    shortcuts_open: bool,
    responses: HashMap<String, ResponseState>,
    status_toast: Option<String>,
    toast_seq: u64,
}

impl WePostApp {
    fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("failed to start tokio runtime"),
        );
        let data = load_app_data();
        let plugins = list_plugins();
        let mut expanded = HashSet::new();
        let mut open_tabs = Vec::new();
        let mut active_req_id = None;

        if let Some(ws) = data
            .workspaces
            .iter()
            .find(|w| w.id == data.active_workspace_id)
            .or_else(|| data.workspaces.first())
        {
            let valid_ids: HashSet<&str> = ws.nodes.iter().map(|n| n.id.as_str()).collect();
            let valid_req_ids: HashSet<&str> = ws
                .nodes
                .iter()
                .filter(|n| n.is_request())
                .map(|n| n.id.as_str())
                .collect();

            // Restore saved session state if valid
            for eid in &data.expanded_ids {
                if valid_ids.contains(eid.as_str()) {
                    expanded.insert(eid.clone());
                }
            }
            for tid in &data.open_tabs {
                if valid_req_ids.contains(tid.as_str()) && !open_tabs.contains(tid) {
                    open_tabs.push(tid.clone());
                }
            }
            if let Some(aid) = &data.active_req_id {
                if valid_req_ids.contains(aid.as_str()) {
                    active_req_id = Some(aid.clone());
                    if !open_tabs.contains(aid) {
                        open_tabs.push(aid.clone());
                    }
                }
            }

            // Fallbacks if first launch
            if expanded.is_empty() {
                for n in &ws.nodes {
                    if !n.is_request() && n.parent_id.is_none() {
                        expanded.insert(n.id.clone());
                    }
                }
            }
            if active_req_id.is_none() {
                if let Some(first) = ws.nodes.iter().find(|n| n.is_request()) {
                    active_req_id = Some(first.id.clone());
                    if !open_tabs.contains(&first.id) {
                        open_tabs.push(first.id.clone());
                    }
                }
            }
        }

        let initial_tab = data
            .workspaces
            .iter()
            .find(|w| w.id == data.active_workspace_id)
            .or_else(|| data.workspaces.first())
            .and_then(|ws| {
                let aid = active_req_id.as_deref()?;
                ws.nodes.iter().find(|n| n.id == aid)
            })
            .map(|r| {
                if r.method_str().eq_ignore_ascii_case("PLUGIN") {
                    ReqTab::Plugin
                } else {
                    ReqTab::Params
                }
            })
            .unwrap_or(ReqTab::Params);

        let mcp_running_flag = Arc::new(AtomicBool::new(false));
        if data.mcp_enabled {
            let port = if data.mcp_port == 0 { 4524 } else { data.mcp_port };
            mcp_running_flag.store(true, Ordering::Relaxed);
            let flag = Arc::clone(&mcp_running_flag);
            let rt_mcp = Arc::clone(&rt);
            rt_mcp.spawn(async move {
                let _ = run_mcp_http_server(port, flag).await;
            });
        }

        Self {
            focus_handle: cx.focus_handle(),
            rt,
            data,
            plugins,
            sidebar_open: true,
            sidebar_tab: SidebarTab::Collections,
            split_horizontal: true,
            resizing_sidebar: false,
            resizing_split: false,
            split_bounds: std::rc::Rc::new(std::cell::Cell::new((0.0, 0.0, 1000.0, 600.0))),
            topbar_drag_origin: None,
            search_query: String::new(),
            resp_search: String::new(),
            resp_wrap: true,
            resp_tree_mode: false,
            resp_sel_anchor: None,
            resp_sel_end: None,
            resp_selecting: false,
            resp_code_origin_x: std::rc::Rc::new(std::cell::Cell::new(0.0)),
            resp_ctx_menu: None,
            sidebar_blank_ctx_menu: None,
            new_workspace_name: String::new(),
            mock_running: None,
            mock_port: 4525,
            mock_routes: Arc::new(std::sync::RwLock::new(Vec::new())),
            mock_logs: Arc::new(std::sync::Mutex::new(Vec::new())),
            flow_steps: Vec::new(),
            flow_running: false,
            flow_results: Vec::new(),
            confirm_uninstall_plugin_id: None,
            json_collapsed: HashSet::new(),
            expanded,
            open_tabs,
            dirty_ids: HashSet::new(),
            active_req_id,
            req_tab: initial_tab,
            docs_mode: DocsMode::Preview,
            docs_expanded: false,
            split_focus: SplitFocus::Both,
            zoom_hud_visible: false,
            zoom_hud_seq: 0,
            kv_bulk_params: false,
            kv_bulk_headers: false,
            kv_bulk_text: String::new(),
            resp_tab: RespTab::Body,
            resp_raw_mode: false,
            active_field: ActiveField::None,
            cursor_pos: 0,
            marked_range: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            popup_menu: PopupMenu::None,
            ctx_menu: None,
            tab_ctx_menu: None,
            tabbar_scroll: ScrollHandle::new(),
            sidebar_scroll: ScrollHandle::new(),
            field_note_modal: None,
            field_note_share_ws: false,
            cmd_palette_open: false,
            cmd_query: String::new(),
            cmd_selected_idx: 0,
            settings_open: false,
            settings_tab: SettingsTab::General,
            env_modal_open: false,
            new_env_key: String::new(),
            new_env_val: String::new(),
            proxy_pass_visible: false,
            proxy_test_status: None,
            proxy_profile_name: String::new(),
            update_status: None,
            update_url: None,
            script_is_post: false,
            script_results: HashMap::new(),
            prod_confirm_open: false,
            toolbox_open: false,
            toolbox_input: String::new(),
            toolbox_output: String::new(),
            save_modal_open: false,
            save_req_name: String::new(),
            save_target_parent: None,
            save_folder_search: String::new(),
            save_new_folder_open: false,
            save_new_folder_name: String::new(),
            pending_delete_id: None,
            power_modal_open: false,
            power_tab: PowerTab::Bench,
            bench_concurrency: 10,
            bench_total: 50,
            bench_running: false,
            bench_report: None,
            runner_running: false,
            runner_results: Vec::new(),
            wsdl_url_input: String::new(),
            wsdl_loading: false,
            mcp_running_flag,
            in_flight_tasks: HashMap::new(),
            find_replace_open: false,
            find_query: String::new(),
            replace_query: String::new(),
            shortcuts_open: false,
            responses: HashMap::new(),
            status_toast: None,
            toast_seq: 0,
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.status_toast = Some(msg.into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(3))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.toast_seq == seq {
                    this.status_toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn active_workspace(&self) -> Option<&WorkspaceRecord> {
        self.data
            .workspaces
            .iter()
            .find(|w| w.id == self.data.active_workspace_id)
            .or_else(|| self.data.workspaces.first())
    }

    fn active_workspace_mut(&mut self) -> Option<&mut WorkspaceRecord> {
        let target_id = self.data.active_workspace_id.clone();
        let idx = self
            .data
            .workspaces
            .iter()
            .position(|w| w.id == target_id)
            .unwrap_or(0);
        self.data.workspaces.get_mut(idx)
    }

    fn active_env(&self) -> Option<&EnvConfig> {
        let ws = self.active_workspace()?;
        ws.envs
            .iter()
            .find(|e| e.id == ws.active_env_id)
            .or_else(|| ws.envs.first())
    }

    fn active_env_mut(&mut self) -> Option<&mut EnvConfig> {
        let ws = self.active_workspace_mut()?;
        let target = ws.active_env_id.clone();
        let idx = ws.envs.iter().position(|e| e.id == target).unwrap_or(0);
        ws.envs.get_mut(idx)
    }

    fn active_request(&self) -> Option<&TreeNode> {
        let id = self.active_req_id.as_deref()?;
        self.active_workspace()?
            .nodes
            .iter()
            .find(|n| n.id == id && n.is_request())
    }

    fn active_request_mut(&mut self) -> Option<&mut TreeNode> {
        let id = self.active_req_id.clone()?;
        self.active_workspace_mut()?
            .nodes
            .iter_mut()
            .find(|n| n.id == id && n.is_request())
    }

    fn mark_active_dirty(&mut self) {
        if let Some(id) = self.active_req_id.clone() {
            self.dirty_ids.insert(id);
        }
    }

    fn active_breadcrumb(&self) -> String {
        let Some(ws) = self.active_workspace() else {
            return String::new();
        };
        let Some(req) = self.active_request() else {
            return String::new();
        };
        if req.is_draft == Some(true) {
            return format!("临时请求  /  {}", req.name);
        }
        let mut parts = vec![req.name.clone()];
        let mut cur_parent = req.parent_id.clone();
        let mut guard = 0;
        while let Some(pid) = cur_parent {
            guard += 1;
            if guard > 12 {
                break;
            }
            if let Some(p) = ws.nodes.iter().find(|n| n.id == pid) {
                parts.push(p.name.clone());
                cur_parent = p.parent_id.clone();
            } else {
                break;
            }
        }
        parts.reverse();
        parts.join("  /  ")
    }

    fn persist(&mut self) {
        self.data.open_tabs = self.open_tabs.clone();
        self.data.active_req_id = self.active_req_id.clone();
        self.data.expanded_ids = self.expanded.iter().cloned().collect();
        if let Err(err) = save_app_data(&self.data) {
            self.status_toast = Some(err);
        } else {
            self.dirty_ids.clear();
        }
    }

    fn set_active_field(&mut self, field: ActiveField) {
        self.active_field = field;
        let len = self
            .current_field_text()
            .map(|s| s.chars().count())
            .unwrap_or(0);
        self.cursor_pos = len;
    }

    fn render_with_caret(&self, text: &str, focused: bool) -> String {
        if !focused {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let pos = self.cursor_pos.min(chars.len());
        let mut out = String::with_capacity(text.len() + 1);
        for c in &chars[..pos] {
            out.push(*c);
        }
        out.push('|');
        for c in &chars[pos..] {
            out.push(*c);
        }
        out
    }

    fn push_undo_snapshot(&mut self) {
        if self.active_field == ActiveField::None {
            return;
        }
        if let Some(cur) = self.current_field_text() {
            let need_push = self
                .undo_stack
                .last()
                .map(|(f, s)| f != &self.active_field || s != &cur)
                .unwrap_or(true);
            if need_push {
                self.undo_stack.push((self.active_field.clone(), cur));
                if self.undo_stack.len() > 80 {
                    self.undo_stack.remove(0);
                }
                self.redo_stack.clear();
            }
        }
    }

    fn insert_at_cursor(&mut self, insert: &str) {
        self.push_undo_snapshot();
        let pos = self.cursor_pos;
        let added_chars = insert.chars().count();
        self.mutate_active_field(|s| {
            let byte_idx = s
                .char_indices()
                .nth(pos)
                .map(|(idx, _)| idx)
                .unwrap_or(s.len());
            s.insert_str(byte_idx, insert);
        });
        self.cursor_pos = pos + added_chars;
    }

    fn backspace_at_cursor(&mut self) {
        if self.cursor_pos == 0 {
            return;
        }
        self.push_undo_snapshot();
        let pos = self.cursor_pos;
        let mut removed = false;
        self.mutate_active_field(|s| {
            let char_count = s.chars().count();
            let clamped = pos.min(char_count);
            if clamped > 0 {
                if let Some((start, ch)) = s.char_indices().nth(clamped - 1) {
                    s.drain(start..start + ch.len_utf8());
                    removed = true;
                }
            }
        });
        if removed {
            self.cursor_pos = pos.saturating_sub(1);
        }
    }

    fn delete_at_cursor(&mut self) {
        self.push_undo_snapshot();
        let pos = self.cursor_pos;
        self.mutate_active_field(|s| {
            if let Some((start, ch)) = s.char_indices().nth(pos) {
                s.drain(start..start + ch.len_utf8());
            }
        });
    }

    fn undo_edit(&mut self, cx: &mut Context<Self>) {
        if let Some((field, prev)) = self.undo_stack.pop() {
            if let Some(cur) = self.current_field_text() {
                self.redo_stack.push((self.active_field.clone(), cur));
            }
            self.active_field = field;
            let prev_len = prev.chars().count();
            self.mutate_active_field(|s| *s = prev);
            self.cursor_pos = prev_len;
            cx.notify();
        }
    }

    fn redo_edit(&mut self, cx: &mut Context<Self>) {
        if let Some((field, next)) = self.redo_stack.pop() {
            if let Some(cur) = self.current_field_text() {
                self.undo_stack.push((self.active_field.clone(), cur));
            }
            self.active_field = field;
            let next_len = next.chars().count();
            self.mutate_active_field(|s| *s = next);
            self.cursor_pos = next_len;
            cx.notify();
        }
    }

    fn import_curl_from_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
            self.show_toast("剪贴板中没有文本", cx);
            return;
        };
        let parent_id = self
            .active_workspace()
            .and_then(|w| w.nodes.iter().find(|n| n.node_type == "collection"))
            .map(|n| n.id.clone());
        match parse_curl_to_node(&text, parent_id) {
            Ok(node) => {
                let id = node.id.clone();
                let name = node.name.clone();
                if let Some(ws) = self.active_workspace_mut() {
                    ws.nodes.push(node);
                }
                self.persist();
                self.select_request(id, cx);
                self.show_toast(format!("已导入 cURL: {name}"), cx);
            }
            Err(err) => {
                self.show_toast(err, cx);
            }
        }
    }

    fn next_untitled_name(&self) -> String {
        let mut n = 1usize;
        if let Some(ws) = self.active_workspace() {
            loop {
                let candidate = format!("未命名 {n}");
                if !ws.nodes.iter().any(|node| node.name == candidate) {
                    return candidate;
                }
                n += 1;
            }
        }
        "未命名 1".to_string()
    }

    fn create_request_in_parent(&mut self, parent_id: Option<String>, cx: &mut Context<Self>) {
        let id = new_id();
        let draft_name = self.next_untitled_name();
        if let Some(ws) = self.active_workspace_mut() {
            ws.nodes.push(TreeNode {
                id: id.clone(),
                name: draft_name,
                node_type: "request".to_string(),
                parent_id,
                method: Some("GET".to_string()),
                url: Some(String::new()),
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
                is_draft: Some(true),
            });
        }
        self.select_request(id.clone(), cx);
        self.dirty_ids.insert(id);
        self.set_active_field(ActiveField::Url);
        cx.notify();
    }

    fn create_folder_in_parent(&mut self, parent_id: Option<String>, cx: &mut Context<Self>) {
        let id = new_id();
        if let Some(pid) = &parent_id {
            self.expanded.insert(pid.clone());
        }
        if let Some(ws) = self.active_workspace_mut() {
            ws.nodes.push(TreeNode {
                id: id.clone(),
                name: "新建文件夹".to_string(),
                node_type: "folder".to_string(),
                parent_id,
                method: None,
                url: None,
                headers: vec![],
                params: vec![],
                body: None,
                body_type: None,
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
        self.expanded.insert(id);
        self.persist();
        self.show_toast("已新建文件夹", cx);
    }

    fn extract_var_to_env(&mut self, key: String, val: String, cx: &mut Context<Self>) {
        let clean_key = key.trim_start_matches('[').trim_end_matches(']').to_string();
        if clean_key.is_empty() {
            return;
        }
        if let Some(env) = self.active_env_mut() {
            env.vars.insert(clean_key.clone(), val);
            self.persist();
            self.show_toast(format!("已提取 {{{{{clean_key}}}}} 到当前环境"), cx);
        } else {
            self.show_toast("请先选择一个环境变量分组", cx);
        }
    }

    fn select_request(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.open_tabs.contains(&id) {
            self.open_tabs.push(id.clone());
        }
        if let Some(tab_idx) = self.open_tabs.iter().position(|t| t == &id) {
            self.tabbar_scroll.scroll_to_item(tab_idx);
        }
        // Auto-expand all ancestor folders so the active request is always visible in the tree (#105)
        if let Some(ws) = self.active_workspace() {
            let mut cur_parent = ws
                .nodes
                .iter()
                .find(|n| n.id == id)
                .and_then(|n| n.parent_id.clone());
            let mut to_expand = Vec::new();
            let mut guard = 0;
            while let Some(pid) = cur_parent {
                guard += 1;
                if guard > 12 {
                    break;
                }
                to_expand.push(pid.clone());
                cur_parent = ws
                    .nodes
                    .iter()
                    .find(|n| n.id == pid)
                    .and_then(|n| n.parent_id.clone());
            }
            for pid in to_expand {
                self.expanded.insert(pid);
            }
        }
        self.active_req_id = Some(id);
        self.active_field = ActiveField::None;
        self.popup_menu = PopupMenu::None;
        self.docs_mode = DocsMode::Preview;
        self.resp_sel_anchor = None;
        self.resp_sel_end = None;
        self.resp_selecting = false;
        let is_plugin = self
            .active_request()
            .is_some_and(|r| r.method_str().eq_ignore_ascii_case("PLUGIN"));
        if is_plugin {
            self.req_tab = ReqTab::Plugin;
        } else if self.req_tab == ReqTab::Plugin {
            self.req_tab = ReqTab::Params;
        }
        cx.notify();
    }

    fn close_other_tabs_except(&mut self, keep_id: &str, cx: &mut Context<Self>) {
        self.open_tabs.retain(|t| t == keep_id);
        self.active_req_id = Some(keep_id.to_string());
        self.show_toast("已关闭其他标签页", cx);
    }

    fn close_tabs_to_right(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(pos) = self.open_tabs.iter().position(|t| t == id) {
            self.open_tabs.truncate(pos + 1);
            if let Some(act) = &self.active_req_id {
                if !self.open_tabs.contains(act) {
                    self.active_req_id = Some(id.to_string());
                }
            }
            self.show_toast("已关闭右侧标签页", cx);
        }
    }

    fn close_all_tabs(&mut self, cx: &mut Context<Self>) {
        self.open_tabs.clear();
        self.active_req_id = None;
        self.show_toast("已关闭全部标签页", cx);
    }

    fn create_workspace(&mut self, cx: &mut Context<Self>) {
        let name = self.new_workspace_name.trim().to_string();
        let ws_name = if name.is_empty() {
            format!("Workspace {}", self.data.workspaces.len() + 1)
        } else {
            name
        };
        let ws_id = format!("ws_{}", new_id());
        let col_id = format!("col_{}", new_id());
        let req_id = format!("req_{}", new_id());
        let starter_col = TreeNode {
            id: col_id.clone(),
            name: "默认集合".to_string(),
            node_type: "collection".to_string(),
            parent_id: None,
            method: None,
            url: None,
            headers: vec![],
            params: vec![],
            body: None,
            body_type: None,
            form_params: vec![],
            auth: None,
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: None,
            post_script: None,
            docs: None,
            is_draft: None,
            saved_example: None,
            response_notes: HashMap::new(),
        };
        let starter_req = TreeNode {
            id: req_id.clone(),
            name: "New Request".to_string(),
            node_type: "request".to_string(),
            parent_id: Some(col_id.clone()),
            method: Some("GET".to_string()),
            url: Some("https://httpbin.org/get".to_string()),
            headers: vec![],
            params: vec![],
            body: Some(String::new()),
            body_type: Some("none".to_string()),
            form_params: vec![],
            auth: None,
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: None,
            post_script: None,
            docs: None,
            is_draft: None,
            saved_example: None,
            response_notes: HashMap::new(),
        };
        let ws = WorkspaceRecord {
            id: ws_id.clone(),
            name: ws_name.clone(),
            disk_path: None,
            nodes: vec![starter_col, starter_req],
            envs: vec![EnvConfig {
                id: format!("env_{}", new_id()),
                name: "Local".to_string(),
                vars: HashMap::new(),
            }],
            active_env_id: String::new(),
            shared_field_notes: HashMap::new(),
        };
        let env_id = ws.envs[0].id.clone();
        let mut ws = ws;
        ws.active_env_id = env_id;
        self.data.workspaces.push(ws);
        self.new_workspace_name.clear();
        self.active_field = ActiveField::None;
        self.expanded.insert(col_id);
        self.select_workspace(ws_id, cx);
        self.show_toast(format!("已新建工作区「{ws_name}」"), cx);
    }

    fn delete_workspace(&mut self, ws_id: &str, cx: &mut Context<Self>) {
        if self.data.workspaces.len() <= 1 {
            self.show_toast("至少保留一个工作区", cx);
            return;
        }
        let name = self
            .data
            .workspaces
            .iter()
            .find(|w| w.id == ws_id)
            .map(|w| w.name.clone())
            .unwrap_or_default();
        self.data.workspaces.retain(|w| w.id != ws_id);
        if self.data.active_workspace_id == ws_id {
            if let Some(first) = self.data.workspaces.first().map(|w| w.id.clone()) {
                self.select_workspace(first, cx);
            }
        } else {
            self.persist();
            cx.notify();
        }
        self.show_toast(format!("已删除工作区「{name}」"), cx);
    }

    fn create_new_collection(&mut self, cx: &mut Context<Self>) {
        let col_id = format!("col_{}", new_id());
        let col = TreeNode {
            id: col_id.clone(),
            name: "新建集合".to_string(),
            node_type: "collection".to_string(),
            parent_id: None,
            method: None,
            url: None,
            headers: vec![],
            params: vec![],
            body: None,
            body_type: None,
            form_params: vec![],
            auth: None,
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: None,
            post_script: None,
            docs: None,
            is_draft: None,
            saved_example: None,
            response_notes: HashMap::new(),
        };
        if let Some(ws) = self.active_workspace_mut() {
            ws.nodes.push(col);
        }
        self.expanded.insert(col_id);
        self.persist();
        self.show_toast("已新建集合", cx);
    }

    fn locate_request_in_sidebar(&mut self, req_id: &str, cx: &mut Context<Self>) {
        self.sidebar_open = true;
        self.sidebar_tab = SidebarTab::Collections;
        self.search_query.clear();
        let (ancestors, req_name) = if let Some(ws) = self.active_workspace() {
            let mut chain = Vec::new();
            let mut cur = ws.nodes.iter().find(|n| n.id == req_id);
            let name = cur.map(|n| n.name.clone()).unwrap_or_default();
            while let Some(node) = cur {
                if let Some(pid) = node.parent_id.as_deref() {
                    chain.push(pid.to_string());
                    cur = ws.nodes.iter().find(|n| n.id == pid);
                } else {
                    break;
                }
            }
            (chain, name)
        } else {
            (Vec::new(), String::new())
        };
        for pid in ancestors {
            self.expanded.insert(pid);
        }
        let rows = self.visible_tree_rows();
        if let Some(idx) = rows.iter().position(|(n, _)| n.id == req_id) {
            self.sidebar_scroll.scroll_to_item(idx);
            self.persist();
            self.show_toast(format!("已定位：{req_name}"), cx);
        } else {
            self.show_toast("当前接口不在左侧集合树中", cx);
        }
    }

    fn collapse_all_folders(&mut self, cx: &mut Context<Self>) {
        self.expanded.clear();
        self.persist();
        cx.notify();
    }

    fn expand_all_folders(&mut self, cx: &mut Context<Self>) {
        if let Some(ws) = self.active_workspace() {
            let ids: Vec<String> = ws
                .nodes
                .iter()
                .filter(|n| !n.is_request())
                .map(|n| n.id.clone())
                .collect();
            for id in ids {
                self.expanded.insert(id);
            }
        }
        self.persist();
        cx.notify();
    }

    fn sync_mock_routes(&self) {
        let nodes = self
            .active_workspace()
            .map(|w| w.nodes.as_slice())
            .unwrap_or(&[]);
        let built = build_mock_routes(nodes);
        if let Ok(mut guard) = self.mock_routes.write() {
            *guard = built;
        }
    }

    fn toggle_mock_server(&mut self, cx: &mut Context<Self>) {
        if let Some(flag) = self.mock_running.take() {
            flag.store(false, Ordering::Relaxed);
            self.show_toast("已停止本地 Mock 服务", cx);
            return;
        }
        self.sync_mock_routes();
        let flag = Arc::new(AtomicBool::new(true));
        let flag_bg = Arc::clone(&flag);
        let routes = Arc::clone(&self.mock_routes);
        let logs = Arc::clone(&self.mock_logs);
        let port = self.mock_port;
        let rt = Arc::clone(&self.rt);
        self.mock_running = Some(flag);
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { run_mock_http_server(port, flag_bg, routes, logs).await })
                .await;
            let _ = cx.update(|cx| {
                let _ = this.update(cx, |app, cx| {
                    app.mock_running = None;
                    if let Ok(Err(e)) = res {
                        app.show_toast(e, cx);
                    }
                    cx.notify();
                });
            });
        })
        .detach();
        self.show_toast(format!("Mock 服务已启动: http://127.0.0.1:{port}"), cx);
    }

    fn add_active_to_flow(&mut self, cx: &mut Context<Self>) {
        let Some(req_id) = self.active_req_id.clone() else {
            self.show_toast("请先选中一个接口", cx);
            return;
        };
        let name = self
            .active_request()
            .map(|r| r.name.clone())
            .unwrap_or_else(|| "Request".to_string());
        self.flow_steps.push(FlowStep {
            id: new_id(),
            req_id,
            enabled: true,
            repeat: 1,
            delay_ms: 0,
            stop_on_fail: true,
            condition: String::new(),
        });
        self.show_toast(format!("已将「{name}」加入流程编排"), cx);
    }

    fn run_flow_steps(&mut self, cx: &mut Context<Self>) {
        if self.flow_running {
            return;
        }
        if self.flow_steps.is_empty() {
            self.show_toast("请先添加至少一个接口步骤", cx);
            return;
        }
        let steps = self.flow_steps.clone();
        let all_nodes = self
            .active_workspace()
            .map(|w| w.nodes.clone())
            .unwrap_or_default();
        let plugins = self.plugins.clone();
        let env = self.active_env().cloned();
        let proxy_mode = self.data.proxy_mode.clone();
        let proxy_config = self.data.proxy_config.clone();
        let cookies = self.data.cookies.clone();
        let timeout_secs = self.data.timeout_secs;
        let verify_ssl = self.data.verify_ssl;
        let rt = Arc::clone(&self.rt);

        self.flow_running = true;
        self.flow_results.clear();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let joined = rt
                .spawn(async move {
                    execute_flow(
                        steps,
                        all_nodes,
                        plugins,
                        env,
                        proxy_mode,
                        proxy_config,
                        cookies,
                        timeout_secs,
                        verify_ssl,
                    )
                    .await
                })
                .await;
            let _ = cx.update(|cx| {
                let _ = this.update(cx, |app, cx| {
                    app.flow_running = false;
                    if let Ok((results, updated_vars)) = joined {
                        let ok_n = results.iter().filter(|r| r.passed && !r.skipped).count();
                        let total_n = results.len();
                        app.flow_results = results;
                        if let Some(active_env) = app.active_env_mut() {
                            active_env.vars = updated_vars;
                        }
                        app.persist();
                        app.show_toast(
                            format!("流程编排执行完成：{ok_n}/{total_n} 通过"),
                            cx,
                        );
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn docs_lines(&self) -> Vec<String> {
        let raw = self
            .active_request()
            .and_then(|r| r.docs.as_deref())
            .unwrap_or("");
        if raw.is_empty() {
            vec![String::new()]
        } else {
            raw.split('\n').map(str::to_string).collect()
        }
    }

    fn set_docs_lines(&mut self, lines: Vec<String>) {
        if let Some(req) = self.active_request_mut() {
            req.docs = Some(lines.join("\n"));
        }
        self.mark_active_dirty();
    }

    fn docs_apply_format(&mut self, kind: &str, cx: &mut Context<Self>) {
        // Apply formatting to focused line (or append new line) in Edit mode
        let mut lines = self.docs_lines();
        let idx = match self.active_field {
            ActiveField::DocsLine(i) if i < lines.len() => i,
            _ => {
                if lines.len() == 1 && lines[0].is_empty() {
                    0
                } else {
                    lines.push(String::new());
                    lines.len() - 1
                }
            }
        };
        let cur = lines[idx].clone();
        let stripped = cur
            .trim_start_matches('#')
            .trim_start_matches(' ')
            .to_string();
        match kind {
            "h1" => lines[idx] = format!("# {stripped}"),
            "h2" => lines[idx] = format!("## {stripped}"),
            "h3" => lines[idx] = format!("### {stripped}"),
            "bold" => lines[idx] = format!("{cur}**粗体**"),
            "code" => lines[idx] = format!("{cur}`code`"),
            "list" => {
                if cur.trim_start().starts_with("- ") {
                    lines[idx] = cur.trim_start().trim_start_matches("- ").to_string();
                } else {
                    lines[idx] = format!("- {cur}");
                }
            }
            "quote" => {
                if cur.trim_start().starts_with("> ") {
                    lines[idx] = cur.trim_start().trim_start_matches("> ").to_string();
                } else {
                    lines[idx] = format!("> {cur}");
                }
            }
            "codeblock" => {
                let insert_at = if cur.is_empty() { idx } else { idx + 1 };
                if cur.is_empty() {
                    lines[idx] = "```json".to_string();
                } else {
                    lines.insert(insert_at, "```json".to_string());
                }
                lines.insert(insert_at + 1, "{}".to_string());
                lines.insert(insert_at + 2, "```".to_string());
                self.set_docs_lines(lines);
                self.set_active_field(ActiveField::DocsLine(insert_at + 1));
                cx.notify();
                return;
            }
            "table" => {
                let insert_at = if cur.is_empty() { idx } else { idx + 1 };
                if cur.is_empty() {
                    lines[idx] = "| 字段 | 类型 | 说明 |".to_string();
                } else {
                    lines.insert(insert_at, "| 字段 | 类型 | 说明 |".to_string());
                }
                lines.insert(insert_at + 1, "| --- | --- | --- |".to_string());
                lines.insert(insert_at + 2, "| id | string | 唯一标识 |".to_string());
                self.set_docs_lines(lines);
                self.set_active_field(ActiveField::DocsLine(insert_at + 2));
                cx.notify();
                return;
            }
            _ => {}
        }
        self.set_docs_lines(lines);
        self.set_active_field(ActiveField::DocsLine(idx));
        cx.notify();
    }

    fn show_zoom_hud(&mut self, cx: &mut Context<Self>) {
        self.zoom_hud_visible = true;
        self.zoom_hud_seq = self.zoom_hud_seq.wrapping_add(1);
        let seq = self.zoom_hud_seq;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(3))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.zoom_hud_seq == seq {
                    app.zoom_hud_visible = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn handle_pinch_zoom(&mut self, ev: &PinchEvent, cx: &mut Context<Self>) {
        if ev.delta.abs() > 0.0005 {
            let cur = self.data.code_font_size.clamp(9.0, 28.0);
            let next = (cur * (1.0 + ev.delta)).clamp(9.0, 28.0);
            self.data.code_font_size = (next * 10.0).round() / 10.0;
            self.show_zoom_hud(cx);
        }
        if matches!(ev.phase, TouchPhase::Ended) {
            self.persist();
        }
    }

    fn adjust_code_zoom(&mut self, delta: f32, cx: &mut Context<Self>) {
        let next = (self.data.code_font_size + delta).clamp(9.0, 28.0);
        self.data.code_font_size = (next * 10.0).round() / 10.0;
        self.persist();
        self.show_zoom_hud(cx);
    }

    fn reset_code_zoom(&mut self, cx: &mut Context<Self>) {
        self.data.code_font_size = 12.0;
        self.persist();
        self.show_zoom_hud(cx);
    }

    fn format_kv_bulk(items: &[KVItem], is_header: bool) -> String {
        let sep = if is_header { ": " } else { "=" };
        items
            .iter()
            .filter(|i| !i.key.trim().is_empty() || !i.value.trim().is_empty())
            .map(|i| {
                let prefix = if i.enabled { "" } else { "// " };
                format!("{prefix}{}{sep}{}", i.key, i.value)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn parse_kv_bulk(raw: &str, is_header: bool) -> Vec<KVItem> {
        let mut out = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (enabled, body) = if let Some(rest) = trimmed
                .strip_prefix("//")
                .or_else(|| trimmed.strip_prefix('#'))
            {
                (false, rest.trim())
            } else {
                (true, trimmed)
            };
            if body.is_empty() {
                continue;
            }
            let pair = if is_header {
                body.split_once(':')
                    .or_else(|| body.split_once('\t'))
                    .or_else(|| body.split_once('='))
            } else {
                body.split_once('=')
                    .or_else(|| body.split_once(':'))
                    .or_else(|| body.split_once('\t'))
            };
            if let Some((k, v)) = pair {
                let key = k.trim().to_string();
                let value = v.trim().to_string();
                if !key.is_empty() {
                    out.push(KVItem {
                        id: new_id(),
                        key,
                        value,
                        enabled,
                        description: None,
                    });
                }
            }
        }
        out
    }

    fn toggle_kv_bulk(&mut self, is_header: bool, cx: &mut Context<Self>) {
        let currently_bulk = if is_header {
            self.kv_bulk_headers
        } else {
            self.kv_bulk_params
        };
        if currently_bulk {
            let parsed = Self::parse_kv_bulk(&self.kv_bulk_text, is_header);
            if let Some(req) = self.active_request_mut() {
                if is_header {
                    req.headers = parsed;
                } else {
                    req.params = parsed;
                    let rebuilt = rebuild_url_with_params(req.url_str(), &req.params);
                    req.url = Some(rebuilt);
                }
            }
            if is_header {
                self.kv_bulk_headers = false;
            } else {
                self.kv_bulk_params = false;
            }
            self.active_field = ActiveField::None;
            self.mark_active_dirty();
            self.persist();
            cx.notify();
        } else {
            let text = self
                .active_request()
                .map(|r| {
                    let list = if is_header { &r.headers } else { &r.params };
                    Self::format_kv_bulk(list, is_header)
                })
                .unwrap_or_default();
            self.kv_bulk_text = text;
            if is_header {
                self.kv_bulk_headers = true;
            } else {
                self.kv_bulk_params = true;
            }
            self.set_active_field(ActiveField::KvBulk(is_header));
            cx.notify();
        }
    }

    fn paste_kv_bulk_from_clipboard(&mut self, is_header: bool, cx: &mut Context<Self>) {
        let Some(raw) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.show_toast("剪贴板为空", cx);
            return;
        };
        let parsed = Self::parse_kv_bulk(&raw, is_header);
        if parsed.is_empty() {
            self.show_toast(
                if is_header {
                    "未识别到有效请求头（支持 Key: Value 多行粘贴）"
                } else {
                    "未识别到有效参数（支持 key=value 或 key: value 多行粘贴）"
                },
                cx,
            );
            return;
        }
        let added = parsed.len();
        if let Some(req) = self.active_request_mut() {
            let list = if is_header {
                &mut req.headers
            } else {
                &mut req.params
            };
            for item in parsed {
                if let Some(existing) = list.iter_mut().find(|x| x.key == item.key) {
                    existing.value = item.value;
                    existing.enabled = item.enabled;
                } else {
                    list.push(item);
                }
            }
            if !is_header {
                let rebuilt = rebuild_url_with_params(req.url_str(), &req.params);
                req.url = Some(rebuilt);
            }
        }
        self.mark_active_dirty();
        self.persist();
        self.show_toast(
            format!(
                "已批量导入 {} 条{}",
                added,
                if is_header { "请求头" } else { "参数" }
            ),
            cx,
        );
    }

    fn save_active_response_example(&mut self, cx: &mut Context<Self>) {
        let Some(req_id) = self.active_req_id.clone() else {
            return;
        };
        let Some(ResponseState::Success(res)) = self.responses.get(&req_id) else {
            return;
        };
        let sample = res.formatted_body.clone();
        if let Some(req) = self.active_request_mut() {
            req.saved_example = Some(sample);
        }
        self.persist();
        self.sync_mock_routes();
        self.req_tab = ReqTab::Example;
        self.show_toast("已保存到左侧「响应示例」，可对照右侧直接填写字段备注", cx);
    }

    fn open_field_note_modal(&mut self, field_key: String, cx: &mut Context<Self>) {
        let existing = self
            .active_request()
            .and_then(|r| r.response_notes.get(&field_key).cloned())
            .or_else(|| {
                self.active_workspace()
                    .and_then(|w| w.shared_field_notes.get(&field_key).cloned())
            })
            .unwrap_or_default();
        self.field_note_modal = Some((field_key, existing, true));
        self.set_active_field(ActiveField::FieldNoteText);
        cx.notify();
    }

    fn commit_field_note_modal(&mut self, cx: &mut Context<Self>) {
        let Some((key, note, share_ws)) = self.field_note_modal.take() else {
            return;
        };
        let trimmed = note.trim().to_string();
        if let Some(req) = self.active_request_mut() {
            if trimmed.is_empty() {
                req.response_notes.remove(&key);
            } else {
                req.response_notes.insert(key.clone(), trimmed.clone());
            }
        }
        if share_ws {
            if let Some(ws) = self.active_workspace_mut() {
                if trimmed.is_empty() {
                    ws.shared_field_notes.remove(&key);
                } else {
                    ws.shared_field_notes.insert(key.clone(), trimmed.clone());
                }
            }
        }
        self.active_field = ActiveField::None;
        self.persist();
        if trimmed.is_empty() {
            self.show_toast(format!("已清除字段 `{key}` 的备注"), cx);
        } else {
            self.show_toast(format!("已保存 `{key}` 备注: {trimmed}"), cx);
        }
    }

    fn duplicate_active_request(&mut self, cx: &mut Context<Self>) {
        let Some(mut cloned) = self.active_request().cloned() else {
            return;
        };
        let new_req_id = new_id();
        cloned.id = new_req_id.clone();
        cloned.name = format!("{} (副本)", cloned.name);
        if let Some(ws) = self.active_workspace_mut() {
            ws.nodes.push(cloned);
        }
        self.persist();
        self.select_request(new_req_id, cx);
        self.show_toast("已复制当前请求", cx);
    }

    fn commit_new_env_var(&mut self, cx: &mut Context<Self>) {
        let k = self.new_env_key.trim().to_string();
        if k.is_empty() {
            return;
        }
        let v = self.new_env_val.clone();
        if let Some(env) = self.active_env_mut() {
            env.vars.insert(k.clone(), v);
        }
        self.new_env_key.clear();
        self.new_env_val.clear();
        self.active_field = ActiveField::NewEnvKey;
        self.persist();
        self.show_toast(format!("已添加变量 {k}"), cx);
    }

    fn close_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(pos) = self.open_tabs.iter().position(|t| t == id) {
            self.open_tabs.remove(pos);
            if self.active_req_id.as_deref() == Some(id) {
                self.active_req_id = if pos < self.open_tabs.len() {
                    Some(self.open_tabs[pos].clone())
                } else {
                    self.open_tabs.last().cloned()
                };
            }
        }
        // Clean up unsaved temporary draft when its tab is closed
        let is_draft = self
            .active_workspace()
            .and_then(|ws| ws.nodes.iter().find(|n| n.id == id))
            .map(|n| n.is_draft == Some(true))
            .unwrap_or(false);
        if is_draft {
            if let Some(ws) = self.active_workspace_mut() {
                ws.nodes.retain(|n| n.id != id);
            }
            self.dirty_ids.remove(id);
        }
        cx.notify();
    }

    fn create_new_request(&mut self, cx: &mut Context<Self>) {
        self.create_request_in_parent(None, cx);
    }

    fn handle_save_request(&mut self, cx: &mut Context<Self>) {
        let draft_info = self.active_request().and_then(|req| {
            if req.is_draft == Some(true) {
                Some((req.name.clone(), req.parent_id.clone()))
            } else {
                None
            }
        });
        if let Some((name, parent_id)) = draft_info {
            let default_parent = parent_id.or_else(|| {
                self.active_workspace()
                    .and_then(|w| w.nodes.iter().find(|n| n.node_type == "collection"))
                    .map(|n| n.id.clone())
            });
            self.save_req_name = name;
            self.save_target_parent = default_parent;
            self.save_folder_search.clear();
            self.save_new_folder_open = false;
            self.save_new_folder_name.clear();
            self.save_modal_open = true;
            self.popup_menu = PopupMenu::None;
            self.ctx_menu = None;
            self.set_active_field(ActiveField::SaveReqName);
            cx.notify();
            return;
        }
        if let Some(id) = self.active_req_id.clone() {
            self.dirty_ids.remove(&id);
        }
        self.persist();
        self.show_toast("已保存", cx);
    }

    fn create_folder_in_save_modal(&mut self, cx: &mut Context<Self>) {
        let name = self.save_new_folder_name.trim().to_string();
        if name.is_empty() {
            self.save_new_folder_open = false;
            self.set_active_field(ActiveField::SaveReqName);
            cx.notify();
            return;
        }
        let parent_id = self.save_target_parent.clone();
        let node_type = if parent_id.is_none() {
            "collection"
        } else {
            "folder"
        };
        let fid = new_id();
        if let Some(ws) = self.active_workspace_mut() {
            ws.nodes.push(TreeNode {
                id: fid.clone(),
                name,
                node_type: node_type.to_string(),
                parent_id,
                method: None,
                url: None,
                headers: vec![],
                params: vec![],
                body: None,
                body_type: None,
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
        self.save_target_parent = Some(fid);
        self.save_new_folder_name.clear();
        self.save_new_folder_open = false;
        self.save_folder_search.clear();
        self.set_active_field(ActiveField::SaveReqName);
        self.persist();
        cx.notify();
    }

    fn confirm_save_modal(&mut self, cx: &mut Context<Self>) {
        let name = self.save_req_name.trim().to_string();
        let final_name = if name.is_empty() {
            "未命名请求".to_string()
        } else {
            name
        };
        let target_parent = self.save_target_parent.clone().or_else(|| {
            self.active_workspace()
                .and_then(|w| w.nodes.iter().find(|n| n.node_type == "collection"))
                .map(|n| n.id.clone())
        });
        // Expand full ancestor chain so the newly saved request is visible in sidebar
        let mut ancestors = Vec::new();
        if let Some(ws) = self.active_workspace() {
            let mut cur = target_parent.clone();
            let mut guard = 0;
            while let Some(pid) = cur {
                guard += 1;
                if guard > 16 {
                    break;
                }
                ancestors.push(pid.clone());
                cur = ws
                    .nodes
                    .iter()
                    .find(|n| n.id == pid)
                    .and_then(|n| n.parent_id.clone());
            }
        }
        for pid in ancestors {
            self.expanded.insert(pid);
        }
        if let Some(req) = self.active_request_mut() {
            req.name = final_name.clone();
            req.parent_id = target_parent;
            req.is_draft = Some(false);
        }
        if let Some(id) = self.active_req_id.clone() {
            self.dirty_ids.remove(&id);
        }
        self.save_modal_open = false;
        self.save_new_folder_open = false;
        self.active_field = ActiveField::None;
        self.persist();
        self.show_toast(format!("已保存请求: {final_name}"), cx);
    }

    fn request_delete_node(&mut self, id: String, cx: &mut Context<Self>) {
        self.ctx_menu = None;
        self.popup_menu = PopupMenu::None;
        self.pending_delete_id = Some(id);
        cx.notify();
    }

    fn collect_descendant_ids(&self, root_id: &str) -> Vec<String> {
        let mut to_remove = vec![root_id.to_string()];
        let Some(ws) = self.active_workspace() else {
            return to_remove;
        };
        let mut idx = 0;
        while idx < to_remove.len() {
            let parent = to_remove[idx].clone();
            for n in &ws.nodes {
                if n.parent_id.as_deref() == Some(parent.as_str())
                    && !to_remove.contains(&n.id)
                {
                    to_remove.push(n.id.clone());
                }
            }
            idx += 1;
        }
        to_remove
    }

    fn delete_request(&mut self, id: &str, cx: &mut Context<Self>) {
        let all_ids = self.collect_descendant_ids(id);
        let removed_count = all_ids.len();
        let mut removed_nodes: Vec<TreeNode> = Vec::new();
        if let Some(ws) = self.active_workspace_mut() {
            for n in &ws.nodes {
                if all_ids.contains(&n.id) {
                    removed_nodes.push(n.clone());
                }
            }
            ws.nodes.retain(|n| !all_ids.contains(&n.id));
        }
        // Move deleted nodes to Trash for recovery (#82)
        for rn in removed_nodes {
            self.data.trash.insert(0, rn);
        }
        self.data.trash.truncate(100);
        for rid in &all_ids {
            self.dirty_ids.remove(rid);
            self.responses.remove(rid);
            self.script_results.remove(rid);
            self.expanded.remove(rid);
            self.close_tab(rid, cx);
        }
        self.pending_delete_id = None;
        self.persist();
        if removed_count > 1 {
            self.show_toast(format!("已移入回收站（含 {} 项子内容）", removed_count - 1), cx);
        } else {
            self.show_toast("已移入回收站（可在设置→数据迁移还原）", cx);
        }
    }

    fn cancel_active_request(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.active_req_id.clone() {
            self.in_flight_tasks.remove(&id);
            self.responses.insert(id, ResponseState::Idle);
            self.show_toast("已取消请求", cx);
        }
    }

    fn run_global_find_replace(&mut self, cx: &mut Context<Self>) {
        let find = self.find_query.clone();
        if find.is_empty() {
            self.show_toast("请输入查找内容", cx);
            return;
        }
        let rep = self.replace_query.clone();
        let mut count = 0usize;
        if let Some(ws) = self.active_workspace_mut() {
            for n in &mut ws.nodes {
                if let Some(u) = &mut n.url {
                    if u.contains(&find) {
                        *u = u.replace(&find, &rep);
                        count += 1;
                    }
                }
                for h in &mut n.headers {
                    if h.value.contains(&find) {
                        h.value = h.value.replace(&find, &rep);
                        count += 1;
                    }
                }
            }
        }
        self.find_replace_open = false;
        self.active_field = ActiveField::None;
        self.persist();
        self.show_toast(format!("全局替换完成，共更新 {count} 处"), cx);
    }

    fn set_method(&mut self, method: &str, cx: &mut Context<Self>) {
        if let Some(req) = self.active_request_mut() {
            req.method = Some(method.to_string());
            if method == "PLUGIN" && req.plugin_protocol.is_none() {
                req.plugin_protocol = Some("java-rpc".to_string());
            }
        }
        if method == "PLUGIN" {
            self.req_tab = ReqTab::Plugin;
        }
        self.popup_menu = PopupMenu::None;
        self.mark_active_dirty();
        self.persist();
        cx.notify();
    }

    fn select_env(&mut self, env_id: String, cx: &mut Context<Self>) {
        if let Some(ws) = self.active_workspace_mut() {
            ws.active_env_id = env_id;
        }
        self.popup_menu = PopupMenu::None;
        self.persist();
        cx.notify();
    }

    fn select_workspace(&mut self, ws_id: String, cx: &mut Context<Self>) {
        self.data.active_workspace_id = ws_id;
        self.popup_menu = PopupMenu::None;
        self.expanded.clear();
        self.open_tabs.clear();
        self.active_req_id = None;
        if let Some(ws) = self.active_workspace() {
            let first_col = ws
                .nodes
                .iter()
                .find(|n| !n.is_request() && n.parent_id.is_none())
                .map(|n| n.id.clone());
            let first_req = ws
                .nodes
                .iter()
                .find(|n| n.is_request())
                .map(|n| n.id.clone());
            if let Some(c) = first_col {
                self.expanded.insert(c);
            }
            if let Some(r) = first_req {
                self.open_tabs.push(r.clone());
                self.active_req_id = Some(r);
            }
        }
        self.persist();
        cx.notify();
    }

    fn format_request_json(&mut self, cx: &mut Context<Self>) {
        let Some(req) = self.active_request_mut() else {
            return;
        };
        let raw = req.body.clone().unwrap_or_default();
        match serde_json::from_str::<serde_json::Value>(raw.trim()) {
            Ok(val) => {
                if let Ok(pretty) = serde_json::to_string_pretty(&val) {
                    req.body = Some(pretty);
                    self.mark_active_dirty();
                    self.status_toast = Some("已格式化 JSON".to_string());
                }
            }
            Err(e) => {
                self.status_toast = Some(format!("JSON 语法错误: {e}"));
            }
        }
        cx.notify();
    }

    fn import_legacy_data(&mut self, cx: &mut Context<Self>) {
        match import_from_legacy_webview() {
            Ok((workspaces, active_id, source)) => {
                let total_reqs: usize = workspaces
                    .iter()
                    .flat_map(|w| w.nodes.iter())
                    .filter(|n| n.is_request())
                    .count();
                self.data.workspaces = workspaces;
                self.data.active_workspace_id = active_id;
                self.plugins = list_plugins();
                self.expanded.clear();
                self.open_tabs.clear();
                self.active_req_id = None;
                if let Some(ws) = self.active_workspace() {
                    let first_col = ws
                        .nodes
                        .iter()
                        .find(|n| !n.is_request() && n.parent_id.is_none())
                        .map(|n| n.id.clone());
                    let first_req = ws
                        .nodes
                        .iter()
                        .find(|n| n.is_request())
                        .map(|n| n.id.clone());
                    if let Some(cid) = first_col {
                        self.expanded.insert(cid);
                    }
                    if let Some(rid) = first_req {
                        self.open_tabs.push(rid.clone());
                        self.active_req_id = Some(rid);
                    }
                }
                self.persist();
                self.status_toast = Some(format!(
                    "已从 {source} 导入 {total_reqs} 个接口及 {} 个插件",
                    self.plugins.len()
                ));
            }
            Err(err) => {
                self.status_toast = Some(err);
            }
        }
        cx.notify();
    }

    fn is_prod_env(&self) -> bool {
        self.active_env().is_some_and(|e| {
            let n = e.name.to_lowercase();
            n.contains("prod") || n.contains("生产") || n.contains("线上")
        })
    }

    fn send_active_request(&mut self, cx: &mut Context<Self>) {
        let Some(node) = self.active_request() else {
            return;
        };
        let is_write = matches!(
            node.method_str().to_uppercase().as_str(),
            "POST" | "PUT" | "DELETE" | "PATCH" | "PLUGIN"
        );
        if self.is_prod_env() && is_write {
            self.prod_confirm_open = true;
            cx.notify();
            return;
        }
        self.execute_active_request_now(cx);
    }

    fn execute_active_request_now(&mut self, cx: &mut Context<Self>) {
        let Some(mut node) = self.active_request().cloned() else {
            return;
        };
        self.prod_confirm_open = false;
        let req_id = node.id.clone();

        // 1. Execute Pre-request script if present
        let mut pre_logs: Vec<String> = Vec::new();
        if let Some(pre) = node.pre_script.clone() {
            if !pre.trim().is_empty() {
                let env_vars = self
                    .active_env()
                    .map(|e| e.vars.clone())
                    .unwrap_or_default();
                let pre_res = run_script(&pre, &env_vars, None);
                if !pre_res.env_updates.is_empty() {
                    if let Some(env_mut) = self.active_env_mut() {
                        for (k, v) in pre_res.env_updates {
                            match v {
                                Some(val) => {
                                    env_mut.vars.insert(k, val);
                                }
                                None => {
                                    env_mut.vars.remove(&k);
                                }
                            }
                        }
                    }
                }
                if !pre_res.added_headers.is_empty() {
                    apply_added_headers(&mut node.headers, &pre_res.added_headers);
                }
                pre_logs = pre_res.logs;
            }
        }

        let env = self.active_env().cloned();
        let post_script = node.post_script.clone().unwrap_or_default();
        let proxy_mode = self.data.proxy_mode.clone();
        let proxy_config = self.data.proxy_config.clone();
        let cookies = self.data.cookies.clone();
        let rt = Arc::clone(&self.rt);
        let is_plugin = node.method_str().eq_ignore_ascii_case("PLUGIN");
        let all_nodes = self
            .active_workspace()
            .map(|w| w.nodes.clone())
            .unwrap_or_default();

        self.responses.insert(req_id.clone(), ResponseState::Loading);
        self.resp_sel_anchor = None;
        self.resp_sel_end = None;
        self.resp_selecting = false;
        self.status_toast = None;
        self.popup_menu = PopupMenu::None;
        cx.notify();

        let (stream_tx, stream_rx) =
            tokio::sync::mpsc::unbounded_channel::<model::HttpResponseData>();
        if !is_plugin {
            let req_id_stream = req_id.clone();
            let rt_stream = Arc::clone(&self.rt);
            let rx_shared = Arc::new(tokio::sync::Mutex::new(stream_rx));
            cx.spawn(async move |this, cx| {
                loop {
                    let rx_c = Arc::clone(&rx_shared);
                    let rt_s = Arc::clone(&rt_stream);
                    let next_chunk = cx
                        .background_executor()
                        .spawn(async move {
                            rt_s.block_on(async move {
                                let mut guard = rx_c.lock().await;
                                guard.recv().await
                            })
                        })
                        .await;
                    let Some(partial) = next_chunk else {
                        break;
                    };
                    let keep = this
                        .update(cx, |app, cx| {
                            app.responses.insert(
                                req_id_stream.clone(),
                                ResponseState::Success(partial),
                            );
                            cx.notify();
                        })
                        .is_ok();
                    if !keep {
                        break;
                    }
                }
            })
            .detach();
        }

        let timeout_secs = self.data.timeout_secs;
        let verify_ssl = self.data.verify_ssl;
        let req_id_task = req_id.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if is_plugin {
                        drop(stream_tx);
                        let env_vars = env.map(|e| e.vars).unwrap_or_default();
                        rt.block_on(execute_plugin_node(
                            node,
                            all_nodes,
                            env_vars,
                            proxy_mode,
                            proxy_config,
                        ))
                    } else {
                        rt.block_on(execute_request_with_options(
                            node,
                            env,
                            proxy_mode,
                            proxy_config,
                            &cookies,
                            timeout_secs,
                            verify_ssl,
                            Some(stream_tx),
                        ))
                    }
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.in_flight_tasks.remove(&req_id);
                match result {
                    Ok(data) => {
                        // Auto-capture Set-Cookie headers into Cookie Jar
                        let new_cookies = extract_set_cookies(&data.final_url, &data.headers);
                        for nc in new_cookies {
                            if let Some(existing) = app
                                .data
                                .cookies
                                .iter_mut()
                                .find(|c| c.domain == nc.domain && c.name == nc.name)
                            {
                                existing.value = nc.value;
                            } else {
                                app.data.cookies.push(nc);
                            }
                        }

                        // 2. Execute Post-response script & assertions
                        let mut combined_res = ScriptExecutionResult {
                            logs: pre_logs,
                            ..Default::default()
                        };
                        if !post_script.trim().is_empty() {
                            let cur_vars = app
                                .active_env()
                                .map(|e| e.vars.clone())
                                .unwrap_or_default();
                            let post_res = run_script(&post_script, &cur_vars, Some(&data));
                            if !post_res.env_updates.is_empty() {
                                if let Some(env_mut) = app.active_env_mut() {
                                    for (k, v) in post_res.env_updates {
                                        match v {
                                            Some(val) => {
                                                env_mut.vars.insert(k, val);
                                            }
                                            None => {
                                                env_mut.vars.remove(&k);
                                            }
                                        }
                                    }
                                }
                            }
                            combined_res.assertions = post_res.assertions;
                            combined_res.logs.extend(post_res.logs);
                        }
                        if !combined_res.assertions.is_empty() || !combined_res.logs.is_empty() {
                            app.script_results.insert(req_id.clone(), combined_res);
                        } else {
                            app.script_results.remove(&req_id);
                        }

                        let ts = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        let req_meta = app
                            .active_workspace()
                            .and_then(|w| w.nodes.iter().find(|n| n.id == req_id))
                            .map(|n| (n.name.clone(), n.method_str().to_string()))
                            .unwrap_or_else(|| ("Request".to_string(), "GET".to_string()));
                        app.data.history.insert(
                            0,
                            HistoryEntry {
                                id: new_id(),
                                timestamp_ms: ts,
                                name: req_meta.0,
                                method: req_meta.1,
                                url: data.final_url.clone(),
                                status: data.status,
                                status_text: data.status_text.clone(),
                                duration_ms: data.duration_ms,
                                size_bytes: data.size_bytes,
                                req_id: Some(req_id.clone()),
                            },
                        );
                        app.data.history.truncate(100);
                        app.responses
                            .insert(req_id.clone(), ResponseState::Success(data));
                        let _ = save_app_data(&app.data);
                    }
                    Err(err) => {
                        app.responses
                            .insert(req_id.clone(), ResponseState::Error(err));
                    }
                }
                cx.notify();
            });
        });
        self.in_flight_tasks.insert(req_id_task, task);
    }

    fn start_benchmark(&mut self, cx: &mut Context<Self>) {
        let Some(node) = self.active_request().cloned() else {
            self.show_toast("请先选择一个 HTTP 请求", cx);
            return;
        };
        if node.method_str().eq_ignore_ascii_case("PLUGIN") {
            self.show_toast("压测仅支持 HTTP/HTTPS 接口", cx);
            return;
        }
        let env = self.active_env().cloned();
        let pm = self.data.proxy_mode.clone();
        let pc = self.data.proxy_config.clone();
        let ck = self.data.cookies.clone();
        let conc = self.bench_concurrency;
        let total = self.bench_total;
        let rt = Arc::clone(&self.rt);
        self.bench_running = true;
        self.bench_report = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(run_load_benchmark(node, env, pm, pc, ck, conc, total))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.bench_running = false;
                app.bench_report = Some(report);
                cx.notify();
            });
        })
        .detach();
    }

    fn start_collection_runner(&mut self, cx: &mut Context<Self>) {
        let reqs: Vec<TreeNode> = self
            .active_workspace()
            .map(|w| {
                w.nodes
                    .iter()
                    .filter(|n| n.is_request() && !n.method_str().eq_ignore_ascii_case("PLUGIN"))
                    .take(50)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if reqs.is_empty() {
            self.show_toast("当前工作区没有可运行的 HTTP 接口", cx);
            return;
        }
        let env = self.active_env().cloned();
        let pm = self.data.proxy_mode.clone();
        let pc = self.data.proxy_config.clone();
        let ck = self.data.cookies.clone();
        let rt = Arc::clone(&self.rt);
        self.runner_running = true;
        self.runner_results.clear();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    rt.block_on(async move {
                        let mut out = Vec::new();
                        for r in reqs {
                            let name = r.name.clone();
                            let method = r.method_str().to_string();
                            match execute_request(r, env.clone(), pm.clone(), pc.clone(), &ck).await
                            {
                                Ok(resp) => {
                                    let ok = (200..400).contains(&resp.status);
                                    out.push((name, method, resp.status, resp.duration_ms, ok));
                                }
                                Err(_) => {
                                    out.push((name, method, 0, 0, false));
                                }
                            }
                        }
                        out
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.runner_running = false;
                app.runner_results = results;
                cx.notify();
            });
        })
        .detach();
    }

    fn start_wsdl_import(&mut self, cx: &mut Context<Self>) {
        let url = self.wsdl_url_input.trim().to_string();
        if url.is_empty() {
            self.show_toast("请先输入 WSDL 地址（如 http://.../service?wsdl）", cx);
            return;
        }
        let rt = Arc::clone(&self.rt);
        self.wsdl_loading = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { rt.block_on(fetch_and_parse_wsdl(url)) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.wsdl_loading = false;
                match res {
                    Ok(nodes) => {
                        let col_id = nodes.first().map(|n| n.id.clone());
                        let req_count = nodes.iter().filter(|n| n.is_request()).count();
                        let first_req = nodes.iter().find(|n| n.is_request()).map(|n| n.id.clone());
                        if let Some(ws) = app.active_workspace_mut() {
                            ws.nodes.extend(nodes);
                        }
                        if let Some(cid) = col_id {
                            app.expanded.insert(cid);
                        }
                        app.persist();
                        if let Some(rid) = first_req {
                            app.select_request(rid, cx);
                        }
                        app.power_modal_open = false;
                        app.show_toast(format!("已导入 WSDL，共生成 {req_count} 个 SOAP 接口"), cx);
                    }
                    Err(e) => {
                        app.show_toast(e, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn import_postman_or_openapi_from_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
            self.show_toast("剪贴板为空，请先复制 Postman 或 OpenAPI JSON", cx);
            return;
        };
        match import_postman_or_openapi(&text) {
            Ok((nodes, kind)) => {
                let col_id = nodes.first().map(|n| n.id.clone());
                let req_count = nodes.iter().filter(|n| n.is_request()).count();
                let first_req = nodes.iter().find(|n| n.is_request()).map(|n| n.id.clone());
                if let Some(ws) = self.active_workspace_mut() {
                    ws.nodes.extend(nodes);
                }
                if let Some(cid) = col_id {
                    self.expanded.insert(cid);
                }
                self.persist();
                if let Some(rid) = first_req {
                    self.select_request(rid, cx);
                }
                self.show_toast(format!("已从 {kind} 导入 {req_count} 个接口"), cx);
            }
            Err(e) => self.show_toast(e, cx),
        }
    }

    fn export_git_folder(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.active_workspace().cloned() else {
            return;
        };
        let out_dir = storage::app_data_dir().join("git-export").join(&ws.id);
        match export_workspace_git_dir(&ws, &out_dir) {
            Ok(n) => {
                let path_str = out_dir.display().to_string();
                cx.write_to_clipboard(ClipboardItem::new_string(path_str.clone()));
                self.show_toast(format!("已导出 {n} 个接口到 Git 目录（路径已复制）"), cx);
            }
            Err(e) => self.show_toast(e, cx),
        }
    }

    fn toggle_mcp_server(&mut self, cx: &mut Context<Self>) {
        let next = !self.data.mcp_enabled;
        self.data.mcp_enabled = next;
        let port = if self.data.mcp_port == 0 {
            4524
        } else {
            self.data.mcp_port
        };
        if next {
            self.mcp_running_flag.store(true, Ordering::Relaxed);
            let flag = Arc::clone(&self.mcp_running_flag);
            let rt = Arc::clone(&self.rt);
            rt.spawn(async move {
                let _ = run_mcp_http_server(port, flag).await;
            });
            self.show_toast(format!("内置 MCP Server 已启动: http://127.0.0.1:{port}"), cx);
        } else {
            self.mcp_running_flag.store(false, Ordering::Relaxed);
            self.show_toast("内置 MCP Server 已停止", cx);
        }
        self.persist();
    }

    fn active_response_lines(&self) -> Option<Vec<String>> {
        let req_id = self.active_req_id.as_deref()?;
        let ResponseState::Success(res) = self.responses.get(req_id)? else {
            return None;
        };
        let content = if self.resp_raw_mode {
            &res.body
        } else {
            &res.formatted_body
        };
        Some(content.lines().map(str::to_string).collect())
    }

    fn copy_selected_response_lines(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(a), Some(b)) = (self.resp_sel_anchor, self.resp_sel_end) else {
            return false;
        };
        let Some(lines) = self.active_response_lines() else {
            return false;
        };
        if lines.is_empty() {
            return false;
        }
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        if start == end {
            // Empty caret: copy the whole current line
            let Some(line) = lines.get(start.0) else {
                return false;
            };
            cx.write_to_clipboard(ClipboardItem::new_string(line.clone()));
            self.show_toast(format!("已复制第 {} 行", start.0 + 1), cx);
            return true;
        }
        let text = if start.0 == end.0 {
            let line = lines.get(start.0).map(String::as_str).unwrap_or("");
            line.chars()
                .skip(start.1)
                .take(end.1.saturating_sub(start.1))
                .collect::<String>()
        } else {
            let mut out = Vec::new();
            for row in start.0..=end.0.min(lines.len().saturating_sub(1)) {
                let line = &lines[row];
                if row == start.0 {
                    out.push(line.chars().skip(start.1).collect::<String>());
                } else if row == end.0 {
                    out.push(line.chars().take(end.1).collect::<String>());
                } else {
                    out.push(line.clone());
                }
            }
            out.join("\n")
        };
        if text.is_empty() {
            return false;
        }
        let char_count = text.chars().count();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.show_toast(format!("已复制选中的 {char_count} 个字符"), cx);
        true
    }

    fn test_manual_proxy(&mut self, cx: &mut Context<Self>) {
        let cfg = self.data.proxy_config.clone();
        let rt = Arc::clone(&self.rt);
        self.proxy_test_status = Some("正在测试代理连通性...".to_string());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { rt.block_on(test_proxy_connection(cfg)) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(msg) => app.proxy_test_status = Some(msg),
                    Err(err) => app.proxy_test_status = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.rt);
        self.update_status = Some("正在检查 GitHub 最新版本...".to_string());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { rt.block_on(check_latest_release()) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let current = format!("v{}", env!("CARGO_PKG_VERSION"));
                match res {
                    Ok((tag, url)) => {
                        app.update_url = Some(url);
                        if tag == current {
                            app.update_status = Some(format!("当前 {current} 已是最新正式版"));
                        } else {
                            app.update_status = Some(format!(
                                "当前 {current} · GitHub 最新正式版 {tag}（当前为纯 Rust gpui 预览版）"
                            ));
                        }
                    }
                    Err(err) => {
                        app.update_status = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ensure_kv_row(list: &mut Vec<KVItem>, idx: usize) {
        while list.len() <= idx {
            list.push(KVItem {
                id: new_id(),
                key: String::new(),
                value: String::new(),
                enabled: true,
                description: None,
            });
        }
    }

    fn current_field_text(&self) -> Option<String> {
        match &self.active_field {
            ActiveField::None => None,
            ActiveField::Search => Some(self.search_query.clone()),
            ActiveField::RespSearch => Some(self.resp_search.clone()),
            ActiveField::CmdPalette => Some(self.cmd_query.clone()),
            ActiveField::PluginConfig(pid, fkey) => self
                .plugins
                .iter()
                .find(|p| p.manifest.id == *pid)
                .and_then(|p| p.config.get(fkey))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .or_else(|| Some(String::new())),
            ActiveField::Url => self.active_request().map(|r| r.url_str().to_string()),
            ActiveField::Body => self.active_request().map(|r| r.body_str().to_string()),
            ActiveField::Docs => self
                .active_request()
                .map(|r| r.docs.clone().unwrap_or_default()),
            ActiveField::DocsLine(idx) => {
                let lines = self.docs_lines();
                Some(lines.get(*idx).cloned().unwrap_or_default())
            }
            ActiveField::AuthToken => self
                .active_request()
                .and_then(|r| r.auth.as_ref())
                .and_then(|a| a.token.clone()),
            ActiveField::AuthUser => self
                .active_request()
                .and_then(|r| r.auth.as_ref())
                .and_then(|a| a.username.clone()),
            ActiveField::AuthPass => self
                .active_request()
                .and_then(|r| r.auth.as_ref())
                .and_then(|a| a.password.clone()),
            ActiveField::AuthApiKeyName => self
                .active_request()
                .and_then(|r| r.auth.as_ref())
                .and_then(|a| a.api_key_name.clone()),
            ActiveField::AuthApiKeyVal => self
                .active_request()
                .and_then(|r| r.auth.as_ref())
                .and_then(|a| a.api_key_value.clone()),
            ActiveField::ParamKey(i) => self
                .active_request()
                .and_then(|r| r.params.get(*i))
                .map(|p| p.key.clone()),
            ActiveField::ParamVal(i) => self
                .active_request()
                .and_then(|r| r.params.get(*i))
                .map(|p| p.value.clone()),
            ActiveField::ParamDesc(i) => self
                .active_request()
                .and_then(|r| r.params.get(*i))
                .map(|p| p.description.clone().unwrap_or_default()),
            ActiveField::HeaderKey(i) => self
                .active_request()
                .and_then(|r| r.headers.get(*i))
                .map(|h| h.key.clone()),
            ActiveField::HeaderVal(i) => self
                .active_request()
                .and_then(|r| r.headers.get(*i))
                .map(|h| h.value.clone()),
            ActiveField::HeaderDesc(i) => self
                .active_request()
                .and_then(|r| r.headers.get(*i))
                .map(|h| h.description.clone().unwrap_or_default()),
            ActiveField::KvBulk(_) => Some(self.kv_bulk_text.clone()),
            ActiveField::EnvVarVal(k) => self
                .active_env()
                .and_then(|e| e.vars.get(k))
                .cloned(),
            ActiveField::ReqName => self.active_request().map(|r| r.name.clone()),
            ActiveField::PluginService => self
                .active_request()
                .and_then(|r| r.plugin_payload.as_ref())
                .and_then(|p| p.get("serviceName"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            ActiveField::PluginMethod => self
                .active_request()
                .and_then(|r| r.plugin_payload.as_ref())
                .and_then(|p| p.get("methodName"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            ActiveField::PluginParams => self
                .active_request()
                .and_then(|r| r.plugin_payload.as_ref())
                .and_then(|p| p.get("params"))
                .map(|v| match v {
                    serde_json::Value::String(s) => s.clone(),
                    other => serde_json::to_string_pretty(other).unwrap_or_default(),
                }),
            ActiveField::NewEnvKey => Some(self.new_env_key.clone()),
            ActiveField::NewEnvVal => Some(self.new_env_val.clone()),
            ActiveField::ProxyHost => Some(self.data.proxy_config.host.clone()),
            ActiveField::ProxyPort => Some(self.data.proxy_config.port.clone()),
            ActiveField::ProxyUser => Some(self.data.proxy_config.username.clone()),
            ActiveField::ProxyPass => Some(self.data.proxy_config.password.clone()),
            ActiveField::ProxyNoProxy => Some(self.data.proxy_config.no_proxy.clone()),
            ActiveField::ProxyProfileName => Some(self.proxy_profile_name.clone()),
            ActiveField::PreScript => self
                .active_request()
                .map(|r| r.pre_script.clone().unwrap_or_default()),
            ActiveField::PostScript => self
                .active_request()
                .map(|r| r.post_script.clone().unwrap_or_default()),
            ActiveField::ToolboxInput => Some(self.toolbox_input.clone()),
            ActiveField::SaveReqName => Some(self.save_req_name.clone()),
            ActiveField::SaveFolderSearch => Some(self.save_folder_search.clone()),
            ActiveField::SaveNewFolderName => Some(self.save_new_folder_name.clone()),
            ActiveField::FormKey(i) => self
                .active_request()
                .and_then(|r| r.form_params.get(*i))
                .map(|p| p.key.clone()),
            ActiveField::FormVal(i) => self
                .active_request()
                .and_then(|r| r.form_params.get(*i))
                .map(|p| p.value.clone()),
            ActiveField::WsdlUrl => Some(self.wsdl_url_input.clone()),
            ActiveField::FindQuery => Some(self.find_query.clone()),
            ActiveField::ReplaceQuery => Some(self.replace_query.clone()),
            ActiveField::FieldNoteText => self
                .field_note_modal
                .as_ref()
                .map(|(_, text, _)| text.clone()),
            ActiveField::FieldNoteInline(k) => Some(
                self.active_request()
                    .and_then(|r| r.response_notes.get(k).cloned())
                    .or_else(|| {
                        self.active_workspace()
                            .and_then(|w| w.shared_field_notes.get(k).cloned())
                    })
                    .unwrap_or_default(),
            ),
            ActiveField::NewWorkspaceName => Some(self.new_workspace_name.clone()),
            ActiveField::FlowCondition(idx) => {
                self.flow_steps.get(*idx).map(|s| s.condition.clone())
            }
        }
    }

    fn mutate_active_field(&mut self, f: impl FnOnce(&mut String)) {
        let mut modified_req = false;
        match self.active_field.clone() {
            ActiveField::None => {}
            ActiveField::Search => f(&mut self.search_query),
            ActiveField::RespSearch => f(&mut self.resp_search),
            ActiveField::CmdPalette => f(&mut self.cmd_query),
            ActiveField::PluginConfig(pid, fkey) => {
                let mut cur = self
                    .plugins
                    .iter()
                    .find(|p| p.manifest.id == pid)
                    .and_then(|p| p.config.get(&fkey))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                f(&mut cur);
                let _ = update_plugin_config_field(&pid, &fkey, cur);
                self.plugins = list_plugins();
            }
            ActiveField::Url => {
                if let Some(req) = self.active_request_mut() {
                    let s = req.url.get_or_insert_with(String::new);
                    f(s);
                    // Bidirectional sync: URL query -> params
                    let (_, parsed_params) = split_url_query(s);
                    req.params = parsed_params;
                    modified_req = true;
                }
            }
            ActiveField::Body => {
                if let Some(req) = self.active_request_mut() {
                    let s = req.body.get_or_insert_with(String::new);
                    f(s);
                    if req.body_type.as_deref() == Some("none") || req.body_type.is_none() {
                        req.body_type = Some("json".to_string());
                    }
                    modified_req = true;
                }
            }
            ActiveField::Docs => {
                if let Some(req) = self.active_request_mut() {
                    let s = req.docs.get_or_insert_with(String::new);
                    f(s);
                    modified_req = true;
                }
            }
            ActiveField::DocsLine(idx) => {
                let mut lines = self.docs_lines();
                if idx >= lines.len() {
                    lines.resize(idx + 1, String::new());
                }
                f(&mut lines[idx]);
                if let Some(req) = self.active_request_mut() {
                    req.docs = Some(lines.join("\n"));
                    modified_req = true;
                }
            }
            ActiveField::AuthToken => {
                if let Some(req) = self.active_request_mut() {
                    let auth = req.auth.get_or_insert_with(AuthConfig::default);
                    let s = auth.token.get_or_insert_with(String::new);
                    f(s);
                    modified_req = true;
                }
            }
            ActiveField::AuthUser => {
                if let Some(req) = self.active_request_mut() {
                    let auth = req.auth.get_or_insert_with(AuthConfig::default);
                    let s = auth.username.get_or_insert_with(String::new);
                    f(s);
                    modified_req = true;
                }
            }
            ActiveField::AuthPass => {
                if let Some(req) = self.active_request_mut() {
                    let auth = req.auth.get_or_insert_with(AuthConfig::default);
                    let s = auth.password.get_or_insert_with(String::new);
                    f(s);
                    modified_req = true;
                }
            }
            ActiveField::AuthApiKeyName => {
                if let Some(req) = self.active_request_mut() {
                    let auth = req.auth.get_or_insert_with(AuthConfig::default);
                    let s = auth.api_key_name.get_or_insert_with(String::new);
                    f(s);
                    modified_req = true;
                }
            }
            ActiveField::AuthApiKeyVal => {
                if let Some(req) = self.active_request_mut() {
                    let auth = req.auth.get_or_insert_with(AuthConfig::default);
                    let s = auth.api_key_value.get_or_insert_with(String::new);
                    f(s);
                    modified_req = true;
                }
            }
            ActiveField::ParamKey(i) => {
                if let Some(req) = self.active_request_mut() {
                    Self::ensure_kv_row(&mut req.params, i);
                    f(&mut req.params[i].key);
                    let rebuilt = rebuild_url_with_params(req.url_str(), &req.params);
                    req.url = Some(rebuilt);
                    modified_req = true;
                }
            }
            ActiveField::ParamVal(i) => {
                if let Some(req) = self.active_request_mut() {
                    Self::ensure_kv_row(&mut req.params, i);
                    f(&mut req.params[i].value);
                    let rebuilt = rebuild_url_with_params(req.url_str(), &req.params);
                    req.url = Some(rebuilt);
                    modified_req = true;
                }
            }
            ActiveField::ParamDesc(i) => {
                if let Some(req) = self.active_request_mut() {
                    Self::ensure_kv_row(&mut req.params, i);
                    let d = req.params[i].description.get_or_insert_with(String::new);
                    f(d);
                    modified_req = true;
                }
            }
            ActiveField::HeaderKey(i) => {
                if let Some(req) = self.active_request_mut() {
                    Self::ensure_kv_row(&mut req.headers, i);
                    f(&mut req.headers[i].key);
                    modified_req = true;
                }
            }
            ActiveField::HeaderVal(i) => {
                if let Some(req) = self.active_request_mut() {
                    Self::ensure_kv_row(&mut req.headers, i);
                    f(&mut req.headers[i].value);
                    modified_req = true;
                }
            }
            ActiveField::HeaderDesc(i) => {
                if let Some(req) = self.active_request_mut() {
                    Self::ensure_kv_row(&mut req.headers, i);
                    let d = req.headers[i].description.get_or_insert_with(String::new);
                    f(d);
                    modified_req = true;
                }
            }
            ActiveField::KvBulk(_) => f(&mut self.kv_bulk_text),
            ActiveField::EnvVarVal(k) => {
                if let Some(env) = self.active_env_mut() {
                    let val = env.vars.entry(k).or_default();
                    f(val);
                }
            }
            ActiveField::ReqName => {
                if let Some(req) = self.active_request_mut() {
                    f(&mut req.name);
                    modified_req = true;
                }
            }
            ActiveField::PluginService => {
                if let Some(req) = self.active_request_mut() {
                    let map = req.plugin_payload.get_or_insert_with(HashMap::new);
                    let mut cur = map
                        .get("serviceName")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    f(&mut cur);
                    map.insert("serviceName".to_string(), serde_json::Value::String(cur));
                    modified_req = true;
                }
            }
            ActiveField::PluginMethod => {
                if let Some(req) = self.active_request_mut() {
                    let map = req.plugin_payload.get_or_insert_with(HashMap::new);
                    let mut cur = map
                        .get("methodName")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    f(&mut cur);
                    map.insert("methodName".to_string(), serde_json::Value::String(cur));
                    modified_req = true;
                }
            }
            ActiveField::PluginParams => {
                if let Some(req) = self.active_request_mut() {
                    let map = req.plugin_payload.get_or_insert_with(HashMap::new);
                    let mut cur = map
                        .get("params")
                        .map(|v| match v {
                            serde_json::Value::String(s) => s.clone(),
                            other => serde_json::to_string_pretty(other).unwrap_or_default(),
                        })
                        .unwrap_or_default();
                    f(&mut cur);
                    map.insert("params".to_string(), serde_json::Value::String(cur));
                    modified_req = true;
                }
            }
            ActiveField::NewEnvKey => f(&mut self.new_env_key),
            ActiveField::NewEnvVal => f(&mut self.new_env_val),
            ActiveField::ProxyHost => f(&mut self.data.proxy_config.host),
            ActiveField::ProxyPort => f(&mut self.data.proxy_config.port),
            ActiveField::ProxyUser => f(&mut self.data.proxy_config.username),
            ActiveField::ProxyPass => f(&mut self.data.proxy_config.password),
            ActiveField::ProxyNoProxy => f(&mut self.data.proxy_config.no_proxy),
            ActiveField::ProxyProfileName => f(&mut self.proxy_profile_name),
            ActiveField::PreScript => {
                if let Some(req) = self.active_request_mut() {
                    let s = req.pre_script.get_or_insert_with(String::new);
                    f(s);
                    modified_req = true;
                }
            }
            ActiveField::PostScript => {
                if let Some(req) = self.active_request_mut() {
                    let s = req.post_script.get_or_insert_with(String::new);
                    f(s);
                    modified_req = true;
                }
            }
            ActiveField::ToolboxInput => f(&mut self.toolbox_input),
            ActiveField::SaveReqName => f(&mut self.save_req_name),
            ActiveField::SaveFolderSearch => f(&mut self.save_folder_search),
            ActiveField::SaveNewFolderName => f(&mut self.save_new_folder_name),
            ActiveField::FormKey(i) => {
                if let Some(req) = self.active_request_mut() {
                    Self::ensure_kv_row(&mut req.form_params, i);
                    f(&mut req.form_params[i].key);
                    modified_req = true;
                }
            }
            ActiveField::FormVal(i) => {
                if let Some(req) = self.active_request_mut() {
                    Self::ensure_kv_row(&mut req.form_params, i);
                    f(&mut req.form_params[i].value);
                    modified_req = true;
                }
            }
            ActiveField::WsdlUrl => f(&mut self.wsdl_url_input),
            ActiveField::FindQuery => f(&mut self.find_query),
            ActiveField::ReplaceQuery => f(&mut self.replace_query),
            ActiveField::FieldNoteText => {
                if let Some((_, text, _)) = &mut self.field_note_modal {
                    f(text);
                }
            }
            ActiveField::FieldNoteInline(k) => {
                let mut cur = self
                    .active_request()
                    .and_then(|r| r.response_notes.get(&k).cloned())
                    .or_else(|| {
                        self.active_workspace()
                            .and_then(|w| w.shared_field_notes.get(&k).cloned())
                    })
                    .unwrap_or_default();
                f(&mut cur);
                let share = self.field_note_share_ws;
                if let Some(req) = self.active_request_mut() {
                    if cur.is_empty() {
                        req.response_notes.remove(&k);
                    } else {
                        req.response_notes.insert(k.clone(), cur.clone());
                    }
                }
                if share {
                    if let Some(ws) = self.active_workspace_mut() {
                        if cur.is_empty() {
                            ws.shared_field_notes.remove(&k);
                        } else {
                            ws.shared_field_notes.insert(k, cur);
                        }
                    }
                }
                modified_req = true;
            }
            ActiveField::NewWorkspaceName => f(&mut self.new_workspace_name),
            ActiveField::FlowCondition(idx) => {
                if let Some(step) = self.flow_steps.get_mut(idx) {
                    f(&mut step.condition);
                }
            }
        }
        if modified_req {
            self.mark_active_dirty();
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let cmd = ks.modifiers.platform || ks.modifiers.control;

        if cmd && ks.key.eq_ignore_ascii_case("enter") {
            self.send_active_request(cx);
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("s") {
            self.handle_save_request(cx);
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("d") {
            self.duplicate_active_request(cx);
            return;
        }
        if cmd && matches!(ks.key.as_str(), "1" | "2" | "3" | "4" | "5") {
            let is_plugin = self
                .active_request()
                .is_some_and(|r| r.method_str().eq_ignore_ascii_case("PLUGIN"));
            self.req_tab = match ks.key.as_str() {
                "1" => if is_plugin { ReqTab::Plugin } else { ReqTab::Params },
                "2" => if is_plugin { ReqTab::Params } else { ReqTab::Auth },
                "3" => if is_plugin { ReqTab::Auth } else { ReqTab::Headers },
                "4" => if is_plugin { ReqTab::Headers } else { ReqTab::Body },
                _ => ReqTab::Docs,
            };
            cx.notify();
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("b") {
            self.sidebar_open = !self.sidebar_open;
            cx.notify();
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("n") {
            self.create_new_request(cx);
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("w") {
            if let Some(id) = self.active_req_id.clone() {
                self.close_tab(&id, cx);
            }
            return;
        }
        if cmd && ks.key == "/" {
            self.shortcuts_open = !self.shortcuts_open;
            cx.notify();
            return;
        }
        if cmd && ks.modifiers.shift && ks.key.eq_ignore_ascii_case("h") {
            self.find_replace_open = !self.find_replace_open;
            if self.find_replace_open {
                self.set_active_field(ActiveField::FindQuery);
            } else {
                self.active_field = ActiveField::None;
            }
            cx.notify();
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("t") {
            self.toolbox_open = !self.toolbox_open;
            if self.toolbox_open {
                if let Some(tok) = self
                    .active_request()
                    .and_then(|r| r.auth.as_ref())
                    .and_then(|a| a.token.clone())
                {
                    if self.toolbox_input.is_empty() && !tok.is_empty() {
                        self.toolbox_input = tok;
                    }
                }
                self.set_active_field(ActiveField::ToolboxInput);
            } else {
                self.active_field = ActiveField::None;
            }
            cx.notify();
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("k") {
            self.cmd_palette_open = !self.cmd_palette_open;
            self.cmd_query.clear();
            self.popup_menu = PopupMenu::None;
            self.ctx_menu = None;
            if self.cmd_palette_open {
                self.set_active_field(ActiveField::CmdPalette);
            } else {
                self.active_field = ActiveField::None;
            }
            cx.notify();
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("z") {
            if ks.modifiers.shift {
                self.redo_edit(cx);
            } else {
                self.undo_edit(cx);
            }
            return;
        }
        if cmd && (ks.key == "=" || ks.key == "+") {
            self.adjust_code_zoom(1.5, cx);
            return;
        }
        if cmd && ks.key == "-" {
            self.adjust_code_zoom(-1.5, cx);
            return;
        }
        if cmd && ks.key == "0" {
            self.reset_code_zoom(cx);
            return;
        }
        if cmd && ks.modifiers.shift && ks.key.eq_ignore_ascii_case("l") {
            if let Some(id) = self.active_req_id.clone() {
                self.locate_request_in_sidebar(&id, cx);
            }
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("l") {
            self.set_active_field(ActiveField::Url);
            self.popup_menu = PopupMenu::None;
            cx.notify();
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("f") {
            self.sidebar_open = true;
            self.sidebar_tab = SidebarTab::Collections;
            self.set_active_field(ActiveField::Search);
            self.popup_menu = PopupMenu::None;
            cx.notify();
            return;
        }
        if cmd && ks.key == "," {
            self.settings_open = !self.settings_open;
            self.env_modal_open = false;
            self.active_field = ActiveField::None;
            self.popup_menu = PopupMenu::None;
            cx.notify();
            return;
        }
        if self.field_note_modal.is_some() && ks.key == "escape" {
            self.field_note_modal = None;
            self.active_field = ActiveField::None;
            cx.notify();
            return;
        }
        if self.tab_ctx_menu.is_some() && ks.key == "escape" {
            self.tab_ctx_menu = None;
            cx.notify();
            return;
        }
        if self.shortcuts_open && ks.key == "escape" {
            self.shortcuts_open = false;
            cx.notify();
            return;
        }
        if self.find_replace_open && ks.key == "escape" {
            self.find_replace_open = false;
            self.active_field = ActiveField::None;
            cx.notify();
            return;
        }
        if self.power_modal_open && ks.key == "escape" {
            self.power_modal_open = false;
            self.active_field = ActiveField::None;
            cx.notify();
            return;
        }
        if self.save_modal_open && ks.key == "escape" {
            self.save_modal_open = false;
            self.active_field = ActiveField::None;
            cx.notify();
            return;
        }
        if self.pending_delete_id.is_some() {
            if ks.key == "escape" {
                self.pending_delete_id = None;
                cx.notify();
                return;
            }
            if ks.key == "enter" {
                if let Some(id) = self.pending_delete_id.clone() {
                    self.delete_request(&id, cx);
                }
                return;
            }
        }
        if self.prod_confirm_open && ks.key == "escape" {
            self.prod_confirm_open = false;
            cx.notify();
            return;
        }
        if self.toolbox_open && ks.key == "escape" {
            self.toolbox_open = false;
            self.active_field = ActiveField::None;
            cx.notify();
            return;
        }
        if self.cmd_palette_open && ks.key == "escape" {
            self.cmd_palette_open = false;
            self.active_field = ActiveField::None;
            cx.notify();
            return;
        }
        if self.ctx_menu.is_some() && ks.key == "escape" {
            self.ctx_menu = None;
            cx.notify();
            return;
        }
        if self.settings_open || self.popup_menu != PopupMenu::None {
            if ks.key == "escape" {
                self.settings_open = false;
                self.popup_menu = PopupMenu::None;
                cx.notify();
                return;
            }
            if self.popup_menu != PopupMenu::None {
                return;
            }
        }
        if self.env_modal_open && ks.key == "escape" {
            self.env_modal_open = false;
            self.active_field = ActiveField::None;
            self.persist();
            cx.notify();
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("v") {
            if let Some(item) = cx.read_from_clipboard() {
                if let Some(text) = item.text() {
                    if self.active_field == ActiveField::None
                        && text.trim_start().starts_with("curl ")
                    {
                        self.import_curl_from_clipboard(cx);
                    } else {
                        self.insert_at_cursor(&text);
                        cx.notify();
                    }
                }
            }
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("c") {
            if let Some(text) = self.current_field_text() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            } else {
                self.copy_selected_response_lines(cx);
            }
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("x") {
            if let Some(text) = self.current_field_text() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.push_undo_snapshot();
                self.mutate_active_field(|s| s.clear());
                self.cursor_pos = 0;
                cx.notify();
            }
            return;
        }
        if cmd && ks.key == "backspace" {
            self.push_undo_snapshot();
            self.mutate_active_field(|s| s.clear());
            self.cursor_pos = 0;
            cx.notify();
            return;
        }
        if cmd && ks.key == "left" {
            self.cursor_pos = 0;
            cx.notify();
            return;
        }
        if cmd && ks.key == "right" {
            self.cursor_pos = self
                .current_field_text()
                .map(|s| s.chars().count())
                .unwrap_or(0);
            cx.notify();
            return;
        }

        if self.active_field == ActiveField::None {
            if cmd && ks.key.eq_ignore_ascii_case("a") && self.resp_sel_end.is_some() {
                if let Some(lines) = self.active_response_lines() {
                    if !lines.is_empty() {
                        let last_row = lines.len() - 1;
                        let last_col = lines[last_row].chars().count();
                        self.resp_sel_anchor = Some((0, 0));
                        self.resp_sel_end = Some((last_row, last_col));
                        cx.notify();
                    }
                }
                return;
            }
            if let Some((row, col)) = self.resp_sel_end.or(self.resp_sel_anchor) {
                if let Some(lines) = self.active_response_lines() {
                    let max_row = lines.len().saturating_sub(1);
                    let cur_len = lines.get(row).map(|l| l.chars().count()).unwrap_or(0);
                    let next_pos = match ks.key.as_str() {
                        "left" if cmd => Some((row, 0)),
                        "right" if cmd => Some((row, cur_len)),
                        "left" => {
                            if col > 0 {
                                Some((row, col - 1))
                            } else if row > 0 {
                                let prev_len = lines[row - 1].chars().count();
                                Some((row - 1, prev_len))
                            } else {
                                Some((0, 0))
                            }
                        }
                        "right" => {
                            if col < cur_len {
                                Some((row, col + 1))
                            } else if row < max_row {
                                Some((row + 1, 0))
                            } else {
                                Some((row, cur_len))
                            }
                        }
                        "up" => {
                            let nr = row.saturating_sub(1);
                            let nl = lines.get(nr).map(|l| l.chars().count()).unwrap_or(0);
                            Some((nr, col.min(nl)))
                        }
                        "down" => {
                            let nr = (row + 1).min(max_row);
                            let nl = lines.get(nr).map(|l| l.chars().count()).unwrap_or(0);
                            Some((nr, col.min(nl)))
                        }
                        _ => None,
                    };
                    if let Some(pos) = next_pos {
                        if ks.modifiers.shift {
                            if self.resp_sel_anchor.is_none() {
                                self.resp_sel_anchor = Some((row, col));
                            }
                            self.resp_sel_end = Some(pos);
                        } else {
                            self.resp_sel_anchor = Some(pos);
                            self.resp_sel_end = Some(pos);
                        }
                        cx.notify();
                        return;
                    }
                }
            }
            if ks.key == "escape" && (self.resp_sel_anchor.is_some() || self.resp_ctx_menu.is_some())
            {
                self.resp_sel_anchor = None;
                self.resp_sel_end = None;
                self.resp_selecting = false;
                self.resp_ctx_menu = None;
                cx.notify();
            }
            return;
        }

        match ks.key.as_str() {
            "up" => {
                if self.cmd_palette_open {
                    self.cmd_selected_idx = self.cmd_selected_idx.saturating_sub(1);
                    cx.notify();
                } else if let ActiveField::DocsLine(idx) = self.active_field {
                    if idx > 0 {
                        let col = self.cursor_pos;
                        let target_len = self
                            .docs_lines()
                            .get(idx - 1)
                            .map(|l| l.chars().count())
                            .unwrap_or(0);
                        self.active_field = ActiveField::DocsLine(idx - 1);
                        self.cursor_pos = col.min(target_len);
                        self.marked_range = None;
                        cx.notify();
                    }
                }
            }
            "down" => {
                if self.cmd_palette_open {
                    self.cmd_selected_idx = (self.cmd_selected_idx + 1).min(11);
                    cx.notify();
                } else if let ActiveField::DocsLine(idx) = self.active_field {
                    let lines = self.docs_lines();
                    if idx + 1 < lines.len() {
                        let col = self.cursor_pos;
                        let target_len = lines[idx + 1].chars().count();
                        self.active_field = ActiveField::DocsLine(idx + 1);
                        self.cursor_pos = col.min(target_len);
                        self.marked_range = None;
                        cx.notify();
                    }
                }
            }
            "left" => {
                self.cursor_pos = self.cursor_pos.saturating_sub(1);
                cx.notify();
            }
            "right" => {
                let max_len = self
                    .current_field_text()
                    .map(|s| s.chars().count())
                    .unwrap_or(0);
                self.cursor_pos = (self.cursor_pos + 1).min(max_len);
                cx.notify();
            }
            "home" => {
                self.cursor_pos = 0;
                cx.notify();
            }
            "end" => {
                self.cursor_pos = self
                    .current_field_text()
                    .map(|s| s.chars().count())
                    .unwrap_or(0);
                cx.notify();
            }
            "backspace" => {
                if let ActiveField::DocsLine(idx) = self.active_field {
                    if self.cursor_pos == 0 && idx > 0 {
                        let mut lines = self.docs_lines();
                        if idx < lines.len() {
                            let cur = lines.remove(idx);
                            let prev_len = lines[idx - 1].chars().count();
                            lines[idx - 1].push_str(&cur);
                            self.set_docs_lines(lines);
                            self.active_field = ActiveField::DocsLine(idx - 1);
                            self.cursor_pos = prev_len;
                            self.marked_range = None;
                            cx.notify();
                            return;
                        }
                    }
                }
                self.backspace_at_cursor();
                cx.notify();
            }
            "delete" => {
                self.delete_at_cursor();
                cx.notify();
            }
            "tab" => {
                match self.active_field.clone() {
                    ActiveField::Body
                    | ActiveField::Docs
                    | ActiveField::DocsLine(_)
                    | ActiveField::PluginParams
                    | ActiveField::PreScript
                    | ActiveField::PostScript => {
                        self.insert_at_cursor("  ");
                    }
                    ActiveField::PluginService => self.set_active_field(ActiveField::PluginMethod),
                    ActiveField::PluginMethod => self.set_active_field(ActiveField::PluginParams),
                    ActiveField::NewEnvKey => self.set_active_field(ActiveField::NewEnvVal),
                    ActiveField::ProxyHost => self.set_active_field(ActiveField::ProxyPort),
                    ActiveField::ProxyPort => self.set_active_field(ActiveField::ProxyUser),
                    ActiveField::ProxyUser => self.set_active_field(ActiveField::ProxyPass),
                    ActiveField::ProxyPass => self.set_active_field(ActiveField::ProxyNoProxy),
                    ActiveField::ParamKey(i) => self.set_active_field(ActiveField::ParamVal(i)),
                    ActiveField::ParamVal(i) => self.set_active_field(ActiveField::ParamKey(i + 1)),
                    ActiveField::HeaderKey(i) => self.set_active_field(ActiveField::HeaderVal(i)),
                    ActiveField::HeaderVal(i) => self.set_active_field(ActiveField::HeaderKey(i + 1)),
                    _ => {}
                }
                cx.notify();
            }
            "enter" => {
                if self.active_field == ActiveField::NewWorkspaceName {
                    self.create_workspace(cx);
                } else if self.active_field == ActiveField::FieldNoteText {
                    self.commit_field_note_modal(cx);
                } else if matches!(self.active_field, ActiveField::FieldNoteInline(_)) {
                    self.active_field = ActiveField::None;
                    self.persist();
                } else if self.active_field == ActiveField::WsdlUrl {
                    self.start_wsdl_import(cx);
                } else if self.active_field == ActiveField::SaveReqName {
                    self.confirm_save_modal(cx);
                } else if self.active_field == ActiveField::SaveNewFolderName {
                    self.create_folder_in_save_modal(cx);
                } else if self.active_field == ActiveField::CmdPalette {
                    self.execute_top_palette_match(cx);
                } else if self.active_field == ActiveField::Url {
                    self.active_field = ActiveField::None;
                    self.send_active_request(cx);
                } else if self.active_field == ActiveField::ReqName {
                    self.active_field = ActiveField::None;
                    self.persist();
                    self.show_toast("已重命名接口", cx);
                } else if matches!(self.active_field, ActiveField::NewEnvKey | ActiveField::NewEnvVal) {
                    self.commit_new_env_var(cx);
                } else if let ActiveField::DocsLine(idx) = self.active_field {
                    let mut lines = self.docs_lines();
                    if idx >= lines.len() {
                        lines.resize(idx + 1, String::new());
                    }
                    let cur = lines[idx].clone();
                    let chars: Vec<char> = cur.chars().collect();
                    let split_at = self.cursor_pos.min(chars.len());
                    let left: String = chars[..split_at].iter().collect();
                    let right: String = chars[split_at..].iter().collect();
                    let next_prefix = if left.trim_start().starts_with("- ")
                        && left.trim() != "-"
                    {
                        "- "
                    } else if left.trim_start().starts_with("* ") && left.trim() != "*" {
                        "* "
                    } else {
                        ""
                    };
                    lines[idx] = left;
                    let new_line = format!("{next_prefix}{right}");
                    let new_col = next_prefix.chars().count();
                    lines.insert(idx + 1, new_line);
                    self.set_docs_lines(lines);
                    self.active_field = ActiveField::DocsLine(idx + 1);
                    self.cursor_pos = new_col;
                    self.marked_range = None;
                    cx.notify();
                } else if matches!(
                    self.active_field,
                    ActiveField::Body
                        | ActiveField::Docs
                        | ActiveField::PluginParams
                        | ActiveField::PreScript
                        | ActiveField::PostScript
                        | ActiveField::ToolboxInput
                        | ActiveField::KvBulk(_)
                ) {
                    self.insert_at_cursor("\n");
                    cx.notify();
                }
            }
            "escape" => {
                if self.active_field == ActiveField::Search && !self.search_query.is_empty() {
                    self.search_query.clear();
                    self.cursor_pos = 0;
                } else if self.active_field == ActiveField::RespSearch && !self.resp_search.is_empty() {
                    self.resp_search.clear();
                    self.cursor_pos = 0;
                } else {
                    self.active_field = ActiveField::None;
                }
                cx.notify();
            }
            "space" => {
                // Handled by EntityInputHandler for native IME compatibility
            }
            _ => {
                // Printable characters & Chinese IME composition are delivered via EntityInputHandler
            }
        }
    }

    fn visible_tree_rows(&self) -> Vec<(TreeNode, usize)> {
        let Some(ws) = self.active_workspace() else {
            return vec![];
        };
        let query = self.search_query.trim().to_lowercase();
        if !query.is_empty() {
            return ws
                .nodes
                .iter()
                .filter(|n| {
                    n.is_request()
                        && n.is_draft != Some(true)
                        && (n.name.to_lowercase().contains(&query)
                            || n.url_str().to_lowercase().contains(&query))
                })
                .take(200)
                .cloned()
                .map(|n| (n, 0))
                .collect();
        }

        let mut children_map: HashMap<Option<String>, Vec<&TreeNode>> = HashMap::new();
        for n in &ws.nodes {
            if n.is_draft == Some(true) {
                continue;
            }
            children_map.entry(n.parent_id.clone()).or_default().push(n);
        }

        let mut out = Vec::new();
        fn walk(
            parent: Option<String>,
            depth: usize,
            map: &HashMap<Option<String>, Vec<&TreeNode>>,
            expanded: &HashSet<String>,
            out: &mut Vec<(TreeNode, usize)>,
        ) {
            if let Some(list) = map.get(&parent) {
                for node in list {
                    out.push(((*node).clone(), depth));
                    if !node.is_request() && expanded.contains(&node.id) {
                        walk(Some(node.id.clone()), depth + 1, map, expanded, out);
                    }
                }
            }
        }
        walk(None, 0, &children_map, &self.expanded, &mut out);
        out
    }

    fn render_topbar(
        &self,
        theme: &AppTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ws_name = self
            .active_workspace()
            .map(|w| w.name.clone())
            .unwrap_or_else(|| "WePost".to_string());
        let breadcrumb = self.active_breadcrumb();
        let fullscreen = window.is_fullscreen();

        #[cfg(target_os = "macos")]
        let left_pad = if fullscreen { px(12.0) } else { px(78.0) };
        #[cfg(not(target_os = "macos"))]
        let left_pad = px(12.0);

        div()
            .id("topbar-drag")
            .h(px(38.0))
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .pl(left_pad)
            .pr(px(12.0))
            .bg(theme.bg_window)
            .border_b_1()
            .border_color(theme.border_hairline)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, window, _| {
                    if ev.click_count >= 2 {
                        this.topbar_drag_origin = None;
                        window.zoom_window();
                    } else {
                        this.topbar_drag_origin = Some(ev.position);
                    }
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .id("btn-ws-switcher")
                            .flex_shrink_0()
                            .h(px(24.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(theme.bg_surface)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .whitespace_nowrap()
                            .child(ws_name)
                            .child(icon_svg("icons/chevron-down.svg", px(11.0), theme.text_muted))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.popup_menu = if this.popup_menu == PopupMenu::Workspace {
                                        PopupMenu::None
                                    } else {
                                        PopupMenu::Workspace
                                    };
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(if self.active_field == ActiveField::ReqName {
                        div()
                            .id("topbar-req-rename")
                            .w(px(240.0))
                            .h(px(24.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(theme.border_focus)
                            .flex()
                            .items_center()
                            .cursor_text()
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .whitespace_nowrap()
                            .truncate()
                            .child(format!(
                                "{}|",
                                self.active_request()
                                    .map(|r| r.name.as_str())
                                    .unwrap_or("")
                            ))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .into_any_element()
                    } else {
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_muted)
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(breadcrumb),
                            )
                            .when(self.active_req_id.is_some(), |d| {
                                d.child(
                                    div()
                                        .id("btn-rename-req")
                                        .w(px(20.0))
                                        .h(px(20.0))
                                        .rounded(px(4.0))
                                        .flex_shrink_0()
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .child(icon_svg(
                                            "icons/pencil.svg",
                                            px(11.0),
                                            theme.text_muted,
                                        ))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.active_field = ActiveField::ReqName;
                                                cx.notify();
                                            }),
                                        ),
                                )
                            })
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .child(
                        div()
                            .id("btn-open-power")
                            .w(px(28.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .bg(if self.power_modal_open {
                                theme.bg_active
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(icon_svg(
                                "icons/terminal.svg",
                                px(14.0),
                                if self.power_modal_open {
                                    theme.accent
                                } else {
                                    theme.text_secondary
                                },
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.power_modal_open = !this.power_modal_open;
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-open-toolbox")
                            .w(px(28.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .bg(if self.toolbox_open {
                                theme.bg_active
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(icon_svg(
                                "icons/shield.svg",
                                px(14.5),
                                if self.toolbox_open {
                                    theme.accent
                                } else {
                                    theme.text_secondary
                                },
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toolbox_open = !this.toolbox_open;
                                    if this.toolbox_open {
                                        this.set_active_field(ActiveField::ToolboxInput);
                                    }
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-toggle-split")
                            .w(px(28.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(icon_svg(
                                if self.split_horizontal {
                                    "icons/columns.svg"
                                } else {
                                    "icons/rows.svg"
                                },
                                px(14.5),
                                theme.text_secondary,
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.split_horizontal = !this.split_horizontal;
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-toggle-sidebar")
                            .w(px(28.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(icon_svg(
                                "icons/panel-left.svg",
                                px(14.5),
                                if self.sidebar_open {
                                    theme.text_primary
                                } else {
                                    theme.text_muted
                                },
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.sidebar_open = !this.sidebar_open;
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-toggle-theme")
                            .w(px(28.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(icon_svg(
                                if theme.is_dark {
                                    "icons/sun.svg"
                                } else {
                                    "icons/moon.svg"
                                },
                                px(14.5),
                                theme.text_secondary,
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    let next_dark = if this.data.theme_mode == "dark" {
                                        false
                                    } else if this.data.theme_mode == "light" {
                                        true
                                    } else {
                                        !this.data.dark_mode
                                    };
                                    this.data.dark_mode = next_dark;
                                    this.data.theme_mode = if next_dark {
                                        "dark".to_string()
                                    } else {
                                        "light".to_string()
                                    };
                                    this.persist();
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-open-settings")
                            .w(px(28.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .bg(if self.settings_open {
                                theme.bg_active
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(icon_svg(
                                "icons/settings.svg",
                                px(14.5),
                                theme.text_secondary,
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.settings_open = !this.settings_open;
                                    this.env_modal_open = false;
                                    this.popup_menu = PopupMenu::None;
                                    this.active_field = ActiveField::None;
                                    if this.settings_open {
                                        this.plugins = list_plugins();
                                    }
                                    cx.notify();
                                }),
                            ),
                    ),
            )
    }

    fn render_sidebar(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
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

        div()
            .w(px(sb_width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(theme.bg_sidebar)
            .border_r_1()
            .border_color(theme.border_hairline)
            .child(
                div()
                    .h(px(36.0))
                    .px(px(8.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme.border_hairline)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .p(px(2.0))
                            .rounded(px(6.0))
                            .bg(theme.bg_subtle)
                            .child(
                                div()
                                    .id("sb-tab-collections")
                                    .h(px(22.0))
                                    .px(px(7.0))
                                    .rounded(px(4.5))
                                    .bg(if self.sidebar_tab == SidebarTab::Collections {
                                        theme.bg_surface
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(11.0))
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
                                    .child(format!("集合 {req_count}"))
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
                                    .h(px(22.0))
                                    .px(px(7.0))
                                    .rounded(px(4.5))
                                    .bg(if self.sidebar_tab == SidebarTab::History {
                                        theme.bg_surface
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(11.0))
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
                                        format!("历史 {hist_count}")
                                    } else {
                                        "历史".to_string()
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
                            .child(
                                div()
                                    .id("btn-import-curl")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(5.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg(
                                        "icons/terminal.svg",
                                        px(13.0),
                                        theme.text_muted,
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.import_curl_from_clipboard(cx);
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-locate-active")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(5.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg(
                                        "icons/locate.svg",
                                        px(13.5),
                                        theme.text_muted,
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(id) = this.active_req_id.clone() {
                                                this.locate_request_in_sidebar(&id, cx);
                                            } else {
                                                this.show_toast("当前未打开任何接口", cx);
                                            }
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-collapse-all")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(5.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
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
                                                        .filter(|n| !n.is_request() && n.parent_id.is_none())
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
                            .child(
                                div()
                                    .id("btn-new-req")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(5.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg("icons/plus.svg", px(14.0), theme.text_secondary))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.create_new_request(cx);
                                        }),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(7.0))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(theme.border_hairline)
                    .child(
                        div()
                            .id("sidebar-search")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(7.0))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(if search_focused {
                                theme.border_focus
                            } else {
                                theme.border_subtle
                            })
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_text()
                            .min_w_0()
                            .overflow_hidden()
                            .child(icon_svg("icons/search.svg", px(13.0), theme.text_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.0))
                                    .text_color(if self.search_query.is_empty() {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(if self.search_query.is_empty() {
                                        if search_focused {
                                            "输入关键词筛选...".to_string()
                                        } else {
                                            "搜索接口名或 URL...".to_string()
                                        }
                                    } else {
                                        format!(
                                            "{}{}",
                                            self.search_query,
                                            if search_focused { "|" } else { "" }
                                        )
                                    }),
                            )
                            .when(!self.search_query.is_empty(), |d| {
                                d.child(
                                    div()
                                        .font_family("Menlo")
                                        .text_size(px(10.0))
                                        .text_color(theme.text_muted)
                                        .flex_shrink_0()
                                        .child(format!("{}", rows.len())),
                                )
                                .child(
                                    div()
                                        .id("btn-clear-search")
                                        .w(px(16.0))
                                        .h(px(16.0))
                                        .rounded(px(4.0))
                                        .flex_shrink_0()
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .child(icon_svg("icons/x.svg", px(10.5), theme.text_muted))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.search_query.clear();
                                                cx.notify();
                                            }),
                                        ),
                                )
                            })
                            .when(!self.search_query.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("btn-clear-search")
                                        .w(px(16.0))
                                        .h(px(16.0))
                                        .rounded(px(4.0))
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .child(icon_svg("icons/x.svg", px(11.0), theme.text_muted))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.search_query.clear();
                                                cx.notify();
                                            }),
                                        ),
                                )
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.active_field = ActiveField::Search;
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
                    .children(self.data.history.iter().map(|h| {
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
                                                    .font_family("Menlo")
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
                                            .font_family("Menlo")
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
                                    .font_family("Menlo")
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
                                        let exists = this.active_workspace().is_some_and(|w| {
                                            w.nodes.iter().any(|n| &n.id == rid)
                                        });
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
                    .id("sidebar-tree-scroll")
                    .track_scroll(&self.sidebar_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(6.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.5))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.popup_menu = PopupMenu::None;
                            this.ctx_menu = None;
                            this.tab_ctx_menu = None;
                            this.resp_ctx_menu = None;
                            this.sidebar_blank_ctx_menu = Some((ev.position.x, ev.position.y));
                            cx.notify();
                        }),
                    )
                    .children(rows.into_iter().map(|(node, depth)| {
                        let is_req = node.is_request();
                        let is_active = self.active_req_id.as_deref() == Some(&node.id);
                        let is_expanded = self.expanded.contains(&node.id);
                        let node_id = node.id.clone();
                        let ctx_id = node.id.clone();
                        let del_id = node.id.clone();
                        let capped_depth = depth.min(5);
                        let base_indent = 8.0 + (capped_depth as f32) * 14.0;
                        // Align request badges under sibling folder icons (past the chevron slot)
                        let indent = px(if is_req && capped_depth > 0 {
                            base_indent + 14.0
                        } else {
                            base_indent
                        });

                        let row = div()
                            .id(SharedString::from(format!("tree-{}", node.id)))
                            .group("tree-row")
                            .h(px(28.0))
                            .w_full()
                            .flex_shrink_0()
                            .pl(indent)
                            .pr(px(6.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .bg(if is_active {
                                theme.accent_soft
                            } else {
                                gpui::transparent_black()
                            })
                            .relative()
                            .children((0..capped_depth).map(|lvl| {
                                let gx = 8.0 + (lvl as f32) * 14.0 + 6.0;
                                div()
                                    .absolute()
                                    .left(px(gx))
                                    .top(px(0.0))
                                    .bottom(px(0.0))
                                    .w(px(1.0))
                                    .bg(theme.border_hairline)
                            }))
                            .when(is_active, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .left(px(3.0))
                                        .top(px(5.0))
                                        .bottom(px(5.0))
                                        .w(px(2.5))
                                        .rounded_full()
                                        .bg(theme.accent),
                                )
                            })
                            .hover(|s| s.bg(theme.bg_hover))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.popup_menu = PopupMenu::None;
                                    this.ctx_menu = Some((
                                        ctx_id.clone(),
                                        ev.position.x,
                                        ev.position.y,
                                    ));
                                    cx.notify();
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.ctx_menu = None;
                                    if is_req {
                                        this.select_request(node_id.clone(), cx);
                                    } else {
                                        if this.expanded.contains(&node_id) {
                                            this.expanded.remove(&node_id);
                                        } else {
                                            this.expanded.insert(node_id.clone());
                                        }
                                        cx.notify();
                                    }
                                }),
                            );

                        if is_req {
                            let raw_m = node.method_str();
                            let short_m = method_short_label(raw_m);
                            let m_col = method_color(theme, raw_m);
                            let m_bg = method_tint_bg(theme, raw_m);
                            row.child(
                                div()
                                    .w(px(36.0))
                                    .h(px(18.0))
                                    .flex_shrink_0()
                                    .rounded(px(4.0))
                                    .bg(m_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(9.5))
                                    .font_family("Menlo")
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(m_col)
                                    .whitespace_nowrap()
                                    .child(short_m),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.0))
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
                                    .id(SharedString::from(format!("del-{}", del_id)))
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
                                    .child(icon_svg("icons/trash.svg", px(11.0), theme.text_muted))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.request_delete_node(del_id.clone(), cx);
                                        }),
                                    ),
                            )
                        } else {
                            let is_collection = node.node_type == "collection";
                            row.child(icon_svg(
                                if is_expanded {
                                    "icons/chevron-down.svg"
                                } else {
                                    "icons/chevron-right.svg"
                                },
                                px(13.0),
                                theme.text_muted,
                            ))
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
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.5))
                                    .font_weight(if is_collection {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(theme.text_primary)
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(node.name),
                            )
                        }
                    }))
                    .into_any_element()
            })
    }

    fn render_tabbar(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let ws = self.active_workspace();
        let tab_count = self.open_tabs.len();
        div()
            .h(px(36.0))
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(8.0))
            .bg(theme.bg_window)
            .border_b_1()
            .border_color(theme.border_hairline)
            .child(
                div()
                    .id("tabbar-scroll")
                    .track_scroll(&self.tabbar_scroll)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .children(self.open_tabs.iter().filter_map(|tab_id| {
                        let node = ws?.nodes.iter().find(|n| &n.id == tab_id)?;
                        let is_active = self.active_req_id.as_deref() == Some(tab_id.as_str());
                        let is_dirty =
                            self.dirty_ids.contains(tab_id) || node.is_draft == Some(true);
                        let id_select = tab_id.clone();
                        let id_close = tab_id.clone();
                        let id_mid_close = tab_id.clone();
                        let id_ctx = tab_id.clone();
                        let raw_m = node.method_str();
                        let short_m = method_short_label(raw_m);
                        let m_col = method_color(theme, raw_m);
                        Some(
                            div()
                                .id(SharedString::from(format!("tab-{tab_id}")))
                                .h(px(26.0))
                                .max_w(px(200.0))
                                .flex_shrink_0()
                                .px(px(9.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .bg(if is_active {
                                    theme.bg_surface
                                } else {
                                    gpui::transparent_black()
                                })
                                .border_1()
                                .border_color(if is_active {
                                    theme.border_subtle
                                } else {
                                    gpui::transparent_black()
                                })
                                .hover(|s| s.bg(theme.bg_hover))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.tab_ctx_menu = None;
                                        this.select_request(id_select.clone(), cx);
                                    }),
                                )
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.popup_menu = PopupMenu::None;
                                        this.ctx_menu = None;
                                        this.tab_ctx_menu =
                                            Some((id_ctx.clone(), ev.position.x, ev.position.y));
                                        cx.notify();
                                    }),
                                )
                                .on_mouse_down(
                                    MouseButton::Middle,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.close_tab(&id_mid_close, cx);
                                    }),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(10.0))
                                        .font_family("Menlo")
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(m_col)
                                        .whitespace_nowrap()
                                        .child(short_m),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(11.5))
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
                                        .child(node.name.clone()),
                                )
                                .when(is_dirty, |d| {
                                    d.child(
                                        div()
                                            .w(px(6.0))
                                            .h(px(6.0))
                                            .rounded_full()
                                            .bg(theme.status_warn)
                                            .flex_shrink_0(),
                                    )
                                })
                                .child(
                                    div()
                                        .id(SharedString::from(format!("tab-x-{tab_id}")))
                                        .w(px(16.0))
                                        .h(px(16.0))
                                        .rounded(px(4.0))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .child(icon_svg("icons/x.svg", px(11.0), theme.text_muted))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.close_tab(&id_close, cx);
                                            }),
                                        ),
                                ),
                        )
                    })),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .pl(px(4.0))
                    .border_l_1()
                    .border_color(theme.border_hairline)
                    .child(
                        div()
                            .id("tab-add-btn")
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(5.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(icon_svg("icons/plus.svg", px(13.0), theme.text_secondary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.create_new_request(cx);
                                }),
                            ),
                    )
                    .when(tab_count >= 1, |d| {
                        d.child(
                            div()
                                .id("tab-dropdown-btn")
                                .h(px(24.0))
                                .px(px(6.0))
                                .rounded(px(5.0))
                                .bg(if self.popup_menu == PopupMenu::TabList {
                                    theme.bg_active
                                } else {
                                    gpui::transparent_black()
                                })
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .gap(px(3.0))
                                .cursor_pointer()
                                .font_family("Menlo")
                                .text_size(px(10.5))
                                .text_color(theme.text_muted)
                                .when(tab_count > 1, |el| el.child(format!("{tab_count}")))
                                .child(icon_svg("icons/chevron-down.svg", px(11.5), theme.text_muted))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.tab_ctx_menu = None;
                                        this.popup_menu = if this.popup_menu == PopupMenu::TabList {
                                            PopupMenu::None
                                        } else {
                                            PopupMenu::TabList
                                        };
                                        cx.notify();
                                    }),
                                ),
                        )
                    }),
            )
    }

    fn render_url_bar(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(req) = self.active_request() else {
            return div().into_any_element();
        };

        let raw_m = req.method_str();
        let short_m = method_short_label(raw_m);
        let m_col = method_color(theme, raw_m);
        let url_focused = self.active_field == ActiveField::Url;
        let raw_url = req.url_str().to_string();
        let env_vars = self
            .active_env()
            .map(|e| e.vars.clone())
            .unwrap_or_default();
        let is_loading = matches!(self.responses.get(&req.id), Some(ResponseState::Loading));

        let mut url_tokens: Vec<(String, bool, Option<String>)> = Vec::new();
        {
            let bytes = raw_url.as_bytes();
            let mut i = 0;
            let mut lit_start = 0;
            while i < bytes.len() {
                if i + 1 < bytes.len() && bytes[i] == b'{' && bytes[i + 1] == b'{' {
                    if let Some(end_rel) = raw_url[i + 2..].find("}}") {
                        if i > lit_start {
                            url_tokens.push((raw_url[lit_start..i].to_string(), false, None));
                        }
                        let raw_var = raw_url[i..i + 2 + end_rel + 2].to_string();
                        let var_name = raw_url[i + 2..i + 2 + end_rel].trim().to_string();
                        let val = env_vars.get(&var_name).cloned();
                        url_tokens.push((raw_var, true, val));
                        i += 2 + end_rel + 2;
                        lit_start = i;
                        continue;
                    }
                }
                let ch = raw_url[i..].chars().next().unwrap();
                i += ch.len_utf8();
            }
            if lit_start < raw_url.len() {
                url_tokens.push((raw_url[lit_start..].to_string(), false, None));
            }
        }

        div()
            .w_full()
            .flex_shrink_0()
            .px(px(14.0))
            .py(px(10.0))
            .bg(theme.bg_surface)
            .border_b_1()
            .border_color(theme.border_hairline)
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(36.0))
                            .rounded(px(8.0))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(if url_focused {
                                theme.border_focus
                            } else {
                                theme.border_subtle
                            })
                            .shadow(if url_focused {
                                vec![BoxShadow {
                                    color: theme.accent_ring,
                                    offset: point(px(0.0), px(0.0)),
                                    blur_radius: px(0.0),
                                    spread_radius: px(3.0),
                                    inset: false,
                                }]
                            } else {
                                shadow_sm(theme)
                            })
                            .flex()
                            .items_center()
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("btn-method")
                                    .h_full()
                                    .px(px(12.0))
                                    .flex_shrink_0()
                                    .bg(if self.popup_menu == PopupMenu::Method {
                                        theme.bg_subtle
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| s.bg(theme.bg_subtle))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .border_r_1()
                                    .border_color(theme.border_hairline)
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_family("Menlo")
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(m_col)
                                            .whitespace_nowrap()
                                            .child(short_m),
                                    )
                                    .child(icon_svg(
                                        "icons/chevron-down.svg",
                                        px(11.5),
                                        theme.text_muted,
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.popup_menu =
                                                if this.popup_menu == PopupMenu::Method {
                                                    PopupMenu::None
                                                } else {
                                                    PopupMenu::Method
                                                };
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("input-url")
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .px(px(10.0))
                                    .flex()
                                    .items_center()
                                    .overflow_hidden()
                                    .cursor_text()
                                    .font_family("Menlo")
                                    .text_size(px(12.5))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.popup_menu = PopupMenu::None;
                                            this.active_field = ActiveField::Url;
                                            cx.notify();
                                        }),
                                    )
                                    .when(raw_url.is_empty(), |d| {
                                        d.text_color(theme.text_muted)
                                            .whitespace_nowrap()
                                            .child("https://api.example.com/v1/...")
                                    })
                                    .when(!raw_url.is_empty(), |d| {
                                        d.children(url_tokens.into_iter().map(
                                            |(seg, is_var, resolved)| {
                                                if is_var {
                                                    if url_focused {
                                                        let var_col = if resolved.is_some() {
                                                            theme.badge_get
                                                        } else {
                                                            theme.status_warn
                                                        };
                                                        let mut var_bg = var_col;
                                                        var_bg.a =
                                                            if theme.is_dark { 0.16 } else { 0.11 };
                                                        div()
                                                            .px(px(4.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(var_bg)
                                                            .text_color(var_col)
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .whitespace_nowrap()
                                                            .child(seg)
                                                    } else if let Some(val) = resolved {
                                                        div()
                                                            .text_color(theme.text_muted)
                                                            .whitespace_nowrap()
                                                            .child(val)
                                                    } else {
                                                        let mut warn_bg = theme.status_warn;
                                                        warn_bg.a =
                                                            if theme.is_dark { 0.16 } else { 0.11 };
                                                        div()
                                                            .px(px(4.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(warn_bg)
                                                            .text_color(theme.status_warn)
                                                            .whitespace_nowrap()
                                                            .child(seg)
                                                    }
                                                } else {
                                                    div()
                                                        .text_color(theme.text_primary)
                                                        .whitespace_nowrap()
                                                        .child(seg)
                                                }
                                            },
                                        ))
                                        .when(url_focused, |d| {
                                            d.child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(15.0))
                                                    .bg(theme.border_focus),
                                            )
                                        })
                                    }),
                            )
                            .child(
                                div()
                                    .id("btn-copy-curl")
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .rounded(px(6.0))
                                    .flex_shrink_0()
                                    .hover(|s| s.bg(theme.bg_subtle))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg("icons/terminal.svg", px(13.5), theme.text_muted))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(r) = this.active_request() {
                                                let curl = build_curl_command(r, this.active_env());
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    curl,
                                                ));
                                                this.status_toast =
                                                    Some("已复制 cURL 命令".to_string());
                                                cx.notify();
                                            }
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-save-req")
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .mr(px(4.0))
                                    .rounded(px(6.0))
                                    .flex_shrink_0()
                                    .hover(|s| s.bg(theme.bg_subtle))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg("icons/save.svg", px(13.5), theme.text_muted))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.handle_save_request(cx);
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-send")
                            .h(px(36.0))
                            .px(px(16.0))
                            .flex_shrink_0()
                            .rounded(px(8.0))
                            .bg(if is_loading {
                                theme.status_err
                            } else {
                                theme.accent
                            })
                            .shadow(shadow_accent(theme))
                            .hover(|s| {
                                s.bg(if is_loading {
                                    theme.status_err
                                } else {
                                    theme.accent_hover
                                })
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.accent_fg)
                            .whitespace_nowrap()
                            .when(is_loading, |d| {
                                d.child(render_loading_dots("send-dots", theme.accent_fg, 4.0))
                                    .child("取消")
                            })
                            .when(!is_loading, |d| {
                                d.child("发送").child(icon_svg(
                                    "icons/arrow-up.svg",
                                    px(13.5),
                                    theme.accent_fg,
                                ))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if is_loading {
                                        this.cancel_active_request(cx);
                                    } else {
                                        this.send_active_request(cx);
                                    }
                                }),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// Spreadsheet-style KV table with an automatic trailing blank row (zero manual "+ Add" button!).
    fn render_kv_table(
        &self,
        theme: &AppTheme,
        items: &[KVItem],
        is_header: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key_col_title = if is_header { "请求头名" } else { "参数名" };
        let scroll_id = if is_header {
            "req-headers-scroll"
        } else {
            "req-params-scroll"
        };
        let is_bulk = if is_header {
            self.kv_bulk_headers
        } else {
            self.kv_bulk_params
        };
        let show_desc = self.data.show_kv_description;
        let bulk_focused = self.active_field == ActiveField::KvBulk(is_header);

        // Always append one ghost row at the bottom if the last row is non-empty (or list is empty)
        let need_ghost = items
            .last()
            .map(|last| !last.key.is_empty() || !last.value.is_empty())
            .unwrap_or(true);
        let row_count = items.len() + if need_ghost { 1 } else { 0 };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                // Compact toolbar for Bulk Paste & Bulk Edit
                div()
                    .h(px(30.0))
                    .px(px(12.0))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(theme.border_hairline)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child(if is_bulk {
                                if is_header {
                                    "每行一条 Key: Value（// 开头表示禁用）"
                                } else {
                                    "每行一条 key=value 或 key: value（// 开头表示禁用）"
                                }
                            } else if is_header {
                                "HTTP 请求头"
                            } else {
                                "Query 查询参数"
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .when(!is_bulk, |d| {
                                d.child(
                                    div()
                                        .id(SharedString::from(format!("btn-kv-paste-{is_header}")))
                                        .px(px(7.0))
                                        .py(px(2.0))
                                        .rounded(px(5.0))
                                        .bg(theme.bg_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .cursor_pointer()
                                        .text_size(px(10.5))
                                        .text_color(theme.text_secondary)
                                        .whitespace_nowrap()
                                        .child("批量粘贴")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.paste_kv_bulk_from_clipboard(is_header, cx);
                                            }),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id(SharedString::from(format!("btn-kv-bulk-{is_header}")))
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded(px(5.0))
                                    .bg(if is_bulk {
                                        theme.accent
                                    } else {
                                        theme.bg_subtle
                                    })
                                    .hover(|s| {
                                        if is_bulk {
                                            s.bg(theme.accent_hover)
                                        } else {
                                            s.bg(theme.bg_hover)
                                        }
                                    })
                                    .cursor_pointer()
                                    .text_size(px(10.5))
                                    .font_weight(if is_bulk {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if is_bulk {
                                        theme.accent_fg
                                    } else {
                                        theme.text_secondary
                                    })
                                    .whitespace_nowrap()
                                    .child(if is_bulk { "完成编辑" } else { "批量编辑" })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_kv_bulk(is_header, cx);
                                        }),
                                    ),
                            ),
                    ),
            )
            .child(if is_bulk {
                let caret_text = if bulk_focused {
                    self.render_with_caret(&self.kv_bulk_text, true)
                } else {
                    self.kv_bulk_text.clone()
                };
                let bulk_lines: Vec<String> = caret_text.split('\n').map(str::to_string).collect();
                div()
                    .id(SharedString::from(format!("kv-bulk-ed-{is_header}")))
                    .flex_1()
                    .w_full()
                    .min_w_0()
                    .min_h_0()
                    .px(px(14.0))
                    .py(px(10.0))
                    .bg(theme.bg_surface)
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .cursor_text()
                    .font_family("Menlo")
                    .text_size(px(12.0))
                    .line_height(px(20.0))
                    .flex()
                    .flex_col()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.set_active_field(ActiveField::KvBulk(is_header));
                            cx.notify();
                        }),
                    )
                    .when(self.kv_bulk_text.is_empty() && !bulk_focused, |d| {
                        d.text_color(theme.text_muted).child(if is_header {
                            "Authorization: Bearer xxx\nContent-Type: application/json"
                        } else {
                            "page=1\npageSize=20"
                        })
                    })
                    .when(!self.kv_bulk_text.is_empty() || bulk_focused, |d| {
                        d.children(bulk_lines.into_iter().enumerate().map(|(li, l)| {
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_start()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(24.0))
                                        .flex_shrink_0()
                                        .text_right()
                                        .text_size(px(10.5))
                                        .text_color(theme.text_muted)
                                        .child(format!("{}", li + 1)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(theme.text_primary)
                                        .child(if l.is_empty() { " ".to_string() } else { l }),
                                )
                        }))
                    })
                    .into_any_element()
            } else {
                div()
                    .id(scroll_id)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(12.0))
                    .child(
                        div()
                            .w_full()
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(theme.border_hairline)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(30.0))
                                    .px(px(8.0))
                                    .bg(theme.bg_subtle)
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child(div().w(px(20.0)).flex_shrink_0())
                                    .child(div().flex_1().child(key_col_title))
                                    .child(div().flex_1().child("值"))
                                    .when(show_desc, |d| d.child(div().flex_1().child("备注")))
                                    .child(div().w(px(24.0)).flex_shrink_0()),
                            )
                            .children((0..row_count).map(|idx| {
                                let is_ghost = idx >= items.len();
                                let (key_str, val_str, desc_str, enabled) =
                                    if let Some(item) = items.get(idx) {
                                        (
                                            item.key.clone(),
                                            item.value.clone(),
                                            item.description.clone().unwrap_or_default(),
                                            item.enabled,
                                        )
                                    } else {
                                        (String::new(), String::new(), String::new(), true)
                                    };
                                let k_field = if is_header {
                                    ActiveField::HeaderKey(idx)
                                } else {
                                    ActiveField::ParamKey(idx)
                                };
                                let v_field = if is_header {
                                    ActiveField::HeaderVal(idx)
                                } else {
                                    ActiveField::ParamVal(idx)
                                };
                                let d_field = if is_header {
                                    ActiveField::HeaderDesc(idx)
                                } else {
                                    ActiveField::ParamDesc(idx)
                                };
                                let k_focus = self.active_field == k_field;
                                let v_focus = self.active_field == v_field;
                                let d_focus = self.active_field == d_field;
                                let is_last = idx + 1 == row_count;

                                let mut row = div()
                                    .h(px(32.0))
                                    .px(px(8.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .opacity(if enabled { 1.0 } else { 0.45 });
                                if !is_last {
                                    row = row.border_b_1().border_color(theme.border_hairline);
                                }

                                row.child(if is_ghost {
                                    div().w(px(20.0)).flex_shrink_0().into_any_element()
                                } else {
                                    div()
                                        .id(SharedString::from(format!(
                                            "kv-chk-{}-{}",
                                            is_header, idx
                                        )))
                                        .w(px(16.0))
                                        .h(px(16.0))
                                        .mx(px(2.0))
                                        .rounded(px(4.0))
                                        .flex_shrink_0()
                                        .border_1()
                                        .border_color(if enabled {
                                            theme.accent
                                        } else {
                                            theme.border_subtle
                                        })
                                        .bg(if enabled {
                                            theme.accent
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .when(enabled, |d| {
                                            d.child(icon_svg(
                                                "icons/check.svg",
                                                px(11.0),
                                                theme.accent_fg,
                                            ))
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                if let Some(req) = this.active_request_mut() {
                                                    let list = if is_header {
                                                        &mut req.headers
                                                    } else {
                                                        &mut req.params
                                                    };
                                                    if let Some(r) = list.get_mut(idx) {
                                                        r.enabled = !r.enabled;
                                                        this.mark_active_dirty();
                                                    }
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .into_any_element()
                                })
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "kv-k-{}-{}",
                                            is_header, idx
                                        )))
                                        .flex_1()
                                        .min_w_0()
                                        .h(px(24.0))
                                        .px(px(6.0))
                                        .rounded(px(4.0))
                                        .bg(if k_focus {
                                            theme.bg_input
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .border_1()
                                        .border_color(if k_focus {
                                            theme.border_focus
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .flex()
                                        .items_center()
                                        .cursor_text()
                                        .text_size(px(12.0))
                                        .font_family("Menlo")
                                        .text_color(if key_str.is_empty() && !k_focus {
                                            theme.text_muted
                                        } else {
                                            theme.text_primary
                                        })
                                        .whitespace_nowrap()
                                        .truncate()
                                        .child(if key_str.is_empty() && !k_focus {
                                            if is_ghost {
                                                if is_header {
                                                    "输入新请求头名...".to_string()
                                                } else {
                                                    "输入新参数名...".to_string()
                                                }
                                            } else {
                                                "Key".to_string()
                                            }
                                        } else {
                                            self.render_with_caret(&key_str, k_focus)
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.set_active_field(k_field.clone());
                                                cx.notify();
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "kv-v-{}-{}",
                                            is_header, idx
                                        )))
                                        .flex_1()
                                        .min_w_0()
                                        .h(px(24.0))
                                        .px(px(6.0))
                                        .rounded(px(4.0))
                                        .bg(if v_focus {
                                            theme.bg_input
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .border_1()
                                        .border_color(if v_focus {
                                            theme.border_focus
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .flex()
                                        .items_center()
                                        .cursor_text()
                                        .text_size(px(12.0))
                                        .font_family("Menlo")
                                        .text_color(if val_str.is_empty() && !v_focus {
                                            theme.text_muted
                                        } else {
                                            theme.text_primary
                                        })
                                        .whitespace_nowrap()
                                        .truncate()
                                        .child(if val_str.is_empty() && !v_focus {
                                            "Value".to_string()
                                        } else {
                                            self.render_with_caret(&val_str, v_focus)
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.set_active_field(v_field.clone());
                                                cx.notify();
                                            }),
                                        ),
                                )
                                .when(show_desc, |d| {
                                    d.child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "kv-d-{}-{}",
                                                is_header, idx
                                            )))
                                            .flex_1()
                                            .min_w_0()
                                            .h(px(24.0))
                                            .px(px(6.0))
                                            .rounded(px(4.0))
                                            .bg(if d_focus {
                                                theme.bg_input
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .border_1()
                                            .border_color(if d_focus {
                                                theme.border_focus
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .cursor_text()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_secondary)
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(self.render_with_caret(&desc_str, d_focus))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.set_active_field(d_field.clone());
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                })
                                .child(if is_ghost {
                                    div().w(px(22.0)).flex_shrink_0().into_any_element()
                        } else {
                            div()
                                .id(SharedString::from(format!("kv-del-{}-{}", is_header, idx)))
                                .w(px(22.0))
                                .h(px(22.0))
                                .rounded(px(4.0))
                                .flex_shrink_0()
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .child(icon_svg("icons/trash.svg", px(12.0), theme.text_muted))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(req) = this.active_request_mut() {
                                            let list = if is_header {
                                                &mut req.headers
                                            } else {
                                                &mut req.params
                                            };
                                            if idx < list.len() {
                                                list.remove(idx);
                                                this.active_field = ActiveField::None;
                                                this.mark_active_dirty();
                                            }
                                        }
                                        cx.notify();
                                    }),
                                )
                                .into_any_element()
                        })
                    })))
                    .into_any_element()
            })
    }

    fn render_auth_panel(&self, theme: &AppTheme, req: &TreeNode, cx: &mut Context<Self>) -> impl IntoElement {
        let auth = req.auth.clone().unwrap_or_default();
        let cur_type = auth.auth_type.as_str();

        let render_input = |id: &'static str,
                            label: &'static str,
                            val: String,
                            placeholder: &'static str,
                            field: ActiveField,
                            cx: &mut Context<Self>| {
            let focused = self.active_field == field;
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
                        .font_family("Menlo")
                        .text_size(px(12.0))
                        .text_color(if val.is_empty() && !focused {
                            theme.text_muted
                        } else {
                            theme.text_primary
                        })
                        .whitespace_nowrap()
                        .truncate()
                        .child(if val.is_empty() && !focused {
                            placeholder.to_string()
                        } else {
                            format!("{val}{}", if focused { "|" } else { "" })
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.active_field = field.clone();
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
                "bearer" => render_input(
                    "auth-token",
                    "Bearer Token（支持 {{token}} 变量）",
                    auth.token.unwrap_or_default(),
                    "{{token}}",
                    ActiveField::AuthToken,
                    cx,
                )
                .into_any_element(),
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
                "apikey" => div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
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
                    .into_any_element(),
                _ => div()
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child("当前请求未配置独立认证（可在上方选择 Bearer / Basic / API Key）")
                    .into_any_element(),
            })
    }

    fn render_plugin_panel(&self, theme: &AppTheme, req: &TreeNode, cx: &mut Context<Self>) -> impl IntoElement {
        let all_nodes = self
            .active_workspace()
            .map(|w| w.nodes.as_slice())
            .unwrap_or(&[]);
        let inherited_jars = resolve_inherited_jar_paths(req, all_nodes);
        let payload_map = req.plugin_payload.as_ref();
        let service_name = payload_map
            .and_then(|p| p.get("serviceName"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let method_name = payload_map
            .and_then(|p| p.get("methodName"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let params_str = payload_map
            .and_then(|p| p.get("params"))
            .map(|v| match v {
                serde_json::Value::String(s) => s.clone(),
                other => serde_json::to_string_pretty(other).unwrap_or_default(),
            })
            .unwrap_or_else(|| "[]".to_string());
        let proto = req.plugin_protocol.as_deref().unwrap_or("java-rpc");
        let matched_plugin = self
            .plugins
            .iter()
            .find(|p| p.manifest.protocol_id == proto);
        let svc_focused = self.active_field == ActiveField::PluginService;
        let mth_focused = self.active_field == ActiveField::PluginMethod;
        let prm_focused = self.active_field == ActiveField::PluginParams;
        let copy_params = params_str.clone();

        div()
            .id("req-plugin-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(14.0))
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
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon_svg("icons/plug.svg", px(14.0), theme.badge_plugin))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_primary)
                                    .child(match matched_plugin {
                                        Some(p) => format!(
                                            "{} v{} ({})",
                                            p.manifest.name,
                                            p.manifest.version,
                                            if p.enabled { "已启用" } else { "已禁用" }
                                        ),
                                        None => format!("未找到插件: {proto}"),
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-open-plugin-settings")
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(theme.bg_surface)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .hover(|s| s.bg(theme.bg_hover))
                            .cursor_pointer()
                            .text_size(px(11.0))
                            .text_color(theme.text_primary)
                            .child("配置插件")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.plugins = list_plugins();
                                    this.settings_tab = SettingsTab::Plugins;
                                    this.settings_open = true;
                                    cx.notify();
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child("服务接口全限定名 (serviceName)"),
                            )
                            .child(
                                div()
                                    .id("plg-input-service")
                                    .h(px(30.0))
                                    .px(px(9.0))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if svc_focused {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .cursor_text()
                                    .font_family("Menlo")
                                    .text_size(px(11.5))
                                    .text_color(if service_name.is_empty() {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(if service_name.is_empty() && !svc_focused {
                                        "例如: com.example.service.IUserService".to_string()
                                    } else {
                                        format!(
                                            "{}{}",
                                            service_name,
                                            if svc_focused { "|" } else { "" }
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.set_active_field(ActiveField::PluginService);
                                            cx.notify();
                                        }),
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
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child("调用方法名 (methodName)"),
                            )
                            .child(
                                div()
                                    .id("plg-input-method")
                                    .h(px(30.0))
                                    .px(px(9.0))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if mth_focused {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .cursor_text()
                                    .font_family("Menlo")
                                    .text_size(px(11.5))
                                    .text_color(if method_name.is_empty() {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(if method_name.is_empty() && !mth_focused {
                                        "例如: queryById".to_string()
                                    } else {
                                        format!(
                                            "{}{}",
                                            method_name,
                                            if mth_focused { "|" } else { "" }
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.set_active_field(ActiveField::PluginMethod);
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child(format!("JAR / API 依赖路径 ({})", inherited_jars.len())),
                            )
                            .child(
                                div()
                                    .id("btn-add-jar-path")
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded(px(5.0))
                                    .bg(theme.bg_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .cursor_pointer()
                                    .text_size(px(10.5))
                                    .text_color(theme.accent)
                                    .child("+ 添加 JAR / 目录")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|_this, _, _, cx| {
                                            cx.stop_propagation();
                                            let rx = cx.prompt_for_paths(
                                                gpui::PathPromptOptions {
                                                    files: true,
                                                    directories: true,
                                                    multiple: true,
                                                    prompt: Some(
                                                        "选择 API 契约 .jar 文件或目录".into(),
                                                    ),
                                                },
                                            );
                                            cx.spawn(async move |this, cx| {
                                                if let Ok(Ok(Some(paths))) = rx.await {
                                                    let _ = cx.update(|cx| {
                                                        let _ = this.update(cx, |app, cx| {
                                                            let mut added = 0usize;
                                                            if let Some(req) =
                                                                app.active_request_mut()
                                                            {
                                                                let map = req
                                                                    .plugin_payload
                                                                    .get_or_insert_with(
                                                                        HashMap::new,
                                                                    );
                                                                let entry = map
                                                                    .entry("jarPaths".to_string())
                                                                    .or_insert_with(|| {
                                                                        serde_json::Value::Array(
                                                                            Vec::new(),
                                                                        )
                                                                    });
                                                                if let Some(arr) = entry.as_array_mut()
                                                                {
                                                                    for p in paths {
                                                                        let s = p
                                                                            .to_string_lossy()
                                                                            .to_string();
                                                                        let exists = arr.iter().any(
                                                                            |v| {
                                                                                v.as_str()
                                                                                    == Some(
                                                                                        s.as_str(),
                                                                                    )
                                                                            },
                                                                        );
                                                                        if !exists {
                                                                            arr.push(
                                                                                serde_json::Value::String(
                                                                                    s,
                                                                                ),
                                                                            );
                                                                            added += 1;
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                            if added > 0 {
                                                                app.mark_active_dirty();
                                                                app.persist();
                                                                app.show_toast(
                                                                    format!(
                                                                        "已添加 {added} 个 JAR 路径"
                                                                    ),
                                                                    cx,
                                                                );
                                                            }
                                                            cx.notify();
                                                        });
                                                    });
                                                }
                                            })
                                            .detach();
                                        }),
                                    ),
                            ),
                    )
                    .when(inherited_jars.is_empty(), |d| {
                        d.child(
                            div()
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(px(5.0))
                                .bg(theme.bg_subtle)
                                .text_size(px(11.0))
                                .text_color(theme.text_muted)
                                .child("尚未配置 JAR 依赖，点击右上角「+ 添加 JAR / 目录」选择本地 API 契约包"),
                        )
                    })
                    .children(inherited_jars.into_iter().enumerate().map(|(ji, jar)| {
                        let jar_exists = std::path::Path::new(&jar).exists();
                        let jar_del = jar.clone();
                        div()
                            .id(SharedString::from(format!("jar-item-{ji}")))
                            .px(px(8.0))
                            .py(px(3.5))
                            .rounded(px(5.0))
                            .bg(theme.bg_subtle)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family("Menlo")
                                    .text_size(px(11.0))
                                    .text_color(if jar_exists {
                                        theme.text_secondary
                                    } else {
                                        theme.status_err
                                    })
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(jar),
                            )
                            .when(!jar_exists, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(4.0))
                                        .py(px(0.5))
                                        .rounded(px(3.0))
                                        .bg(theme.bg_surface)
                                        .text_size(px(9.5))
                                        .text_color(theme.status_err)
                                        .child("不存在"),
                                )
                            })
                            .child(
                                div()
                                    .id(SharedString::from(format!("jar-del-{ji}")))
                                    .w(px(18.0))
                                    .h(px(18.0))
                                    .rounded(px(4.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .child(icon_svg("icons/x.svg", px(10.0), theme.text_muted))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            let active_id = this.active_req_id.clone();
                                            if let (Some(req_id), Some(ws)) =
                                                (active_id, this.active_workspace_mut())
                                            {
                                                // Collect active node + ancestor chain IDs
                                                let mut chain_ids = vec![req_id.clone()];
                                                let mut cur_p = ws
                                                    .nodes
                                                    .iter()
                                                    .find(|n| n.id == req_id)
                                                    .and_then(|n| n.parent_id.clone());
                                                let mut g = 0;
                                                while let Some(pid) = cur_p {
                                                    g += 1;
                                                    if g > 12 {
                                                        break;
                                                    }
                                                    chain_ids.push(pid.clone());
                                                    cur_p = ws
                                                        .nodes
                                                        .iter()
                                                        .find(|n| n.id == pid)
                                                        .and_then(|n| n.parent_id.clone());
                                                }
                                                for node in ws.nodes.iter_mut() {
                                                    if !chain_ids.contains(&node.id) {
                                                        continue;
                                                    }
                                                    if let Some(map) = node.plugin_payload.as_mut()
                                                    {
                                                        if let Some(arr) = map
                                                            .get_mut("jarPaths")
                                                            .and_then(|v| v.as_array_mut())
                                                        {
                                                            arr.retain(|v| {
                                                                v.as_str()
                                                                    .map(|s| s.trim() != jar_del)
                                                                    .unwrap_or(true)
                                                            });
                                                        }
                                                    }
                                                }
                                            }
                                            this.mark_active_dirty();
                                            this.persist();
                                            this.show_toast("已移除该 JAR 路径", cx);
                                        }),
                                    ),
                            )
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child("参数数组 JSON (params · 点击编辑)"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .id("btn-fmt-plg-params")
                                            .px(px(7.0))
                                            .py(px(2.0))
                                            .rounded(px(5.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .cursor_pointer()
                                            .text_size(px(10.5))
                                            .text_color(theme.text_secondary)
                                            .child("格式化")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    let cur = this
                                                        .active_request()
                                                        .and_then(|r| r.plugin_payload.as_ref())
                                                        .and_then(|p| p.get("params"))
                                                        .and_then(|v| v.as_str())
                                                        .unwrap_or("")
                                                        .to_string();
                                                    match serde_json::from_str::<serde_json::Value>(&cur) {
                                                        Ok(v) => {
                                                            if let Ok(pretty) = serde_json::to_string_pretty(&v) {
                                                                if let Some(req) = this.active_request_mut() {
                                                                    req.plugin_payload
                                                                        .get_or_insert_with(HashMap::new)
                                                                        .insert(
                                                                            "params".to_string(),
                                                                            serde_json::Value::String(pretty),
                                                                        );
                                                                }
                                                                this.mark_active_dirty();
                                                                this.show_toast("已格式化参数 JSON", cx);
                                                            }
                                                        }
                                                        Err(e) => {
                                                            this.show_toast(format!("JSON 语法错误: {e}"), cx);
                                                        }
                                                    }
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-copy-plg-params")
                                            .px(px(7.0))
                                            .py(px(2.0))
                                            .rounded(px(5.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .cursor_pointer()
                                            .text_size(px(10.5))
                                            .text_color(theme.text_secondary)
                                            .child("复制")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                                        copy_params.clone(),
                                                    ));
                                                    this.show_toast("已复制插件参数 JSON", cx);
                                                }),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("plg-input-params")
                            .w_full()
                            .min_w_0()
                            .min_h(px(140.0))
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .overflow_x_hidden()
                            .bg(if prm_focused {
                                theme.bg_input
                            } else {
                                theme.bg_subtle
                            })
                            .border_1()
                            .border_color(if prm_focused {
                                theme.border_focus
                            } else {
                                theme.border_hairline
                            })
                            .cursor_text()
                            .font_family("Menlo")
                            .text_size(px(11.5))
                            .line_height(px(18.0))
                            .flex()
                            .flex_col()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.set_active_field(ActiveField::PluginParams);
                                    cx.notify();
                                }),
                            )
                            .children(
                                format!(
                                    "{}{}",
                                    params_str,
                                    if prm_focused { "|" } else { "" }
                                )
                                .lines()
                                .map(|line| {
                                    render_highlighted_line_with_cursor(
                                        line, "json", theme, "", None, None, true,
                                    )
                                }),
                            ),
                    ),
            )
    }

    fn render_request_pane(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(req) = self.active_request() else {
            return div()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .text_color(theme.text_muted)
                .child("从左侧选择一个接口，或按 ⌘N 新建请求")
                .into_any_element();
        };

        let is_plugin = req.method_str().eq_ignore_ascii_case("PLUGIN");
        let body_focused = self.active_field == ActiveField::Body;
        let docs_focused = self.active_field == ActiveField::Docs;
        let active_params = req
            .params
            .iter()
            .filter(|p| p.enabled && !p.key.trim().is_empty())
            .count();
        let active_headers = req
            .headers
            .iter()
            .filter(|h| h.enabled && !h.key.trim().is_empty())
            .count();
        let has_auth = req
            .auth
            .as_ref()
            .is_some_and(|a| a.auth_type != "none" && !a.auth_type.is_empty());
        let has_docs = req.docs.as_deref().is_some_and(|d| !d.trim().is_empty());
        let has_scripts = req.pre_script.as_deref().is_some_and(|s| !s.trim().is_empty())
            || req.post_script.as_deref().is_some_and(|s| !s.trim().is_empty());
        let cur_body_mode = req.body_type_str().to_string();

        let body_section = match self.req_tab {
            ReqTab::Params => self
                .render_kv_table(theme, &req.params, false, cx)
                .into_any_element(),

            ReqTab::Auth => self.render_auth_panel(theme, req, cx).into_any_element(),

            ReqTab::Headers => self
                .render_kv_table(theme, &req.headers, true, cx)
                .into_any_element(),

            ReqTab::Plugin => self.render_plugin_panel(theme, req, cx).into_any_element(),

            ReqTab::Scripts => {
                let pre_text = req.pre_script.clone().unwrap_or_default();
                let post_text = req.post_script.clone().unwrap_or_default();
                let has_pre = !pre_text.trim().is_empty();
                let has_post = !post_text.trim().is_empty();
                let is_post = self.script_is_post;
                let active_text = if is_post { post_text } else { pre_text };
                let field = if is_post {
                    ActiveField::PostScript
                } else {
                    ActiveField::PreScript
                };
                let focused = self.active_field == field;
                let snippets: &[(&str, &str)] = if is_post {
                    &[
                        ("断言 200", "assertStatus(200);"),
                        ("断言 code=0000", "assertJson(\"$.code\", \"0000\");"),
                        ("提取 Token", "extract(\"token\", \"$.data.token\");"),
                        ("包含校验", "assertContains(\"success\");"),
                        ("打印状态", "console.log(pm.response.code);"),
                    ]
                } else {
                    &[
                        ("注入时间戳头", "setHeader(\"X-Timestamp\", timestamp());"),
                        ("注入 TraceId", "setHeader(\"X-Trace-Id\", uuid());"),
                        ("设置环境变量", "pm.environment.set(\"reqTime\", timestamp());"),
                        ("打印日志", "console.log(\"Pre-request started\");"),
                    ]
                };

                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(36.0))
                            .px(px(12.0))
                            .flex_shrink_0()
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .p(px(2.0))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_subtle)
                                    .child(
                                        div()
                                            .id("script-sub-pre")
                                            .h(px(22.0))
                                            .px(px(8.0))
                                            .rounded(px(4.5))
                                            .bg(if !is_post {
                                                theme.bg_surface
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .cursor_pointer()
                                            .text_size(px(11.0))
                                            .font_weight(if !is_post {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if !is_post {
                                                theme.text_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .child("前置脚本 (Pre)")
                                            .when(has_pre, |d| {
                                                d.child(
                                                    div()
                                                        .w(px(5.0))
                                                        .h(px(5.0))
                                                        .rounded_full()
                                                        .bg(theme.accent),
                                                )
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.script_is_post = false;
                                                    this.set_active_field(ActiveField::PreScript);
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("script-sub-post")
                                            .h(px(22.0))
                                            .px(px(8.0))
                                            .rounded(px(4.5))
                                            .bg(if is_post {
                                                theme.bg_surface
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .cursor_pointer()
                                            .text_size(px(11.0))
                                            .font_weight(if is_post {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if is_post {
                                                theme.text_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .child("后置脚本 / 断言 (Post)")
                                            .when(has_post, |d| {
                                                d.child(
                                                    div()
                                                        .w(px(5.0))
                                                        .h(px(5.0))
                                                        .rounded_full()
                                                        .bg(theme.status_ok),
                                                )
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.script_is_post = true;
                                                    this.set_active_field(ActiveField::PostScript);
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(6.0))
                            .flex_shrink_0()
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme.text_muted)
                                    .child("快捷片段:"),
                            )
                            .children(snippets.iter().map(|(label, code)| {
                                let code_s = (*code).to_string();
                                div()
                                    .id(SharedString::from(format!("snip-{label}")))
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded(px(4.5))
                                    .bg(theme.bg_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .cursor_pointer()
                                    .text_size(px(10.5))
                                    .text_color(theme.text_secondary)
                                    .child(format!("+ {label}"))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            let is_p = this.script_is_post;
                                            if let Some(r) = this.active_request_mut() {
                                                let slot = if is_p {
                                                    r.post_script.get_or_insert_with(String::new)
                                                } else {
                                                    r.pre_script.get_or_insert_with(String::new)
                                                };
                                                if !slot.is_empty() && !slot.ends_with('\n') {
                                                    slot.push('\n');
                                                }
                                                slot.push_str(&code_s);
                                            }
                                            this.mark_active_dirty();
                                            this.set_active_field(if is_p {
                                                ActiveField::PostScript
                                            } else {
                                                ActiveField::PreScript
                                            });
                                            cx.notify();
                                        }),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .id("script-editor-area")
                            .flex_1()
                            .min_h_0()
                            .p(px(12.0))
                            .overflow_y_scroll()
                            .cursor_text()
                            .font_family("Menlo")
                            .text_size(px(12.0))
                            .line_height(px(19.0))
                            .text_color(if active_text.is_empty() && !focused {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .child(if active_text.is_empty() && !focused {
                                if is_post {
                                    "// 点击此处编写后置脚本或点上方快捷片段，例如:\n// assertStatus(200);\n// extract(\"hxToken\", \"$.data.token\");".to_string()
                                } else {
                                    "// 点击此处编写前置脚本或点上方快捷片段，例如:\n// setHeader(\"X-Trace-Id\", uuid());\n// pm.environment.set(\"ts\", timestamp());".to_string()
                                }
                            } else {
                                self.render_with_caret(&active_text, focused)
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
                    .into_any_element()
            }

            ReqTab::Body => {
                let body_text = req.body_str().to_string();
                let lang = if cur_body_mode == "json" {
                    "json"
                } else if cur_body_mode == "xml" {
                    "xml"
                } else {
                    detect_body_lang("", &body_text)
                };
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(34.0))
                            .px(px(12.0))
                            .flex_shrink_0()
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
                                    .children(BODY_MODES.into_iter().map(|(mode_id, label)| {
                                        let sel = cur_body_mode == mode_id;
                                        div()
                                            .id(SharedString::from(format!("bmode-{mode_id}")))
                                            .h(px(22.0))
                                            .px(px(8.0))
                                            .rounded(px(5.0))
                                            .bg(if sel {
                                                theme.bg_active
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.0))
                                            .font_weight(if sel {
                                                FontWeight::MEDIUM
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
                                                    if let Some(r) = this.active_request_mut() {
                                                        r.body_type = Some(mode_id.to_string());
                                                        this.mark_active_dirty();
                                                    }
                                                    cx.notify();
                                                }),
                                            )
                                    })),
                            )
                            .when(cur_body_mode == "json", |d| {
                                d.child(
                                    div()
                                        .id("btn-format-json")
                                        .h(px(22.0))
                                        .px(px(8.0))
                                        .rounded(px(5.0))
                                        .bg(theme.bg_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_secondary)
                                        .child(icon_svg(
                                            "icons/sparkles.svg",
                                            px(11.5),
                                            theme.text_secondary,
                                        ))
                                        .child("格式化")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.format_request_json(cx);
                                            }),
                                        ),
                                )
                            }),
                    )
                    .child(if cur_body_mode == "none" {
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .text_color(theme.text_muted)
                            .child("当前请求无 Body（可在上方切换为 JSON / XML / Text / Form-Data / URLEncoded）")
                            .into_any_element()
                    } else if cur_body_mode == "form-data" || cur_body_mode == "urlencoded" {
                        let is_multipart = cur_body_mode == "form-data";
                        let mut form_rows: Vec<(usize, KVItem, bool)> = req
                            .form_params
                            .iter()
                            .enumerate()
                            .map(|(i, it)| (i, it.clone(), false))
                            .collect();
                        let need_blank = form_rows.last().is_none_or(|(_, last, _)| {
                            !last.key.is_empty() || !last.value.is_empty()
                        });
                        if need_blank {
                            let idx = form_rows.len();
                            form_rows.push((
                                idx,
                                KVItem {
                                    id: format!("blank-form-{idx}"),
                                    key: String::new(),
                                    value: String::new(),
                                    enabled: true,
                                    description: None,
                                },
                                true,
                            ));
                        }
                        div()
                            .id("req-form-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(12.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .when(is_multipart, |d| {
                                d.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_muted)
                                        .child("提示：值以 `@/绝对/文件/路径` 开头即可作为 multipart 文件上传"),
                                )
                            })
                            .child(
                                div()
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .children(form_rows.into_iter().map(|(idx, item, is_blank)| {
                                        let kf = ActiveField::FormKey(idx);
                                        let vf = ActiveField::FormVal(idx);
                                        let k_foc = self.active_field == kf;
                                        let v_foc = self.active_field == vf;
                                        div()
                                            .h(px(32.0))
                                            .px(px(10.0))
                                            .border_b_1()
                                            .border_color(theme.border_hairline)
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .font_family("Menlo")
                                            .text_size(px(11.5))
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("fk-{idx}")))
                                                    .w(px(160.0))
                                                    .h(px(24.0))
                                                    .px(px(6.0))
                                                    .rounded(px(4.0))
                                                    .bg(if k_foc {
                                                        theme.bg_input
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .border_1()
                                                    .border_color(if k_foc {
                                                        theme.border_focus
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .cursor_text()
                                                    .text_color(if item.key.is_empty() && !k_foc {
                                                        theme.text_muted
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .child(if item.key.is_empty() && !k_foc {
                                                        "字段名...".to_string()
                                                    } else {
                                                        self.render_with_caret(&item.key, k_foc)
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.set_active_field(kf.clone());
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("fv-{idx}")))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .h(px(24.0))
                                                    .px(px(6.0))
                                                    .rounded(px(4.0))
                                                    .bg(if v_foc {
                                                        theme.bg_input
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .border_1()
                                                    .border_color(if v_foc {
                                                        theme.border_focus
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .cursor_text()
                                                    .text_color(if item.value.is_empty() && !v_foc {
                                                        theme.text_muted
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(if item.value.is_empty() && !v_foc {
                                                        if is_multipart {
                                                            "值 或 @/path/to/file".to_string()
                                                        } else {
                                                            "Value".to_string()
                                                        }
                                                    } else {
                                                        self.render_with_caret(&item.value, v_foc)
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.set_active_field(vf.clone());
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                            .when(!is_blank, |d| {
                                                d.child(
                                                    div()
                                                        .id(SharedString::from(format!("fdel-{idx}")))
                                                        .w(px(18.0))
                                                        .h(px(18.0))
                                                        .rounded(px(4.0))
                                                        .hover(|s| s.bg(theme.bg_hover))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .child(icon_svg(
                                                            "icons/trash.svg",
                                                            px(11.0),
                                                            theme.text_muted,
                                                        ))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                if let Some(r) =
                                                                    this.active_request_mut()
                                                                {
                                                                    if idx < r.form_params.len() {
                                                                        r.form_params.remove(idx);
                                                                    }
                                                                }
                                                                this.mark_active_dirty();
                                                                cx.notify();
                                                            }),
                                                        ),
                                                )
                                            })
                                    })),
                            )
                            .into_any_element()
                    } else {
                        let code_fs = self.data.code_font_size.clamp(9.0, 28.0);
                        let code_lh = (code_fs * 1.58).round();
                        let gutter_w = (code_fs * 2.5).max(30.0);
                        div()
                            .id("req-body-editor")
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .px(px(10.0))
                            .py(px(8.0))
                            .bg(theme.bg_surface)
                            .overflow_y_scroll()
                            .overflow_x_hidden()
                            .cursor_text()
                            .font_family("Menlo")
                            .text_size(px(code_fs))
                            .line_height(px(code_lh))
                            .flex()
                            .flex_col()
                            .on_pinch(cx.listener(|this, ev: &PinchEvent, _, cx| {
                                cx.stop_propagation();
                                this.handle_pinch_zoom(ev, cx);
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.set_active_field(ActiveField::Body);
                                    cx.notify();
                                }),
                            )
                            .when(body_text.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_start()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .w(px(gutter_w))
                                                .flex_shrink_0()
                                                .text_right()
                                                .text_size(px((code_fs - 1.0).max(9.0)))
                                                .text_color(theme.text_muted)
                                                .child("1"),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_color(theme.text_muted)
                                                .child(if body_focused {
                                                    "| 点击此处输入或粘贴 JSON / XML 请求体..."
                                                } else {
                                                    "点击此处输入或粘贴 JSON / XML 请求体..."
                                                }),
                                        ),
                                )
                            })
                            .when(!body_text.is_empty(), |d| {
                                let lines: Vec<String> =
                                    body_text.split('\n').map(str::to_string).collect();
                                let last_idx = lines.len().saturating_sub(1);
                                d.children(lines.into_iter().enumerate().map(|(i, line)| {
                                    let display_line = if body_focused && i == last_idx {
                                        format!("{line}|")
                                    } else {
                                        line
                                    };
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_start()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .w(px(gutter_w))
                                                .flex_shrink_0()
                                                .text_right()
                                                .text_size(px((code_fs - 1.0).max(9.0)))
                                                .text_color(theme.text_muted)
                                                .child(format!("{}", i + 1)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(render_highlighted_line_with_cursor(
                                                    &display_line,
                                                    lang,
                                                    theme,
                                                    "",
                                                    None,
                                                    None,
                                                    true,
                                                )),
                                        )
                                }))
                            })
                            .into_any_element()
                    })
                    .into_any_element()
            }

            ReqTab::Docs => {
                let docs_text = req.docs.clone().unwrap_or_default();
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(34.0))
                            .px(px(12.0))
                            .flex_shrink_0()
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                // Left: clean label in Preview mode, rich formatting toolbar in Edit / Source modes
                                if self.docs_mode == DocsMode::Preview {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(px(11.0))
                                        .text_color(theme.text_muted)
                                        .child(icon_svg("icons/eye.svg", px(12.0), theme.text_muted))
                                        .child("阅读预览")
                                        .into_any_element()
                                } else {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(2.0))
                                        .overflow_x_hidden()
                                        .children(
                                            [
                                                ("h1", "H1"),
                                                ("h2", "H2"),
                                                ("h3", "H3"),
                                                ("bold", "B"),
                                                ("code", "</>"),
                                                ("list", "列表"),
                                                ("quote", "引用"),
                                                ("codeblock", "代码块"),
                                                ("table", "表格"),
                                            ]
                                            .into_iter()
                                            .map(|(cmd, lbl)| {
                                                div()
                                                    .id(SharedString::from(format!("md-fmt-{cmd}")))
                                                    .h(px(22.0))
                                                    .px(px(5.5))
                                                    .rounded(px(4.5))
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .text_size(px(10.5))
                                                    .font_weight(
                                                        if cmd == "bold" || cmd.starts_with('h') {
                                                            FontWeight::SEMIBOLD
                                                        } else {
                                                            FontWeight::NORMAL
                                                        },
                                                    )
                                                    .text_color(theme.text_secondary)
                                                    .whitespace_nowrap()
                                                    .child(lbl)
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.docs_apply_format(cmd, cx);
                                                        }),
                                                    )
                                            }),
                                        )
                                        .into_any_element()
                                },
                            )
                            .child(
                                // Right: segmented mode switch (预览 | 编辑 | 源码) + 放大
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .p(px(2.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .gap(px(2.0))
                                            .children(
                                                [
                                                    (DocsMode::Preview, "预览"),
                                                    (DocsMode::Edit, "编辑"),
                                                ]
                                                .into_iter()
                                                .map(|(mode, lbl)| {
                                                    let active = self.docs_mode == mode;
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "btn-docs-mode-{mode:?}"
                                                        )))
                                                        .h(px(20.0))
                                                        .px(px(8.0))
                                                        .rounded(px(4.5))
                                                        .bg(if active {
                                                            theme.bg_surface
                                                        } else {
                                                            gpui::transparent_black()
                                                        })
                                                        .hover(|s| s.bg(theme.bg_hover))
                                                        .flex()
                                                        .items_center()
                                                        .cursor_pointer()
                                                        .text_size(px(10.5))
                                                        .font_weight(if active {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(if active {
                                                            theme.text_primary
                                                        } else {
                                                            theme.text_muted
                                                        })
                                                        .whitespace_nowrap()
                                                        .child(lbl)
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.docs_mode = mode;
                                                                match mode {
                                                                    DocsMode::Preview => {
                                                                        if matches!(
                                                                            this.active_field,
                                                                            ActiveField::Docs
                                                                                | ActiveField::DocsLine(_)
                                                                        ) {
                                                                            this.active_field =
                                                                                ActiveField::None;
                                                                        }
                                                                    }
                                                                    DocsMode::Edit => {
                                                                        let last_idx = this
                                                                            .docs_lines()
                                                                            .len()
                                                                            .saturating_sub(1);
                                                                        this.set_active_field(
                                                                            ActiveField::DocsLine(
                                                                                last_idx,
                                                                            ),
                                                                        );
                                                                    }
                                                                }
                                                                cx.notify();
                                                            }),
                                                        )
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-docs-expand")
                                            .h(px(22.0))
                                            .px(px(7.0))
                                            .rounded(px(5.0))
                                            .bg(if self.docs_expanded {
                                                theme.accent_soft
                                            } else {
                                                theme.bg_subtle
                                            })
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(10.5))
                                            .font_weight(if self.docs_expanded {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if self.docs_expanded {
                                                theme.accent
                                            } else {
                                                theme.text_secondary
                                            })
                                            .whitespace_nowrap()
                                            .child(if self.docs_expanded {
                                                "还原"
                                            } else {
                                                "放大"
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.docs_expanded = !this.docs_expanded;
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                            ),
                    )
                    .child(match self.docs_mode {
                        DocsMode::Preview => div()
                            .id("req-docs-readonly")
                            .flex_1()
                            .w_full()
                            .min_w_0()
                            .min_h_0()
                            .px(px(20.0))
                            .py(px(16.0))
                            .bg(theme.bg_surface)
                            .overflow_y_scroll()
                            .overflow_x_hidden()
                            .child(
                                div()
                                    .w_full()
                                    .when(self.docs_expanded, |d| d.max_w(px(860.0)).mx_auto())
                                    .child(if docs_text.trim().is_empty() {
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_muted)
                                            .child("暂无接口文档，点击右上角「编辑」开始撰写")
                                            .into_any_element()
                                    } else {
                                        render_markdown(&docs_text, theme)
                                    }),
                            )
                            .into_any_element(),

                        DocsMode::Edit => {
                            // Borderless, line-numbered Markdown source editor — click any line to edit directly
                            let _ = docs_focused;
                            let src_lines = self.docs_lines();
                            let last_idx = src_lines.len().saturating_sub(1);
                            let is_empty_doc = src_lines.len() == 1
                                && src_lines[0].is_empty()
                                && !matches!(self.active_field, ActiveField::DocsLine(_));
                            div()
                                .id("req-docs-editor")
                                .flex_1()
                                .w_full()
                                .min_w_0()
                                .min_h_0()
                                .px(px(18.0))
                                .py(px(14.0))
                                .bg(theme.bg_surface)
                                .overflow_y_scroll()
                                .overflow_x_hidden()
                                .cursor_text()
                                .font_family("Menlo")
                                .text_size(px(12.5))
                                .line_height(px(22.0))
                                .flex()
                                .flex_col()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.set_active_field(ActiveField::DocsLine(last_idx));
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .when(self.docs_expanded, |d| d.max_w(px(860.0)).mx_auto())
                                        .flex()
                                        .flex_col()
                                        .when(is_empty_doc, |d| {
                                            d.text_color(theme.text_muted)
                                                .child("# 接口说明\n\n点击此处编写 Markdown 文档...")
                                        })
                                        .when(!is_empty_doc, |d| {
                                            d.children(src_lines.into_iter().enumerate().map(
                                                |(li, line)| {
                                                    let is_line_focused = self.active_field
                                                        == ActiveField::DocsLine(li);
                                                    let display = if is_line_focused {
                                                        self.render_with_caret(&line, true)
                                                    } else {
                                                        line
                                                    };
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "md-src-line-{li}"
                                                        )))
                                                        .w_full()
                                                        .min_w_0()
                                                        .flex()
                                                        .items_start()
                                                        .gap(px(12.0))
                                                        .cursor_text()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.set_active_field(
                                                                    ActiveField::DocsLine(li),
                                                                );
                                                                cx.notify();
                                                            }),
                                                        )
                                                        .child(
                                                            div()
                                                                .w(px(26.0))
                                                                .flex_shrink_0()
                                                                .text_right()
                                                                .text_size(px(10.5))
                                                                .text_color(if is_line_focused {
                                                                    theme.accent
                                                                } else {
                                                                    theme.text_muted
                                                                })
                                                                .child(format!("{}", li + 1)),
                                                        )
                                                        .child(render_markdown_source_line(
                                                            &display, theme,
                                                        ))
                                                },
                                            ))
                                        }),
                                )
                                .into_any_element()
                        }
                    })
                    .into_any_element()
            }
            ReqTab::Example => self
                .render_example_and_notes_pane(theme, cx)
                .into_any_element(),
        };

        let mut tabs: Vec<(ReqTab, &'static str, Option<String>, bool)> = Vec::new();
        tabs.push((
            ReqTab::Params,
            "参数",
            (active_params > 0).then(|| active_params.to_string()),
            false,
        ));
        if is_plugin {
            tabs.push((ReqTab::Plugin, "插件参数", None, false));
        } else {
            tabs.push((ReqTab::Body, "请求体", None, false));
        }
        tabs.push((
            ReqTab::Headers,
            "请求头",
            (active_headers > 0).then(|| active_headers.to_string()),
            false,
        ));
        tabs.push((ReqTab::Auth, "认证", None, has_auth));
        tabs.push((ReqTab::Scripts, "脚本", None, has_scripts));
        tabs.push((ReqTab::Docs, "文档", None, has_docs));
        let has_example = req.saved_example.is_some() || !req.response_notes.is_empty();
        tabs.push((ReqTab::Example, "响应示例", None, has_example));

        let mut pane = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.bg_surface);
        if self.split_horizontal {
            pane = pane.border_r_1().border_color(theme.border_hairline);
        } else {
            pane = pane.border_b_1().border_color(theme.border_hairline);
        }

        pane.child(
            div()
                .h(px(36.0))
                .flex_shrink_0()
                .px(px(14.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .border_b_1()
                .border_color(theme.border_hairline)
                .child(
                    div()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(px(14.0))
                        .children(tabs.into_iter().map(|(tab, label, badge, show_dot)| {
                            let active = self.req_tab == tab;
                            div()
                                .id(SharedString::from(format!("req-tab-{tab:?}")))
                                .h_full()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .cursor_pointer()
                                .text_size(px(12.0))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if active {
                                    theme.text_primary
                                } else {
                                    theme.text_muted
                                })
                                .border_b_2()
                                .border_color(if active {
                                    theme.accent
                                } else {
                                    gpui::transparent_black()
                                })
                                .whitespace_nowrap()
                                .child(label)
                                .when_some(badge, |d, b| {
                                    d.child(
                                        div()
                                            .h(px(16.0))
                                            .min_w(px(16.0))
                                            .px(px(5.0))
                                            .rounded_full()
                                            .bg(theme.bg_subtle)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if active {
                                                theme.text_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .child(b),
                                    )
                                })
                                .when(show_dot, |d| {
                                    d.child(
                                        div()
                                            .w(px(5.0))
                                            .h(px(5.0))
                                            .rounded_full()
                                            .bg(theme.badge_get),
                                    )
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.req_tab = tab;
                                        cx.notify();
                                    }),
                                )
                        })),
                )
                .child({
                    let is_req_max = self.split_focus == SplitFocus::RequestOnly
                        || (self.req_tab == ReqTab::Docs && self.docs_expanded);
                    div()
                        .id("btn-req-pane-expand")
                        .w(px(24.0))
                        .h(px(24.0))
                        .rounded(px(5.0))
                        .flex_shrink_0()
                        .bg(if is_req_max {
                            theme.accent_soft
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(|s| s.bg(theme.bg_hover))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .child(icon_svg(
                            if is_req_max {
                                "icons/minimize.svg"
                            } else {
                                "icons/maximize.svg"
                            },
                            px(12.5),
                            if is_req_max {
                                theme.accent
                            } else {
                                theme.text_muted
                            },
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                if this.split_focus == SplitFocus::RequestOnly {
                                    this.split_focus = SplitFocus::Both;
                                    this.docs_expanded = false;
                                } else {
                                    this.split_focus = SplitFocus::RequestOnly;
                                }
                                cx.notify();
                            }),
                        )
                }),
        )
        .child(body_section)
        .into_any_element()
    }

    fn render_response_pane(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self
            .active_req_id
            .as_deref()
            .and_then(|id| self.responses.get(id))
            .cloned()
            .unwrap_or(ResponseState::Idle);
        let resp_hdr_count = match &state {
            ResponseState::Success(r) => r.headers.len(),
            _ => 0,
        };
        let resp_search_focused = self.active_field == ActiveField::RespSearch;

        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.bg_surface)
            .child(
                div()
                    .h(px(36.0))
                    .flex_shrink_0()
                    .px(px(14.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme.border_hairline)
                    .child(
                        div()
                            .h_full()
                            .flex()
                            .items_center()
                            .gap(px(13.0))
                            .children(
                                [
                                    (RespTab::Body, "响应体", None),
                                    (
                                        RespTab::Headers,
                                        "响应头",
                                        (resp_hdr_count > 0).then(|| resp_hdr_count.to_string()),
                                    ),
                                    (RespTab::Timeline, "时间线", None),
                                    {
                                        let sr = self
                                            .active_req_id
                                            .as_ref()
                                            .and_then(|id| self.script_results.get(id));
                                        match sr {
                                            Some(r) if !r.assertions.is_empty() => {
                                                let ok_n = r
                                                    .assertions
                                                    .iter()
                                                    .filter(|a| a.passed)
                                                    .count();
                                                (
                                                    RespTab::Scripts,
                                                    "断言",
                                                    Some(format!("{ok_n}/{}", r.assertions.len())),
                                                )
                                            }
                                            Some(r) if !r.logs.is_empty() => (
                                                RespTab::Scripts,
                                                "控制台",
                                                Some(r.logs.len().to_string()),
                                            ),
                                            _ => (RespTab::Scripts, "断言", None),
                                        }
                                    },
                                ]
                                .into_iter()
                                .map(|(tab, label, badge)| {
                                    let active = self.resp_tab == tab;
                                    div()
                                        .id(SharedString::from(format!("resp-tab-{tab:?}")))
                                        .h_full()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active {
                                            theme.text_primary
                                        } else {
                                            theme.text_muted
                                        })
                                        .border_b_2()
                                        .border_color(if active {
                                            theme.accent
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .whitespace_nowrap()
                                        .child(label)
                                        .when_some(badge, |d, b| {
                                            d.child(
                                                div()
                                                    .h(px(16.0))
                                                    .min_w(px(16.0))
                                                    .px(px(5.0))
                                                    .rounded_full()
                                                    .bg(theme.bg_subtle)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(if active {
                                                        theme.text_primary
                                                    } else {
                                                        theme.text_muted
                                                    })
                                                    .child(b),
                                            )
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.resp_tab = tab;
                                                cx.notify();
                                            }),
                                        )
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .flex_shrink_0()
                            .child(match &state {
                                ResponseState::Success(res) => {
                                    let is_ok_status = (200..300).contains(&res.status);
                                    let st_col = if is_ok_status {
                                        theme.status_ok
                                    } else if (300..400).contains(&res.status) {
                                        theme.status_warn
                                    } else {
                                        theme.status_err
                                    };
                                    let mut st_bg = st_col;
                                    st_bg.a = if theme.is_dark { 0.16 } else { 0.11 };
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .flex_shrink_0()
                                        .text_size(px(11.0))
                                        .child(
                                            div()
                                                .px(px(7.0))
                                                .py(px(2.0))
                                                .rounded_full()
                                                .bg(st_bg)
                                                .flex()
                                                .items_center()
                                                .gap(px(5.0))
                                                .font_family("Menlo")
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(st_col)
                                                .whitespace_nowrap()
                                                .when(is_ok_status, |d| {
                                                    d.child(render_pulse_dot("resp-ok-dot", st_col, 5.5))
                                                })
                                                .child(format!("{} {}", res.status, res.status_text)),
                                        )
                                        .child(
                                            div()
                                                .id("btn-resp-timing-jump")
                                                .px(px(5.0))
                                                .py(px(1.5))
                                                .rounded(px(4.5))
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .cursor_pointer()
                                                .font_family("Menlo")
                                                .text_color(theme.text_muted)
                                                .whitespace_nowrap()
                                                .child(format!(
                                                    "{} ms · {}",
                                                    res.duration_ms,
                                                    format_bytes(res.size_bytes)
                                                ))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.resp_tab = RespTab::Timeline;
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                        .into_any_element()
                                }
                                _ => div().into_any_element(),
                            })
                            .child({
                                let is_resp_max = self.split_focus == SplitFocus::ResponseOnly;
                                div()
                                    .id("btn-resp-pane-expand")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(5.0))
                                    .flex_shrink_0()
                                    .bg(if is_resp_max {
                                        theme.accent_soft
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg(
                                        if is_resp_max {
                                            "icons/minimize.svg"
                                        } else {
                                            "icons/maximize.svg"
                                        },
                                        px(12.5),
                                        if is_resp_max {
                                            theme.accent
                                        } else {
                                            theme.text_muted
                                        },
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            if this.split_focus == SplitFocus::ResponseOnly {
                                                this.split_focus = SplitFocus::Both;
                                            } else {
                                                this.split_focus = SplitFocus::ResponseOnly;
                                                this.docs_expanded = false;
                                            }
                                            cx.notify();
                                        }),
                                    )
                            }),
                    ),
            )
            .child(match state {
                ResponseState::Idle => {
                    let has_example = self
                        .active_request()
                        .and_then(|r| r.saved_example.as_ref())
                        .is_some();
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child("准备就绪"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.0))
                                .text_size(px(11.0))
                                .text_color(theme.text_muted)
                                .children(
                                    [
                                        ("⌘↵", "发送"),
                                        ("⌘L", "地址"),
                                        ("⌘S", "保存"),
                                        ("⌘,", "设置"),
                                    ]
                                    .into_iter()
                                    .map(|(k, label)| {
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.5))
                                                    .rounded(px(4.0))
                                                    .bg(theme.bg_subtle)
                                                    .font_family("Menlo")
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_secondary)
                                                    .child(k),
                                            )
                                            .child(label)
                                    }),
                                ),
                        )
                        .when(has_example, |d| {
                            d.child(
                                div()
                                    .id("btn-load-saved-example")
                                    .mt(px(4.0))
                                    .px(px(12.0))
                                    .py(px(5.0))
                                    .rounded(px(7.0))
                                    .bg(theme.accent_soft)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.accent)
                                    .child("查看已保存的响应示例（含字段注释）")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.req_tab = ReqTab::Example;
                                            cx.notify();
                                        }),
                                    ),
                            )
                        })
                        .into_any_element()
                }
                ResponseState::Loading => div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(render_loading_sweep_bar(theme.accent, theme.bg_subtle))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(10.0))
                            .child(render_loading_dots("resp-loading-dots", theme.accent, 6.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_muted)
                                    .child("正在执行请求..."),
                            ),
                    )
                    .into_any_element(),
                ResponseState::Error(err) => div()
                    .flex_1()
                    .p(px(16.0))
                    .text_size(px(12.0))
                    .font_family("Menlo")
                    .line_height(px(19.0))
                    .text_color(theme.status_err)
                    .child(err)
                    .into_any_element(),
                ResponseState::Success(res) => {
                    let reveal_id = SharedString::from(format!(
                        "resp-reveal-{:?}-{}-{}",
                        self.resp_tab, res.duration_ms, res.size_bytes
                    ));
                    let inner = match self.resp_tab {
                    RespTab::Body => {
                        let content = if self.resp_raw_mode {
                            &res.body
                        } else {
                            &res.formatted_body
                        };
                        let lang = detect_body_lang(&res.content_type, content);
                        let lines: Arc<Vec<String>> = if self.resp_raw_mode {
                            if !res.cached_raw_lines.is_empty() {
                                Arc::clone(&res.cached_raw_lines)
                            } else {
                                Arc::new(content.lines().map(str::to_string).collect())
                            }
                        } else if !res.cached_pretty_lines.is_empty() {
                            Arc::clone(&res.cached_pretty_lines)
                        } else {
                            Arc::new(content.lines().map(str::to_string).collect())
                        };
                        let line_count = lines.len();
                        let gutter_w = if line_count >= 10000 {
                            50.0
                        } else if line_count >= 1000 {
                            42.0
                        } else {
                            32.0
                        };
                        let needle_lower = self.resp_search.to_lowercase();
                        let match_count = if needle_lower.is_empty() {
                            0
                        } else {
                            lines
                                .iter()
                                .filter(|l| l.to_lowercase().contains(&needle_lower))
                                .count()
                        };
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(
                                // Compact response search bar
                                div()
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .flex_shrink_0()
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("resp-search-input")
                                            .flex_1()
                                            .max_w(px(240.0))
                                            .h(px(22.0))
                                            .px(px(7.0))
                                            .rounded(px(5.0))
                                            .bg(theme.bg_subtle)
                                            .border_1()
                                            .border_color(if resp_search_focused {
                                                theme.border_focus
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_text()
                                            .child(icon_svg(
                                                "icons/search.svg",
                                                px(11.5),
                                                theme.text_muted,
                                            ))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(11.0))
                                                    .text_color(if self.resp_search.is_empty() {
                                                        theme.text_muted
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(if self.resp_search.is_empty() {
                                                        "在响应中搜索...".to_string()
                                                    } else {
                                                        format!(
                                                            "{}{}",
                                                            self.resp_search,
                                                            if resp_search_focused { "|" } else { "" }
                                                        )
                                                    }),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.set_active_field(ActiveField::RespSearch);
                                                    cx.notify();
                                                }),
                                            )
                                            .when(!self.resp_search.is_empty(), |d| {
                                                d.child(
                                                    div()
                                                        .font_family("Menlo")
                                                        .text_size(px(10.0))
                                                        .text_color(theme.accent)
                                                        .flex_shrink_0()
                                                        .child(format!("{match_count} 行")),
                                                )
                                                .child(
                                                    div()
                                                        .id("btn-clear-resp-search")
                                                        .w(px(15.0))
                                                        .h(px(15.0))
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
                                                            cx.listener(|this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.resp_search.clear();
                                                                cx.notify();
                                                            }),
                                                        ),
                                                )
                                            }),
                                    )
                                    .child({
                                        let copy_body_bar = content.to_string();
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .flex_shrink_0()
                                            .when_some(
                                                self.resp_sel_anchor.zip(self.resp_sel_end),
                                                |d, (a, b)| {
                                                    let label = if a == b {
                                                        format!("{}:{}", b.0 + 1, b.1 + 1)
                                                    } else if a.0 == b.0 {
                                                        let chars = a.1.abs_diff(b.1);
                                                        format!("已选{chars}字")
                                                    } else {
                                                        let rows = a.0.abs_diff(b.0) + 1;
                                                        format!("已选{rows}行")
                                                    };
                                                    d.child(
                                                        div()
                                                            .id("btn-copy-sel-lines")
                                                            .px(px(5.0))
                                                            .py(px(1.5))
                                                            .rounded(px(4.5))
                                                            .bg(theme.accent_soft)
                                                            .hover(|s| s.bg(theme.bg_hover))
                                                            .cursor_pointer()
                                                            .text_size(px(10.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(theme.accent)
                                                            .whitespace_nowrap()
                                                            .child(label)
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(|this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    this.copy_selected_response_lines(cx);
                                                                }),
                                                            ),
                                                    )
                                                },
                                            )
                                            .when((self.data.code_font_size - 12.0).abs() > 0.2, |d| {
                                                let pct = ((self.data.code_font_size / 12.0)
                                                    * 100.0)
                                                    .round()
                                                    as i32;
                                                d.child(
                                                    div()
                                                        .id("btn-resp-zoom-reset")
                                                        .px(px(5.0))
                                                        .py(px(1.5))
                                                        .rounded(px(4.5))
                                                        .bg(theme.bg_subtle)
                                                        .hover(|s| s.bg(theme.bg_hover))
                                                        .cursor_pointer()
                                                        .font_family("Menlo")
                                                        .text_size(px(10.0))
                                                        .text_color(theme.text_muted)
                                                        .whitespace_nowrap()
                                                        .child(format!("{pct}%"))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(|this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.show_zoom_hud(cx);
                                                            }),
                                                        ),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id("btn-resp-wrap-toggle")
                                                    .px(px(5.0))
                                                    .py(px(1.5))
                                                    .rounded(px(4.5))
                                                    .bg(if self.resp_wrap {
                                                        theme.accent_soft
                                                    } else {
                                                        theme.bg_subtle
                                                    })
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .cursor_pointer()
                                                    .text_size(px(10.5))
                                                    .text_color(if self.resp_wrap {
                                                        theme.accent
                                                    } else {
                                                        theme.text_secondary
                                                    })
                                                    .whitespace_nowrap()
                                                    .child("换行")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.resp_wrap = !this.resp_wrap;
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("btn-resp-raw-toggle")
                                                    .px(px(5.0))
                                                    .py(px(1.5))
                                                    .rounded(px(4.5))
                                                    .bg(theme.bg_subtle)
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .cursor_pointer()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_secondary)
                                                    .whitespace_nowrap()
                                                    .child(if self.resp_raw_mode { "美化" } else { "原始" })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.resp_raw_mode = !this.resp_raw_mode;
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("btn-resp-unescape")
                                                    .px(px(5.0))
                                                    .py(px(1.5))
                                                    .rounded(px(4.5))
                                                    .bg(theme.bg_subtle)
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .cursor_pointer()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_secondary)
                                                    .whitespace_nowrap()
                                                    .child("反转义")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            if let Some(id) = this.active_req_id.clone() {
                                                                if let Some(ResponseState::Success(res)) =
                                                                    this.responses.get_mut(&id)
                                                                {
                                                                    match unescape_json_string(&res.body) {
                                                                        Ok(u) => {
                                                                            res.formatted_body = u;
                                                                            this.resp_raw_mode = false;
                                                                            this.show_toast("已反转义嵌套 JSON", cx);
                                                                        }
                                                                        Err(e) => {
                                                                            this.show_toast(e, cx);
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }),
                                                    ),
                                            )
                                            .when(lang == "json", |d| {
                                                d.child(
                                                    div()
                                                        .id("btn-resp-tree-toggle")
                                                        .px(px(5.0))
                                                        .py(px(1.5))
                                                        .rounded(px(4.5))
                                                        .bg(if self.resp_tree_mode {
                                                            theme.accent_soft
                                                        } else {
                                                            theme.bg_subtle
                                                        })
                                                        .hover(|s| s.bg(theme.bg_hover))
                                                        .cursor_pointer()
                                                        .text_size(px(10.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(if self.resp_tree_mode {
                                                            theme.accent
                                                        } else {
                                                            theme.text_secondary
                                                        })
                                                        .whitespace_nowrap()
                                                        .child(if self.resp_tree_mode {
                                                            "代码"
                                                        } else {
                                                            "树形"
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(|this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.resp_tree_mode =
                                                                    !this.resp_tree_mode;
                                                                cx.notify();
                                                            }),
                                                        ),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id("btn-save-resp-example")
                                                    .px(px(5.0))
                                                    .py(px(1.5))
                                                    .rounded(px(4.5))
                                                    .bg(theme.bg_subtle)
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .cursor_pointer()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_secondary)
                                                    .whitespace_nowrap()
                                                    .child("存示例")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.save_active_response_example(cx);
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("btn-copy-resp")
                                                    .px(px(5.0))
                                                    .py(px(1.5))
                                                    .rounded(px(4.5))
                                                    .bg(theme.bg_subtle)
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(3.0))
                                                    .cursor_pointer()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_secondary)
                                                    .whitespace_nowrap()
                                                    .child(icon_svg(
                                                        "icons/copy.svg",
                                                        px(11.0),
                                                        theme.text_secondary,
                                                    ))
                                                    .child("复制")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            cx.write_to_clipboard(
                                                                ClipboardItem::new_string(
                                                                    copy_body_bar.clone(),
                                                                ),
                                                            );
                                                            this.show_toast(
                                                                "已复制响应体到剪贴板",
                                                                cx,
                                                            );
                                                        }),
                                                    ),
                                            )
                                    }),
                            )
                            .child({
                                let mut merged_notes: HashMap<String, String> = self
                                    .active_workspace()
                                    .map(|w| w.shared_field_notes.clone())
                                    .unwrap_or_default();
                                if let Some(req) = self.active_request() {
                                    for (k, v) in &req.response_notes {
                                        merged_notes.insert(k.clone(), v.clone());
                                    }
                                }
                                let field_notes = Arc::new(merged_notes);
                                if self.resp_tree_mode && lang == "json" {
                                    let parsed_json_opt = res
                                        .cached_json
                                        .clone()
                                        .or_else(|| {
                                            serde_json::from_str::<serde_json::Value>(content)
                                                .ok()
                                                .map(Arc::new)
                                        });
                                    if let Some(parsed_json) = parsed_json_opt {
                                        let tree_rows = flatten_json_tree(
                                            &parsed_json,
                                            &self.json_collapsed,
                                            800,
                                        );
                                        div()
                                            .id("resp-json-tree")
                                            .flex_1()
                                            .min_h_0()
                                            .py(px(8.0))
                                            .px(px(10.0))
                                            .overflow_y_scroll()
                                            .on_pinch(cx.listener(|this, ev: &PinchEvent, _, cx| {
                                                cx.stop_propagation();
                                                this.handle_pinch_zoom(ev, cx);
                                            }))
                                            .font_family("Menlo")
                                            .text_size(px(self.data.code_font_size.clamp(9.0, 28.0)))
                                            .flex()
                                            .flex_col()
                                            .gap(px(1.5))
                                            .children(tree_rows.into_iter().map(|row| {
                                                let p_toggle = row.path.clone();
                                                let p_copy = row.path.clone();
                                                let val_copy = row.raw_scalar.clone();
                                                let ext_key = row.key.clone().unwrap_or_else(|| "value".to_string());
                                                let ext_val = row.raw_scalar.clone();
                                                let note_key_opt = row.key.clone();
                                                let inline_note = row
                                                    .key
                                                    .as_deref()
                                                    .and_then(|k| field_notes.get(k))
                                                    .cloned();
                                                let val_color = match row.kind {
                                                    JsonNodeKind::String => theme.badge_get,
                                                    JsonNodeKind::Number => theme.status_warn,
                                                    JsonNodeKind::Bool | JsonNodeKind::Null => {
                                                        theme.badge_plugin
                                                    }
                                                    _ => theme.text_muted,
                                                };
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "jt-{}",
                                                        row.path
                                                    )))
                                                    .relative()
                                                    .group("jt-row")
                                                    .w_full()
                                                    .min_h(px(24.0))
                                                    .flex_shrink_0()
                                                    .pl(px((row.depth as f32) * 16.0 + 4.0))
                                                    .pr(px(8.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .flex()
                                                    .items_start()
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .flex()
                                                            .items_start()
                                                            .gap(px(5.0))
                                                            .cursor_pointer()
                                                            .when(row.is_expandable, |d| {
                                                                d.child(
                                                                    div()
                                                                        .pt(px(3.5))
                                                                        .flex_shrink_0()
                                                                        .child(icon_svg(
                                                                            if row.is_collapsed {
                                                                                "icons/chevron-right.svg"
                                                                            } else {
                                                                                "icons/chevron-down.svg"
                                                                            },
                                                                            px(11.0),
                                                                            theme.text_muted,
                                                                        )),
                                                                )
                                                            })
                                                            .when(!row.is_expandable, |d| {
                                                                d.child(div().w(px(11.0)).flex_shrink_0())
                                                            })
                                                            .when_some(row.key, |d, k| {
                                                                d.child(
                                                                    div()
                                                                        .flex_shrink_0()
                                                                        .text_color(theme.accent)
                                                                        .whitespace_nowrap()
                                                                        .child(format!("{k}:")),
                                                                )
                                                            })
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .text_color(val_color)
                                                                    .child(row.value_preview),
                                                            )
                                                            .when_some(inline_note, |d, note| {
                                                                let note_fs = (self.data.code_font_size.clamp(9.0, 28.0) * 0.9).max(10.0);
                                                                d.child(
                                                                    div()
                                                                        .ml(px(6.0))
                                                                        .flex_shrink_0()
                                                                        .text_size(px(note_fs))
                                                                        .text_color(theme.text_muted)
                                                                        .whitespace_nowrap()
                                                                        .child(format!("// {note}")),
                                                                )
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    if row.is_expandable {
                                                                        if this.json_collapsed.contains(&p_toggle) {
                                                                            this.json_collapsed.remove(&p_toggle);
                                                                        } else {
                                                                            this.json_collapsed.insert(p_toggle.clone());
                                                                        }
                                                                        cx.notify();
                                                                    }
                                                                }),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .right(px(4.0))
                                                            .top(px(2.0))
                                                            .px(px(4.0))
                                                            .py(px(1.5))
                                                            .rounded(px(5.0))
                                                            .bg(theme.bg_elevated)
                                                            .border_1()
                                                            .border_color(theme.border_hairline)
                                                            .shadow(shadow_sm(theme))
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(4.0))
                                                            .opacity(0.0)
                                                            .group_hover("jt-row", |s| s.opacity(1.0))
                                                            .when_some(note_key_opt, |d, nk| {
                                                                d.child(
                                                                    div()
                                                                        .id(SharedString::from(format!(
                                                                            "jtn-{}",
                                                                            row.path
                                                                        )))
                                                                        .px(px(5.0))
                                                                        .py(px(1.0))
                                                                        .rounded(px(3.5))
                                                                        .bg(theme.bg_subtle)
                                                                        .hover(|s| s.bg(theme.bg_active))
                                                                        .cursor_pointer()
                                                                        .text_size(px(9.5))
                                                                        .text_color(theme.text_secondary)
                                                                        .child("备注")
                                                                        .on_mouse_down(
                                                                            MouseButton::Left,
                                                                            cx.listener(move |this, _, _, cx| {
                                                                                cx.stop_propagation();
                                                                                this.open_field_note_modal(nk.clone(), cx);
                                                                            }),
                                                                        ),
                                                                )
                                                            })
                                                            .child(
                                                                div()
                                                                    .id(SharedString::from(format!(
                                                                        "jtp-{}",
                                                                        p_copy
                                                                    )))
                                                                    .px(px(5.0))
                                                                    .py(px(1.0))
                                                                    .rounded(px(3.5))
                                                                    .bg(theme.bg_subtle)
                                                                    .hover(|s| s.bg(theme.bg_active))
                                                                    .cursor_pointer()
                                                                    .text_size(px(9.5))
                                                                    .text_color(theme.text_secondary)
                                                                    .child("Path")
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        cx.listener(move |this, _, _, cx| {
                                                                            cx.stop_propagation();
                                                                            cx.write_to_clipboard(ClipboardItem::new_string(p_copy.clone()));
                                                                            this.show_toast(format!("已复制 {p_copy}"), cx);
                                                                        }),
                                                                    ),
                                                            )
                                                            .when_some(val_copy, |d, vc| {
                                                                d.child(
                                                                    div()
                                                                        .id(SharedString::from(format!(
                                                                            "jtv-{}",
                                                                            row.path
                                                                        )))
                                                                        .px(px(5.0))
                                                                        .py(px(1.0))
                                                                        .rounded(px(3.5))
                                                                        .bg(theme.bg_subtle)
                                                                        .hover(|s| s.bg(theme.bg_active))
                                                                        .cursor_pointer()
                                                                        .text_size(px(9.5))
                                                                        .text_color(theme.text_secondary)
                                                                        .child("值")
                                                                        .on_mouse_down(
                                                                            MouseButton::Left,
                                                                            cx.listener(move |this, _, _, cx| {
                                                                                cx.stop_propagation();
                                                                                cx.write_to_clipboard(ClipboardItem::new_string(vc.clone()));
                                                                                this.show_toast("已复制字段值", cx);
                                                                            }),
                                                                        ),
                                                                )
                                                            })
                                                            .when_some(ext_val, |d, ev| {
                                                                d.child(
                                                                    div()
                                                                        .id(SharedString::from(format!(
                                                                            "jte-{}",
                                                                            row.path
                                                                        )))
                                                                        .px(px(5.0))
                                                                        .py(px(1.0))
                                                                        .rounded(px(3.5))
                                                                        .bg(theme.accent_soft)
                                                                        .hover(|s| s.bg(theme.accent))
                                                                        .cursor_pointer()
                                                                        .text_size(px(9.5))
                                                                        .text_color(theme.accent)
                                                                        .child("→ 变量")
                                                                        .on_mouse_down(
                                                                            MouseButton::Left,
                                                                            cx.listener(move |this, _, _, cx| {
                                                                                cx.stop_propagation();
                                                                                this.extract_var_to_env(ext_key.clone(), ev.clone(), cx);
                                                                            }),
                                                                        ),
                                                                )
                                                            }),
                                                    )
                                            }))
                                            .into_any_element()
                                    } else {
                                        div()
                                            .p(px(16.0))
                                            .text_size(px(12.0))
                                            .text_color(theme.text_muted)
                                            .child("响应不是有效的 JSON，无法渲染树形视图")
                                            .into_any_element()
                                    }
                                } else {
                                    let lines_for_vlist = Arc::clone(&lines);
                                    let notes_for_vlist = Arc::clone(&field_notes);
                                    let theme_copy = *theme;
                                    let needle_copy = self.resp_search.clone();
                                    let lang_copy = lang;
                                    let wrap_on = self.resp_wrap;
                                    let code_fs = self.data.code_font_size.clamp(9.0, 28.0);
                                    let code_lh = (code_fs * 1.58).round().max(16.0);
                                    let sel_bounds = self
                                        .resp_sel_anchor
                                        .zip(self.resp_sel_end)
                                        .map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
                                    let caret_pos = self.resp_sel_end;
                                    let origin_x_paint = self.resp_code_origin_x.clone();
                                    let origin_x_hit = self.resp_code_origin_x.clone();
                                    let view_entity = cx.entity().clone();
                                    div()
                                        .relative()
                                        .flex_1()
                                        .min_h_0()
                                        .w_full()
                                        .py(px(8.0))
                                        .px(px(8.0))
                                        .flex()
                                        .flex_col()
                                        .on_pinch(cx.listener(|this, ev: &PinchEvent, _, cx| {
                                            cx.stop_propagation();
                                            this.handle_pinch_zoom(ev, cx);
                                        }))
                                        .child(
                                            // Invisible layout probe to capture exact code area left X
                                            canvas(
                                                move |bounds, _window, _cx| {
                                                    let left: f32 = bounds.origin.x.into();
                                                    origin_x_paint.set(left);
                                                },
                                                |_, _, _, _| {},
                                            )
                                            .absolute()
                                            .inset_0(),
                                        )
                                        .child(if wrap_on && line_count <= 2000 {
                                            // Adaptive-height scrollable view when word-wrap is enabled (prevents wrapped lines from overlapping adjacent rows)
                                            div()
                                                .id("resp-body-wrap-scroll")
                                                .flex_1()
                                                .min_h_0()
                                                .w_full()
                                                .overflow_y_scroll()
                                                .flex()
                                                .flex_col()
                                                .children((0..line_count.max(1)).map(move |i| {
                                                    let line = lines_for_vlist
                                                        .get(i)
                                                        .map(String::as_str)
                                                        .unwrap_or("");
                                                    let line_len = line.chars().count();
                                                    let is_caret_line = caret_pos
                                                        .is_some_and(|(r, _)| r == i);
                                                    let cursor_col = caret_pos
                                                        .filter(|(r, _)| *r == i)
                                                        .map(|(_, c)| c.min(line_len));
                                                    let sel_cols = sel_bounds.and_then(|(s, e)| {
                                                        if s == e || i < s.0 || i > e.0 {
                                                            None
                                                        } else if s.0 == e.0 {
                                                            Some((
                                                                s.1.min(line_len),
                                                                e.1.min(line_len),
                                                            ))
                                                        } else if i == s.0 {
                                                            Some((s.1.min(line_len), line_len))
                                                        } else if i == e.0 {
                                                            Some((0, e.1.min(line_len)))
                                                        } else {
                                                            Some((0, line_len))
                                                        }
                                                    });
                                                    let json_key = if lang_copy == "json" {
                                                        extract_json_key(line).map(str::to_string)
                                                    } else {
                                                        None
                                                    };
                                                    let note_text = json_key
                                                        .as_deref()
                                                        .and_then(|k| notes_for_vlist.get(k))
                                                        .cloned();
                                                    let line_owned = line.to_string();
                                                    let line_owned_mv = line_owned.clone();
                                                    let ox_down = origin_x_hit.clone();
                                                    let ox_move = origin_x_hit.clone();
                                                    let ent_down = view_entity.clone();
                                                    let ent_move = view_entity.clone();
                                                    let ent_rclick = view_entity.clone();
                                                    let rclick_key = json_key.clone();
                                                    let code_offset = 8.0 + 3.0 + gutter_w + 10.0;
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "rline-{i}"
                                                        )))
                                                        .min_h(px(code_lh))
                                                        .w_full()
                                                        .flex_shrink_0()
                                                        .px(px(3.0))
                                                        .rounded(px(3.0))
                                                        .bg(if is_caret_line {
                                                            theme_copy.bg_subtle
                                                        } else {
                                                            gpui::transparent_black()
                                                        })
                                                        .cursor_text()
                                                        .font_family("Menlo")
                                                        .text_size(px(code_fs))
                                                        .line_height(px(code_lh))
                                                        .flex()
                                                        .items_start()
                                                        .gap(px(10.0))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            move |ev, _, cx| {
                                                                cx.stop_propagation();
                                                                let mx: f32 = ev.position.x.into();
                                                                let rel_x = mx
                                                                    - (ox_down.get() + code_offset);
                                                                let col = x_to_char_col_sized(
                                                                    &line_owned,
                                                                    rel_x,
                                                                    code_fs,
                                                                );
                                                                let click_cnt = ev.click_count;
                                                                let shift = ev.modifiers.shift;
                                                                let line_for_dbl =
                                                                    line_owned.clone();
                                                                ent_down.update(cx, |app, cx| {
                                                                    app.active_field =
                                                                        ActiveField::None;
                                                                    app.resp_ctx_menu = None;
                                                                    if click_cnt >= 3 {
                                                                        app.resp_sel_anchor =
                                                                            Some((i, 0));
                                                                        app.resp_sel_end = Some((
                                                                            i,
                                                                            line_for_dbl
                                                                                .chars()
                                                                                .count(),
                                                                        ));
                                                                        app.resp_selecting = false;
                                                                    } else if click_cnt == 2 {
                                                                        let (ws, we) =
                                                                            word_bounds_at(
                                                                                &line_for_dbl,
                                                                                col,
                                                                            );
                                                                        app.resp_sel_anchor =
                                                                            Some((i, ws));
                                                                        app.resp_sel_end =
                                                                            Some((i, we));
                                                                        app.resp_selecting = false;
                                                                    } else if shift
                                                                        && app
                                                                            .resp_sel_anchor
                                                                            .is_some()
                                                                    {
                                                                        app.resp_sel_end =
                                                                            Some((i, col));
                                                                    } else {
                                                                        app.resp_sel_anchor =
                                                                            Some((i, col));
                                                                        app.resp_sel_end =
                                                                            Some((i, col));
                                                                        app.resp_selecting = true;
                                                                    }
                                                                    cx.notify();
                                                                });
                                                            },
                                                        )
                                                        .on_mouse_down(
                                                            MouseButton::Right,
                                                            move |ev, _, cx| {
                                                                cx.stop_propagation();
                                                                let key = rclick_key.clone();
                                                                let pos = ev.position;
                                                                ent_rclick.update(cx, |app, cx| {
                                                                    app.popup_menu =
                                                                        PopupMenu::None;
                                                                    app.ctx_menu = None;
                                                                    app.tab_ctx_menu = None;
                                                                    app.resp_ctx_menu = Some((
                                                                        i, key, pos.x, pos.y,
                                                                    ));
                                                                    cx.notify();
                                                                });
                                                            },
                                                        )
                                                        .on_mouse_move(move |ev, _, cx| {
                                                            let mx: f32 = ev.position.x.into();
                                                            let rel_x = mx
                                                                - (ox_move.get() + code_offset);
                                                            let col = x_to_char_col_sized(
                                                                &line_owned_mv,
                                                                rel_x,
                                                                code_fs,
                                                            );
                                                            ent_move.update(cx, |app, cx| {
                                                                if app.resp_selecting
                                                                    && app.resp_sel_end
                                                                        != Some((i, col))
                                                                {
                                                                    app.resp_sel_end =
                                                                        Some((i, col));
                                                                    cx.notify();
                                                                }
                                                            });
                                                        })
                                                        .child(
                                                            div()
                                                                .w(px(gutter_w))
                                                                .flex_shrink_0()
                                                                .text_right()
                                                                .text_size(px((code_fs * 0.85).max(10.0)))
                                                                .text_color(if is_caret_line {
                                                                    theme_copy.accent
                                                                } else {
                                                                    theme_copy.text_muted
                                                                })
                                                                .child(format!("{}", i + 1)),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .flex()
                                                                .flex_wrap()
                                                                .items_center()
                                                                .child(
                                                                    render_highlighted_line_with_cursor(
                                                                        line,
                                                                        lang_copy,
                                                                        &theme_copy,
                                                                        &needle_copy,
                                                                        cursor_col,
                                                                        sel_cols,
                                                                        true,
                                                                    ),
                                                                )
                                                                .when_some(note_text, |d, note| {
                                                                    d.child(
                                                                        div()
                                                                            .ml(px(8.0))
                                                                            .text_size(px(
                                                                                (code_fs * 0.9)
                                                                                    .max(10.0),
                                                                            ))
                                                                            .text_color(
                                                                                theme_copy
                                                                                    .text_muted,
                                                                            )
                                                                            .whitespace_nowrap()
                                                                            .child(format!(
                                                                                "// {note}"
                                                                            )),
                                                                    )
                                                                }),
                                                        )
                                                }))
                                                .into_any_element()
                                        } else {
                                            uniform_list(
                                                "resp-body-vlist",
                                                line_count.max(1),
                                                move |range, _window, _cx| {
                                                    range
                                                        .map(|i| {
                                                            let line = lines_for_vlist
                                                                .get(i)
                                                                .map(String::as_str)
                                                                .unwrap_or("");
                                                            let line_len = line.chars().count();
                                                            let is_caret_line = caret_pos
                                                                .is_some_and(|(r, _)| r == i);
                                                            let cursor_col = caret_pos
                                                                .filter(|(r, _)| *r == i)
                                                                .map(|(_, c)| c.min(line_len));
                                                            let sel_cols = sel_bounds.and_then(
                                                                |(s, e)| {
                                                                    if s == e || i < s.0 || i > e.0
                                                                    {
                                                                        None
                                                                    } else if s.0 == e.0 {
                                                                        Some((
                                                                            s.1.min(line_len),
                                                                            e.1.min(line_len),
                                                                        ))
                                                                    } else if i == s.0 {
                                                                        Some((
                                                                            s.1.min(line_len),
                                                                            line_len,
                                                                        ))
                                                                    } else if i == e.0 {
                                                                        Some((0, e.1.min(line_len)))
                                                                    } else {
                                                                        Some((0, line_len))
                                                                    }
                                                                },
                                                            );
                                                            let json_key = if lang_copy == "json" {
                                                                extract_json_key(line)
                                                                    .map(str::to_string)
                                                            } else {
                                                                None
                                                            };
                                                            let note_text = json_key
                                                                .as_deref()
                                                                .and_then(|k| {
                                                                    notes_for_vlist.get(k)
                                                                })
                                                                .cloned();
                                                            let line_owned = line.to_string();
                                                            let line_owned_mv = line_owned.clone();
                                                            let ox_down = origin_x_hit.clone();
                                                            let ox_move = origin_x_hit.clone();
                                                            let ent_down = view_entity.clone();
                                                            let ent_move = view_entity.clone();
                                                            let ent_rclick = view_entity.clone();
                                                            let rclick_key = json_key.clone();
                                                            let code_offset =
                                                                8.0 + 3.0 + gutter_w + 10.0;
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "rline-{i}"
                                                                )))
                                                                .h(px(code_lh))
                                                                .w_full()
                                                                .overflow_hidden()
                                                                .px(px(3.0))
                                                                .rounded(px(3.0))
                                                                .bg(if is_caret_line {
                                                                    theme_copy.bg_subtle
                                                                } else {
                                                                    gpui::transparent_black()
                                                                })
                                                                .cursor_text()
                                                                .font_family("Menlo")
                                                                .text_size(px(code_fs))
                                                                .line_height(px(code_lh))
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(10.0))
                                                                .whitespace_nowrap()
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    move |ev, _, cx| {
                                                                        cx.stop_propagation();
                                                                        let mx: f32 =
                                                                            ev.position.x.into();
                                                                        let rel_x = mx
                                                                            - (ox_down.get()
                                                                                + code_offset);
                                                                        let col = x_to_char_col_sized(
                                                                            &line_owned,
                                                                            rel_x,
                                                                            code_fs,
                                                                        );
                                                                        let click_cnt =
                                                                            ev.click_count;
                                                                        let shift =
                                                                            ev.modifiers.shift;
                                                                        let line_for_dbl =
                                                                            line_owned.clone();
                                                                        ent_down.update(
                                                                            cx,
                                                                            |app, cx| {
                                                                                app.active_field =
                                                                                    ActiveField::None;
                                                                                app.resp_ctx_menu =
                                                                                    None;
                                                                                if click_cnt >= 3 {
                                                                                    app.resp_sel_anchor = Some((i, 0));
                                                                                    app.resp_sel_end = Some((i, line_for_dbl.chars().count()));
                                                                                    app.resp_selecting = false;
                                                                                } else if click_cnt == 2 {
                                                                                    let (ws, we) = word_bounds_at(&line_for_dbl, col);
                                                                                    app.resp_sel_anchor = Some((i, ws));
                                                                                    app.resp_sel_end = Some((i, we));
                                                                                    app.resp_selecting = false;
                                                                                } else if shift
                                                                                    && app
                                                                                        .resp_sel_anchor
                                                                                        .is_some()
                                                                                {
                                                                                    app.resp_sel_end =
                                                                                        Some((i, col));
                                                                                } else {
                                                                                    app.resp_sel_anchor =
                                                                                        Some((i, col));
                                                                                    app.resp_sel_end =
                                                                                        Some((i, col));
                                                                                    app.resp_selecting =
                                                                                        true;
                                                                                }
                                                                                cx.notify();
                                                                            },
                                                                        );
                                                                    },
                                                                )
                                                                .on_mouse_down(
                                                                    MouseButton::Right,
                                                                    move |ev, _, cx| {
                                                                        cx.stop_propagation();
                                                                        let key =
                                                                            rclick_key.clone();
                                                                        let pos = ev.position;
                                                                        ent_rclick.update(
                                                                            cx,
                                                                            |app, cx| {
                                                                                app.popup_menu =
                                                                                    PopupMenu::None;
                                                                                app.ctx_menu = None;
                                                                                app.tab_ctx_menu =
                                                                                    None;
                                                                                app.resp_ctx_menu =
                                                                                    Some((
                                                                                        i,
                                                                                        key,
                                                                                        pos.x,
                                                                                        pos.y,
                                                                                    ));
                                                                                cx.notify();
                                                                            },
                                                                        );
                                                                    },
                                                                )
                                                                .on_mouse_move(
                                                                    move |ev, _, cx| {
                                                                        let mx: f32 =
                                                                            ev.position.x.into();
                                                                        let rel_x = mx
                                                                            - (ox_move.get()
                                                                                + code_offset);
                                                                        let col = x_to_char_col_sized(
                                                                            &line_owned_mv,
                                                                            rel_x,
                                                                            code_fs,
                                                                        );
                                                                        ent_move.update(
                                                                            cx,
                                                                            |app, cx| {
                                                                                if app.resp_selecting
                                                                                    && app.resp_sel_end
                                                                                        != Some((
                                                                                            i, col,
                                                                                        ))
                                                                                {
                                                                                    app.resp_sel_end =
                                                                                        Some((
                                                                                            i, col,
                                                                                        ));
                                                                                    cx.notify();
                                                                                }
                                                                            },
                                                                        );
                                                                    },
                                                                )
                                                                .child(
                                                                    div()
                                                                        .w(px(gutter_w))
                                                                        .flex_shrink_0()
                                                                        .text_right()
                                                                        .text_size(px(
                                                                            (code_fs * 0.85)
                                                                                .max(10.0),
                                                                        ))
                                                                        .text_color(
                                                                            if is_caret_line {
                                                                                theme_copy.accent
                                                                            } else {
                                                                                theme_copy
                                                                                    .text_muted
                                                                            },
                                                                        )
                                                                        .child(format!("{}", i + 1)),
                                                                )
                                                                .child(
                                                                    render_highlighted_line_with_cursor(
                                                                        line,
                                                                        lang_copy,
                                                                        &theme_copy,
                                                                        &needle_copy,
                                                                        cursor_col,
                                                                        sel_cols,
                                                                        false,
                                                                    ),
                                                                )
                                                                .when_some(note_text, |d, note| {
                                                                    d.child(
                                                                        div()
                                                                            .ml(px(8.0))
                                                                            .text_size(px(
                                                                                (code_fs * 0.9)
                                                                                    .max(10.0),
                                                                            ))
                                                                            .text_color(
                                                                                theme_copy
                                                                                    .text_muted,
                                                                            )
                                                                            .whitespace_nowrap()
                                                                            .child(format!(
                                                                                "// {note}"
                                                                            )),
                                                                    )
                                                                })
                                                        })
                                                        .collect()
                                                },
                                            )
                                            .flex_1()
                                            .h_full()
                                            .into_any_element()
                                        })
                                        .into_any_element()
                                }
                            })
                            .into_any_element()
                    }
                    RespTab::Headers => div()
                        .id("resp-hdr-scroll")
                        .flex_1()
                        .min_h_0()
                        .p(px(12.0))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(theme.bg_subtle)
                                .text_size(px(11.0))
                                .font_family("Menlo")
                                .text_color(theme.text_muted)
                                .whitespace_nowrap()
                                .truncate()
                                .child(format!("Final URL: {}", res.final_url)),
                        )
                        .child(
                            // Proper bordered Response Headers table
                            div()
                                .w_full()
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(theme.border_hairline)
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .h(px(30.0))
                                        .px(px(10.0))
                                        .bg(theme.bg_subtle)
                                        .border_b_1()
                                        .border_color(theme.border_hairline)
                                        .flex()
                                        .items_center()
                                        .gap(px(12.0))
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_muted)
                                        .child(div().w(px(180.0)).flex_shrink_0().child("响应头名"))
                                        .child(div().flex_1().child("值（点击行复制）")),
                                )
                                .children(res.headers.into_iter().enumerate().map(|(i, (k, v))| {
                                    let val_copy = v.clone();
                                    let row_bg = if i % 2 == 1 {
                                        theme.bg_window
                                    } else {
                                        gpui::transparent_black()
                                    };
                                    div()
                                        .id(SharedString::from(format!("rh-{i}")))
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .bg(row_bg)
                                        .border_b_1()
                                        .border_color(theme.border_hairline)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .cursor_pointer()
                                        .flex()
                                        .items_start()
                                        .gap(px(12.0))
                                        .font_family("Menlo")
                                        .text_size(px(11.5))
                                        .child(
                                            div()
                                                .w(px(180.0))
                                                .flex_shrink_0()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text_secondary)
                                                .whitespace_nowrap()
                                                .truncate()
                                                .child(k),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_color(theme.text_primary)
                                                .child(v),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    val_copy.clone(),
                                                ));
                                                this.show_toast("已复制响应头值", cx);
                                            }),
                                        )
                                })),
                        )
                        .into_any_element(),

                    RespTab::Timeline => self
                        .render_timeline_pane(theme, res.timeline.as_ref(), res.size_bytes, cx)
                        .into_any_element(),

                    RespTab::Scripts => {
                        let sr = self
                            .active_req_id
                            .as_ref()
                            .and_then(|id| self.script_results.get(id))
                            .cloned()
                            .unwrap_or_default();
                        div()
                            .id("resp-scripts-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(14.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .when(sr.assertions.is_empty() && sr.logs.is_empty(), |d| {
                                d.child(
                                    div()
                                        .p(px(16.0))
                                        .rounded(px(8.0))
                                        .bg(theme.bg_subtle)
                                        .text_size(px(12.0))
                                        .text_color(theme.text_muted)
                                        .child("暂无断言或脚本日志。请在左侧「脚本」Tab 编写前置/后置脚本后重新发送请求。"),
                                )
                            })
                            .when(!sr.assertions.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text_secondary)
                                                .child(format!("断言结果 ({})", sr.assertions.len())),
                                        )
                                        .children(sr.assertions.into_iter().map(|a| {
                                            let col = if a.passed {
                                                theme.status_ok
                                            } else {
                                                theme.status_err
                                            };
                                            let mut bg = col;
                                            bg.a = if theme.is_dark { 0.14 } else { 0.09 };
                                            div()
                                                .px(px(10.0))
                                                .py(px(7.0))
                                                .rounded(px(7.0))
                                                .bg(bg)
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(
                                                            div()
                                                                .font_family("Menlo")
                                                                .text_size(px(11.0))
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_color(col)
                                                                .child(if a.passed { "PASS" } else { "FAIL" }),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(12.0))
                                                                .text_color(theme.text_primary)
                                                                .child(a.name),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .font_family("Menlo")
                                                        .text_size(px(11.0))
                                                        .text_color(theme.text_secondary)
                                                        .child(a.message),
                                                )
                                        })),
                                )
                            })
                            .when(!sr.logs.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text_secondary)
                                                .child("脚本控制台输出"),
                                        )
                                        .child(
                                            div()
                                                .p(px(10.0))
                                                .rounded(px(8.0))
                                                .bg(theme.bg_subtle)
                                                .font_family("Menlo")
                                                .text_size(px(11.5))
                                                .line_height(px(18.0))
                                                .text_color(theme.text_primary)
                                                .flex()
                                                .flex_col()
                                                .children(sr.logs.into_iter().map(|l| div().child(l))),
                                        ),
                                )
                            })
                            .into_any_element()
                    }
                    };
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(animate_reveal(reveal_id, inner))
                        .into_any_element()
                }
            })
            .when(self.zoom_hud_visible, |d| {
                let fs = self.data.code_font_size.clamp(9.0, 28.0);
                let pct = ((fs / 12.0) * 100.0).round() as i32;
                d.child(
                    div()
                        .id("resp-zoom-hud")
                        .occlude()
                        .absolute()
                        .bottom(px(14.0))
                        .right(px(14.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(9.0))
                        .bg(theme.bg_elevated)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .shadow(shadow_popover(theme))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .font_family("Menlo")
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .whitespace_nowrap()
                                .child(format!("字体 {:.0}px ({pct}%)", fs)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .id("btn-hud-zoom-out")
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .rounded(px(5.0))
                                        .bg(theme.bg_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .font_family("Menlo")
                                        .text_size(px(12.0))
                                        .text_color(theme.text_primary)
                                        .child("−")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.adjust_code_zoom(-1.0, cx);
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("btn-hud-zoom-in")
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .rounded(px(5.0))
                                        .bg(theme.bg_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .font_family("Menlo")
                                        .text_size(px(12.0))
                                        .text_color(theme.text_primary)
                                        .child("+")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.adjust_code_zoom(1.0, cx);
                                            }),
                                        ),
                                ),
                        )
                        .child(div().w(px(1.0)).h(px(14.0)).bg(theme.border_hairline))
                        .child(
                            div()
                                .id("btn-hud-zoom-reset")
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.5))
                                .hover(|s| s.bg(theme.bg_hover))
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.accent)
                                .whitespace_nowrap()
                                .child("重置")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.reset_code_zoom(cx);
                                    }),
                                ),
                        ),
                )
            })
    }

    fn render_timeline_pane(
        &self,
        theme: &AppTheme,
        timeline: Option<&model::RequestTimeline>,
        response_body_bytes: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(tl) = timeline else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p(px(20.0))
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child("当前响应暂无时间线数据，请重新发送 HTTP 请求查看详细耗时瀑布图。")
                .into_any_element();
        };

        let mut phases: Vec<(&'static str, u64, u64, gpui::Hsla)> = Vec::new();
        let mut cursor = 0u64;
        phases.push(("准备阶段 (Prepare)", tl.prepare_ms, cursor, gpui::rgb(0x94a3b8).into()));
        cursor += tl.prepare_ms;
        if let Some(dns) = tl.dns_ms {
            phases.push(("DNS 解析 (Lookup)", dns, cursor, gpui::rgb(0x0ea5e9).into()));
            cursor += dns;
        }
        phases.push(("首包等待 (TTFB)", tl.ttfb_ms, cursor, gpui::rgb(0x10b981).into()));
        cursor += tl.ttfb_ms;
        phases.push(("内容下载 (Download)", tl.download_ms, cursor, gpui::rgb(0x6366f1).into()));
        cursor += tl.download_ms;

        let scale_total = tl.total_ms.max(cursor).max(1) as f32;
        let m_col = method_color(theme, &tl.request_method);
        let m_bg = method_tint_bg(theme, &tl.request_method);
        let req_headers = tl.request_headers.clone();
        let req_body_preview = tl.request_body_preview.clone();
        let req_url_copy = tl.request_url.clone();

        div()
            .id("resp-timeline-scroll")
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            // 1. Wire Summary Card
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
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
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(5.0))
                                    .py(px(1.5))
                                    .rounded(px(4.0))
                                    .bg(m_bg)
                                    .font_family("Menlo")
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(m_col)
                                    .child(tl.request_method.clone()),
                            )
                            .child(
                                div()
                                    .id("tl-req-url")
                                    .flex_1()
                                    .min_w_0()
                                    .font_family("Menlo")
                                    .text_size(px(11.5))
                                    .text_color(theme.text_primary)
                                    .whitespace_nowrap()
                                    .truncate()
                                    .cursor_pointer()
                                    .child(tl.request_url.clone())
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                req_url_copy.clone(),
                                            ));
                                            this.show_toast("已复制请求 URL", cx);
                                        }),
                                    ),
                            ),
                    )
                    .when(tl.redirected, |d| {
                        d.child(
                            div()
                                .font_family("Menlo")
                                .text_size(px(10.5))
                                .text_color(theme.status_warn)
                                .whitespace_nowrap()
                                .truncate()
                                .child(format!("↳ 重定向至: {}", tl.final_url)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(10.5))
                            .font_family("Menlo")
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(theme.bg_surface)
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .text_color(theme.text_secondary)
                                    .child(tl.http_version.clone()),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(theme.bg_surface)
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .text_color(if tl.tls {
                                        theme.status_ok
                                    } else {
                                        theme.text_muted
                                    })
                                    .child(if tl.tls { "HTTPS / TLS" } else { "HTTP 明文" }),
                            )
                            .when_some(tl.remote_addr.clone(), |d, addr| {
                                d.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(theme.bg_surface)
                                        .border_1()
                                        .border_color(theme.border_hairline)
                                        .text_color(theme.text_secondary)
                                        .child(format!("IP {addr}")),
                                )
                            })
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(theme.bg_surface)
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .text_color(theme.text_secondary)
                                    .child(tl.proxy_used.clone()),
                            ),
                    ),
            )
            // 2. Waterfall Timing Chart
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(theme.border_hairline)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(30.0))
                            .px(px(10.0))
                            .bg(theme.bg_subtle)
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_secondary)
                                    .child("耗时瀑布图 (Waterfall)"),
                            )
                            .child(
                                div()
                                    .font_family("Menlo")
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_primary)
                                    .child(format!("总耗时 {} ms", tl.total_ms)),
                            ),
                    )
                    .child(
                        div()
                            .p(px(10.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .children(phases.into_iter().map(|(label, ms, offset, color)| {
                                let left_pct = ((offset as f32) / scale_total * 100.0).clamp(0.0, 96.0);
                                let width_pct = ((ms as f32) / scale_total * 100.0)
                                    .max(if ms > 0 { 2.0 } else { 0.8 })
                                    .min(100.0 - left_pct);
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .w(px(136.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .w(px(7.0))
                                                    .h(px(7.0))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(color),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_secondary)
                                                    .whitespace_nowrap()
                                                    .child(label),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .relative()
                                            .flex_1()
                                            .h(px(8.0))
                                            .rounded(px(4.0))
                                            .bg(theme.bg_subtle)
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .absolute()
                                                    .top_0()
                                                    .bottom_0()
                                                    .left(gpui::relative(left_pct / 100.0))
                                                    .w(gpui::relative(width_pct / 100.0))
                                                    .min_w(px(3.0))
                                                    .rounded(px(4.0))
                                                    .bg(color),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(56.0))
                                            .flex_shrink_0()
                                            .text_right()
                                            .font_family("Menlo")
                                            .text_size(px(11.0))
                                            .text_color(theme.text_primary)
                                            .child(format!("{ms} ms")),
                                    )
                            })),
                    ),
            )
            // 3. Transfer Size Stats
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .children(
                        [
                            ("请求体大小", format_bytes(tl.request_body_bytes)),
                            ("响应头大小", format_bytes(tl.response_headers_bytes)),
                            ("响应体大小", format_bytes(response_body_bytes)),
                        ]
                        .into_iter()
                        .map(|(k, v)| {
                            div()
                                .flex_1()
                                .p(px(9.0))
                                .rounded(px(7.0))
                                .bg(theme.bg_subtle)
                                .border_1()
                                .border_color(theme.border_hairline)
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(theme.text_muted)
                                        .child(k),
                                )
                                .child(
                                    div()
                                        .font_family("Menlo")
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(v),
                                )
                        }),
                    ),
            )
            // 4. Sent Request Headers
            .when(!req_headers.is_empty(), |d| {
                let hdr_len = req_headers.len();
                d.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(theme.border_hairline)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .h(px(28.0))
                                .px(px(10.0))
                                .bg(theme.bg_subtle)
                                .border_b_1()
                                .border_color(theme.border_hairline)
                                .flex()
                                .items_center()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_secondary)
                                .child(format!("实际发送请求头 ({hdr_len})")),
                        )
                        .children(req_headers.into_iter().enumerate().map(|(i, (k, v))| {
                            let val_copy = v.clone();
                            let is_last = i + 1 == hdr_len;
                            div()
                                .id(SharedString::from(format!("tl-hdr-{i}")))
                                .px(px(10.0))
                                .py(px(5.0))
                                .when(!is_last, |d| {
                                    d.border_b_1().border_color(theme.border_hairline)
                                })
                                .hover(|s| s.bg(theme.bg_hover))
                                .cursor_pointer()
                                .flex()
                                .items_start()
                                .gap(px(10.0))
                                .font_family("Menlo")
                                .text_size(px(11.0))
                                .child(
                                    div()
                                        .w(px(140.0))
                                        .flex_shrink_0()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_secondary)
                                        .whitespace_nowrap()
                                        .truncate()
                                        .child(k),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(theme.text_primary)
                                        .child(v),
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            val_copy.clone(),
                                        ));
                                        this.show_toast("已复制请求头值", cx);
                                    }),
                                )
                        })),
                )
            })
            // 5. Sent Request Body Preview
            .when_some(req_body_preview, |d, preview| {
                d.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_secondary)
                                .child("实际发送请求体快照"),
                        )
                        .child(
                            div()
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(theme.bg_subtle)
                                .border_1()
                                .border_color(theme.border_hairline)
                                .font_family("Menlo")
                                .text_size(px(11.0))
                                .line_height(px(17.0))
                                .text_color(theme.text_primary)
                                .child(preview),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_example_and_notes_pane(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let saved_example = self
            .active_request()
            .and_then(|r| r.saved_example.clone());
        let live_body = self
            .active_req_id
            .as_deref()
            .and_then(|id| self.responses.get(id))
            .and_then(|s| match s {
                ResponseState::Success(r) => Some(r.formatted_body.clone()),
                _ => None,
            });
        let source_json_str = saved_example.as_deref().or(live_body.as_deref());
        let fields: Vec<(String, String, String)> = source_json_str
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
            .map(|v| extract_json_fields(&v))
            .unwrap_or_default();

        let req_notes = self
            .active_request()
            .map(|r| r.response_notes.clone())
            .unwrap_or_default();
        let ws_notes = self
            .active_workspace()
            .map(|w| w.shared_field_notes.clone())
            .unwrap_or_default();

        let has_live = live_body.is_some();
        let has_saved = saved_example.is_some();
        let copy_sample = saved_example.clone().unwrap_or_default();

        div()
            .id("resp-example-scroll")
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                // Header actions card (2-row layout so buttons never clip)
                div()
                    .w_full()
                    .min_w_0()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(theme.bg_subtle)
                    .border_1()
                    .border_color(theme.border_hairline)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .whitespace_nowrap()
                                            .child("响应示例与字段注释"),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(if has_saved {
                                                theme.accent_soft
                                            } else {
                                                theme.bg_surface
                                            })
                                            .text_size(px(10.0))
                                            .text_color(if has_saved {
                                                theme.accent
                                            } else {
                                                theme.text_muted
                                            })
                                            .whitespace_nowrap()
                                            .child(if has_saved {
                                                "已保存"
                                            } else {
                                                "未保存"
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .flex_shrink_0()
                                    .when(has_live, |d| {
                                        d.child(
                                            div()
                                                .id("btn-ex-update-from-live")
                                                .px(px(7.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .bg(theme.accent)
                                                .hover(|s| s.bg(theme.accent_hover))
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.accent_fg)
                                                .whitespace_nowrap()
                                                .child(if has_saved {
                                                    "更新示例"
                                                } else {
                                                    "存为示例"
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.save_active_response_example(cx);
                                                    }),
                                                ),
                                        )
                                    })
                                    .when(has_saved, |d| {
                                        d.child(
                                            div()
                                                .id("btn-ex-copy")
                                                .px(px(7.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .bg(theme.bg_surface)
                                                .border_1()
                                                .border_color(theme.border_subtle)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_secondary)
                                                .whitespace_nowrap()
                                                .child("复制")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(
                                                                copy_sample.clone(),
                                                            ),
                                                        );
                                                        this.show_toast("已复制保存的响应示例", cx);
                                                    }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("btn-ex-clear")
                                                .px(px(7.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .bg(theme.bg_surface)
                                                .border_1()
                                                .border_color(theme.border_subtle)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .text_color(theme.status_err)
                                                .whitespace_nowrap()
                                                .child("清空")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        if let Some(req) = this.active_request_mut()
                                                        {
                                                            req.saved_example = None;
                                                        }
                                                        this.persist();
                                                        this.show_toast("已清空响应示例", cx);
                                                    }),
                                                ),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child("点击下方任意字段填写备注，切回「响应体」或下次请求时将自动显示 // 注释"),
                    ),
            )
            // Field notes table
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_secondary)
                                    .child(format!("字段注释表 ({} 个字段)", fields.len())),
                            )
                            .child(
                                div()
                                    .id("btn-toggle-share-ws-notes")
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.field_note_share_ws = !this.field_note_share_ws;
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w(px(13.0))
                                            .h(px(13.0))
                                            .rounded(px(3.5))
                                            .border_1()
                                            .border_color(if self.field_note_share_ws {
                                                theme.accent
                                            } else {
                                                theme.border_subtle
                                            })
                                            .bg(if self.field_note_share_ws {
                                                theme.accent
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(self.field_note_share_ws, |d| {
                                                d.child(icon_svg(
                                                    "icons/check.svg",
                                                    px(9.0),
                                                    theme.accent_fg,
                                                ))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.text_muted)
                                            .child("同步到工作区共享字典"),
                                    ),
                            ),
                    )
                    .child(if fields.is_empty() {
                        div()
                            .p(px(16.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(theme.border_hairline)
                            .text_size(px(12.0))
                            .text_color(theme.text_muted)
                            .child("暂无可解析的 JSON 字段。请先发送请求并点击右上角「存为示例」，系统将自动提取所有字段供填写备注。")
                            .into_any_element()
                    } else {
                        div()
                            .w_full()
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(theme.border_hairline)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .bg(theme.bg_subtle)
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child(div().w(px(118.0)).flex_shrink_0().child("字段名"))
                                    .child(div().w(px(50.0)).flex_shrink_0().child("类型"))
                                    .child(div().w(px(108.0)).flex_shrink_0().child("示例值"))
                                    .child(div().flex_1().min_w_0().child("备注")),
                            )
                            .children(fields.into_iter().enumerate().map(
                                |(idx, (fname, ftype, sample))| {
                                    let req_note = req_notes.get(&fname).cloned();
                                    let shared_note = ws_notes.get(&fname).cloned();
                                    let is_shared_only =
                                        req_note.is_none() && shared_note.is_some();
                                    let display_note = req_note.or(shared_note).unwrap_or_default();
                                    let field_id = ActiveField::FieldNoteInline(fname.clone());
                                    let focused = self.active_field == field_id;
                                    let row_bg = if idx % 2 == 1 {
                                        theme.bg_window
                                    } else {
                                        gpui::transparent_black()
                                    };
                                    div()
                                        .id(SharedString::from(format!("fn-row-{idx}")))
                                        .min_h(px(32.0))
                                        .px(px(10.0))
                                        .py(px(3.0))
                                        .bg(row_bg)
                                        .border_b_1()
                                        .border_color(theme.border_hairline)
                                        .flex()
                                        .items_center()
                                        .gap(px(10.0))
                                        .text_size(px(11.5))
                                        .child(
                                            div()
                                                .w(px(118.0))
                                                .flex_shrink_0()
                                                .font_family("Menlo")
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.accent)
                                                .whitespace_nowrap()
                                                .truncate()
                                                .child(fname),
                                        )
                                        .child(
                                            div()
                                                .w(px(50.0))
                                                .flex_shrink_0()
                                                .font_family("Menlo")
                                                .text_size(px(10.0))
                                                .text_color(theme.text_muted)
                                                .child(ftype),
                                        )
                                        .child(
                                            div()
                                                .w(px(108.0))
                                                .flex_shrink_0()
                                                .font_family("Menlo")
                                                .text_size(px(10.5))
                                                .text_color(theme.text_secondary)
                                                .whitespace_nowrap()
                                                .truncate()
                                                .child(sample),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("fn-cell-{idx}")))
                                                .flex_1()
                                                .min_w_0()
                                                .h(px(24.0))
                                                .px(px(6.0))
                                                .rounded(px(4.5))
                                                .bg(if focused {
                                                    theme.bg_input
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .border_1()
                                                .border_color(if focused {
                                                    theme.border_focus
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .hover(|s| {
                                                    if focused {
                                                        s
                                                    } else {
                                                        s.bg(theme.bg_hover)
                                                    }
                                                })
                                                .cursor_text()
                                                .flex()
                                                .items_center()
                                                .gap(px(5.0))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.set_active_field(field_id.clone());
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_color(
                                                            if !display_note.is_empty() || focused {
                                                                theme.text_primary
                                                            } else {
                                                                theme.text_muted
                                                            },
                                                        )
                                                        .whitespace_nowrap()
                                                        .truncate()
                                                        .child(
                                                            if focused {
                                                                format!("{display_note}|")
                                                            } else {
                                                                display_note.clone()
                                                            },
                                                        ),
                                                )
                                                .when(is_shared_only && !focused, |d| {
                                                    d.child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .px(px(4.0))
                                                            .py(px(0.5))
                                                            .rounded(px(3.0))
                                                            .bg(theme.bg_subtle)
                                                            .text_size(px(9.5))
                                                            .text_color(theme.text_muted)
                                                            .child("共享"),
                                                    )
                                                }),
                                        )
                                },
                            ))
                            .into_any_element()
                    }),
            )
            // Saved example raw JSON preview
            .when_some(saved_example, |d, ex| {
                let mut merged = ws_notes.clone();
                for (k, v) in &req_notes {
                    merged.insert(k.clone(), v.clone());
                }
                let ex_lines: Vec<String> = ex.lines().take(200).map(str::to_string).collect();
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_secondary)
                                .child("已保存的响应示例（含行内注释预览）"),
                        )
                        .child(
                            div()
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(theme.bg_subtle)
                                .border_1()
                                .border_color(theme.border_hairline)
                                .font_family("Menlo")
                                .text_size(px(11.5))
                                .line_height(px(18.0))
                                .flex()
                                .flex_col()
                                .children(ex_lines.into_iter().map(|line| {
                                    let note = extract_json_key(&line)
                                        .and_then(|k| merged.get(k))
                                        .cloned();
                                    div()
                                        .flex()
                                        .items_center()
                                        .child(render_highlighted_line(&line, "json", theme, ""))
                                        .when_some(note, |d, n| {
                                            d.child(
                                                div()
                                                    .ml(px(6.0))
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_muted)
                                                    .child(format!("// {n}")),
                                            )
                                        })
                                })),
                        ),
                )
            })
    }

    fn render_statusbar(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let env_name = self
            .active_env()
            .map(|e| e.name.clone())
            .unwrap_or_else(|| "No Env".to_string());
        let proxy_label = match self.data.proxy_mode.as_str() {
            "direct" => "直连".to_string(),
            "manual" => {
                let h = self.data.proxy_config.host.trim();
                let p = self.data.proxy_config.port.trim();
                if h.is_empty() {
                    "手动代理 (未配置)".to_string()
                } else if p.is_empty() {
                    format!("代理 {h}")
                } else {
                    format!("代理 {h}:{p}")
                }
            }
            _ => "系统代理".to_string(),
        };
        let is_manual_proxy = self.data.proxy_mode == "manual";

        div()
            .h(px(26.0))
            .w_full()
            .flex_shrink_0()
            .px(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .bg(theme.bg_window)
            .border_t_1()
            .border_color(theme.border_hairline)
            .text_size(px(11.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_color(theme.text_secondary)
                            .font_weight(FontWeight::MEDIUM)
                            .whitespace_nowrap()
                            .child(render_pulse_dot("engine-dot", theme.status_ok, 6.5))
                            .child("Pure Rust · GPUI 0.3"),
                    )
                    .when_some(self.status_toast.clone(), |d, msg| {
                        let toast_id = SharedString::from(format!("toast-{msg}"));
                        d.child(animate_toast(
                            toast_id,
                            div()
                                .px(px(8.0))
                                .py(px(1.5))
                                .rounded_full()
                                .bg(theme.accent_soft)
                                .text_color(theme.accent)
                                .font_weight(FontWeight::MEDIUM)
                                .whitespace_nowrap()
                                .child(msg),
                        ))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .when(self.mock_running.is_some(), |d| {
                        d.child(
                            div()
                                .id("btn-status-mock")
                                .px(px(6.0))
                                .py(px(1.5))
                                .rounded(px(4.0))
                                .bg(theme.accent_soft)
                                .hover(|s| s.bg(theme.bg_hover))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .font_family("Menlo")
                                .text_size(px(10.5))
                                .text_color(theme.accent)
                                .whitespace_nowrap()
                                .child(render_pulse_dot("sb-mock-dot", theme.status_ok, 5.0))
                                .child(format!("Mock :{}", self.mock_port))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.sync_mock_routes();
                                        this.power_tab = PowerTab::Mock;
                                        this.power_modal_open = true;
                                        cx.notify();
                                    }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("btn-status-cmdk")
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .bg(theme.bg_subtle)
                            .hover(|s| s.bg(theme.bg_hover))
                            .cursor_pointer()
                            .font_family("Menlo")
                            .text_size(px(10.5))
                            .text_color(theme.text_muted)
                            .whitespace_nowrap()
                            .child("⌘K 命令")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.cmd_palette_open = true;
                                    this.cmd_query.clear();
                                    this.set_active_field(ActiveField::CmdPalette);
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-proxy-mode")
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .bg(if is_manual_proxy {
                                theme.accent_soft
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(theme.bg_hover))
                            .cursor_pointer()
                            .text_color(if is_manual_proxy {
                                theme.accent
                            } else {
                                theme.text_secondary
                            })
                            .whitespace_nowrap()
                            .child(format!("网络: {proxy_label}"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.settings_tab = SettingsTab::Network;
                                    this.settings_open = true;
                                    this.popup_menu = PopupMenu::None;
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-env-dropdown")
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .bg(if self.popup_menu == PopupMenu::Env {
                                theme.bg_active
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_color(theme.text_primary)
                            .whitespace_nowrap()
                            .child(format!("环境: {env_name}"))
                            .child(icon_svg("icons/chevron-down.svg", px(10.5), theme.text_muted))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.popup_menu = if this.popup_menu == PopupMenu::Env {
                                        PopupMenu::None
                                    } else {
                                        PopupMenu::Env
                                    };
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-version-about")
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .hover(|s| s.bg(theme.bg_hover).text_color(theme.text_primary))
                            .cursor_pointer()
                            .font_family("Menlo")
                            .text_color(theme.text_muted)
                            .whitespace_nowrap()
                            .child(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.settings_tab = SettingsTab::About;
                                    this.settings_open = true;
                                    this.popup_menu = PopupMenu::None;
                                    this.check_for_updates(cx);
                                }),
                            ),
                    ),
            )
    }

    fn render_popup_menu(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        match self.popup_menu {
            PopupMenu::None => div().into_any_element(),

            PopupMenu::Method => {
                let current_m = self
                    .active_request()
                    .map(|r| r.method_str().to_uppercase())
                    .unwrap_or_else(|| "GET".to_string());
                let left_offset = if self.sidebar_open {
                    px(290.0)
                } else {
                    px(14.0)
                };
                div()
                    .id("popup-method")
                    .occlude()
                    .absolute()
                    .top(px(122.0))
                    .left(left_offset)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(animate_popover(
                        "anim-popup-method",
                        div()
                            .w(px(152.0))
                            .p(px(5.0))
                            .rounded(px(10.0))
                            .bg(theme.bg_elevated)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .shadow(shadow_popover(theme))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(ALL_METHODS.into_iter().map(|m| {
                                let sel = current_m == m;
                                let col = method_color(theme, m);
                                let bg = method_tint_bg(theme, m);
                                let label = method_short_label(m);
                                div()
                                    .id(SharedString::from(format!("pick-m-{m}")))
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(if sel {
                                        theme.bg_subtle
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(4.0))
                                            .bg(bg)
                                            .font_family("Menlo")
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(col)
                                            .child(label),
                                    )
                                    .when(sel, |d| {
                                        d.child(icon_svg("icons/check.svg", px(12.5), theme.accent))
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.set_method(m, cx);
                                        }),
                                    )
                            })),
                    ))
                    .into_any_element()
            }

            PopupMenu::Env => {
                let envs = self
                    .active_workspace()
                    .map(|w| w.envs.clone())
                    .unwrap_or_default();
                let active_env_id = self
                    .active_workspace()
                    .map(|w| w.active_env_id.clone())
                    .unwrap_or_default();
                div()
                    .id("popup-env")
                    .occlude()
                    .absolute()
                    .bottom(px(30.0))
                    .right(px(56.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(animate_popover(
                        "anim-popup-env",
                        div()
                            .w(px(228.0))
                            .p(px(5.0))
                            .rounded(px(10.0))
                            .bg(theme.bg_elevated)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .shadow(shadow_popover(theme))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(envs.into_iter().map(|env| {
                                let sel = env.id == active_env_id;
                                let var_count = env.vars.len();
                                let env_id = env.id.clone();
                                div()
                                    .id(SharedString::from(format!("pick-env-{}", env.id)))
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(if sel {
                                        theme.bg_subtle
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_primary)
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(env.name),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(
                                                div()
                                                    .font_family("Menlo")
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_muted)
                                                    .child(format!("{var_count} vars")),
                                            )
                                            .when(sel, |d| {
                                                d.child(icon_svg(
                                                    "icons/check.svg",
                                                    px(12.0),
                                                    theme.accent,
                                                ))
                                            }),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.select_env(env_id.clone(), cx);
                                        }),
                                    )
                            }))
                            .child(div().my(px(2.0)).h(px(1.0)).w_full().bg(theme.border_hairline))
                            .child(
                                div()
                                    .id("btn-manage-envs")
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(theme.text_secondary)
                                    .child(icon_svg("icons/pencil.svg", px(11.5), theme.text_muted))
                                    .child("编辑当前环境变量...")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.popup_menu = PopupMenu::None;
                                            this.env_modal_open = true;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    ))
                    .into_any_element()
            }

            PopupMenu::Workspace => {
                let active_ws = self.data.active_workspace_id.clone();
                let ws_count = self.data.workspaces.len();
                let new_ws_focused = self.active_field == ActiveField::NewWorkspaceName;
                div()
                    .id("popup-ws")
                    .occlude()
                    .absolute()
                    .top(px(38.0))
                    .left(px(74.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(animate_popover(
                        "anim-popup-ws",
                        div()
                            .w(px(248.0))
                            .p(px(6.0))
                            .rounded(px(10.0))
                            .bg(theme.bg_elevated)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .shadow(shadow_popover(theme))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(self.data.workspaces.iter().map(|ws| {
                                let sel = ws.id == active_ws;
                                let ws_id = ws.id.clone();
                                let ws_id_del = ws.id.clone();
                                let count = ws.nodes.iter().filter(|n| n.is_request()).count();
                                div()
                                    .id(SharedString::from(format!("pick-ws-{}", ws.id)))
                                    .group("ws-item")
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(if sel {
                                        theme.bg_subtle
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_primary)
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(ws.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .font_family("Menlo")
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_muted)
                                                    .child(format!("{count}")),
                                            )
                                            .when(sel, |d| {
                                                d.child(icon_svg(
                                                    "icons/check.svg",
                                                    px(12.0),
                                                    theme.accent,
                                                ))
                                            })
                                            .when(ws_count > 1, |d| {
                                                d.child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "del-ws-{}",
                                                            ws.id
                                                        )))
                                                        .w(px(18.0))
                                                        .h(px(18.0))
                                                        .rounded(px(4.0))
                                                        .opacity(0.0)
                                                        .group_hover("ws-item", |s| s.opacity(1.0))
                                                        .hover(|s| s.bg(theme.bg_active))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .child(icon_svg(
                                                            "icons/x.svg",
                                                            px(10.5),
                                                            theme.text_muted,
                                                        ))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.delete_workspace(
                                                                    &ws_id_del, cx,
                                                                );
                                                            }),
                                                        ),
                                                )
                                            }),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.select_workspace(ws_id.clone(), cx);
                                        }),
                                    )
                            }))
                            .child(div().h(px(1.0)).my(px(4.0)).bg(theme.border_hairline))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .id("input-new-ws-name")
                                            .flex_1()
                                            .min_w_0()
                                            .h(px(26.0))
                                            .px(px(7.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_input)
                                            .border_1()
                                            .border_color(if new_ws_focused {
                                                theme.border_focus
                                            } else {
                                                theme.border_subtle
                                            })
                                            .flex()
                                            .items_center()
                                            .cursor_text()
                                            .text_size(px(11.5))
                                            .text_color(
                                                if self.new_workspace_name.is_empty()
                                                    && !new_ws_focused
                                                {
                                                    theme.text_muted
                                                } else {
                                                    theme.text_primary
                                                },
                                            )
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(
                                                if self.new_workspace_name.is_empty()
                                                    && !new_ws_focused
                                                {
                                                    "新工作区名称...".to_string()
                                                } else {
                                                    format!(
                                                        "{}{}",
                                                        self.new_workspace_name,
                                                        if new_ws_focused { "|" } else { "" }
                                                    )
                                                },
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.set_active_field(
                                                        ActiveField::NewWorkspaceName,
                                                    );
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-create-ws")
                                            .h(px(26.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.accent)
                                            .hover(|s| s.bg(theme.accent_hover))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .flex_shrink_0()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.accent_fg)
                                            .whitespace_nowrap()
                                            .child("+ 新建")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.create_workspace(cx);
                                                }),
                                            ),
                                    ),
                            ),
                    ))
                    .into_any_element()
            }

            PopupMenu::TabList => {
                let ws_nodes = self
                    .active_workspace()
                    .map(|w| w.nodes.as_slice())
                    .unwrap_or(&[]);
                let items: Vec<(String, String, String, bool, bool)> = self
                    .open_tabs
                    .iter()
                    .filter_map(|id| {
                        ws_nodes.iter().find(|n| &n.id == id).map(|n| {
                            (
                                n.id.clone(),
                                n.method_str().to_uppercase(),
                                n.name.clone(),
                                self.active_req_id.as_deref() == Some(n.id.as_str()),
                                self.dirty_ids.contains(&n.id),
                            )
                        })
                    })
                    .collect();
                let active_id_for_other = self.active_req_id.clone();
                let tab_count = items.len();
                div()
                    .id("popup-tablist")
                    .occlude()
                    .absolute()
                    .top(px(74.0))
                    .right(px(10.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(animate_popover(
                        "anim-popup-tablist",
                        div()
                            .w(px(286.0))
                            .rounded(px(10.0))
                            .bg(theme.bg_elevated)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .shadow(shadow_popover(theme))
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .h(px(30.0))
                                    .px(px(10.0))
                                    .bg(theme.bg_subtle)
                                    .border_b_1()
                                    .border_color(theme.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child(format!("已打开标签页 ({tab_count})")),
                            )
                            .child(
                                div()
                                    .id("popup-tablist-scroll")
                                    .max_h(px(310.0))
                                    .overflow_y_scroll()
                                    .p(px(5.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .children(items.into_iter().map(
                                        |(id, method, name, active, dirty)| {
                                            let m_col = method_color(theme, &method);
                                            let m_bg = method_tint_bg(theme, &method);
                                            let id_sel = id.clone();
                                            let id_close = id.clone();
                                            div()
                                                .id(SharedString::from(format!("pick-tab-{id}")))
                                                .h(px(28.0))
                                                .px(px(7.0))
                                                .rounded(px(6.0))
                                                .bg(if active {
                                                    theme.bg_subtle
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(6.0))
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.popup_menu = PopupMenu::None;
                                                        this.select_request(id_sel.clone(), cx);
                                                    }),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .px(px(4.0))
                                                                .py(px(1.0))
                                                                .rounded(px(3.5))
                                                                .bg(m_bg)
                                                                .font_family("Menlo")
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
                                                                .whitespace_nowrap()
                                                                .truncate()
                                                                .child(name),
                                                        )
                                                        .when(dirty, |d| {
                                                            d.child(
                                                                div()
                                                                    .w(px(5.0))
                                                                    .h(px(5.0))
                                                                    .rounded_full()
                                                                    .flex_shrink_0()
                                                                    .bg(theme.status_warn),
                                                            )
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(4.0))
                                                        .when(active, |d| {
                                                            d.child(icon_svg(
                                                                "icons/check.svg",
                                                                px(11.5),
                                                                theme.accent,
                                                            ))
                                                        })
                                                        .child(
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "pick-tab-x-{id}"
                                                                )))
                                                                .w(px(18.0))
                                                                .h(px(18.0))
                                                                .rounded(px(4.0))
                                                                .hover(|s| s.bg(theme.bg_active))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .cursor_pointer()
                                                                .child(icon_svg(
                                                                    "icons/x.svg",
                                                                    px(10.5),
                                                                    theme.text_muted,
                                                                ))
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    cx.listener(
                                                                        move |this, _, _, cx| {
                                                                            cx.stop_propagation();
                                                                            this.close_tab(
                                                                                &id_close, cx,
                                                                            );
                                                                        },
                                                                    ),
                                                                ),
                                                        ),
                                                )
                                        },
                                    )),
                            )
                            .when(tab_count > 1, |d| {
                                d.child(
                                    div()
                                        .p(px(6.0))
                                        .border_t_1()
                                        .border_color(theme.border_hairline)
                                        .bg(theme.bg_subtle)
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .id("tablist-close-others")
                                                .flex_1()
                                                .h(px(24.0))
                                                .rounded(px(5.0))
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_secondary)
                                                .child("关闭其他")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.popup_menu = PopupMenu::None;
                                                        if let Some(id) = active_id_for_other.clone()
                                                        {
                                                            this.close_other_tabs_except(&id, cx);
                                                        }
                                                    }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("tablist-close-all")
                                                .flex_1()
                                                .h(px(24.0))
                                                .rounded(px(5.0))
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .text_color(theme.status_err)
                                                .child("关闭全部")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.popup_menu = PopupMenu::None;
                                                        this.close_all_tabs(cx);
                                                    }),
                                                ),
                                        ),
                                )
                            }),
                    ))
                    .into_any_element()
            }
        }
    }

    fn render_env_modal(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let env = self.active_env();
        let env_name = env.map(|e| e.name.clone()).unwrap_or_default();
        let mut entries: Vec<(String, String)> = env
            .map(|e| e.vars.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        entries.sort_by(|a, b| a.0.cmp(&b.0));

        div()
            .id("env-backdrop")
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
                    this.env_modal_open = false;
                    this.active_field = ActiveField::None;
                    this.persist();
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-env-card",
                div()
                    .id("env-card")
                    .w(px(540.0))
                    .max_h(px(460.0))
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
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(format!("环境变量 — {env_name}")),
                            )
                            .child(
                                div()
                                    .id("btn-close-env-modal")
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded(px(6.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg("icons/x.svg", px(14.0), theme.text_muted))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.env_modal_open = false;
                                            this.active_field = ActiveField::None;
                                            this.persist();
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("env-vars-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(14.0))
                            .child(
                                div()
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(theme.border_hairline)
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .h(px(28.0))
                                            .px(px(10.0))
                                            .bg(theme.bg_subtle)
                                            .border_b_1()
                                            .border_color(theme.border_hairline)
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_muted)
                                            .child(div().w(px(150.0)).child("变量名"))
                                            .child(div().flex_1().child("值（点击编辑）")),
                                    )
                                    .children(entries.into_iter().map(|(k, v)| {
                                        let field = ActiveField::EnvVarVal(k.clone());
                                        let focused = self.active_field == field;
                                        let k_del = k.clone();
                                        let k_id = k.clone();
                                        div()
                                            .h(px(32.0))
                                            .px(px(10.0))
                                            .border_b_1()
                                            .border_color(theme.border_hairline)
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .font_family("Menlo")
                                            .text_size(px(12.0))
                                            .child(
                                                div()
                                                    .w(px(150.0))
                                                    .flex_shrink_0()
                                                    .text_color(theme.badge_get)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(k),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "env-v-{:?}",
                                                        field
                                                    )))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .h(px(24.0))
                                                    .px(px(6.0))
                                                    .rounded(px(4.0))
                                                    .bg(if focused {
                                                        theme.bg_input
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .border_1()
                                                    .border_color(if focused {
                                                        theme.border_focus
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .cursor_text()
                                                    .text_color(theme.text_primary)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(format!(
                                                        "{v}{}",
                                                        if focused { "|" } else { "" }
                                                    ))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.set_active_field(field.clone());
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "env-del-{k_id}"
                                                    )))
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
                                                        "icons/x.svg",
                                                        px(11.0),
                                                        theme.text_muted,
                                                    ))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            if let Some(env) = this.active_env_mut()
                                                            {
                                                                env.vars.remove(&k_del);
                                                            }
                                                            if this.active_field
                                                                == ActiveField::EnvVarVal(
                                                                    k_del.clone(),
                                                                )
                                                            {
                                                                this.active_field =
                                                                    ActiveField::None;
                                                            }
                                                            this.persist();
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                    })),
                            )
                            .child(
                                div()
                                    .mt(px(10.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("new-env-key")
                                            .w(px(150.0))
                                            .h(px(30.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_input)
                                            .border_1()
                                            .border_color(
                                                if self.active_field == ActiveField::NewEnvKey {
                                                    theme.border_focus
                                                } else {
                                                    theme.border_subtle
                                                },
                                            )
                                            .flex()
                                            .items_center()
                                            .cursor_text()
                                            .font_family("Menlo")
                                            .text_size(px(11.5))
                                            .text_color(if self.new_env_key.is_empty() {
                                                theme.text_muted
                                            } else {
                                                theme.text_primary
                                            })
                                            .child(
                                                if self.new_env_key.is_empty()
                                                    && self.active_field != ActiveField::NewEnvKey
                                                {
                                                    "新变量名...".to_string()
                                                } else {
                                                    format!(
                                                        "{}{}",
                                                        self.new_env_key,
                                                        if self.active_field
                                                            == ActiveField::NewEnvKey
                                                        {
                                                            "|"
                                                        } else {
                                                            ""
                                                        }
                                                    )
                                                },
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.active_field = ActiveField::NewEnvKey;
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("new-env-val")
                                            .flex_1()
                                            .min_w_0()
                                            .h(px(30.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_input)
                                            .border_1()
                                            .border_color(
                                                if self.active_field == ActiveField::NewEnvVal {
                                                    theme.border_focus
                                                } else {
                                                    theme.border_subtle
                                                },
                                            )
                                            .flex()
                                            .items_center()
                                            .cursor_text()
                                            .font_family("Menlo")
                                            .text_size(px(11.5))
                                            .text_color(if self.new_env_val.is_empty() {
                                                theme.text_muted
                                            } else {
                                                theme.text_primary
                                            })
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(
                                                if self.new_env_val.is_empty()
                                                    && self.active_field != ActiveField::NewEnvVal
                                                {
                                                    "变量值...".to_string()
                                                } else {
                                                    format!(
                                                        "{}{}",
                                                        self.new_env_val,
                                                        if self.active_field
                                                            == ActiveField::NewEnvVal
                                                        {
                                                            "|"
                                                        } else {
                                                            ""
                                                        }
                                                    )
                                                },
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.active_field = ActiveField::NewEnvVal;
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-add-env-var")
                                            .h(px(30.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.accent)
                                            .hover(|s| s.bg(theme.accent_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.accent_fg)
                                            .child("添加")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.commit_new_env_var(cx);
                                                }),
                                            ),
                                    ),
                            ),
                    ),
            ))
    }

    fn render_settings_modal(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let nav_items: [(SettingsTab, &'static str, &'static str); 5] = [
            (SettingsTab::General, "外观", "icons/sun.svg"),
            (SettingsTab::Network, "网络", "icons/globe.svg"),
            (SettingsTab::Plugins, "插件", "icons/plug.svg"),
            (SettingsTab::Migration, "数据迁移", "icons/download.svg"),
            (SettingsTab::About, "关于", "icons/layers.svg"),
        ];

        let right_content = match self.settings_tab {
            SettingsTab::General => div()
                .flex()
                .flex_col()
                .gap(px(18.0))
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
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .child("明暗模式"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(theme.text_muted)
                                        .child("切换浅色 / 深色原生 GPU 主题"),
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
                                        ("system", "跟随系统"),
                                        ("light", "浅色"),
                                        ("dark", "深色"),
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
                                            .px(px(9.0))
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
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .child(tr(&self.data.language, "界面语言", "Language")),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(theme.text_muted)
                                        .child("简体中文 / English (i18n)"),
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
                                .children([("zh", "中文"), ("en", "English")].into_iter().map(
                                    |(lid, lbl)| {
                                        let sel = self.data.language == lid;
                                        let l_s = lid.to_string();
                                        div()
                                            .id(SharedString::from(format!("lang-{lid}")))
                                            .h(px(24.0))
                                            .px(px(9.0))
                                            .rounded(px(6.0))
                                            .bg(if sel {
                                                theme.bg_surface
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(if sel {
                                                theme.text_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .child(lbl)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.data.language = l_s.clone();
                                                    this.persist();
                                                    cx.notify();
                                                }),
                                            )
                                    },
                                )),
                        ),
                )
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
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .child("参数 / 请求头显示「备注」列"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(theme.text_muted)
                                        .child("默认隐藏以保持表格简洁，开启后可为每条参数和请求头填写说明"),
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
                                .children([(false, "隐藏"), (true, "显示")].into_iter().map(
                                    |(val, lbl)| {
                                        let sel = self.data.show_kv_description == val;
                                        div()
                                            .id(SharedString::from(format!("kv-desc-{val}")))
                                            .h(px(24.0))
                                            .px(px(9.0))
                                            .rounded(px(6.0))
                                            .bg(if sel {
                                                theme.bg_surface
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(if sel {
                                                theme.text_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .child(lbl)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.data.show_kv_description = val;
                                                    this.persist();
                                                    cx.notify();
                                                }),
                                            )
                                    },
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child("主题风格预设"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(7.0))
                                .children(THEME_PRESETS.iter().map(|(id, title, desc)| {
                                    let sel = self.data.theme_preset == *id
                                        || (self.data.theme_preset.is_empty() && *id == "studio");
                                    let preview = theme_for(theme.is_dark, id);
                                    let preset_id = (*id).to_string();
                                    div()
                                        .id(SharedString::from(format!("preset-{id}")))
                                        .p(px(10.0))
                                        .rounded(px(9.0))
                                        .bg(if sel {
                                            theme.accent_soft
                                        } else {
                                            theme.bg_window
                                        })
                                        .border_1()
                                        .border_color(if sel {
                                            theme.accent
                                        } else {
                                            theme.border_hairline
                                        })
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .cursor_pointer()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(10.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(3.0))
                                                        .p(px(4.0))
                                                        .rounded(px(6.0))
                                                        .bg(preview.bg_sidebar)
                                                        .border_1()
                                                        .border_color(preview.border_subtle)
                                                        .child(
                                                            div()
                                                                .w(px(12.0))
                                                                .h(px(12.0))
                                                                .rounded_full()
                                                                .bg(preview.accent),
                                                        )
                                                        .child(
                                                            div()
                                                                .w(px(12.0))
                                                                .h(px(12.0))
                                                                .rounded_full()
                                                                .bg(preview.bg_surface)
                                                                .border_1()
                                                                .border_color(preview.border_subtle),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(1.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(12.5))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(theme.text_primary)
                                                                .child(*title),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.0))
                                                                .text_color(theme.text_muted)
                                                                .child(*desc),
                                                        ),
                                                ),
                                        )
                                        .when(sel, |d| {
                                            d.child(icon_svg(
                                                "icons/check.svg",
                                                px(14.0),
                                                theme.accent,
                                            ))
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.data.theme_preset = preset_id.clone();
                                                this.persist();
                                                cx.notify();
                                            }),
                                        )
                                })),
                        ),
                )
                .into_any_element(),

            SettingsTab::Network => {
                let pcfg = &self.data.proxy_config;
                let is_manual = self.data.proxy_mode == "manual";
                let pass_display = if self.proxy_pass_visible {
                    pcfg.password.clone()
                } else {
                    "•".repeat(pcfg.password.chars().count())
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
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
                                                            .font_family("Menlo")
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
                                                .font_family("Menlo")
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
                                                        "例如: 10.216.10.50".to_string()
                                                    } else {
                                                        self.render_with_caret(
                                                            &pcfg.host,
                                                            self.active_field
                                                                == ActiveField::ProxyHost,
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
                                                .font_family("Menlo")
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
                                                        "8080".to_string()
                                                    } else {
                                                        self.render_with_caret(
                                                            &pcfg.port,
                                                            self.active_field
                                                                == ActiveField::ProxyPort,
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
                                                .font_family("Menlo")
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
                                                        "可选（无需认证可留空）".to_string()
                                                    } else {
                                                        self.render_with_caret(
                                                            &pcfg.username,
                                                            self.active_field
                                                                == ActiveField::ProxyUser,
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
                                                .font_family("Menlo")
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
                                                        "可选".to_string()
                                                    } else {
                                                        self.render_with_caret(
                                                            &pass_display,
                                                            self.active_field
                                                                == ActiveField::ProxyPass,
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
                                                .font_family("Menlo")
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
                                                        "localhost,127.0.0.1".to_string()
                                                    } else {
                                                        self.render_with_caret(
                                                            &pcfg.no_proxy,
                                                            self.active_field
                                                                == ActiveField::ProxyNoProxy,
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
                                                        "方案名（如：上海跳板机A）...".to_string()
                                                    } else {
                                                        self.render_with_caret(
                                                            &self.proxy_profile_name,
                                                            self.active_field
                                                                == ActiveField::ProxyProfileName,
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
                                                        .font_family("Menlo")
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
                                                    if let Ok(Ok(Some(paths))) = rx.await {
                                                        if let Some(p) = paths.first() {
                                                            let res = install_plugin_from_path(p);
                                                            let _ = cx.update(|cx| {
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
                .child(
                    div()
                        .p(px(12.0))
                        .rounded(px(9.0))
                        .bg(theme.bg_window)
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
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(format!(
                                            "内置 MCP Server (127.0.0.1:{})",
                                            self.data.mcp_port
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_muted)
                                        .child("允许 Antigravity / Claude / Cursor 直接调用 WePost 接口"),
                                ),
                        )
                        .child(
                            div()
                                .id("toggle-mcp-server")
                                .cursor_pointer()
                                .child(render_spring_switch(
                                    "sw-mcp-server",
                                    self.data.mcp_enabled,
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
                                                .font_family("Menlo")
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
                                .font_family("Menlo")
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
                                                    .font_family("Menlo")
                                                    .text_size(px(11.0))
                                                    .text_color(if val.is_empty() && !focused {
                                                        theme.text_muted
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(if val.is_empty() && !focused {
                                                        placeholder
                                                    } else {
                                                        self.render_with_caret(&val, focused)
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

            SettingsTab::Migration => div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .child("从原 Vela / WePost v0.1 一键导入"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme.text_muted)
                        .child("自动读取本机工作区、接口集合、环境变量及已安装插件（不改动原数据）"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .id("settings-import-vela")
                                .h(px(30.0))
                                .px(px(12.0))
                                .rounded(px(7.0))
                                .bg(theme.accent)
                                .hover(|s| s.opacity(0.9))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.accent_fg)
                                .child(icon_svg("icons/download.svg", px(13.0), theme.accent_fg))
                                .child("一键导入原 Vela 数据")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.import_legacy_data(cx);
                                    }),
                                ),
                        )
                        .when_some(self.status_toast.clone(), |d, msg| {
                            d.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(theme.status_ok)
                                    .child(msg),
                            )
                        }),
                )
                .child(div().my(px(4.0)).h(px(1.0)).w_full().bg(theme.border_hairline))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .child("Postman v2.1 / OpenAPI 3.0 & Git 目录协作"),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("btn-import-pm-oa")
                                .h(px(30.0))
                                .px(px(12.0))
                                .rounded(px(7.0))
                                .bg(theme.bg_subtle)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child("从剪贴板导入 Postman / OpenAPI")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.import_postman_or_openapi_from_clipboard(cx);
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id("btn-export-git-dir")
                                .h(px(30.0))
                                .px(px(12.0))
                                .rounded(px(7.0))
                                .bg(theme.bg_subtle)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child("导出 Git 友好型目录")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.export_git_folder(cx);
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id("btn-import-git-dir")
                                .h(px(30.0))
                                .px(px(12.0))
                                .rounded(px(7.0))
                                .bg(theme.bg_subtle)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child("导入 Git 目录")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        let Some(ws_id) =
                                            this.active_workspace().map(|w| w.id.clone())
                                        else {
                                            return;
                                        };
                                        let dir =
                                            storage::app_data_dir().join("git-export").join(&ws_id);
                                        match import_workspace_git_dir(&dir) {
                                            Ok(nodes) => {
                                                let cnt = nodes
                                                    .iter()
                                                    .filter(|n| n.is_request())
                                                    .count();
                                                if let Some(ws) = this.active_workspace_mut() {
                                                    ws.nodes.extend(nodes);
                                                }
                                                this.persist();
                                                this.show_toast(
                                                    format!("已从 Git 目录导入 {cnt} 个接口"),
                                                    cx,
                                                );
                                            }
                                            Err(e) => this.show_toast(e, cx),
                                        }
                                    }),
                                ),
                        )
                        .when(!self.data.trash.is_empty(), |d| {
                            d.child(
                                div()
                                    .id("btn-restore-trash")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(theme.accent_soft)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.accent)
                                    .child(format!("还原回收站 ({})", self.data.trash.len()))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            let items: Vec<TreeNode> =
                                                this.data.trash.drain(..).collect();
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
                        .when_some(list_backups().into_iter().next(), |d, (bname, bpath)| {
                            d.child(
                                div()
                                    .id("btn-restore-latest-backup")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_subtle)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(theme.text_secondary)
                                    .child(format!("恢复最新快照 ({bname})"))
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
                            )
                        })
                        .child(
                            div()
                                .id("btn-clear-cookies")
                                .h(px(30.0))
                                .px(px(12.0))
                                .rounded(px(7.0))
                                .bg(theme.bg_subtle)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_secondary)
                                .child(format!("清空 Cookie Jar ({})", self.data.cookies.len()))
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
                )
                .into_any_element(),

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
                                        .font_family("Menlo")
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
                                .font_family("Menlo")
                                .text_size(px(11.0))
                                .text_color(theme.text_muted)
                                .child("Repository: https://github.com/MikoYeah/WePost"),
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
                                .h(px(30.0))
                                .px(px(12.0))
                                .rounded(px(7.0))
                                .bg(theme.accent)
                                .hover(|s| s.bg(theme.accent_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.accent_fg)
                                .child("检查更新")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.check_for_updates(cx);
                                    }),
                                ),
                        )
                        .when_some(self.update_url.clone(), |d, url| {
                            let url_open = url.clone();
                            d.child(
                                div()
                                    .id("btn-open-release-url")
                                    .h(px(30.0))
                                    .px(px(10.0))
                                    .rounded(px(7.0))
                                    .bg(theme.accent_soft)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.accent)
                                    .child("在浏览器打开")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            cx.stop_propagation();
                                            cx.open_url(&url_open);
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-copy-release-url")
                                    .h(px(30.0))
                                    .px(px(10.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_subtle)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(theme.text_primary)
                                    .child("复制链接")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                url.clone(),
                                            ));
                                            this.show_toast("已复制 GitHub Releases 链接", cx);
                                        }),
                                    ),
                            )
                        }),
                )
                .when_some(self.update_status.clone(), |d, status| {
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
                    this.settings_open = false;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-settings-card",
                div()
                    .id("settings-card")
                    .w(px(680.0))
                    .h(px(520.0))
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
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(icon_svg(
                                        "icons/settings.svg",
                                        px(15.0),
                                        theme.text_primary,
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child("设置"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-close-settings")
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded(px(6.0))
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg("icons/x.svg", px(14.0), theme.text_muted))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.settings_open = false;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(
                                // Left Settings Nav
                                div()
                                    .w(px(144.0))
                                    .flex_shrink_0()
                                    .bg(theme.bg_sidebar)
                                    .border_r_1()
                                    .border_color(theme.border_hairline)
                                    .p(px(8.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .children(nav_items.into_iter().map(|(tab, label, icon)| {
                                        let active = self.settings_tab == tab;
                                        div()
                                            .id(SharedString::from(format!("stab-{tab:?}")))
                                            .h(px(30.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(if active {
                                                theme.bg_active
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .font_weight(if active {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if active {
                                                theme.text_primary
                                            } else {
                                                theme.text_secondary
                                            })
                                            .child(icon_svg(
                                                icon,
                                                px(13.5),
                                                if active {
                                                    theme.text_primary
                                                } else {
                                                    theme.text_muted
                                                },
                                            ))
                                            .child(label)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.settings_tab = tab;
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
                                    .id("settings-right-scroll")
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .p(px(18.0))
                                    .overflow_y_scroll()
                                    .child(right_content),
                            ),
                    ),
            ))
    }

    fn execute_top_palette_match(&mut self, cx: &mut Context<Self>) {
        let q = self.cmd_query.trim().to_lowercase();
        let matched_req = self.active_workspace().and_then(|ws| {
            let matches: Vec<String> = ws
                .nodes
                .iter()
                .filter(|n| {
                    n.is_request()
                        && (q.is_empty()
                            || n.name.to_lowercase().contains(&q)
                            || n.url_str().to_lowercase().contains(&q)
                            || n.method_str().to_lowercase().contains(&q))
                })
                .take(12)
                .map(|n| n.id.clone())
                .collect();
            if matches.is_empty() {
                None
            } else {
                let idx = self.cmd_selected_idx.min(matches.len() - 1);
                Some(matches[idx].clone())
            }
        });
        self.cmd_palette_open = false;
        self.active_field = ActiveField::None;
        if let Some(rid) = matched_req {
            self.select_request(rid, cx);
        } else {
            cx.notify();
        }
    }

    fn render_context_menu(
        &self,
        theme: &AppTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some((node_id, raw_x, raw_y)) = self.ctx_menu.clone() else {
            return div().into_any_element();
        };
        let Some(node) = self
            .active_workspace()
            .and_then(|w| w.nodes.iter().find(|n| n.id == node_id))
            .cloned()
        else {
            return div().into_any_element();
        };
        let is_req = node.is_request();
        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();
        let menu_w = 176.0_f32;
        let menu_h = if is_req { 168.0_f32 } else { 112.0_f32 };
        let rx: f32 = raw_x.into();
        let ry: f32 = raw_y.into();
        let clamped_x = rx.min((vp_w - menu_w - 8.0).max(8.0)).max(8.0);
        let clamped_y = if ry + menu_h + 12.0 > vp_h {
            (ry - menu_h).max(44.0)
        } else {
            ry.max(44.0)
        };
        let id1 = node.id.clone();
        let id2 = node.id.clone();
        let id3 = node.id.clone();
        let id4 = node.id.clone();
        let id5 = node.id.clone();

        div()
            .id("ctx-menu-wrap")
            .occlude()
            .absolute()
            .left(px(clamped_x))
            .top(px(clamped_y))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(animate_popover(
                "anim-ctx-menu",
                div()
                    .w(px(172.0))
                    .p(px(5.0))
                    .rounded(px(10.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_popover(theme))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .when(is_req, |d| {
                        d.child(
                            div()
                                .id("ctx-open")
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child("打开接口")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.ctx_menu = None;
                                        this.select_request(id1.clone(), cx);
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id("ctx-rename")
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child("重命名")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.ctx_menu = None;
                                        this.select_request(id2.clone(), cx);
                                        this.set_active_field(ActiveField::ReqName);
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id("ctx-dup")
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child("复制请求 (⌘D)")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.ctx_menu = None;
                                        this.select_request(id3.clone(), cx);
                                        this.duplicate_active_request(cx);
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id("ctx-curl")
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child("复制为 cURL")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.ctx_menu = None;
                                        let env = this.active_env();
                                        let curl = build_curl_command(&node, env);
                                        cx.write_to_clipboard(ClipboardItem::new_string(curl));
                                        this.show_toast("已复制 cURL 命令", cx);
                                    }),
                                ),
                        )
                    })
                    .when(!is_req, |d| {
                        d.child(
                            div()
                                .id("ctx-new-req-in")
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child("在此新建请求")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.ctx_menu = None;
                                        this.create_request_in_parent(Some(id4.clone()), cx);
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id("ctx-new-folder-in")
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child("新建子文件夹")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.ctx_menu = None;
                                        this.create_folder_in_parent(Some(id5.clone()), cx);
                                    }),
                                ),
                        )
                    })
                    .child(div().my(px(2.0)).h(px(1.0)).w_full().bg(theme.border_hairline))
                    .child(
                        div()
                            .id("ctx-del")
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.status_err)
                            .child("删除")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.request_delete_node(node_id.clone(), cx);
                                }),
                            ),
                    ),
            ))
            .into_any_element()
    }

    fn render_command_palette(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let q = self.cmd_query.trim().to_lowercase();
        let req_matches: Vec<TreeNode> = self
            .active_workspace()
            .map(|ws| {
                ws.nodes
                    .iter()
                    .filter(|n| {
                        n.is_request()
                            && (q.is_empty()
                                || n.name.to_lowercase().contains(&q)
                                || n.url_str().to_lowercase().contains(&q)
                                || n.method_str().to_lowercase().contains(&q))
                    })
                    .take(12)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        div()
            .id("cmd-palette-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.scrim)
            .flex()
            .justify_center()
            .pt(px(84.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.cmd_palette_open = false;
                    this.active_field = ActiveField::None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-cmd-palette",
                div()
                    .id("cmd-palette-card")
                    .w(px(560.0))
                    .max_h(px(440.0))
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
                            .px(px(14.0))
                            .flex_shrink_0()
                            .border_b_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon_svg("icons/search.svg", px(15.0), theme.accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.5))
                                    .text_color(if self.cmd_query.is_empty() {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(if self.cmd_query.is_empty() {
                                        "搜索接口名、URL、方法，或执行快捷命令...".to_string()
                                    } else {
                                        self.render_with_caret(
                                            &self.cmd_query,
                                            self.active_field == ActiveField::CmdPalette,
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(theme.bg_subtle)
                                    .font_family("Menlo")
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .child("ESC"),
                            ),
                    )
                    .child(
                        div()
                            .id("cmd-palette-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .when(q.is_empty(), |d| {
                                d.child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_muted)
                                        .child("快捷动作"),
                                )
                                .child(
                                    div()
                                        .id("cmd-act-curl")
                                        .h(px(30.0))
                                        .px(px(8.0))
                                        .rounded(px(6.0))
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(theme.text_primary)
                                        .child("从剪贴板导入 cURL 命令")
                                        .child(
                                            div()
                                                .font_family("Menlo")
                                                .text_size(px(10.5))
                                                .text_color(theme.text_muted)
                                                .child("⌘V"),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.cmd_palette_open = false;
                                                this.active_field = ActiveField::None;
                                                this.import_curl_from_clipboard(cx);
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("cmd-act-new")
                                        .h(px(30.0))
                                        .px(px(8.0))
                                        .rounded(px(6.0))
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(theme.text_primary)
                                        .child("新建空白 HTTP 请求")
                                        .child(
                                            div()
                                                .font_family("Menlo")
                                                .text_size(px(10.5))
                                                .text_color(theme.text_muted)
                                                .child("⌘N"),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.cmd_palette_open = false;
                                                this.create_new_request(cx);
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("cmd-act-env")
                                        .h(px(30.0))
                                        .px(px(8.0))
                                        .rounded(px(6.0))
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(theme.text_primary)
                                        .child("编辑当前环境变量...")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.cmd_palette_open = false;
                                                this.active_field = ActiveField::None;
                                                this.env_modal_open = true;
                                                cx.notify();
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("cmd-act-findrep")
                                        .h(px(30.0))
                                        .px(px(8.0))
                                        .rounded(px(6.0))
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(theme.text_primary)
                                        .child("全局查找替换 URL / Header")
                                        .child(
                                            div()
                                                .font_family("Menlo")
                                                .text_size(px(10.5))
                                                .text_color(theme.text_muted)
                                                .child("⌘⇧H"),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.cmd_palette_open = false;
                                                this.find_replace_open = true;
                                                this.set_active_field(ActiveField::FindQuery);
                                                cx.notify();
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("cmd-act-shortcuts")
                                        .h(px(30.0))
                                        .px(px(8.0))
                                        .rounded(px(6.0))
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(theme.text_primary)
                                        .child("查看全部快捷键速查表")
                                        .child(
                                            div()
                                                .font_family("Menlo")
                                                .text_size(px(10.5))
                                                .text_color(theme.text_muted)
                                                .child("⌘/"),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.cmd_palette_open = false;
                                                this.shortcuts_open = true;
                                                cx.notify();
                                            }),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child(format!("接口跳转 ({})", req_matches.len())),
                            )
                            .children(req_matches.into_iter().enumerate().map(|(idx, n)| {
                                let rid = n.id.clone();
                                let m_col = method_color(theme, n.method_str());
                                let m_bg = method_tint_bg(theme, n.method_str());
                                let is_sel = idx == self.cmd_selected_idx;
                                div()
                                    .id(SharedString::from(format!("cmd-req-{}", n.id)))
                                    .h(px(32.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(if is_sel {
                                        theme.accent_soft
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .w(px(38.0))
                                            .h(px(18.0))
                                            .flex_shrink_0()
                                            .rounded(px(4.0))
                                            .bg(m_bg)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .font_family("Menlo")
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(m_col)
                                            .child(method_short_label(n.method_str())),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_primary)
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(n.name),
                                    )
                                    .child(
                                        div()
                                            .max_w(px(180.0))
                                            .font_family("Menlo")
                                            .text_size(px(10.5))
                                            .text_color(theme.text_muted)
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(n.url.unwrap_or_default()),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.cmd_palette_open = false;
                                            this.select_request(rid.clone(), cx);
                                        }),
                                    )
                            })),
                    ),
            ))
    }
    fn render_prod_confirm_modal(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let env_name = self
            .active_env()
            .map(|e| e.name.clone())
            .unwrap_or_else(|| "PROD".to_string());
        let (method, url) = self
            .active_request()
            .map(|r| (r.method_str().to_string(), r.url_str().to_string()))
            .unwrap_or_default();

        div()
            .id("prod-guard-backdrop")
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
                    this.prod_confirm_open = false;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-prod-guard",
                div()
                    .w(px(440.0))
                    .p(px(18.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.status_err)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon_svg("icons/shield.svg", px(18.0), theme.status_err))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.status_err)
                                    .child(format!("生产环境写操作确认 ({env_name})")),
                            ),
                    )
                    .child(
                        div()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(theme.bg_subtle)
                            .font_family("Menlo")
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
                            .child(format!("{method} {url}")),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.text_secondary)
                            .child("当前处于生产环境，继续发送可能修改线上真实数据。请确认无误后再执行。"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("btn-prod-cancel")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_primary)
                                    .child("取消")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.prod_confirm_open = false;
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-prod-confirm")
                                    .h(px(30.0))
                                    .px(px(14.0))
                                    .rounded(px(7.0))
                                    .bg(theme.status_err)
                                    .hover(|s| s.opacity(0.9))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_fg)
                                    .child("确认发送到生产")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.execute_active_request_now(cx);
                                        }),
                                    ),
                            ),
                    ),
            ))
    }

    fn render_toolbox_modal(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.active_field == ActiveField::ToolboxInput;
        let out_copy = self.toolbox_output.clone();

        div()
            .id("toolbox-backdrop")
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
                    this.toolbox_open = false;
                    this.active_field = ActiveField::None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-toolbox-card",
                div()
                    .w(px(580.0))
                    .max_h(px(500.0))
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
                            .h(px(42.0))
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
                                    .gap(px(8.0))
                                    .child(icon_svg("icons/shield.svg", px(15.0), theme.accent))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child("开发者工具箱 · JWT / Base64 / JSON 反转义 (⌘T)"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-close-toolbox")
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
                                            this.toolbox_open = false;
                                            this.active_field = ActiveField::None;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .p(px(14.0))
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("toolbox-input-box")
                                    .min_h(px(74.0))
                                    .max_h(px(120.0))
                                    .p(px(9.0))
                                    .rounded(px(8.0))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if focused {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .overflow_y_scroll()
                                    .cursor_text()
                                    .font_family("Menlo")
                                    .text_size(px(11.5))
                                    .text_color(if self.toolbox_input.is_empty() && !focused {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .child(if self.toolbox_input.is_empty() && !focused {
                                        "粘贴 JWT Token、Base64 字符串或转义 JSON...".to_string()
                                    } else {
                                        self.render_with_caret(&self.toolbox_input, focused)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.set_active_field(ActiveField::ToolboxInput);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("tb-jwt")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.accent)
                                            .hover(|s| s.bg(theme.accent_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.accent_fg)
                                            .child("解码 JWT")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    match decode_jwt(&this.toolbox_input) {
                                                        Ok((h, p)) => {
                                                            this.toolbox_output = format!(
                                                                "// Header\n{h}\n\n// Payload\n{p}"
                                                            );
                                                        }
                                                        Err(e) => this.toolbox_output = e,
                                                    }
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("tb-b64-enc")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("Base64 编码")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toolbox_output =
                                                        base64_encode(this.toolbox_input.as_bytes());
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("tb-b64-dec")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("Base64 解码")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toolbox_output =
                                                        match base64_decode(&this.toolbox_input) {
                                                            Ok(b) => String::from_utf8_lossy(&b)
                                                                .to_string(),
                                                            Err(e) => e,
                                                        };
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("tb-unescape")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child("JSON 反转义")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toolbox_output =
                                                        match unescape_json_string(&this.toolbox_input) {
                                                            Ok(s) => s,
                                                            Err(e) => e,
                                                        };
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .when(!self.toolbox_output.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .id("tb-copy-out")
                                                .h(px(26.0))
                                                .px(px(10.0))
                                                .rounded(px(6.0))
                                                .bg(theme.accent_soft)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .text_color(theme.accent)
                                                .child("复制结果")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(
                                                                out_copy.clone(),
                                                            ),
                                                        );
                                                        this.show_toast("已复制工具箱结果", cx);
                                                    }),
                                                ),
                                        )
                                    }),
                            )
                            .when(!self.toolbox_output.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("toolbox-output-scroll")
                                        .max_h(px(210.0))
                                        .p(px(10.0))
                                        .rounded(px(8.0))
                                        .bg(theme.bg_subtle)
                                        .overflow_y_scroll()
                                        .font_family("Menlo")
                                        .text_size(px(11.5))
                                        .line_height(px(18.0))
                                        .text_color(theme.text_primary)
                                        .child(self.toolbox_output.clone()),
                                )
                            }),
                    ),
            ))
    }
    fn render_save_modal(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let name_focused = self.active_field == ActiveField::SaveReqName;
        let search_focused = self.active_field == ActiveField::SaveFolderSearch;
        let new_folder_focused = self.active_field == ActiveField::SaveNewFolderName;

        // Build breadcrumb path from root -> save_target_parent
        let mut breadcrumb: Vec<(Option<String>, String)> =
            vec![(None, "全部集合".to_string())];
        if let (Some(ws), Some(mut cur_id)) = (self.active_workspace(), self.save_target_parent.clone())
        {
            let mut chain: Vec<(Option<String>, String)> = Vec::new();
            let mut guard = 0;
            while guard < 16 {
                guard += 1;
                if let Some(node) = ws.nodes.iter().find(|n| n.id == cur_id) {
                    chain.push((Some(node.id.clone()), node.name.clone()));
                    if let Some(pid) = node.parent_id.clone() {
                        cur_id = pid;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            chain.reverse();
            breadcrumb.extend(chain);
        }
        let bc_total = breadcrumb.len();

        // Collect folders to display: either search matches across workspace or direct children of current dir
        let q = self.save_folder_search.trim().to_lowercase();
        let mut visible_dirs: Vec<(String, String)> = Vec::new();
        if let Some(ws) = self.active_workspace() {
            if !q.is_empty() {
                for n in &ws.nodes {
                    if !n.is_request() && n.name.to_lowercase().contains(&q) {
                        visible_dirs.push((n.id.clone(), n.name.clone()));
                    }
                }
            } else {
                for n in &ws.nodes {
                    if !n.is_request() && n.parent_id == self.save_target_parent {
                        visible_dirs.push((n.id.clone(), n.name.clone()));
                    }
                }
            }
        }

        div()
            .id("save-modal-backdrop")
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
                    this.save_modal_open = false;
                    this.save_new_folder_open = false;
                    this.active_field = ActiveField::None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-save-modal",
                div()
                    .w(px(460.0))
                    .max_h(px(520.0))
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
                            .px(px(18.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child("保存请求"),
                            )
                            .child(
                                div()
                                    .id("btn-close-save-modal")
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
                                            this.save_modal_open = false;
                                            this.save_new_folder_open = false;
                                            this.active_field = ActiveField::None;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(18.0))
                            .pb(px(16.0))
                            .pt(px(2.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_secondary)
                                            .child("请求名称"),
                                    )
                                    .child(
                                        div()
                                            .id("save-req-name-input")
                                            .h(px(34.0))
                                            .px(px(10.0))
                                            .rounded(px(7.0))
                                            .bg(theme.bg_input)
                                            .border_1()
                                            .border_color(if name_focused {
                                                theme.border_focus
                                            } else {
                                                theme.border_subtle
                                            })
                                            .flex()
                                            .items_center()
                                            .cursor_text()
                                            .text_size(px(12.5))
                                            .text_color(theme.text_primary)
                                            .child(self.render_with_caret(
                                                &self.save_req_name,
                                                name_focused,
                                            ))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.set_active_field(ActiveField::SaveReqName);
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(7.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_secondary)
                                            .child("保存到集合目录"),
                                    )
                                    .child(
                                        // Clickable breadcrumb bar
                                        div()
                                            .flex()
                                            .items_center()
                                            .flex_wrap()
                                            .gap(px(4.0))
                                            .children(
                                                breadcrumb
                                                    .into_iter()
                                                    .enumerate()
                                                    .map(|(i, (target_id, label))| {
                                                        let is_last = i + 1 == bc_total;
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(4.0))
                                                            .when(i > 0, |d| {
                                                                d.child(
                                                                    div()
                                                                        .text_size(px(11.0))
                                                                        .text_color(theme.text_muted)
                                                                        .child(">"),
                                                                )
                                                            })
                                                            .child(
                                                                div()
                                                                    .id(SharedString::from(format!(
                                                                        "save-bc-{i}"
                                                                    )))
                                                                    .px(px(3.0))
                                                                    .rounded(px(4.0))
                                                                    .hover(|s| s.bg(theme.bg_hover))
                                                                    .cursor_pointer()
                                                                    .text_size(px(11.5))
                                                                    .font_weight(if is_last {
                                                                        FontWeight::SEMIBOLD
                                                                    } else {
                                                                        FontWeight::NORMAL
                                                                    })
                                                                    .text_color(if is_last {
                                                                        theme.text_primary
                                                                    } else {
                                                                        theme.text_muted
                                                                    })
                                                                    .child(label)
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        cx.listener(move |this, _, _, cx| {
                                                                            cx.stop_propagation();
                                                                            this.save_target_parent =
                                                                                target_id.clone();
                                                                            this.save_folder_search.clear();
                                                                            cx.notify();
                                                                        }),
                                                                    ),
                                                            )
                                                    })
                                                    .collect::<Vec<_>>(),
                                            ),
                                    )
                                    .child(
                                        // Search folders input
                                        div()
                                            .id("save-folder-search")
                                            .h(px(30.0))
                                            .px(px(9.0))
                                            .rounded(px(7.0))
                                            .bg(theme.bg_subtle)
                                            .border_1()
                                            .border_color(if search_focused {
                                                theme.border_focus
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_text()
                                            .child(icon_svg(
                                                "icons/search.svg",
                                                px(12.0),
                                                theme.text_muted,
                                            ))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(12.0))
                                                    .text_color(if self.save_folder_search.is_empty()
                                                        && !search_focused
                                                    {
                                                        theme.text_muted
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .child(
                                                        if self.save_folder_search.is_empty()
                                                            && !search_focused
                                                        {
                                                            "搜索集合或文件夹...".to_string()
                                                        } else {
                                                            self.render_with_caret(
                                                                &self.save_folder_search,
                                                                search_focused,
                                                            )
                                                        },
                                                    ),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.set_active_field(
                                                        ActiveField::SaveFolderSearch,
                                                    );
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("save-folder-list")
                                            .h(px(195.0))
                                            .overflow_y_scroll()
                                            .p(px(4.0))
                                            .rounded(px(8.0))
                                            .bg(theme.bg_surface)
                                            .border_1()
                                            .border_color(theme.border_hairline)
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .when(visible_dirs.is_empty(), |d| {
                                                d.items_center().justify_center().child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(theme.text_muted)
                                                        .child(if !q.is_empty() {
                                                            "未找到匹配的集合或文件夹"
                                                        } else {
                                                            "当前目录下暂无子文件夹，可直接点击「保存」"
                                                        }),
                                                )
                                            })
                                            .children(visible_dirs.into_iter().map(
                                                |(fid, fname)| {
                                                    let fid_c = fid.clone();
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "sdir-{fid}"
                                                        )))
                                                        .h(px(32.0))
                                                        .px(px(10.0))
                                                        .rounded(px(6.0))
                                                        .hover(|s| s.bg(theme.bg_hover))
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .cursor_pointer()
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(8.0))
                                                                .min_w_0()
                                                                .child(icon_svg(
                                                                    "icons/folder.svg",
                                                                    px(13.5),
                                                                    theme.text_muted,
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .min_w_0()
                                                                        .text_size(px(12.5))
                                                                        .text_color(
                                                                            theme.text_primary,
                                                                        )
                                                                        .whitespace_nowrap()
                                                                        .truncate()
                                                                        .child(fname),
                                                                ),
                                                        )
                                                        .child(icon_svg(
                                                            "icons/chevron-right.svg",
                                                            px(12.0),
                                                            theme.text_muted,
                                                        ))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.save_target_parent =
                                                                    Some(fid_c.clone());
                                                                this.save_folder_search.clear();
                                                                cx.notify();
                                                            }),
                                                        )
                                                },
                                            )),
                                    ),
                            )
                            .when(self.save_new_folder_open, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .id("save-new-folder-input")
                                                .flex_1()
                                                .h(px(28.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_input)
                                                .border_1()
                                                .border_color(if new_folder_focused {
                                                    theme.border_focus
                                                } else {
                                                    theme.border_subtle
                                                })
                                                .flex()
                                                .items_center()
                                                .cursor_text()
                                                .text_size(px(12.0))
                                                .text_color(
                                                    if self.save_new_folder_name.is_empty()
                                                        && !new_folder_focused
                                                    {
                                                        theme.text_muted
                                                    } else {
                                                        theme.text_primary
                                                    },
                                                )
                                                .child(
                                                    if self.save_new_folder_name.is_empty()
                                                        && !new_folder_focused
                                                    {
                                                        if self.save_target_parent.is_none() {
                                                            "输入新集合名称，回车创建...".to_string()
                                                        } else {
                                                            "输入新文件夹名称，回车创建..."
                                                                .to_string()
                                                        }
                                                    } else {
                                                        self.render_with_caret(
                                                            &self.save_new_folder_name,
                                                            new_folder_focused,
                                                        )
                                                    },
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.set_active_field(
                                                            ActiveField::SaveNewFolderName,
                                                        );
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("btn-save-new-folder-ok")
                                                .h(px(28.0))
                                                .px(px(10.0))
                                                .rounded(px(6.0))
                                                .bg(theme.bg_subtle)
                                                .hover(|s| s.bg(theme.bg_hover))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_primary)
                                                .child("创建")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.create_folder_in_save_modal(cx);
                                                    }),
                                                ),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .pt(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .id("btn-save-new-folder")
                                            .h(px(28.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child(icon_svg(
                                                "icons/folder.svg",
                                                px(12.5),
                                                theme.text_muted,
                                            ))
                                            .child(if self.save_target_parent.is_none() {
                                                "新建集合"
                                            } else {
                                                "新建文件夹"
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.save_new_folder_open =
                                                        !this.save_new_folder_open;
                                                    if this.save_new_folder_open {
                                                        this.save_new_folder_name.clear();
                                                        this.set_active_field(
                                                            ActiveField::SaveNewFolderName,
                                                        );
                                                    } else {
                                                        this.set_active_field(
                                                            ActiveField::SaveReqName,
                                                        );
                                                    }
                                                    cx.notify();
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
                                                    .id("btn-save-modal-cancel")
                                                    .h(px(30.0))
                                                    .px(px(12.0))
                                                    .rounded(px(7.0))
                                                    .hover(|s| s.bg(theme.bg_hover))
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_secondary)
                                                    .child("取消")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.save_modal_open = false;
                                                            this.save_new_folder_open = false;
                                                            this.active_field = ActiveField::None;
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("btn-save-modal-ok")
                                                    .h(px(30.0))
                                                    .px(px(16.0))
                                                    .rounded(px(7.0))
                                                    .bg(theme.accent)
                                                    .hover(|s| s.bg(theme.accent_hover))
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.accent_fg)
                                                    .child("保存")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.confirm_save_modal(cx);
                                                        }),
                                                    ),
                                            ),
                                    ),
                            ),
                    ),
            ))
    }

    fn render_delete_confirm_modal(
        &self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(target_id) = self.pending_delete_id.clone() else {
            return div().into_any_element();
        };
        let (name, is_req) = self
            .active_workspace()
            .and_then(|w| w.nodes.iter().find(|n| n.id == target_id))
            .map(|n| (n.name.clone(), n.is_request()))
            .unwrap_or_else(|| ("未知项".to_string(), true));
        let desc_count = self.collect_descendant_ids(&target_id).len().saturating_sub(1);

        div()
            .id("del-confirm-backdrop")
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
                    this.pending_delete_id = None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-del-confirm",
                div()
                    .w(px(400.0))
                    .p(px(18.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon_svg("icons/trash.svg", px(16.0), theme.status_err))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_primary)
                                    .child(if is_req { "确认删除接口？" } else { "确认删除目录？" }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .text_color(theme.text_secondary)
                            .child(if !is_req && desc_count > 0 {
                                format!(
                                    "即将删除「{name}」及其包含的 {desc_count} 个子接口/子文件夹，此操作不可撤销。"
                                )
                            } else {
                                format!("即将永久删除「{name}」，此操作不可撤销。")
                            }),
                    )
                    .child(
                        div()
                            .pt(px(4.0))
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("btn-del-cancel")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_primary)
                                    .child("取消")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.pending_delete_id = None;
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-del-confirm")
                                    .h(px(30.0))
                                    .px(px(14.0))
                                    .rounded(px(7.0))
                                    .bg(theme.status_err)
                                    .hover(|s| s.opacity(0.9))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_fg)
                                    .child("确认删除")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.delete_request(&target_id, cx);
                                        }),
                                    ),
                            ),
                    ),
            ))
            .into_any_element()
    }
    fn render_power_modal(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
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
                    .w(px(760.0))
                    .max_h(px(560.0))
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
                                                    .font_family("Menlo")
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
                                                    .font_family("Menlo")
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
                                        .font_family("Menlo")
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
                                                                    .font_family("Menlo")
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
                                                            .font_family("Menlo")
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
                                            .font_family("Menlo")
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
                                                    "http://example.com/service.asmx?wsdl"
                                                        .to_string()
                                                } else {
                                                    self.render_with_caret(
                                                        &self.wsdl_url_input,
                                                        wsdl_focused,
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
                    }),
            ))
    }
    fn render_flow_tab(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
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
                                                            .font_family("Menlo")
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
                                                            .font_family("Menlo")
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
                                                            .font_family("Menlo")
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
                                            .font_family("Menlo")
                                            .text_size(px(10.5))
                                            .text_color(if cond_val.is_empty() && !cond_focused {
                                                theme.text_muted
                                            } else {
                                                theme.text_primary
                                            })
                                            .child(if cond_val.is_empty() && !cond_focused {
                                                "分支条件 (可选，如 {{token}} != \"\")".to_string()
                                            } else {
                                                format!(
                                                    "{cond_val}{}",
                                                    if cond_focused { "|" } else { "" }
                                                )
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
                                                            .font_family("Menlo")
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
                                                    .font_family("Menlo")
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
                                                .font_family("Menlo")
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

    fn render_mock_tab(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let is_running = self.mock_running.is_some();
        let port = self.mock_port;
        let routes: Vec<MockRoute> = self
            .active_workspace()
            .map(|w| build_mock_routes(&w.nodes))
            .unwrap_or_default();
        let with_example_count = routes.iter().filter(|r| r.body.is_some()).count();
        let logs: Vec<MockHitLog> = self
            .mock_logs
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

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
                                                    .font_family("Menlo")
                                                    .text_size(px(9.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(m_col)
                                                    .child(method_short_label(&r.method)),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .font_family("Menlo")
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
                                            .font_family("Menlo")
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
                                            .font_family("Menlo")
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

    fn render_find_replace_modal(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let f_foc = self.active_field == ActiveField::FindQuery;
        let r_foc = self.active_field == ActiveField::ReplaceQuery;
        div()
            .id("findrep-backdrop")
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
                    this.find_replace_open = false;
                    this.active_field = ActiveField::None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-findrep",
                div()
                    .w(px(460.0))
                    .p(px(18.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child("全局查找替换 (⌘⇧H)"),
                    )
                    .child(
                        div()
                            .id("fr-find-in")
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded(px(7.0))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(if f_foc {
                                theme.border_focus
                            } else {
                                theme.border_subtle
                            })
                            .flex()
                            .items_center()
                            .cursor_text()
                            .font_family("Menlo")
                            .text_size(px(12.0))
                            .text_color(if self.find_query.is_empty() && !f_foc {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .child(if self.find_query.is_empty() && !f_foc {
                                "查找内容（如 http://10.216.10.82:8088）...".to_string()
                            } else {
                                self.render_with_caret(&self.find_query, f_foc)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.set_active_field(ActiveField::FindQuery);
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("fr-rep-in")
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded(px(7.0))
                            .bg(theme.bg_input)
                            .border_1()
                            .border_color(if r_foc {
                                theme.border_focus
                            } else {
                                theme.border_subtle
                            })
                            .flex()
                            .items_center()
                            .cursor_text()
                            .font_family("Menlo")
                            .text_size(px(12.0))
                            .text_color(if self.replace_query.is_empty() && !r_foc {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .child(if self.replace_query.is_empty() && !r_foc {
                                "替换为（如 {{baseUrl}}）...".to_string()
                            } else {
                                self.render_with_caret(&self.replace_query, r_foc)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.set_active_field(ActiveField::ReplaceQuery);
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("btn-fr-cancel")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_primary)
                                    .child("取消")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.find_replace_open = false;
                                            this.active_field = ActiveField::None;
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-fr-run")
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
                                    .child("全部替换")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.run_global_find_replace(cx);
                                        }),
                                    ),
                            ),
                    ),
            ))
    }

    fn render_shortcuts_modal(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let items = [
            ("⌘↵", "发送当前请求"),
            ("⌘K", "全局命令面板 / 搜索接口"),
            ("⌘T", "开发者工具箱 (JWT / Base64)"),
            ("⌘S", "保存请求 / 弹出草稿保存框"),
            ("⌘N", "新建空白请求"),
            ("⌘D", "复制当前请求"),
            ("⌘W", "关闭当前标签页"),
            ("⌘L", "聚焦 URL 地址栏"),
            ("⌘F", "聚焦侧边栏搜索"),
            ("⌘B", "展开/收起侧边栏"),
            ("⌘⇧H", "全局查找替换 URL / Header"),
            ("⌘Z / ⌘⇧Z", "撤销 / 重做编辑"),
            ("⌘1 ~ ⌘5", "快速切换请求区 Tab"),
            ("⌘,", "打开设置面板"),
            ("⌘/", "打开/关闭本快捷键速查表"),
        ];
        div()
            .id("shortcuts-backdrop")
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
                    this.shortcuts_open = false;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-shortcuts",
                div()
                    .w(px(460.0))
                    .p(px(18.0))
                    .rounded(px(14.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_modal(theme))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child("WePost 快捷键速查表 (⌘/)"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .children(items.into_iter().map(|(k, desc)| {
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .py(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child(desc),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(4.0))
                                            .bg(theme.bg_subtle)
                                            .font_family("Menlo")
                                            .text_size(px(11.0))
                                            .text_color(theme.text_primary)
                                            .child(k),
                                    )
                            })),
                    ),
            ))
    }
}

impl EntityInputHandler for WePostApp {
    fn text_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        adjusted_range: &mut Option<std::ops::Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.current_field_text()?;
        let start = utf16_to_utf8_offset(&text, range_utf16.start);
        let end = utf16_to_utf8_offset(&text, range_utf16.end);
        *adjusted_range = Some(range_utf16);
        Some(text[start..end].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if self.active_field == ActiveField::None {
            return None;
        }
        let text = self.current_field_text().unwrap_or_default();
        let u16_pos = char_idx_to_utf16(&text, self.cursor_pos);
        Some(UTF16Selection {
            range: u16_pos..u16_pos,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        self.marked_range.clone()
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<std::ops::Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_field == ActiveField::None {
            return;
        }
        self.push_undo_snapshot();
        let replace_u16 = range_utf16.or_else(|| self.marked_range.take());
        let mut next_cursor = self.cursor_pos;
        self.mutate_active_field(|s| {
            let (start_b, end_b) = if let Some(r) = replace_u16 {
                (utf16_to_utf8_offset(s, r.start), utf16_to_utf8_offset(s, r.end))
            } else {
                let b = s
                    .char_indices()
                    .nth(next_cursor)
                    .map(|(i, _)| i)
                    .unwrap_or(s.len());
                (b, b)
            };
            s.replace_range(start_b..end_b, new_text);
            next_cursor = utf8_byte_to_char_idx(s, start_b + new_text.len());
        });
        self.marked_range = None;
        self.cursor_pos = next_cursor;
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<std::ops::Range<usize>>,
        new_text: &str,
        _new_selected_range: Option<std::ops::Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_field == ActiveField::None {
            return;
        }
        let replace_u16 = range_utf16.or_else(|| self.marked_range.take());
        let mut next_cursor = self.cursor_pos;
        let mut new_marked: Option<std::ops::Range<usize>> = None;
        self.mutate_active_field(|s| {
            let (start_b, end_b) = if let Some(r) = replace_u16 {
                (utf16_to_utf8_offset(s, r.start), utf16_to_utf8_offset(s, r.end))
            } else {
                let b = s
                    .char_indices()
                    .nth(next_cursor)
                    .map(|(i, _)| i)
                    .unwrap_or(s.len());
                (b, b)
            };
            s.replace_range(start_b..end_b, new_text);
            let start_u16 = s[..start_b].encode_utf16().count();
            let inserted_u16 = new_text.encode_utf16().count();
            if inserted_u16 > 0 {
                new_marked = Some(start_u16..start_u16 + inserted_u16);
            }
            next_cursor = utf8_byte_to_char_idx(s, start_b + new_text.len());
        });
        self.marked_range = new_marked;
        self.cursor_pos = next_cursor;
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: std::ops::Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(
            point(element_bounds.origin.x + px(320.0), element_bounds.origin.y + px(110.0)),
            size(px(1.0), px(20.0)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        _point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.cursor_pos)
    }
}

impl WePostApp {
    fn render_resp_context_menu(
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
        let menu_w = 204.0_f32;
        let menu_h = if json_key.is_some() { 132.0_f32 } else { 102.0_f32 };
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
                    .w(px(200.0))
                    .p(px(5.0))
                    .rounded(px(10.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_popover(theme))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .when(has_sel, |d| {
                        d.child(
                            div()
                                .id("rctx-copy-sel")
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .hover(|s| s.bg(theme.bg_hover))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child("复制选中内容 (⌘C)")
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
                                    if let Some(lines) = this.active_response_lines() {
                                        if let Some(l) = lines.get(line_idx) {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                l.clone(),
                                            ));
                                            this.show_toast(
                                                format!("已复制第 {} 行", line_idx + 1),
                                                cx,
                                            );
                                        }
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
                    .child(
                        div()
                            .id("rctx-open-example-tab")
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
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

    fn render_tab_context_menu(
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
        let menu_w = 176.0_f32;
        let menu_h = 192.0_f32;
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
                    .w(px(172.0))
                    .p(px(5.0))
                    .rounded(px(10.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_popover(theme))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .id("tctx-close")
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
                            .child("关闭当前标签")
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
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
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
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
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
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.status_err)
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
                    .child(div().h(px(1.0)).my(px(2.0)).bg(theme.border_hairline))
                    .child(
                        div()
                            .id("tctx-locate")
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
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
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
                            .child("重命名接口")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.tab_ctx_menu = None;
                                    this.select_request(tab_id.clone(), cx);
                                    this.set_active_field(ActiveField::ReqName);
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("tctx-dup")
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
                            .child("复制请求")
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
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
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

    fn render_sidebar_blank_menu(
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
        let menu_w = 186.0_f32;
        let menu_h = 196.0_f32;
        let rx: f32 = raw_x.into();
        let ry: f32 = raw_y.into();
        let clamped_x = rx.min((vp_w - menu_w - 8.0).max(8.0)).max(8.0);
        let clamped_y = if ry + menu_h + 12.0 > vp_h {
            (ry - menu_h).max(44.0)
        } else {
            ry.max(44.0)
        };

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
                    .w(px(182.0))
                    .p(px(5.0))
                    .rounded(px(10.0))
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .shadow(shadow_popover(theme))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .id("sbctx-new-req")
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
                            .child("新建接口")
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
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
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
                    .child(div().h(px(1.0)).my(px(2.0)).bg(theme.border_hairline))
                    .child(
                        div()
                            .id("sbctx-import-curl")
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
                            .child("从剪贴板导入 cURL")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.sidebar_blank_ctx_menu = None;
                                    this.import_curl_from_clipboard(cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("sbctx-import-spec")
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
                            .child("导入 Postman / OpenAPI")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.sidebar_blank_ctx_menu = None;
                                    this.import_postman_or_openapi_from_clipboard(cx);
                                }),
                            ),
                    )
                    .child(div().h(px(1.0)).my(px(2.0)).bg(theme.border_hairline))
                    .child(
                        div()
                            .id("sbctx-expand-all")
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_secondary)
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
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(theme.bg_hover))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(theme.text_secondary)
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

    fn render_field_note_modal(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((field_key, draft, shared)) = self.field_note_modal.clone() else {
            return div().into_any_element();
        };
        let input_focused = self.active_field == ActiveField::FieldNoteText;

        div()
            .id("field-note-backdrop")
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
                    this.field_note_modal = None;
                    this.active_field = ActiveField::None;
                    cx.notify();
                }),
            )
            .child(animate_modal_card(
                "anim-field-note-card",
                div()
                    .id("field-note-card")
                    .w(px(420.0))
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
                            .h(px(42.0))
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
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child("字段注释"),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(4.0))
                                            .bg(theme.accent_soft)
                                            .font_family("Menlo")
                                            .text_size(px(11.0))
                                            .text_color(theme.accent)
                                            .child(field_key),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-close-field-note")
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
                                            this.field_note_modal = None;
                                            this.active_field = ActiveField::None;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .p(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(theme.text_muted)
                                    .child("填写备注后，每次请求响应中同名字段后将自动显示 // 注释；留空保存即清除注释。"),
                            )
                            .child(
                                div()
                                    .id("field-note-input")
                                    .h(px(34.0))
                                    .px(px(10.0))
                                    .rounded(px(7.0))
                                    .bg(theme.bg_input)
                                    .border_1()
                                    .border_color(if input_focused {
                                        theme.border_focus
                                    } else {
                                        theme.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .cursor_text()
                                    .text_size(px(12.5))
                                    .text_color(if draft.is_empty() && !input_focused {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .child(if draft.is_empty() && !input_focused {
                                        "例如：用户唯一标识 / 订单状态 (0待付 1已付)".to_string()
                                    } else {
                                        format!(
                                            "{}{}",
                                            draft,
                                            if input_focused { "|" } else { "" }
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.set_active_field(ActiveField::FieldNoteText);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("field-note-share-toggle")
                                    .flex()
                                    .items_center()
                                    .gap(px(7.0))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some((_, _, sh)) = this.field_note_modal.as_mut()
                                            {
                                                *sh = !*sh;
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w(px(15.0))
                                            .h(px(15.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if shared {
                                                theme.accent
                                            } else {
                                                theme.border_subtle
                                            })
                                            .bg(if shared {
                                                theme.accent
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(shared, |d| {
                                                d.child(icon_svg(
                                                    "icons/check.svg",
                                                    px(10.0),
                                                    theme.accent_fg,
                                                ))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_secondary)
                                            .child("同步到工作区共享字段字典（其他接口同名字段自动复用）"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(16.0))
                            .py(px(10.0))
                            .bg(theme.bg_subtle)
                            .border_t_1()
                            .border_color(theme.border_hairline)
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("btn-cancel-field-note")
                                    .px(px(12.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(theme.bg_surface)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .hover(|s| s.bg(theme.bg_hover))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .child("取消")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.field_note_modal = None;
                                            this.active_field = ActiveField::None;
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-commit-field-note")
                                    .px(px(14.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.accent_fg)
                                    .child("保存 (↵)")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.commit_field_note_modal(cx);
                                        }),
                                    ),
                            ),
                    ),
            ))
            .into_any_element()
    }
}

impl Render for WePostApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_dark = match self.data.theme_mode.as_str() {
            "dark" => true,
            "light" => false,
            _ => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        let theme = theme_for(is_dark, &self.data.theme_preset);
        let sb_width = self.data.sidebar_width.clamp(180.0, 480.0);
        let sidebar_target = if self.sidebar_open { sb_width } else { 0.0_f32 };

        let split_container = if self.split_horizontal {
            div().flex_1().min_h_0().flex().flex_row()
        } else {
            div().flex_1().min_h_0().flex().flex_col()
        };

        div()
            .relative()
            .key_context("WePost")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if let Some(orig) = this.topbar_drag_origin {
                    let dx: f32 = (ev.position.x - orig.x).into();
                    let dy: f32 = (ev.position.y - orig.y).into();
                    if dx.abs() + dy.abs() > 3.0 {
                        this.topbar_drag_origin = None;
                        window.start_window_move();
                    }
                }
                if this.resizing_sidebar {
                    let x: f32 = ev.position.x.into();
                    this.data.sidebar_width = x.clamp(180.0, 480.0);
                    cx.notify();
                }
                if this.resizing_split {
                    let (ox, oy, bw, bh) = this.split_bounds.get();
                    if this.split_horizontal && bw > 200.0 {
                        let mx: f32 = ev.position.x.into();
                        this.data.split_ratio = ((mx - ox) / bw).clamp(0.20, 0.80);
                        cx.notify();
                    } else if !this.split_horizontal && bh > 200.0 {
                        let my: f32 = ev.position.y.into();
                        this.data.split_ratio = ((my - oy) / bh).clamp(0.20, 0.80);
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.topbar_drag_origin = None;
                    if this.resizing_sidebar || this.resizing_split {
                        this.resizing_sidebar = false;
                        this.resizing_split = false;
                        this.persist();
                        cx.notify();
                    }
                    if this.resp_selecting {
                        this.resp_selecting = false;
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let mut changed = false;
                    if this.active_field != ActiveField::None {
                        let was_inline_note =
                            matches!(this.active_field, ActiveField::FieldNoteInline(_));
                        this.active_field = ActiveField::None;
                        if was_inline_note {
                            this.persist();
                        }
                        changed = true;
                    }
                    if this.popup_menu != PopupMenu::None {
                        this.popup_menu = PopupMenu::None;
                        changed = true;
                    }
                    if this.ctx_menu.is_some() {
                        this.ctx_menu = None;
                        changed = true;
                    }
                    if this.tab_ctx_menu.is_some() {
                        this.tab_ctx_menu = None;
                        changed = true;
                    }
                    if this.resp_ctx_menu.is_some() {
                        this.resp_ctx_menu = None;
                        changed = true;
                    }
                    if this.sidebar_blank_ctx_menu.is_some() {
                        this.sidebar_blank_ctx_menu = None;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.bg_window)
            .text_color(theme.text_primary)
            .child(ImeBridge::new(cx.entity().clone(), self.focus_handle.clone()))
            .child(self.render_topbar(&theme, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(if self.resizing_sidebar {
                        div()
                            .h_full()
                            .w(px(sb_width))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .child(self.render_sidebar(&theme, cx))
                            .into_any_element()
                    } else {
                        div()
                            .h_full()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .child(self.render_sidebar(&theme, cx))
                            .with_spring(
                                "sidebar-spring-drawer",
                                SpringAnimation::new(SPRING_GENTLE).to(sidebar_target),
                                move |el, w| {
                                    let clamped = w.max(0.0);
                                    let op = (clamped / sb_width.max(1.0)).clamp(0.0, 1.0);
                                    el.w(px(clamped)).opacity(op)
                                },
                            )
                            .into_any_element()
                    })
                    .when(self.sidebar_open, |d| {
                        d.child(
                            div()
                                .id("sidebar-resize-handle")
                                .w(px(4.0))
                                .h_full()
                                .flex_shrink_0()
                                .cursor_col_resize()
                                .hover(|s| s.bg(theme.accent_soft))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.resizing_sidebar = true;
                                        cx.notify();
                                    }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(self.render_tabbar(&theme, cx))
                            .child(self.render_url_bar(&theme, cx))
                            .child({
                                let show_req = self.split_focus != SplitFocus::ResponseOnly;
                                let show_resp = self.split_focus != SplitFocus::RequestOnly
                                    && !(self.req_tab == ReqTab::Docs && self.docs_expanded);
                                let both = show_req && show_resp;
                                let ratio = self.data.split_ratio.clamp(0.20, 0.80);
                                let sb_paint = self.split_bounds.clone();
                                let req_wrap = if both {
                                    if self.split_horizontal {
                                        div()
                                            .w(gpui::relative(ratio))
                                            .h_full()
                                            .min_w_0()
                                            .min_h_0()
                                            .flex()
                                            .flex_col()
                                    } else {
                                        div()
                                            .h(gpui::relative(ratio))
                                            .w_full()
                                            .min_w_0()
                                            .min_h_0()
                                            .flex()
                                            .flex_col()
                                    }
                                } else {
                                    div().flex_1().min_w_0().min_h_0().flex().flex_col()
                                };
                                let handle = if self.split_horizontal {
                                    div()
                                        .id("split-resize-handle")
                                        .w(px(5.0))
                                        .h_full()
                                        .flex_shrink_0()
                                        .cursor_col_resize()
                                        .bg(if self.resizing_split {
                                            theme.accent_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(|s| s.bg(theme.accent_soft))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                                cx.stop_propagation();
                                                if ev.click_count >= 2 {
                                                    this.data.split_ratio = 0.50;
                                                    this.resizing_split = false;
                                                    this.persist();
                                                } else {
                                                    this.resizing_split = true;
                                                }
                                                cx.notify();
                                            }),
                                        )
                                } else {
                                    div()
                                        .id("split-resize-handle")
                                        .h(px(5.0))
                                        .w_full()
                                        .flex_shrink_0()
                                        .cursor_row_resize()
                                        .bg(if self.resizing_split {
                                            theme.accent_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(|s| s.bg(theme.accent_soft))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                                cx.stop_propagation();
                                                if ev.click_count >= 2 {
                                                    this.data.split_ratio = 0.50;
                                                    this.resizing_split = false;
                                                    this.persist();
                                                } else {
                                                    this.resizing_split = true;
                                                }
                                                cx.notify();
                                            }),
                                        )
                                };
                                split_container
                                    .relative()
                                    .child(
                                        canvas(
                                            move |bounds, _window, _cx| {
                                                let ox: f32 = bounds.origin.x.into();
                                                let oy: f32 = bounds.origin.y.into();
                                                let bw: f32 = bounds.size.width.into();
                                                let bh: f32 = bounds.size.height.into();
                                                sb_paint.set((ox, oy, bw, bh));
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .inset_0(),
                                    )
                                    .when(show_req, |d| {
                                        d.child(req_wrap.child(self.render_request_pane(&theme, cx)))
                                    })
                                    .when(both, |d| d.child(handle))
                                    .when(show_resp, |d| {
                                        d.child(self.render_response_pane(&theme, cx))
                                    })
                            }),
                    ),
            )
            .child(self.render_statusbar(&theme, cx))
            .when(self.popup_menu != PopupMenu::None, |d| {
                d.child(self.render_popup_menu(&theme, cx))
            })
            .when(self.ctx_menu.is_some(), |d| {
                d.child(self.render_context_menu(&theme, window, cx))
            })
            .when(self.tab_ctx_menu.is_some(), |d| {
                d.child(self.render_tab_context_menu(&theme, window, cx))
            })
            .when(self.resp_ctx_menu.is_some(), |d| {
                d.child(self.render_resp_context_menu(&theme, window, cx))
            })
            .when(self.sidebar_blank_ctx_menu.is_some(), |d| {
                d.child(self.render_sidebar_blank_menu(&theme, window, cx))
            })
            .when(self.field_note_modal.is_some(), |d| {
                d.child(self.render_field_note_modal(&theme, cx))
            })
            .when(self.cmd_palette_open, |d| {
                d.child(self.render_command_palette(&theme, cx))
            })
            .when(self.env_modal_open, |d| {
                d.child(self.render_env_modal(&theme, cx))
            })
            .when(self.toolbox_open, |d| {
                d.child(self.render_toolbox_modal(&theme, cx))
            })
            .when(self.prod_confirm_open, |d| {
                d.child(self.render_prod_confirm_modal(&theme, cx))
            })
            .when(self.save_modal_open, |d| {
                d.child(self.render_save_modal(&theme, cx))
            })
            .when(self.pending_delete_id.is_some(), |d| {
                d.child(self.render_delete_confirm_modal(&theme, cx))
            })
            .when(self.power_modal_open, |d| {
                d.child(self.render_power_modal(&theme, cx))
            })
            .when(self.find_replace_open, |d| {
                d.child(self.render_find_replace_modal(&theme, cx))
            })
            .when(self.shortcuts_open, |d| {
                d.child(self.render_shortcuts_modal(&theme, cx))
            })
            .when(self.settings_open, |d| {
                d.child(self.render_settings_modal(&theme, cx))
            })
    }
}

fn open_main_window(cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(860.0), px(560.0))),
            app_owns_titlebar_drag: true,
            titlebar: Some(TitlebarOptions {
                title: Some("WePost".into()),
                appears_transparent: true,
                #[cfg(target_os = "macos")]
                traffic_light_position: Some(point(px(14.0), px(11.0))),
                #[cfg(not(target_os = "macos"))]
                traffic_light_position: None,
            }),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| WePostApp::new(window, cx)),
    )
    .detach_and_log_err(cx);
    cx.activate(true);
}

fn main() {
    let app = application().with_assets(WePostAssets);
    app.on_reopen(|cx: &mut App| {
        if cx.windows().is_empty() {
            open_main_window(cx);
        } else {
            cx.activate(true);
        }
    });
    app.run(|cx: &mut App| {
        cx.set_menus(vec![Menu::new("WePost").items(vec![MenuItem::separator()])]);
        open_main_window(cx);
    });
}

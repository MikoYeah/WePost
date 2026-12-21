#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod http_engine;
mod icons;
mod model;
mod storage;
mod theme;

use gpui::{
    div, point, prelude::*, px, size, App, Bounds, ClipboardItem, Context, FocusHandle, FontWeight,
    KeyDownEvent, MouseButton, Render, SharedString, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};
use gpui_platform::application;
use http_engine::{execute_request, format_bytes};
use icons::{icon_svg, WePostAssets};
use model::{new_id, AppData, EnvConfig, KVItem, ResponseState, TreeNode, WorkspaceRecord};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use storage::{import_from_legacy_webview, load_app_data, save_app_data};
use theme::{method_color, method_short_label, method_tint_bg, theme_for, AppTheme};

const METHODS: [&str; 5] = ["GET", "POST", "PUT", "DELETE", "PATCH"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReqTab {
    Params,
    Headers,
    Body,
    Docs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RespTab {
    Body,
    Headers,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ActiveField {
    None,
    Search,
    Url,
    Body,
    ParamKey(usize),
    ParamVal(usize),
    HeaderKey(usize),
    HeaderVal(usize),
}

struct WePostApp {
    focus_handle: FocusHandle,
    rt: Arc<tokio::runtime::Runtime>,
    data: AppData,
    sidebar_open: bool,
    search_query: String,
    expanded: HashSet<String>,
    open_tabs: Vec<String>,
    active_req_id: Option<String>,
    req_tab: ReqTab,
    resp_tab: RespTab,
    active_field: ActiveField,
    settings_open: bool,
    responses: HashMap<String, ResponseState>,
    status_toast: Option<String>,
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
        let mut expanded = HashSet::new();
        let mut open_tabs = Vec::new();
        let mut active_req_id = None;

        if let Some(ws) = data
            .workspaces
            .iter()
            .find(|w| w.id == data.active_workspace_id)
            .or_else(|| data.workspaces.first())
        {
            for n in &ws.nodes {
                if !n.is_request() && n.parent_id.is_none() {
                    expanded.insert(n.id.clone());
                }
                if active_req_id.is_none() && n.is_request() {
                    active_req_id = Some(n.id.clone());
                    open_tabs.push(n.id.clone());
                }
            }
        }

        Self {
            focus_handle: cx.focus_handle(),
            rt,
            data,
            sidebar_open: true,
            search_query: String::new(),
            expanded,
            open_tabs,
            active_req_id,
            req_tab: ReqTab::Params,
            resp_tab: RespTab::Body,
            active_field: ActiveField::None,
            settings_open: false,
            responses: HashMap::new(),
            status_toast: None,
        }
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

    fn active_breadcrumb(&self) -> String {
        let Some(ws) = self.active_workspace() else {
            return String::new();
        };
        let Some(req) = self.active_request() else {
            return String::new();
        };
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
        if let Err(err) = save_app_data(&self.data) {
            self.status_toast = Some(err);
        }
    }

    fn select_request(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.open_tabs.contains(&id) {
            self.open_tabs.push(id.clone());
        }
        self.active_req_id = Some(id);
        self.active_field = ActiveField::None;
        cx.notify();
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
        cx.notify();
    }

    fn create_new_request(&mut self, cx: &mut Context<Self>) {
        let id = new_id();
        if let Some(ws) = self.active_workspace_mut() {
            let parent_id = ws
                .nodes
                .iter()
                .find(|n| n.node_type == "collection")
                .map(|n| n.id.clone());
            ws.nodes.push(TreeNode {
                id: id.clone(),
                name: "New Request".to_string(),
                node_type: "request".to_string(),
                parent_id,
                method: Some("GET".to_string()),
                url: Some("https://httpbin.org/get".to_string()),
                headers: vec![],
                params: vec![],
                body: None,
                body_type: Some("none".to_string()),
                docs: None,
                is_draft: None,
            });
        }
        self.persist();
        self.select_request(id, cx);
        self.active_field = ActiveField::Url;
    }

    fn cycle_method(&mut self, cx: &mut Context<Self>) {
        if let Some(req) = self.active_request_mut() {
            let cur = req.method_str().to_uppercase();
            let next_idx = METHODS
                .iter()
                .position(|&m| m == cur)
                .map(|i| (i + 1) % METHODS.len())
                .unwrap_or(0);
            req.method = Some(METHODS[next_idx].to_string());
        }
        self.persist();
        cx.notify();
    }

    fn cycle_env(&mut self, cx: &mut Context<Self>) {
        if let Some(ws) = self.active_workspace_mut() {
            if ws.envs.len() > 1 {
                let idx = ws
                    .envs
                    .iter()
                    .position(|e| e.id == ws.active_env_id)
                    .unwrap_or(0);
                let next = (idx + 1) % ws.envs.len();
                ws.active_env_id = ws.envs[next].id.clone();
            }
        }
        self.persist();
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
                self.status_toast = Some(format!("已从 {source} 导入 {total_reqs} 个接口"));
            }
            Err(err) => {
                self.status_toast = Some(err);
            }
        }
        cx.notify();
    }

    fn send_active_request(&mut self, cx: &mut Context<Self>) {
        let Some(node) = self.active_request().cloned() else {
            return;
        };
        let req_id = node.id.clone();
        let env = self.active_env().cloned();
        let proxy_mode = self.data.proxy_mode.clone();
        let rt = Arc::clone(&self.rt);

        self.responses.insert(req_id.clone(), ResponseState::Loading);
        self.status_toast = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { rt.block_on(execute_request(node, env, proxy_mode)) })
                .await;

            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(data) => {
                        app.responses
                            .insert(req_id.clone(), ResponseState::Success(data));
                    }
                    Err(err) => {
                        app.responses
                            .insert(req_id.clone(), ResponseState::Error(err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn current_field_text(&self) -> Option<String> {
        match &self.active_field {
            ActiveField::None => None,
            ActiveField::Search => Some(self.search_query.clone()),
            ActiveField::Url => self.active_request().map(|r| r.url_str().to_string()),
            ActiveField::Body => self.active_request().map(|r| r.body_str().to_string()),
            ActiveField::ParamKey(i) => self
                .active_request()
                .and_then(|r| r.params.get(*i))
                .map(|p| p.key.clone()),
            ActiveField::ParamVal(i) => self
                .active_request()
                .and_then(|r| r.params.get(*i))
                .map(|p| p.value.clone()),
            ActiveField::HeaderKey(i) => self
                .active_request()
                .and_then(|r| r.headers.get(*i))
                .map(|h| h.key.clone()),
            ActiveField::HeaderVal(i) => self
                .active_request()
                .and_then(|r| r.headers.get(*i))
                .map(|h| h.value.clone()),
        }
    }

    fn mutate_active_field(&mut self, f: impl FnOnce(&mut String)) {
        match self.active_field.clone() {
            ActiveField::None => {}
            ActiveField::Search => f(&mut self.search_query),
            ActiveField::Url => {
                if let Some(req) = self.active_request_mut() {
                    let s = req.url.get_or_insert_with(String::new);
                    f(s);
                }
            }
            ActiveField::Body => {
                if let Some(req) = self.active_request_mut() {
                    let s = req.body.get_or_insert_with(String::new);
                    f(s);
                    if req.body_type.as_deref() == Some("none") || req.body_type.is_none() {
                        req.body_type = Some("json".to_string());
                    }
                }
            }
            ActiveField::ParamKey(i) => {
                if let Some(req) = self.active_request_mut() {
                    if let Some(item) = req.params.get_mut(i) {
                        f(&mut item.key);
                    }
                }
            }
            ActiveField::ParamVal(i) => {
                if let Some(req) = self.active_request_mut() {
                    if let Some(item) = req.params.get_mut(i) {
                        f(&mut item.value);
                    }
                }
            }
            ActiveField::HeaderKey(i) => {
                if let Some(req) = self.active_request_mut() {
                    if let Some(item) = req.headers.get_mut(i) {
                        f(&mut item.key);
                    }
                }
            }
            ActiveField::HeaderVal(i) => {
                if let Some(req) = self.active_request_mut() {
                    if let Some(item) = req.headers.get_mut(i) {
                        f(&mut item.value);
                    }
                }
            }
        }
    }

    fn handle_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let cmd = ks.modifiers.platform || ks.modifiers.control;

        if cmd && ks.key.eq_ignore_ascii_case("enter") {
            self.send_active_request(cx);
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("s") {
            self.persist();
            self.status_toast = Some("已保存到本地".to_string());
            cx.notify();
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("b") {
            self.sidebar_open = !self.sidebar_open;
            cx.notify();
            return;
        }
        if cmd && ks.key == "," {
            self.settings_open = !self.settings_open;
            self.active_field = ActiveField::None;
            cx.notify();
            return;
        }
        if self.settings_open {
            if ks.key == "escape" {
                self.settings_open = false;
                cx.notify();
            }
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("v") {
            if let Some(item) = cx.read_from_clipboard() {
                if let Some(text) = item.text() {
                    self.mutate_active_field(|s| s.push_str(&text));
                    cx.notify();
                }
            }
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("c") {
            if let Some(text) = self.current_field_text() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            return;
        }

        if self.active_field == ActiveField::None {
            return;
        }

        match ks.key.as_str() {
            "backspace" => {
                self.mutate_active_field(|s| {
                    s.pop();
                });
                cx.notify();
            }
            "enter" => {
                if self.active_field == ActiveField::Url {
                    self.send_active_request(cx);
                } else if self.active_field == ActiveField::Body {
                    self.mutate_active_field(|s| s.push('\n'));
                    cx.notify();
                }
            }
            "escape" => {
                self.active_field = ActiveField::None;
                cx.notify();
            }
            "space" => {
                self.mutate_active_field(|s| s.push(' '));
                cx.notify();
            }
            _ => {
                if !cmd {
                    if let Some(ch) = ks.key_char.as_deref() {
                        if !ch.chars().any(|c| c.is_control()) {
                            self.mutate_active_field(|s| s.push_str(ch));
                            cx.notify();
                        }
                    }
                }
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

    fn render_topbar(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let ws_name = self
            .active_workspace()
            .map(|w| w.name.clone())
            .unwrap_or_else(|| "WePost".to_string());
        let breadcrumb = self.active_breadcrumb();

        #[cfg(target_os = "macos")]
        let left_pad = px(78.0);
        #[cfg(not(target_os = "macos"))]
        let left_pad = px(12.0);

        div()
            .h(px(38.0))
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .pl(left_pad)
            .pr(px(12.0))
            .bg(theme.bg_window)
            .border_b_1()
            .border_color(theme.border_hairline)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .bg(theme.bg_surface)
                            .border_1()
                            .border_color(theme.border_hairline)
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .whitespace_nowrap()
                            .child(ws_name),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.0))
                            .text_color(theme.text_muted)
                            .whitespace_nowrap()
                            .truncate()
                            .child(breadcrumb),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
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
                                    this.data.dark_mode = !this.data.dark_mode;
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
                                    this.settings_open = !this.settings_open;
                                    this.active_field = ActiveField::None;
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
            .map(|w| w.nodes.iter().filter(|n| n.is_request()).count())
            .unwrap_or(0);
        let search_focused = self.active_field == ActiveField::Search;

        div()
            .w(px(276.0))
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
                    .px(px(12.0))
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
                            .gap(px(6.0))
                            .child(icon_svg("icons/layers.svg", px(13.5), theme.text_secondary))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .whitespace_nowrap()
                                    .child("接口集合"),
                            )
                            .child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(theme.bg_subtle)
                                    .text_size(px(10.5))
                                    .font_family("Menlo")
                                    .text_color(theme.text_muted)
                                    .whitespace_nowrap()
                                    .child(format!("{req_count}")),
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
                                cx.listener(|this, _, _, cx| this.create_new_request(cx)),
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
            .child(
                div()
                    .id("sidebar-tree-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(6.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.5))
                    .children(rows.into_iter().map(|(node, depth)| {
                        let is_req = node.is_request();
                        let is_active = self.active_req_id.as_deref() == Some(&node.id);
                        let is_expanded = self.expanded.contains(&node.id);
                        let node_id = node.id.clone();
                        let indent = px(8.0 + (depth.min(5) as f32) * 13.0);

                        let row = div()
                            .id(SharedString::from(format!("tree-{}", node.id)))
                            .h(px(28.0))
                            .w_full()
                            .flex_shrink_0()
                            .pl(indent)
                            .pr(px(8.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .bg(if is_active {
                                theme.bg_active
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(theme.bg_hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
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
                    })),
            )
    }

    fn render_tabbar(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let ws = self.active_workspace();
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
            .overflow_hidden()
            .children(self.open_tabs.iter().filter_map(|tab_id| {
                let node = ws?.nodes.iter().find(|n| &n.id == tab_id)?;
                let is_active = self.active_req_id.as_deref() == Some(tab_id.as_str());
                let id_select = tab_id.clone();
                let id_close = tab_id.clone();
                let raw_m = node.method_str();
                let short_m = method_short_label(raw_m);
                let m_col = method_color(theme, raw_m);
                Some(
                    div()
                        .id(SharedString::from(format!("tab-{tab_id}")))
                        .h(px(26.0))
                        .max_w(px(210.0))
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
                                this.select_request(id_select.clone(), cx);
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
            }))
    }

    /// Full-width composite URL bar:
    /// - Unfocused: displays resolved URL inline with variable segments dimmed (e.g. muted `https://...` + crisp `/path`)
    /// - Focused (clicked): switches to editable `{{baseUrl}}` template with variable pill highlighting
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

        // Tokenize URL into literal segments and `{{var}}` segments with optional resolved value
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
                            .flex()
                            .items_center()
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("btn-method")
                                    .h_full()
                                    .px(px(12.0))
                                    .flex_shrink_0()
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
                                        cx.listener(|this, _, _, cx| this.cycle_method(cx)),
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
                                                        // Editing mode: show `{{baseUrl}}` pill clearly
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
                                                        // Preview mode: show resolved value dimmed/muted inline!
                                                        div()
                                                            .text_color(theme.text_muted)
                                                            .whitespace_nowrap()
                                                            .child(val)
                                                    } else {
                                                        // Unresolved variable stays highlighted in amber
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
                                    .id("btn-save-req")
                                    .w(px(30.0))
                                    .h(px(28.0))
                                    .mr(px(4.0))
                                    .rounded(px(6.0))
                                    .flex_shrink_0()
                                    .hover(|s| s.bg(theme.bg_subtle))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon_svg("icons/save.svg", px(14.0), theme.text_muted))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.persist();
                                            this.status_toast = Some("已保存".to_string());
                                            cx.notify();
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
                            .bg(theme.accent)
                            .hover(|s| s.opacity(0.9))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.accent_fg)
                            .whitespace_nowrap()
                            .child(if is_loading { "发送中" } else { "发送" })
                            .when(!is_loading, |d| {
                                d.child(icon_svg("icons/arrow-up.svg", px(13.5), theme.accent_fg))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| this.send_active_request(cx)),
                            ),
                    ),
            )
            .into_any_element()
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
                .child("从左侧选择一个接口，或点击「+ 新建」开始调试")
                .into_any_element();
        };

        let body_focused = self.active_field == ActiveField::Body;
        let params_len = req.params.len();
        let headers_len = req.headers.len();

        let body_section = match self.req_tab {
            ReqTab::Params => div()
                .id("req-params-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .p(px(12.0))
                .children(req.params.iter().enumerate().map(|(idx, p)| {
                    let k_focus = self.active_field == ActiveField::ParamKey(idx);
                    let v_focus = self.active_field == ActiveField::ParamVal(idx);
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id(SharedString::from(format!("pk-{idx}")))
                                .flex_1()
                                .min_w_0()
                                .h(px(28.0))
                                .px(px(8.0))
                                .rounded(px(5.0))
                                .bg(theme.bg_input)
                                .border_1()
                                .border_color(if k_focus {
                                    theme.border_focus
                                } else {
                                    theme.border_subtle
                                })
                                .flex()
                                .items_center()
                                .text_size(px(12.0))
                                .font_family("Menlo")
                                .text_color(theme.text_primary)
                                .whitespace_nowrap()
                                .truncate()
                                .child(format!("{}{}", p.key, if k_focus { "|" } else { "" }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.active_field = ActiveField::ParamKey(idx);
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("pv-{idx}")))
                                .flex_1()
                                .min_w_0()
                                .h(px(28.0))
                                .px(px(8.0))
                                .rounded(px(5.0))
                                .bg(theme.bg_input)
                                .border_1()
                                .border_color(if v_focus {
                                    theme.border_focus
                                } else {
                                    theme.border_subtle
                                })
                                .flex()
                                .items_center()
                                .text_size(px(12.0))
                                .font_family("Menlo")
                                .text_color(theme.text_primary)
                                .whitespace_nowrap()
                                .truncate()
                                .child(format!("{}{}", p.value, if v_focus { "|" } else { "" }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.active_field = ActiveField::ParamVal(idx);
                                        cx.notify();
                                    }),
                                ),
                        )
                }))
                .child(
                    div()
                        .id("btn-add-param")
                        .w(px(92.0))
                        .h(px(26.0))
                        .rounded(px(6.0))
                        .bg(theme.bg_subtle)
                        .hover(|s| s.bg(theme.bg_hover))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(theme.text_secondary)
                        .whitespace_nowrap()
                        .child("+ 添加参数")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if let Some(req) = this.active_request_mut() {
                                    req.params.push(KVItem {
                                        id: new_id(),
                                        key: String::new(),
                                        value: String::new(),
                                        enabled: true,
                                        description: None,
                                    });
                                    let idx = req.params.len() - 1;
                                    this.active_field = ActiveField::ParamKey(idx);
                                }
                                cx.notify();
                            }),
                        ),
                )
                .into_any_element(),

            ReqTab::Headers => div()
                .id("req-headers-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .p(px(12.0))
                .children(req.headers.iter().enumerate().map(|(idx, h)| {
                    let k_focus = self.active_field == ActiveField::HeaderKey(idx);
                    let v_focus = self.active_field == ActiveField::HeaderVal(idx);
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id(SharedString::from(format!("hk-{idx}")))
                                .flex_1()
                                .min_w_0()
                                .h(px(28.0))
                                .px(px(8.0))
                                .rounded(px(5.0))
                                .bg(theme.bg_input)
                                .border_1()
                                .border_color(if k_focus {
                                    theme.border_focus
                                } else {
                                    theme.border_subtle
                                })
                                .flex()
                                .items_center()
                                .text_size(px(12.0))
                                .font_family("Menlo")
                                .text_color(theme.text_primary)
                                .whitespace_nowrap()
                                .truncate()
                                .child(format!("{}{}", h.key, if k_focus { "|" } else { "" }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.active_field = ActiveField::HeaderKey(idx);
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("hv-{idx}")))
                                .flex_1()
                                .min_w_0()
                                .h(px(28.0))
                                .px(px(8.0))
                                .rounded(px(5.0))
                                .bg(theme.bg_input)
                                .border_1()
                                .border_color(if v_focus {
                                    theme.border_focus
                                } else {
                                    theme.border_subtle
                                })
                                .flex()
                                .items_center()
                                .text_size(px(12.0))
                                .font_family("Menlo")
                                .text_color(theme.text_primary)
                                .whitespace_nowrap()
                                .truncate()
                                .child(format!("{}{}", h.value, if v_focus { "|" } else { "" }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.active_field = ActiveField::HeaderVal(idx);
                                        cx.notify();
                                    }),
                                ),
                        )
                }))
                .child(
                    div()
                        .id("btn-add-header")
                        .w(px(102.0))
                        .h(px(26.0))
                        .rounded(px(6.0))
                        .bg(theme.bg_subtle)
                        .hover(|s| s.bg(theme.bg_hover))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(theme.text_secondary)
                        .whitespace_nowrap()
                        .child("+ 添加请求头")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if let Some(req) = this.active_request_mut() {
                                    req.headers.push(KVItem {
                                        id: new_id(),
                                        key: String::new(),
                                        value: String::new(),
                                        enabled: true,
                                        description: None,
                                    });
                                    let idx = req.headers.len() - 1;
                                    this.active_field = ActiveField::HeaderKey(idx);
                                }
                                cx.notify();
                            }),
                        ),
                )
                .into_any_element(),

            ReqTab::Body => {
                let body_text = req.body_str().to_string();
                div()
                    .id("req-body-editor")
                    .flex_1()
                    .min_h_0()
                    .m(px(12.0))
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(theme.bg_input)
                    .border_1()
                    .border_color(if body_focused {
                        theme.border_focus
                    } else {
                        theme.border_subtle
                    })
                    .overflow_y_scroll()
                    .cursor_text()
                    .text_size(px(12.0))
                    .font_family("Menlo")
                    .line_height(px(19.0))
                    .text_color(if body_text.is_empty() {
                        theme.text_muted
                    } else {
                        theme.text_primary
                    })
                    .child(if body_text.is_empty() {
                        "点击此处输入或粘贴 JSON / XML 请求体...".to_string()
                    } else {
                        format!("{body_text}{}", if body_focused { "|" } else { "" })
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.active_field = ActiveField::Body;
                            cx.notify();
                        }),
                    )
                    .into_any_element()
            }

            ReqTab::Docs => div()
                .id("req-docs-scroll")
                .flex_1()
                .min_h_0()
                .p(px(14.0))
                .overflow_y_scroll()
                .text_size(px(12.5))
                .line_height(px(20.0))
                .text_color(theme.text_secondary)
                .child(
                    req.docs
                        .clone()
                        .filter(|d| !d.trim().is_empty())
                        .unwrap_or_else(|| "暂无接口文档".to_string()),
                )
                .into_any_element(),
        };

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.bg_surface)
            .border_r_1()
            .border_color(theme.border_hairline)
            .child(
                div()
                    .h(px(36.0))
                    .flex_shrink_0()
                    .px(px(14.0))
                    .flex()
                    .items_center()
                    .gap(px(16.0))
                    .border_b_1()
                    .border_color(theme.border_hairline)
                    .children(
                        [
                            (ReqTab::Params, format!("参数 ({params_len})")),
                            (ReqTab::Headers, format!("请求头 ({headers_len})")),
                            (ReqTab::Body, "请求体".to_string()),
                            (ReqTab::Docs, "文档".to_string()),
                        ]
                        .into_iter()
                        .map(|(tab, label)| {
                            let active = self.req_tab == tab;
                            div()
                                .id(SharedString::from(format!("req-tab-{tab:?}")))
                                .h_full()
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
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.req_tab = tab;
                                        cx.notify();
                                    }),
                                )
                        }),
                    ),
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

        div()
            .flex_1()
            .min_w_0()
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
                            .gap(px(16.0))
                            .children(
                                [(RespTab::Body, "响应体"), (RespTab::Headers, "响应头")]
                                    .into_iter()
                                    .map(|(tab, label)| {
                                        let active = self.resp_tab == tab;
                                        div()
                                            .id(SharedString::from(format!("resp-tab-{tab:?}")))
                                            .h_full()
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
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.resp_tab = tab;
                                                    cx.notify();
                                                }),
                                            )
                                    }),
                            ),
                    )
                    .child(match &state {
                        ResponseState::Success(res) => {
                            let st_col = if res.status < 300 {
                                theme.status_ok
                            } else if res.status < 400 {
                                theme.status_warn
                            } else {
                                theme.status_err
                            };
                            let mut st_bg = st_col;
                            st_bg.a = if theme.is_dark { 0.16 } else { 0.11 };
                            let copy_body = res.formatted_body.clone();
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(px(11.5))
                                .child(
                                    div()
                                        .px(px(7.0))
                                        .py(px(2.0))
                                        .rounded(px(5.0))
                                        .bg(st_bg)
                                        .font_family("Menlo")
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(st_col)
                                        .whitespace_nowrap()
                                        .child(format!("{} {}", res.status, res.status_text)),
                                )
                                .child(
                                    div()
                                        .font_family("Menlo")
                                        .text_color(theme.text_muted)
                                        .whitespace_nowrap()
                                        .child(format!("{} ms", res.duration_ms)),
                                )
                                .child(
                                    div()
                                        .font_family("Menlo")
                                        .text_color(theme.text_muted)
                                        .whitespace_nowrap()
                                        .child(format_bytes(res.size_bytes)),
                                )
                                .child(
                                    div()
                                        .id("btn-copy-resp")
                                        .px(px(7.0))
                                        .py(px(2.0))
                                        .rounded(px(5.0))
                                        .bg(theme.bg_subtle)
                                        .hover(|s| s.bg(theme.bg_hover))
                                        .cursor_pointer()
                                        .text_color(theme.text_secondary)
                                        .whitespace_nowrap()
                                        .child("复制")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    copy_body.clone(),
                                                ));
                                                this.status_toast =
                                                    Some("已复制响应体到剪贴板".to_string());
                                                cx.notify();
                                            }),
                                        ),
                                )
                                .into_any_element()
                        }
                        _ => div().into_any_element(),
                    }),
            )
            .child(match state {
                ResponseState::Idle => div()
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
                                [("⌘↵", "发送"), ("⌘S", "保存"), ("⌘B", "侧栏")]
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
                    .into_any_element(),
                ResponseState::Loading => div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child("正在通过 Rust reqwest 发送请求...")
                    .into_any_element(),
                ResponseState::Error(err) => div()
                    .flex_1()
                    .p(px(16.0))
                    .text_size(px(12.0))
                    .font_family("Menlo")
                    .text_color(theme.status_err)
                    .child(err)
                    .into_any_element(),
                ResponseState::Success(res) => match self.resp_tab {
                    RespTab::Body => div()
                        .id("resp-body-scroll")
                        .flex_1()
                        .min_h_0()
                        .p(px(14.0))
                        .overflow_y_scroll()
                        .text_size(px(12.0))
                        .font_family("Menlo")
                        .line_height(px(19.0))
                        .text_color(theme.text_primary)
                        .child(res.formatted_body)
                        .into_any_element(),
                    RespTab::Headers => div()
                        .id("resp-hdr-scroll")
                        .flex_1()
                        .min_h_0()
                        .p(px(14.0))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .children(res.headers.into_iter().map(|(k, v)| {
                            div()
                                .flex()
                                .gap(px(10.0))
                                .text_size(px(12.0))
                                .font_family("Menlo")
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
                                .child(div().flex_1().min_w_0().text_color(theme.text_primary).child(v))
                        }))
                        .into_any_element(),
                },
            })
    }

    fn render_statusbar(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let env_name = self
            .active_env()
            .map(|e| e.name.clone())
            .unwrap_or_else(|| "No Env".to_string());
        let proxy_label = if self.data.proxy_mode == "direct" {
            "直连"
        } else {
            "系统代理"
        };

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
                            .text_color(theme.status_ok)
                            .font_weight(FontWeight::MEDIUM)
                            .whitespace_nowrap()
                            .child("● Pure Rust · GPUI 0.3"),
                    )
                    .when_some(self.status_toast.clone(), |d, msg| {
                        d.child(
                            div()
                                .text_color(theme.text_secondary)
                                .whitespace_nowrap()
                                .child(msg),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .id("btn-proxy-mode")
                            .cursor_pointer()
                            .text_color(theme.text_secondary)
                            .hover(|s| s.text_color(theme.text_primary))
                            .whitespace_nowrap()
                            .child(format!("网络: {proxy_label}"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.data.proxy_mode = if this.data.proxy_mode == "direct" {
                                        "auto".to_string()
                                    } else {
                                        "direct".to_string()
                                    };
                                    this.persist();
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-cycle-env")
                            .cursor_pointer()
                            .text_color(theme.text_primary)
                            .hover(|s| s.text_color(theme.badge_post))
                            .whitespace_nowrap()
                            .child(format!("环境: {env_name}"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| this.cycle_env(cx)),
                            ),
                    )
                    .child(
                        div()
                            .font_family("Menlo")
                            .text_color(theme.text_muted)
                            .whitespace_nowrap()
                            .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                    ),
            )
    }
    fn render_settings_modal(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let mut backdrop = gpui::rgba(0x000000ff);
        backdrop.a = if theme.is_dark { 0.55 } else { 0.28 };
        let proxy_label = if self.data.proxy_mode == "direct" {
            "直连（绕过代理）"
        } else {
            "自动（使用系统代理）"
        };

        div()
            .id("settings-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(backdrop)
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
            .child(
                div()
                    .id("settings-card")
                    .w(px(460.0))
                    .rounded(px(12.0))
                    .bg(theme.bg_surface)
                    .border_1()
                    .border_color(theme.border_subtle)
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
                            .p(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(16.0))
                            // Appearance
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
                                                    .child("外观主题"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child("切换浅色 / 深色原生 GPU 主题"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("settings-theme-toggle")
                                            .h(px(28.0))
                                            .px(px(11.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child(icon_svg(
                                                if theme.is_dark {
                                                    "icons/moon.svg"
                                                } else {
                                                    "icons/sun.svg"
                                                },
                                                px(13.0),
                                                theme.text_secondary,
                                            ))
                                            .child(if theme.is_dark { "深色" } else { "浅色" })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.data.dark_mode = !this.data.dark_mode;
                                                    this.persist();
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                            )
                            .child(div().h(px(1.0)).w_full().bg(theme.border_hairline))
                            // Network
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
                                                    .child("网络代理"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child(proxy_label),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("settings-proxy-toggle")
                                            .h(px(28.0))
                                            .px(px(11.0))
                                            .rounded(px(6.0))
                                            .bg(theme.bg_subtle)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .hover(|s| s.bg(theme.bg_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .text_color(theme.text_primary)
                                            .child(icon_svg(
                                                "icons/globe.svg",
                                                px(13.0),
                                                theme.text_secondary,
                                            ))
                                            .child("切换")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.data.proxy_mode =
                                                        if this.data.proxy_mode == "direct" {
                                                            "auto".to_string()
                                                        } else {
                                                            "direct".to_string()
                                                        };
                                                    this.persist();
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                            )
                            .child(div().h(px(1.0)).w_full().bg(theme.border_hairline))
                            // One-click Vela / WePost v0.1 migration
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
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
                                                    .child("从原 Vela / WePost v0.1 一键导入"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child(
                                                        "自动读取本机工作区、接口集合与环境变量（不改动原数据）",
                                                    ),
                                            ),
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
                                                    .child(icon_svg(
                                                        "icons/download.svg",
                                                        px(13.0),
                                                        theme.accent_fg,
                                                    ))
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
                                    ),
                            ),
                    ),
            )
    }
}

impl Render for WePostApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = theme_for(self.data.dark_mode);

        div()
            .relative()
            .key_context("WePost")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.active_field != ActiveField::None {
                        this.active_field = ActiveField::None;
                        cx.notify();
                    }
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.bg_window)
            .text_color(theme.text_primary)
            .child(self.render_topbar(&theme, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(self.sidebar_open, |d| d.child(self.render_sidebar(&theme, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(self.render_tabbar(&theme, cx))
                            .child(self.render_url_bar(&theme, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .flex()
                                    .child(self.render_request_pane(&theme, cx))
                                    .child(self.render_response_pane(&theme, cx)),
                            ),
                    ),
            )
            .child(self.render_statusbar(&theme, cx))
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
        open_main_window(cx);
    });
}

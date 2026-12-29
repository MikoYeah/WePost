//! Domain Sub-Stores decomposed from `WePostApp` (#401).
//! Groups related UI/application state by bounded domain so mutations remain cohesive
//! and borrow conflicts across unrelated subsystems are eliminated.

use crate::ai_stream::EvalMatrixRow;
use crate::flow_runner::{FlowStep, FlowStepResult};
use crate::model::{HttpResponseData, ResponseState};
use crate::ui::state::{
    AiRespViewMode, DocsMode, OverlayStack, PowerTab, ReqTab, RespTab, SettingsTab, SplitFocus,
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct WorkspaceStore {
    pub expanded: HashSet<String>,
    pub open_tabs: Vec<String>,
    pub dirty_ids: HashSet<String>,
    pub active_req_id: Option<String>,
    pub active_folder_id: Option<String>,
    pub closed_tabs: Vec<String>,
}

impl WorkspaceStore {
    pub fn mark_dirty(&mut self, id: &str) {
        self.dirty_ids.insert(id.to_string());
    }

    pub fn clear_dirty(&mut self) {
        self.dirty_ids.clear();
    }
}

#[derive(Default)]
pub struct EditorState {
    pub cursor_pos: usize,
    pub body_sel_anchor: Option<usize>,
    pub body_sel_end: Option<usize>,
    pub body_selecting: bool,
    pub pending_click_col: Option<usize>,
    pub marked_range: Option<std::ops::Range<usize>>,
}

impl EditorState {
    pub fn clear_selection(&mut self) {
        self.body_sel_anchor = None;
        self.body_sel_end = None;
        self.body_selecting = false;
    }
}

pub struct ResponseViewState {
    pub tab: RespTab,
    pub raw_mode: bool,
    pub tree_mode: bool,
    pub wrap: bool,
    pub ai_view: AiRespViewMode,
    pub ai_thinking_collapsed: bool,
    pub folded_lines: HashSet<usize>,
    pub json_collapsed: HashSet<String>,
    pub responses: HashMap<String, ResponseState>,
}

impl Default for ResponseViewState {
    fn default() -> Self {
        Self {
            tab: RespTab::Body,
            raw_mode: false,
            tree_mode: false,
            wrap: false,
            ai_view: AiRespViewMode::Rendered,
            ai_thinking_collapsed: false,
            folded_lines: HashSet::new(),
            json_collapsed: HashSet::new(),
            responses: HashMap::new(),
        }
    }
}

impl ResponseViewState {
    pub fn latest_success(&self, req_id: &str) -> Option<&HttpResponseData> {
        match self.responses.get(req_id) {
            Some(ResponseState::Success(r)) => Some(r.as_ref()),
            _ => None,
        }
    }
}

pub struct ModalState {
    pub overlays: OverlayStack,
    pub settings_open: bool,
    pub settings_tab: SettingsTab,
    pub power_open: bool,
    pub power_tab: PowerTab,
    pub save_open: bool,
    pub toolbox_open: bool,
    pub find_replace_open: bool,
    pub shortcuts_open: bool,
    pub codegen_open: bool,
    pub cookies_open: bool,
    pub trash_open: bool,
    pub update_open: bool,
    pub req_tab: ReqTab,
    pub docs_mode: DocsMode,
    pub split_focus: SplitFocus,
}

impl Default for ModalState {
    fn default() -> Self {
        Self {
            overlays: OverlayStack::default(),
            settings_open: false,
            settings_tab: SettingsTab::General,
            power_open: false,
            power_tab: PowerTab::Bench,
            save_open: false,
            toolbox_open: false,
            find_replace_open: false,
            shortcuts_open: false,
            codegen_open: false,
            cookies_open: false,
            trash_open: false,
            update_open: false,
            req_tab: ReqTab::Params,
            docs_mode: DocsMode::Preview,
            split_focus: SplitFocus::Both,
        }
    }
}

#[derive(Default)]
pub struct WatermarkDraftState {
    pub text: String,
    pub subtitle: String,
    pub style: String,
    pub sub_font: String,
    pub divider: String,
    pub angle: f32,
    pub opacity: f32,
    pub density: f32,
    pub size: f32,
    pub mode: String,
    pub custom_svg: String,
    pub plugin_name: String,
    pub over_modals: bool,
    pub active_plugin_id: Option<String>,
}

#[derive(Default)]
pub struct McpEvalState {
    pub eval_running: bool,
    pub eval_results: Vec<EvalMatrixRow>,
    pub flow_steps: Vec<FlowStep>,
    pub flow_running: bool,
    pub flow_results: Vec<FlowStepResult>,
}

#[derive(Default)]
pub struct UpdateState {
    pub checking: bool,
    pub installing: bool,
    pub latest_version: Option<String>,
    pub progress: Option<(u64, u64)>,
}

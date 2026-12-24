use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KVItem {
    #[serde(default = "new_id")]
    pub id: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub description: Option<String>,
}

fn default_true() -> bool {
    true
}

pub fn new_id() -> String {
    Uuid::new_v4().to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AuthConfig {
    #[serde(rename = "type", default = "default_auth_type")]
    pub auth_type: String, // "none" | "bearer" | "basic" | "apikey"
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub api_key_name: Option<String>,
    #[serde(default)]
    pub api_key_value: Option<String>,
    #[serde(default)]
    pub api_key_in: Option<String>, // "header" | "query"
    #[serde(default)]
    pub oauth2_token_url: Option<String>,
    #[serde(default)]
    pub oauth2_client_id: Option<String>,
    #[serde(default)]
    pub oauth2_client_secret: Option<String>,
    #[serde(default)]
    pub oauth2_scope: Option<String>,
}

fn default_auth_type() -> String {
    "none".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeNode {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub node_type: String, // "collection" | "folder" | "request"
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: Vec<KVItem>,
    #[serde(default)]
    pub params: Vec<KVItem>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub body_type: Option<String>,
    #[serde(default)]
    pub form_params: Vec<KVItem>,
    #[serde(default)]
    pub auth: Option<AuthConfig>,
    #[serde(default)]
    pub plugin_protocol: Option<String>,
    #[serde(default)]
    pub plugin_payload: Option<HashMap<String, serde_json::Value>>,
    #[serde(default)]
    pub pre_script: Option<String>,
    #[serde(default)]
    pub post_script: Option<String>,
    #[serde(default)]
    pub docs: Option<String>,
    #[serde(default)]
    pub saved_example: Option<String>,
    #[serde(default)]
    pub response_notes: HashMap<String, String>,
    #[serde(default)]
    pub is_draft: Option<bool>,
}

impl TreeNode {
    pub fn is_request(&self) -> bool {
        self.node_type == "request"
    }

    pub fn method_str(&self) -> &str {
        self.method.as_deref().unwrap_or("GET")
    }

    pub fn url_str(&self) -> &str {
        self.url.as_deref().unwrap_or("")
    }

    pub fn body_str(&self) -> &str {
        self.body.as_deref().unwrap_or("")
    }

    pub fn body_type_str(&self) -> &str {
        if let Some(bt) = self.body_type.as_deref() {
            bt
        } else if !self.body_str().trim().is_empty()
            || matches!(
                self.method_str().to_ascii_uppercase().as_str(),
                "POST" | "PUT" | "PATCH" | "GQL" | "GRPC"
            )
        {
            "json"
        } else {
            "none"
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub vars: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRecord {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub disk_path: Option<String>,
    #[serde(default)]
    pub nodes: Vec<TreeNode>,
    #[serde(default)]
    pub envs: Vec<EnvConfig>,
    #[serde(default)]
    pub active_env_id: String,
    #[serde(default)]
    pub shared_field_notes: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub timestamp_ms: u64,
    pub name: String,
    pub method: String,
    pub url: String,
    pub status: u16,
    pub status_text: String,
    pub duration_ms: u64,
    pub size_bytes: usize,
    pub req_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfig {
    #[serde(default = "default_proxy_scheme")]
    pub scheme: String, // "http" | "https" | "socks5"
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub no_proxy: String,
}

fn default_proxy_scheme() -> String {
    "http".to_string()
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            scheme: "http".to_string(),
            host: String::new(),
            port: "8080".to_string(),
            username: String::new(),
            password: String::new(),
            no_proxy: "localhost,127.0.0.1".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieRecord {
    #[serde(default = "new_id")]
    pub id: String,
    pub domain: String,
    pub name: String,
    pub value: String,
    #[serde(default = "default_cookie_path")]
    pub path: String,
}

fn default_cookie_path() -> String {
    "/".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyProfile {
    #[serde(default = "new_id")]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub config: ProxyConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppData {
    pub workspaces: Vec<WorkspaceRecord>,
    pub active_workspace_id: String,
    #[serde(default)]
    pub dark_mode: bool,
    #[serde(default = "default_theme_mode")]
    pub theme_mode: String, // "system" | "light" | "dark"
    #[serde(default = "default_theme_preset")]
    pub theme_preset: String, // "linear" | "bruno" | "nordic" | "warm"
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: String, // "auto" | "direct" | "manual"
    #[serde(default)]
    pub proxy_config: ProxyConfig,
    #[serde(default)]
    pub proxy_profiles: Vec<ProxyProfile>,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
    #[serde(default = "default_split_ratio")]
    pub split_ratio: f32,
    #[serde(default)]
    pub open_tabs: Vec<String>,
    #[serde(default)]
    pub active_req_id: Option<String>,
    #[serde(default)]
    pub expanded_ids: Vec<String>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
    #[serde(default)]
    pub cookies: Vec<CookieRecord>,
    #[serde(default = "default_language")]
    pub language: String, // "zh" | "en"
    #[serde(default)]
    pub mcp_enabled: bool,
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub verify_ssl: bool,
    #[serde(default = "default_code_font_size")]
    pub code_font_size: f32,
    #[serde(default)]
    pub compact_mode: bool,
    #[serde(default)]
    pub show_kv_description: bool,
    #[serde(default)]
    pub auto_trace_header: bool,
    /// Secondary request tabs pinned directly to the request tab bar ("scripts", "docs", "example").
    /// Empty by default so the tab bar stays minimal and tucks them under "More ▾".
    #[serde(default)]
    pub pinned_req_tabs: Vec<String>,
    /// Show the Workspace switcher in the top-left titlebar.
    #[serde(default = "default_true")]
    pub show_workspace_switcher: bool,
    /// Optional subtle workspace watermark text (empty = disabled).
    #[serde(default)]
    pub watermark_text: String,
    #[serde(default)]
    pub trash: Vec<TreeNode>,
}

fn default_timeout_secs() -> u64 {
    30
}

fn default_code_font_size() -> f32 {
    12.0
}

fn default_language() -> String {
    "zh".to_string()
}

fn default_mcp_port() -> u16 {
    4524
}

fn default_theme_mode() -> String {
    "system".to_string()
}

fn default_theme_preset() -> String {
    "linear".to_string()
}

fn default_proxy_mode() -> String {
    "auto".to_string()
}

fn default_sidebar_width() -> f32 {
    276.0
}

fn default_split_ratio() -> f32 {
    0.50
}

impl Default for AppData {
    fn default() -> Self {
        let col_id = "col_starter".to_string();
        let req_id = "req_starter_get".to_string();
        let req_post_id = "req_starter_post".to_string();

        let nodes = vec![
            TreeNode {
                id: col_id.clone(),
                name: "Quick Start".to_string(),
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
                saved_example: None,
                response_notes: HashMap::new(),
                is_draft: None,
            },
            TreeNode {
                id: req_id,
                name: "Get Sample Post".to_string(),
                node_type: "request".to_string(),
                parent_id: Some(col_id.clone()),
                method: Some("GET".to_string()),
                url: Some("{{baseUrl}}/posts/1".to_string()),
                headers: vec![KVItem {
                    id: "h_accept".to_string(),
                    key: "Accept".to_string(),
                    value: "application/json".to_string(),
                    enabled: true,
                    description: None,
                }],
                params: vec![],
                body: None,
                body_type: Some("none".to_string()),
                form_params: vec![],
                auth: None,
                plugin_protocol: None,
                plugin_payload: None,
                pre_script: None,
                post_script: None,
                docs: Some("# Get Sample Post\n\nPress Cmd+Enter or click Send to execute via pure Rust reqwest.".to_string()),
                saved_example: None,
                response_notes: HashMap::new(),
                is_draft: None,
            },
            TreeNode {
                id: req_post_id,
                name: "Create Post (JSON)".to_string(),
                node_type: "request".to_string(),
                parent_id: Some(col_id),
                method: Some("POST".to_string()),
                url: Some("{{baseUrl}}/posts".to_string()),
                headers: vec![KVItem {
                    id: "h_ct".to_string(),
                    key: "Content-Type".to_string(),
                    value: "application/json".to_string(),
                    enabled: true,
                    description: None,
                }],
                params: vec![],
                body: Some("{\n  \"title\": \"WePost GPUI\",\n  \"body\": \"Pure Rust GPU-accelerated API Client\",\n  \"userId\": 1\n}".to_string()),
                body_type: Some("json".to_string()),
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
            },
        ];

        let mut local_vars = HashMap::new();
        local_vars.insert(
            "baseUrl".to_string(),
            "https://jsonplaceholder.typicode.com".to_string(),
        );

        let envs = vec![
            EnvConfig {
                id: "env-none".to_string(),
                name: "No Environment".to_string(),
                vars: HashMap::new(),
            },
            EnvConfig {
                id: "env-local".to_string(),
                name: "Default".to_string(),
                vars: local_vars,
            },
        ];

        let ws = WorkspaceRecord {
            id: "ws_default".to_string(),
            name: "默认空间".to_string(),
            disk_path: None,
            nodes,
            envs,
            active_env_id: "env-local".to_string(),
            shared_field_notes: HashMap::new(),
        };

        Self {
            workspaces: vec![ws],
            active_workspace_id: "ws_default".to_string(),
            dark_mode: false,
            theme_mode: "system".to_string(),
            theme_preset: "linear".to_string(),
            proxy_mode: "auto".to_string(),
            proxy_config: ProxyConfig::default(),
            proxy_profiles: Vec::new(),
            sidebar_width: 276.0,
            split_ratio: 0.50,
            open_tabs: Vec::new(),
            active_req_id: None,
            expanded_ids: Vec::new(),
            history: Vec::new(),
            cookies: Vec::new(),
            language: "zh".to_string(),
            mcp_enabled: false,
            mcp_port: 4524,
            timeout_secs: 30,
            verify_ssl: false,
            code_font_size: 12.0,
            compact_mode: false,
            show_kv_description: false,
            auto_trace_header: false,
            pinned_req_tabs: Vec::new(),
            show_workspace_switcher: true,
            watermark_text: String::new(),
            trash: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RequestTimeline {
    pub prepare_ms: u64,
    pub dns_ms: Option<u64>,
    pub ttfb_ms: u64,
    pub download_ms: u64,
    pub total_ms: u64,
    pub http_version: String,
    pub remote_addr: Option<String>,
    pub proxy_used: String,
    pub tls: bool,
    pub final_url: String,
    pub redirected: bool,
    pub request_method: String,
    pub request_url: String,
    pub request_headers: Vec<(String, String)>,
    pub request_body_preview: Option<String>,
    pub request_body_bytes: usize,
    pub response_headers_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct HttpResponseData {
    pub status: u16,
    pub status_text: String,
    pub duration_ms: u64,
    pub size_bytes: usize,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub formatted_body: String,
    pub content_type: String,
    pub final_url: String,
    pub timeline: Option<RequestTimeline>,
    pub cached_pretty_lines: std::sync::Arc<Vec<String>>,
    pub cached_raw_lines: std::sync::Arc<Vec<String>>,
    pub cached_json: Option<std::sync::Arc<serde_json::Value>>,
    pub leak_warnings: Vec<&'static str>,
}

impl HttpResponseData {
    pub fn with_caches(mut self) -> Self {
        self.cached_pretty_lines =
            std::sync::Arc::new(self.formatted_body.lines().map(str::to_string).collect());
        self.cached_raw_lines =
            std::sync::Arc::new(self.body.lines().map(str::to_string).collect());
        self.cached_json = serde_json::from_str::<serde_json::Value>(self.body.trim())
            .ok()
            .map(std::sync::Arc::new);
        self.leak_warnings = crate::security::audit_response_leaks(&self.body);
        self
    }
}

#[derive(Debug, Clone)]
pub enum ResponseState {
    Idle,
    Loading,
    Success(Box<HttpResponseData>),
    Error(String),
}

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

fn default_mermaid_flow_speed() -> f32 {
    1.0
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
    #[serde(default)]
    pub oauth2_pkce_verifier: Option<String>,
    #[serde(default)]
    pub oauth2_pkce_challenge: Option<String>,
    #[serde(default)]
    pub aws_access_key: Option<String>,
    #[serde(default)]
    pub aws_secret_key: Option<String>,
    #[serde(default)]
    pub aws_session_token: Option<String>,
    #[serde(default)]
    pub aws_region: Option<String>,
    #[serde(default)]
    pub aws_service: Option<String>,
    /// Custom prefix for Bearer auth (defaults to `"Bearer"`, e.g. `"Token"` or `"JWT"`).
    #[serde(default)]
    pub bearer_prefix: Option<String>,
    /// HTTP Digest Auth challenge parameters (RFC 7616).
    #[serde(default)]
    pub digest_realm: Option<String>,
    #[serde(default)]
    pub digest_nonce: Option<String>,
    #[serde(default)]
    pub digest_qop: Option<String>,
    #[serde(default)]
    pub digest_algorithm: Option<String>,
    /// Hawk Auth parameters.
    #[serde(default)]
    pub hawk_id: Option<String>,
    #[serde(default)]
    pub hawk_key: Option<String>,
    #[serde(default)]
    pub hawk_algorithm: Option<String>,
}

/// Per-request network override & redirect policy (#007, #014).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RequestNetworkOptions {
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub verify_ssl: Option<bool>,
    /// `"auto"` | `"http1"` | `"http2"`
    #[serde(default)]
    pub http_version: Option<String>,
    #[serde(default)]
    pub follow_redirects: Option<bool>,
    #[serde(default)]
    pub max_redirects: Option<u32>,
    #[serde(default)]
    pub strip_auth_on_cross_origin_redirect: Option<bool>,
    /// `"auto"` | `"ipv4"` | `"ipv6"`
    #[serde(default)]
    pub ip_preference: Option<String>,
    /// Optional custom `(hostname, ip)` DNS overrides.
    #[serde(default)]
    pub custom_hosts: Vec<(String, String)>,
}

impl Default for RequestNetworkOptions {
    fn default() -> Self {
        Self {
            timeout_secs: None,
            verify_ssl: None,
            http_version: Some("auto".to_string()),
            follow_redirects: Some(true),
            max_redirects: Some(10),
            strip_auth_on_cross_origin_redirect: Some(true),
            ip_preference: Some("auto".to_string()),
            custom_hosts: Vec::new(),
        }
    }
}

/// Single HTTP redirect hop recorded in `RequestTimeline` (#007).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedirectHop {
    pub status: u16,
    pub location: String,
    pub duration_ms: u64,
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
    pub fn new_collection(id: String, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            node_type: "collection".to_string(),
            parent_id: None,
            method: None,
            url: None,
            headers: Vec::new(),
            params: Vec::new(),
            body: None,
            body_type: None,
            form_params: Vec::new(),
            auth: None,
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: None,
            post_script: None,
            docs: None,
            saved_example: None,
            response_notes: HashMap::new(),
            is_draft: None,
        }
    }

    pub fn new_folder(id: String, name: impl Into<String>, parent_id: Option<String>) -> Self {
        Self {
            id,
            name: name.into(),
            node_type: "folder".to_string(),
            parent_id,
            method: None,
            url: None,
            headers: Vec::new(),
            params: Vec::new(),
            body: None,
            body_type: None,
            form_params: Vec::new(),
            auth: None,
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: None,
            post_script: None,
            docs: None,
            saved_example: None,
            response_notes: HashMap::new(),
            is_draft: None,
        }
    }

    pub fn new_request(id: String, name: impl Into<String>, parent_id: Option<String>) -> Self {
        Self {
            id,
            name: name.into(),
            node_type: "request".to_string(),
            parent_id,
            method: Some("GET".to_string()),
            url: Some(String::new()),
            headers: Vec::new(),
            params: Vec::new(),
            body: None,
            body_type: Some("none".to_string()),
            form_params: Vec::new(),
            auth: None,
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: None,
            post_script: None,
            docs: None,
            saved_example: None,
            response_notes: HashMap::new(),
            is_draft: None,
        }
    }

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

impl WorkspaceRecord {
    /// Builds an O(1) lookup map from node ID to index inside `self.nodes`.
    pub fn node_index_map(&self) -> HashMap<&str, usize> {
        self.nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect()
    }

    /// Returns true if moving `dragged_id` under `target_parent_id` would create a cycle.
    pub fn would_create_cycle(&self, dragged_id: &str, target_parent_id: Option<&str>) -> bool {
        let index = self.node_index_map();
        let mut visited = std::collections::HashSet::new();
        let mut cur = target_parent_id;
        while let Some(pid) = cur {
            if pid == dragged_id || !visited.insert(pid) {
                return true;
            }
            cur = index
                .get(pid)
                .and_then(|&idx| self.nodes[idx].parent_id.as_deref());
        }
        false
    }

    /// O(N) BFS descendant collection (replaces O(N^2) repeated linear scans).
    pub fn collect_descendant_ids(&self, root_id: &str) -> Vec<String> {
        let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
        for n in &self.nodes {
            if let Some(pid) = n.parent_id.as_deref() {
                children.entry(pid).or_default().push(n.id.as_str());
            }
        }
        let mut result = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut queue = std::collections::VecDeque::new();
        seen.insert(root_id);
        queue.push_back(root_id);
        while let Some(curr) = queue.pop_front() {
            result.push(curr.to_string());
            if let Some(kids) = children.get(curr) {
                for &k in kids {
                    if seen.insert(k) {
                        queue.push_back(k);
                    }
                }
            }
        }
        result
    }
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
    /// Snapshot of request headers at send time (redacted) for accurate replay.
    #[serde(default)]
    pub request_headers: Vec<KVItem>,
    /// Snapshot of request body at send time (capped) for replay & comparison.
    #[serde(default)]
    pub request_body: Option<String>,
    /// Snapshot of response body at send time (capped at 64 KiB) for Response Diff.
    #[serde(default)]
    pub response_body: Option<String>,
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
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub same_site: Option<String>,
    /// Unix timestamp in seconds when this cookie expires (None = session cookie).
    #[serde(default)]
    pub expires_at: Option<i64>,
    /// RFC 6265 host-only flag: true when Set-Cookie omitted the `Domain` attribute (never sent to subdomains).
    #[serde(default)]
    pub host_only: bool,
}

/// User-authored or AI-generated watermark style plugin (cnblogs-style custom SVG template).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WatermarkPluginPreset {
    #[serde(default = "new_id")]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// SVG template supporting {{text}}, {{lines_svg}}, {{subtitle}}, {{env}}, {{date}},
    /// {{time}}, {{workspace}}, {{version}}, {{angle}}, {{opacity}}, {{tile_w}}, {{tile_h}}.
    pub svg_template: String,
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

/// Reusable saved proxy or SSH jumpbox preset (supports full CRUD in Request Proxy tab).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedProxyPreset {
    #[serde(default = "new_id")]
    pub id: String,
    pub name: String,
    /// "ssh" | "proxy"
    #[serde(default = "default_saved_preset_kind")]
    pub kind: String,
    #[serde(default = "default_proxy_scheme")]
    pub scheme: String,
    #[serde(default)]
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub port: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

fn default_saved_preset_kind() -> String {
    "ssh".to_string()
}

/// Per-request proxy override ("inherit" | "direct" | "profile" | "proxy" | "ssh" | legacy "custom").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestProxyOverride {
    #[serde(default = "default_req_proxy_mode")]
    pub mode: String,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub custom_url: Option<String>,
    // Structured HTTP/HTTPS/SOCKS5 proxy fields
    #[serde(default = "default_proxy_scheme")]
    pub proxy_scheme: String,
    #[serde(default)]
    pub proxy_host: String,
    #[serde(default = "default_req_proxy_port")]
    pub proxy_port: String,
    #[serde(default)]
    pub proxy_username: String,
    #[serde(default)]
    pub proxy_password: String,
    // Structured SSH jumpbox / whitelisted server fields
    #[serde(default)]
    pub ssh_host: String,
    #[serde(default = "default_ssh_port")]
    pub ssh_port: String,
    #[serde(default)]
    pub ssh_username: String,
    #[serde(default)]
    pub ssh_password: String,
}

fn default_req_proxy_mode() -> String {
    "inherit".to_string()
}

fn default_req_proxy_port() -> String {
    "8080".to_string()
}

fn default_ssh_port() -> String {
    "22".to_string()
}

impl Default for RequestProxyOverride {
    fn default() -> Self {
        Self {
            mode: "inherit".to_string(),
            profile_id: None,
            custom_url: None,
            proxy_scheme: "http".to_string(),
            proxy_host: String::new(),
            proxy_port: "8080".to_string(),
            proxy_username: String::new(),
            proxy_password: String::new(),
            ssh_host: String::new(),
            ssh_port: "22".to_string(),
            ssh_username: String::new(),
            ssh_password: String::new(),
        }
    }
}

impl RequestProxyOverride {
    pub fn is_overridden(&self) -> bool {
        self.mode != "inherit"
    }

    /// Parse an inline proxy URL like `http://10.0.0.1:8080`, `socks5://user:pass@127.0.0.1:1080`,
    /// or bare `10.0.0.1:8080` (defaults to `http`) into a `ProxyConfig`.
    pub fn parse_custom_url(raw: &str) -> Option<ProxyConfig> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let (scheme, rest) = if let Some((s, r)) = trimmed.split_once("://") {
            let s_low = s.to_ascii_lowercase();
            let norm = match s_low.as_str() {
                "http" | "https" | "socks5" | "socks5h" => {
                    if s_low == "socks5h" {
                        "socks5".to_string()
                    } else {
                        s_low
                    }
                }
                _ => "http".to_string(),
            };
            (norm, r)
        } else {
            ("http".to_string(), trimmed)
        };
        let rest = rest.split('/').next().unwrap_or(rest);
        let (auth_part, host_port) = match rest.rsplit_once('@') {
            Some((a, hp)) => (Some(a), hp),
            None => (None, rest),
        };
        let (username, password) = match auth_part {
            Some(a) => match a.split_once(':') {
                Some((u, p)) => (u.to_string(), p.to_string()),
                None => (a.to_string(), String::new()),
            },
            None => (String::new(), String::new()),
        };
        let (host, port) = match host_port.rsplit_once(':') {
            Some((h, p)) if !h.is_empty() && !p.is_empty() => (h.to_string(), p.to_string()),
            _ => (host_port.to_string(), "8080".to_string()),
        };
        if host.is_empty() {
            return None;
        }
        Some(ProxyConfig {
            scheme,
            host,
            port,
            username,
            password,
            no_proxy: String::new(),
        })
    }

    /// Resolve effective `(proxy_mode, ProxyConfig)` for non-SSH modes given global settings & saved profiles.
    pub fn resolve(
        &self,
        global_mode: &str,
        global_cfg: &ProxyConfig,
        profiles: &[ProxyProfile],
    ) -> (String, ProxyConfig) {
        match self.mode.as_str() {
            "direct" => ("direct".to_string(), ProxyConfig::default()),
            "profile" => {
                if let Some(pid) = self.profile_id.as_deref()
                    && let Some(p) = profiles.iter().find(|p| p.id == pid)
                {
                    return ("manual".to_string(), p.config.clone());
                }
                (global_mode.to_string(), global_cfg.clone())
            }
            "proxy" => {
                if !self.proxy_host.trim().is_empty() {
                    return (
                        "manual".to_string(),
                        ProxyConfig {
                            scheme: self.proxy_scheme.clone(),
                            host: self.proxy_host.trim().to_string(),
                            port: if self.proxy_port.trim().is_empty() {
                                "8080".to_string()
                            } else {
                                self.proxy_port.trim().to_string()
                            },
                            username: self.proxy_username.clone(),
                            password: self.proxy_password.clone(),
                            no_proxy: String::new(),
                        },
                    );
                }
                (global_mode.to_string(), global_cfg.clone())
            }
            "custom" => {
                if let Some(raw) = self.custom_url.as_deref()
                    && let Some(cfg) = Self::parse_custom_url(raw)
                {
                    return ("manual".to_string(), cfg);
                }
                (global_mode.to_string(), global_cfg.clone())
            }
            _ => (global_mode.to_string(), global_cfg.clone()),
        }
    }
}

pub const CURRENT_SCHEMA_VERSION: u32 = 2;

fn default_schema_version() -> u32 {
    1
}

/// Lightweight UI-only state persisted separately in `ui_state.json` to avoid cloning/re-encrypting
/// the full `AppData` workspace payload on every tab switch, folder toggle, or pane resize.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UiStateSnapshot {
    pub active_workspace_id: String,
    pub open_tabs: Vec<String>,
    pub active_req_id: Option<String>,
    pub expanded_ids: Vec<String>,
    pub has_saved_expanded: bool,
    pub sidebar_width: f32,
    pub split_ratio: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppData {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub workspaces: Vec<WorkspaceRecord>,
    pub active_workspace_id: String,
    #[serde(default)]
    pub dark_mode: bool,
    #[serde(default = "default_theme_mode")]
    pub theme_mode: String, // "system" | "light" | "dark"
    #[serde(default = "default_theme_preset")]
    pub theme_preset: String, // "antigravity" | "linear" | "bruno" | "nordic" | "warm"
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
    pub has_saved_expanded: bool,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
    #[serde(default)]
    pub cookies: Vec<CookieRecord>,
    #[serde(default = "default_language")]
    pub language: String, // "zh-CN" | "zh-TW" | "en" | "ja" | "ru" | "ko" (legacy "zh" supported)
    #[serde(default)]
    pub mcp_enabled: bool,
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default = "default_true")]
    pub verify_ssl: bool,
    #[serde(default = "default_code_font_size")]
    pub code_font_size: f32,
    #[serde(default)]
    pub code_word_wrap: bool,
    #[serde(default)]
    pub compact_mode: bool,
    #[serde(default)]
    pub reduce_motion: bool,
    /// Show flowing direction pulses along Mermaid flowchart edges in Docs Reading mode.
    #[serde(default = "default_true")]
    pub mermaid_flow_anim: bool,
    /// Speed multiplier for Mermaid flowchart flow animation (e.g. 0.5x / 1.0x / 1.6x / 2.4x).
    #[serde(default = "default_mermaid_flow_speed")]
    pub mermaid_flow_speed: f32,
    #[serde(default)]
    pub show_kv_description: bool,
    #[serde(default)]
    pub auto_trace_header: bool,
    /// Secondary request tabs pinned directly to the request tab bar ("scripts", "auth", "docs", "example").
    /// Defaults to `["scripts"]` so Scripts is visible while Auth/Docs/Example tuck cleanly under "More ▾".
    #[serde(default = "default_pinned_req_tabs")]
    pub pinned_req_tabs: Vec<String>,
    /// True once user has explicitly customized pinned request tabs.
    #[serde(default)]
    pub has_custom_pinned_tabs: bool,
    /// Show the Workspace switcher in the top-left titlebar.
    #[serde(default = "default_true")]
    pub show_workspace_switcher: bool,
    /// Optional subtle workspace watermark main text (supports multiline `\n`; empty = disabled in preset mode).
    #[serde(default)]
    pub watermark_text: String,
    /// Optional secondary / English artistic subtitle below main watermark.
    #[serde(default)]
    pub watermark_subtitle: String,
    /// Main watermark typography style: "editorial" | "minimal" | "serif" | "mono" | "stamp"
    #[serde(default = "default_watermark_style")]
    pub watermark_style: String,
    /// Subtitle English artistic font: "tracked_sans" | "editorial_italic" | "didone" | "editorial" | "geometric" | "tech_mono"
    #[serde(default = "default_watermark_sub_font")]
    pub watermark_sub_font: String,
    /// Show a crisp hairline divider between main watermark text and subtitle.
    #[serde(default = "default_true")]
    pub watermark_divider: bool,
    /// Watermark rotation angle in degrees: -30, -24, 0, etc.
    #[serde(default = "default_watermark_angle")]
    pub watermark_angle: i32,
    /// Watermark opacity preset: "low" | "medium" | "high"
    #[serde(default = "default_watermark_opacity")]
    pub watermark_opacity: String,
    /// Watermark tiling density: "sparse" | "medium" | "dense"
    #[serde(default = "default_watermark_density")]
    pub watermark_density: String,
    /// Watermark font size preset: "sm" | "md" | "lg"
    #[serde(default = "default_watermark_size")]
    pub watermark_size: String,
    /// Watermark rendering mode: "preset" | "custom_svg"
    #[serde(default = "default_watermark_mode")]
    pub watermark_mode: String,
    /// User-authored or AI-generated SVG style template when `watermark_mode == "custom_svg"`.
    #[serde(default)]
    pub watermark_custom_svg: String,
    /// Saved custom watermark style plugins (cnblogs-style reusable style snippets).
    #[serde(default)]
    pub watermark_plugins: Vec<WatermarkPluginPreset>,
    /// Active custom watermark plugin ID if selected.
    #[serde(default)]
    pub watermark_active_plugin_id: Option<String>,
    /// Whether watermark also overlays modals (false = workspace canvas only, keeps dialogs crisp).
    #[serde(default)]
    pub watermark_over_modals: bool,
    /// One-time guard so legacy WebKit backfill never re-runs on every launch.
    #[serde(default)]
    pub legacy_plugin_backfilled: bool,
    #[serde(default)]
    pub trash: Vec<TreeNode>,
    /// Persisted response JSON field filter options (null / "" / [] / {}).
    #[serde(default)]
    pub resp_filter_opts: crate::http_engine::JsonFilterOptions,
    /// Optional skipped release version tag (e.g. "3.1.7") for in-app updater.
    #[serde(default)]
    pub skipped_update_version: Option<String>,
    /// Resizable key-column ratio (0.18..=0.65) in Params/Headers KV tables.
    #[serde(default = "default_kv_key_ratio")]
    pub kv_key_ratio: f32,
    /// Per-request proxy overrides keyed by request node ID.
    #[serde(default)]
    pub request_proxy_overrides: HashMap<String, RequestProxyOverride>,
    /// Per-request network & redirect policy overrides (#007, #014).
    #[serde(default)]
    pub request_net_options: HashMap<String, RequestNetworkOptions>,
    /// Per-request structured Path Params (`:id` / `{id}`) (#013).
    #[serde(default)]
    pub request_path_params: HashMap<String, Vec<KVItem>>,
    /// Reusable saved SSH jumpbox / proxy presets (CRUD in Request Proxy tab).
    #[serde(default)]
    pub saved_proxy_presets: Vec<SavedProxyPreset>,
    /// Preserves unknown future JSON fields so older binaries never strip newer settings.
    #[serde(flatten, default)]
    pub extra_fields: serde_json::Map<String, serde_json::Value>,
}

fn default_kv_key_ratio() -> f32 {
    0.36
}

fn default_watermark_mode() -> String {
    "preset".to_string()
}

fn default_pinned_req_tabs() -> Vec<String> {
    vec!["scripts".to_string()]
}

fn default_watermark_style() -> String {
    "editorial".to_string()
}

fn default_watermark_sub_font() -> String {
    "tracked_sans".to_string()
}

fn default_watermark_angle() -> i32 {
    -24
}

fn default_watermark_opacity() -> String {
    "medium".to_string()
}

fn default_watermark_density() -> String {
    "medium".to_string()
}

fn default_watermark_size() -> String {
    "md".to_string()
}

fn default_timeout_secs() -> u64 {
    30
}

fn default_code_font_size() -> f32 {
    12.0
}

fn default_language() -> String {
    "zh-CN".to_string()
}

fn default_mcp_port() -> u16 {
    4524
}

fn default_theme_mode() -> String {
    "system".to_string()
}

fn default_theme_preset() -> String {
    "antigravity".to_string()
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
            schema_version: CURRENT_SCHEMA_VERSION,
            workspaces: vec![ws],
            active_workspace_id: "ws_default".to_string(),
            dark_mode: false,
            theme_mode: "system".to_string(),
            theme_preset: "antigravity".to_string(),
            proxy_mode: "auto".to_string(),
            proxy_config: ProxyConfig::default(),
            proxy_profiles: Vec::new(),
            sidebar_width: 276.0,
            split_ratio: 0.50,
            open_tabs: Vec::new(),
            active_req_id: None,
            expanded_ids: Vec::new(),
            has_saved_expanded: false,
            history: Vec::new(),
            cookies: Vec::new(),
            language: "zh-CN".to_string(),
            mcp_enabled: false,
            mcp_port: 4524,
            timeout_secs: 30,
            verify_ssl: true,
            code_font_size: 12.0,
            code_word_wrap: false,
            compact_mode: false,
            reduce_motion: false,
            mermaid_flow_anim: true,
            mermaid_flow_speed: default_mermaid_flow_speed(),
            show_kv_description: false,
            auto_trace_header: false,
            pinned_req_tabs: default_pinned_req_tabs(),
            has_custom_pinned_tabs: false,
            show_workspace_switcher: true,
            watermark_text: String::new(),
            watermark_subtitle: String::new(),
            watermark_style: default_watermark_style(),
            watermark_sub_font: default_watermark_sub_font(),
            watermark_divider: true,
            watermark_angle: default_watermark_angle(),
            watermark_opacity: default_watermark_opacity(),
            watermark_density: default_watermark_density(),
            watermark_size: default_watermark_size(),
            watermark_mode: default_watermark_mode(),
            watermark_custom_svg: String::new(),
            watermark_plugins: Vec::new(),
            watermark_active_plugin_id: None,
            watermark_over_modals: false,
            legacy_plugin_backfilled: false,
            trash: Vec::new(),
            resp_filter_opts: crate::http_engine::JsonFilterOptions::default(),
            skipped_update_version: None,
            kv_key_ratio: default_kv_key_ratio(),
            request_proxy_overrides: HashMap::new(),
            request_net_options: HashMap::new(),
            request_path_params: HashMap::new(),
            saved_proxy_presets: Vec::new(),
            extra_fields: serde_json::Map::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RequestTimeline {
    pub prepare_ms: u64,
    pub dns_ms: Option<u64>,
    pub ttfb_ms: u64,
    /// Real Time-To-First-Token (ms from request send to first AI content/reasoning token).
    pub ttft_ms: Option<u64>,
    /// Token generation duration (ms from first token to stream end).
    pub generation_ms: Option<u64>,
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
pub struct AiSseEventItem {
    pub seq: usize,
    pub elapsed_ms: u64,
    pub kind: String, // "reasoning" | "content" | "tool" | "usage" | "done" | "event"
    pub preview: String,
}

#[derive(Debug, Clone, Default)]
pub struct AiGeneratedImage {
    pub label: String,
    pub mime_type: String,
    pub bytes: Option<std::sync::Arc<Vec<u8>>>,
    pub url: Option<String>,
    pub revised_prompt: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AiStreamMetrics {
    pub provider: String,
    /// Model requested by the user in the JSON request body (if any).
    pub requested_model: Option<String>,
    /// Actual model reported by the upstream API response (if any).
    pub model: Option<String>,
    pub is_streaming: bool,
    /// Time from request send to first non-empty content or reasoning token (ms).
    pub ttft_ms: Option<u64>,
    /// Time from request send to first non-empty final answer content token (ms).
    pub ttfc_ms: Option<u64>,
    /// HTTP header TTFB for comparison with TTFT (ms).
    pub ttfb_ms: u64,
    /// Time elapsed from first token until latest token / end of stream (ms).
    pub generation_ms: u64,
    pub chunk_count: usize,
    pub token_chunks: usize,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    pub tokens_per_sec: Option<f64>,
    pub is_tps_estimated: bool,
    /// Estimated USD cost for this completion based on model pricing table (if known).
    pub estimated_cost_usd: Option<f64>,
    pub finish_reason: Option<String>,
    pub reasoning_text: String,
    pub content_text: String,
    pub tool_calls: Vec<(String, String)>,
    pub generated_images: Vec<AiGeneratedImage>,
    pub events: Vec<AiSseEventItem>,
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
    pub ai_metrics: Option<AiStreamMetrics>,
    pub raw_bytes: Option<std::sync::Arc<Vec<u8>>>,
    pub cached_pretty_lines: std::sync::Arc<Vec<String>>,
    pub cached_raw_lines: std::sync::Arc<Vec<String>>,
    pub cached_json: Option<std::sync::Arc<serde_json::Value>>,
    pub leak_warnings: Vec<&'static str>,
}

impl HttpResponseData {
    /// Returns true if the MIME type represents a binary payload that must not be lossily decoded as UTF-8.
    pub fn is_binary_content_type(content_type: &str) -> bool {
        let ct = content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if ct.is_empty() {
            return false;
        }
        if ct.starts_with("image/") && !ct.contains("svg") {
            return true;
        }
        if ct.starts_with("audio/") || ct.starts_with("video/") || ct.starts_with("font/") {
            return true;
        }
        matches!(
            ct.as_str(),
            "application/pdf"
                | "application/zip"
                | "application/x-zip-compressed"
                | "application/gzip"
                | "application/x-gzip"
                | "application/x-tar"
                | "application/x-7z-compressed"
                | "application/x-rar-compressed"
                | "application/octet-stream"
                | "application/wasm"
                | "application/protobuf"
                | "application/x-protobuf"
                | "application/grpc"
                | "application/msword"
                | "application/vnd.ms-excel"
                | "application/vnd.ms-powerpoint"
        ) || ct.starts_with("application/vnd.openxmlformats-")
    }

    /// Heuristic check for binary raw bytes when Content-Type is missing or generic.
    pub fn looks_like_binary_bytes(bytes: &[u8]) -> bool {
        let sample = &bytes[..bytes.len().min(8192)];
        if sample.is_empty() {
            return false;
        }
        if sample.contains(&0) {
            return true;
        }
        let non_text = sample
            .iter()
            .filter(|&&b| b < 0x09 || (b > 0x0d && b < 0x20))
            .count();
        non_text * 10 > sample.len() * 3
    }

    pub fn is_binary(&self) -> bool {
        self.raw_bytes.is_some()
            && (Self::is_binary_content_type(&self.content_type)
                || self
                    .raw_bytes
                    .as_deref()
                    .is_some_and(|b| Self::looks_like_binary_bytes(b)))
    }

    /// Render a classic 16-byte-per-row hex + ASCII dump for binary preview.
    pub fn format_hex_dump(bytes: &[u8], max_bytes: usize) -> String {
        let shown = bytes.len().min(max_bytes);
        let mut out = String::with_capacity(shown * 4 + 128);
        for (row_idx, chunk) in bytes[..shown].chunks(16).enumerate() {
            let offset = row_idx * 16;
            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{offset:08x}: "));
            for i in 0..16 {
                if i < chunk.len() {
                    let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{:02x} ", chunk[i]));
                } else {
                    out.push_str("   ");
                }
                if i == 7 {
                    out.push(' ');
                }
            }
            out.push_str(" |");
            for &b in chunk {
                if (0x20..=0x7e).contains(&b) {
                    out.push(b as char);
                } else {
                    out.push('.');
                }
            }
            out.push_str("|\n");
        }
        if bytes.len() > shown {
            let _ = std::fmt::Write::write_fmt(
                &mut out,
                format_args!(
                    "\n... ({} 字节已省略，共 {} 字节，点击「保存文件」可无损导出原始二进制数据)",
                    bytes.len() - shown,
                    bytes.len()
                ),
            );
        }
        out
    }

    pub fn suggested_extension(&self) -> &'static str {
        let ct = self
            .content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        match ct.as_str() {
            "image/png" => "png",
            "image/jpeg" | "image/jpg" => "jpg",
            "image/webp" => "webp",
            "image/gif" => "gif",
            "image/svg+xml" => "svg",
            "application/pdf" => "pdf",
            "application/zip" | "application/x-zip-compressed" => "zip",
            "application/gzip" | "application/x-gzip" => "gz",
            "application/json" => "json",
            "application/xml" | "text/xml" => "xml",
            "text/html" => "html",
            "text/csv" => "csv",
            "text/plain" => "txt",
            _ => "bin",
        }
    }

    /// Save the response payload losslessly to disk (`raw_bytes` if present, else UTF-8 `body`).
    pub fn save_raw_to_file(&self, path: &std::path::Path) -> Result<usize, String> {
        let data: &[u8] = match &self.raw_bytes {
            Some(bytes) => bytes.as_slice(),
            None => self.body.as_bytes(),
        };
        std::fs::write(path, data).map_err(|e| format!("保存响应文件失败: {e}"))?;
        Ok(data.len())
    }

    /// Compute compact `(start..end)` byte-offset line index over `s` (8 bytes per line, zero string copies).
    pub fn compute_line_ranges(s: &str) -> Vec<std::ops::Range<u32>> {
        let mut ranges = Vec::new();
        let bytes = s.as_bytes();
        let mut start = 0usize;
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'\n' {
                let end = if i > start && bytes[i - 1] == b'\r' {
                    i - 1
                } else {
                    i
                };
                ranges.push((start as u32)..(end as u32));
                start = i + 1;
            }
        }
        if start < bytes.len() {
            let end = if bytes.last() == Some(&b'\r') {
                bytes.len() - 1
            } else {
                bytes.len()
            };
            ranges.push((start as u32)..(end as u32));
        }
        ranges
    }

    /// Lazily parse `self.body` as JSON on demand (avoids eager 3-5x RAM amplification for large responses).
    pub fn parse_json_lazy(&self) -> Option<std::sync::Arc<serde_json::Value>> {
        if let Some(ref existing) = self.cached_json {
            return Some(std::sync::Arc::clone(existing));
        }
        if self.is_binary() {
            return None;
        }
        serde_json::from_str::<serde_json::Value>(self.body.trim())
            .ok()
            .map(std::sync::Arc::new)
    }

    pub fn with_caches(mut self) -> Self {
        // Keep eager JSON parsing capped at 256 KB so large payloads don't amplify RAM by 3-5x;
        // larger payloads use `parse_json_lazy()` on demand when entering Tree/JSONPath/Diff.
        const MAX_EAGER_JSON_BYTES: usize = 256 * 1024;
        let raw_lines =
            std::sync::Arc::new(self.body.lines().map(str::to_string).collect::<Vec<_>>());
        if self.formatted_body == self.body {
            self.cached_pretty_lines = std::sync::Arc::clone(&raw_lines);
        } else {
            self.cached_pretty_lines =
                std::sync::Arc::new(self.formatted_body.lines().map(str::to_string).collect());
        }
        self.cached_raw_lines = raw_lines;
        self.cached_json = if !self.is_binary() && self.body.len() <= MAX_EAGER_JSON_BYTES {
            serde_json::from_str::<serde_json::Value>(self.body.trim())
                .ok()
                .map(std::sync::Arc::new)
        } else {
            None
        };
        self.leak_warnings = if self.is_binary() {
            Vec::new()
        } else {
            crate::security::audit_response_leaks(&self.body)
        };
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeDropMode {
    /// Insert as a sibling immediately before `target_id` (inheriting `target.parent_id`, including `None` for root).
    Before,
    /// Nest inside folder/collection `target_id`.
    Into,
    /// Move to root (`parent_id = None`) at the beginning of the workspace list.
    RootStart,
    /// Move to root (`parent_id = None`) at the end of the workspace list.
    RootEnd,
}

/// Applies a sidebar tree node move/reorder in-place.
///
/// Returns `Some(dest_parent)` when a move occurred, or `None` if the move was a no-op or would create a cycle.
/// Non-request nodes automatically sync `node_type` between `"collection"` (top level) and `"folder"` (nested).
pub fn apply_tree_node_move(
    nodes: &mut Vec<TreeNode>,
    dragged_id: &str,
    target_id: Option<&str>,
    mode: TreeDropMode,
) -> Option<Option<String>> {
    let effective_mode = match mode {
        TreeDropMode::Into => {
            let tid = target_id?;
            if dragged_id == tid {
                return None;
            }
            let target_node = nodes.iter().find(|n| n.id == tid)?;
            if target_node.is_request() {
                TreeDropMode::Before
            } else {
                TreeDropMode::Into
            }
        }
        other => other,
    };

    let dest_parent: Option<String> = match effective_mode {
        TreeDropMode::RootStart | TreeDropMode::RootEnd => None,
        TreeDropMode::Before => {
            let tid = target_id?;
            if dragged_id == tid {
                return None;
            }
            nodes.iter().find(|n| n.id == tid)?.parent_id.clone()
        }
        TreeDropMode::Into => {
            let tid = target_id?;
            if dragged_id == tid {
                return None;
            }
            Some(tid.to_string())
        }
    };

    // Prevent moving a folder/collection into itself or one of its own descendants.
    let mut cursor = dest_parent.clone();
    let mut guard = 0usize;
    while let Some(pid) = cursor {
        if pid == dragged_id {
            return None;
        }
        guard += 1;
        if guard > 64 {
            break;
        }
        cursor = nodes
            .iter()
            .find(|n| n.id == pid)
            .and_then(|n| n.parent_id.clone());
    }

    let from_idx = nodes.iter().position(|n| n.id == dragged_id)?;
    let mut moved = nodes.remove(from_idx);
    moved.parent_id = dest_parent.clone();
    if !moved.is_request() {
        moved.node_type = if dest_parent.is_none() {
            "collection".to_string()
        } else {
            "folder".to_string()
        };
    }

    match effective_mode {
        TreeDropMode::RootStart => nodes.insert(0, moved),
        TreeDropMode::RootEnd | TreeDropMode::Into => nodes.push(moved),
        TreeDropMode::Before => {
            if let Some(tid) = target_id
                && let Some(to_idx) = nodes.iter().position(|n| n.id == tid)
            {
                nodes.insert(to_idx, moved);
            } else {
                nodes.push(moved);
            }
        }
    }

    Some(dest_parent)
}

#[cfg(test)]
mod tree_move_tests {
    use super::*;

    fn mk_col(id: &str) -> TreeNode {
        TreeNode::new_collection(id.to_string(), id)
    }

    fn mk_folder(id: &str, parent: &str) -> TreeNode {
        TreeNode::new_folder(id.to_string(), id, Some(parent.to_string()))
    }

    fn mk_req(id: &str, parent: Option<&str>) -> TreeNode {
        TreeNode::new_request(id.to_string(), id, parent.map(str::to_string))
    }

    #[test]
    fn nested_folder_moves_to_root_and_promotes_to_collection() {
        let mut nodes = vec![mk_col("c1"), mk_folder("f1", "c1"), mk_folder("f2", "f1")];
        let res = apply_tree_node_move(&mut nodes, "f2", None, TreeDropMode::RootEnd);
        assert_eq!(res, Some(None));
        let f2 = nodes.iter().find(|n| n.id == "f2").unwrap();
        assert_eq!(f2.parent_id, None);
        assert_eq!(f2.node_type, "collection");
        assert_eq!(nodes.last().unwrap().id, "f2");
    }

    #[test]
    fn folder_dropped_before_top_level_collection_becomes_top_level_sibling() {
        let mut nodes = vec![mk_col("c1"), mk_col("c2"), mk_folder("f1", "c2")];
        let res = apply_tree_node_move(&mut nodes, "f1", Some("c2"), TreeDropMode::Before);
        assert_eq!(res, Some(None));
        let ids: Vec<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, vec!["c1", "f1", "c2"]);
        let f1 = nodes.iter().find(|n| n.id == "f1").unwrap();
        assert_eq!(f1.parent_id, None);
        assert_eq!(f1.node_type, "collection");
    }

    #[test]
    fn folder_dropped_before_sibling_folder_reorders_without_nesting() {
        let mut nodes = vec![mk_col("c1"), mk_folder("f_a", "c1"), mk_folder("f_b", "c1")];
        let res = apply_tree_node_move(&mut nodes, "f_b", Some("f_a"), TreeDropMode::Before);
        assert_eq!(res, Some(Some("c1".to_string())));
        let ids: Vec<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, vec!["c1", "f_b", "f_a"]);
        assert_eq!(nodes[1].parent_id.as_deref(), Some("c1"));
        assert_eq!(nodes[1].node_type, "folder");
    }

    #[test]
    fn collection_dropped_into_folder_demotes_to_folder_and_blocks_cycles() {
        let mut nodes = vec![
            mk_col("c1"),
            mk_col("c2"),
            mk_folder("sub", "c1"),
            mk_req("r1", Some("sub")),
        ];
        // Cycle: cannot drop c1 into its own child sub
        assert_eq!(
            apply_tree_node_move(&mut nodes, "c1", Some("sub"), TreeDropMode::Into),
            None
        );
        // Valid: drop c2 into c1
        let res = apply_tree_node_move(&mut nodes, "c2", Some("c1"), TreeDropMode::Into);
        assert_eq!(res, Some(Some("c1".to_string())));
        let c2 = nodes.iter().find(|n| n.id == "c2").unwrap();
        assert_eq!(c2.parent_id.as_deref(), Some("c1"));
        assert_eq!(c2.node_type, "folder");
    }
}

//! `wepost-core` — Zero-UI core domain primitives for the WePost Cargo Workspace (#404).

use serde::{Deserialize, Serialize};

pub const WEPOST_CORE_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const WEPOST_DATA_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceSummary {
    pub workspace_id: String,
    pub name: String,
    pub request_count: usize,
    pub folder_count: usize,
    pub env_count: usize,
}

/// Unified Command Bus action enum decoupling shortcuts, menus, palette, and MCP (#414, #418).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandAction {
    SendRequest,
    CancelRequest,
    SaveRequest,
    NewRequest,
    ToggleSidebar,
    ToggleWordWrap,
    ToggleThemeMode,
    OpenSettings,
    OpenCommandPalette,
    Undo,
    Redo,
    FormatBody,
}

/// Explicit schema migration step descriptor (#416).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaMigrationStep {
    pub from_version: u32,
    pub to_version: u32,
    pub description: &'static str,
}

pub const SCHEMA_MIGRATIONS: &[SchemaMigrationStep] = &[SchemaMigrationStep {
    from_version: 1,
    to_version: 2,
    description: "Reconcile legacy dark_mode with theme_mode and enable sidecar storage",
}];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WePostError {
    Network(String),
    Timeout(u64),
    Tls(String),
    Auth(String),
    Parse(String),
    Storage(String),
    Security(String),
    Plugin(String),
    Protocol(String),
}

impl std::fmt::Display for WePostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(m) => write!(f, "NetworkError: {m}"),
            Self::Timeout(ms) => write!(f, "TimeoutError: exceeded {ms}ms"),
            Self::Tls(m) => write!(f, "TlsError: {m}"),
            Self::Auth(m) => write!(f, "AuthError: {m}"),
            Self::Parse(m) => write!(f, "ParseError: {m}"),
            Self::Storage(m) => write!(f, "StorageError: {m}"),
            Self::Security(m) => write!(f, "SecurityError: {m}"),
            Self::Plugin(m) => write!(f, "PluginError: {m}"),
            Self::Protocol(m) => write!(f, "ProtocolError: {m}"),
        }
    }
}

impl std::error::Error for WePostError {}

impl From<String> for WePostError {
    fn from(s: String) -> Self {
        Self::Protocol(s)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainError {
    NotFound(String),
    Validation(String),
    SecurityBlocked(String),
    Storage(String),
}

impl std::fmt::Display for DomainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(m) => write!(f, "NotFound: {m}"),
            Self::Validation(m) => write!(f, "Validation: {m}"),
            Self::SecurityBlocked(m) => write!(f, "SecurityBlocked: {m}"),
            Self::Storage(m) => write!(f, "Storage: {m}"),
        }
    }
}

impl std::error::Error for DomainError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_workspace_crate_builds_and_formats_errors() {
        let e = DomainError::SecurityBlocked("offline mode".into());
        assert_eq!(e.to_string(), "SecurityBlocked: offline mode");
        assert_eq!(WEPOST_DATA_SCHEMA_VERSION, 2);
    }
}

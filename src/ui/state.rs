pub const ALL_METHODS: [&str; 12] = [
    "GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS", "GQL", "WS", "SSE", "GRPC",
    "PLUGIN",
];

pub const BODY_MODES: [(&str, &str); 6] = [
    ("none", "None"),
    ("json", "JSON"),
    ("xml", "XML"),
    ("text", "Text"),
    ("form-data", "Form-Data"),
    ("urlencoded", "URLEncoded"),
];

pub const AUTH_TYPES: [(&str, &str); 7] = [
    ("inherit", "Inherit Parent"),
    ("none", "No Auth"),
    ("bearer", "Bearer Token"),
    ("basic", "Basic Auth"),
    ("apikey", "API Key"),
    ("oauth2", "OAuth 2.0"),
    ("awsv4", "AWS SigV4"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReqTab {
    Params,
    Auth,
    Headers,
    Body,
    Plugin,
    Scripts,
    Docs,
    Example,
    Proxy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RespTab {
    Body,
    Headers,
    Timeline,
    Scripts,
    Diff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiRespViewMode {
    Rendered,
    Events,
    Raw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Watermark,
    Network,
    Plugins,
    Migration,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum TabFocusGroup {
    OpenTabs,
    RequestTabs,
    ResponseTabs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupMenu {
    None,
    Method,
    Env,
    Workspace,
    TabList,
    ReqMore,
    DocsInsert,
    DocsToc,
    DocsRefPicker,
    ScriptApiPicker,
    BodyMode,
    SidebarAdd,
    PluginPicker,
    FolderPlugins,
    RespFilter,
    RespMore,
}

/// Unified layered overlay / modal / context-menu stack (#127, #479)
/// supporting Esc layer-by-layer dismissal and automatic keyboard focus restoration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverlayKind {
    Popup(PopupMenu),
    ContextMenu(&'static str),
    Modal(&'static str),
}

#[derive(Clone, Debug)]
pub struct OverlayEntry {
    pub kind: OverlayKind,
    pub return_field: Option<ActiveField>,
}

#[derive(Clone, Debug, Default)]
pub struct OverlayStack {
    entries: Vec<OverlayEntry>,
}

impl OverlayStack {
    pub fn push(&mut self, kind: OverlayKind, return_field: Option<ActiveField>) {
        // Deduplicate same overlay kind at top or anywhere in stack
        self.entries.retain(|e| e.kind != kind);
        self.entries.push(OverlayEntry { kind, return_field });
    }

    pub fn pop(&mut self) -> Option<OverlayEntry> {
        self.entries.pop()
    }

    pub fn top(&self) -> Option<&OverlayEntry> {
        self.entries.last()
    }

    pub fn contains(&self, kind: &OverlayKind) -> bool {
        self.entries.iter().any(|e| &e.kind == kind)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerTab {
    Bench,
    Runner,
    Flow,
    Mock,
    Wsdl,
    McpClient,
    AiEval,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarTab {
    Collections,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocsMode {
    Live,
    Preview,
    Edit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitFocus {
    Both,
    RequestOnly,
    ResponseOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveField {
    None,
    Search,
    RespSearch,
    ReqProxyHost,
    ReqProxyPort,
    ReqProxyUser,
    ReqProxyPass,
    ReqSshHost,
    ReqSshPort,
    ReqSshUser,
    ReqSshPass,
    ReqProxyPresetName,
    CmdPalette,
    ReqName,
    Url,
    UrlSuffix,
    Body,
    Docs,
    DocsLine(usize),
    DocsCodeLang(usize),
    DocsTableCell(usize, usize),
    DocsRefSearch,
    ScriptApiSearch,
    FolderDocs(String),
    PluginService,
    PluginMethod,
    PluginParams,
    PluginConfig(String, String),
    AuthToken,
    AuthUser,
    AuthPass,
    AuthApiKeyName,
    AuthApiKeyVal,
    AuthOAuth2Url,
    AuthOAuth2ClientId,
    AuthOAuth2ClientSecret,
    AuthOAuth2Scope,
    AuthAwsAccessKey,
    AuthAwsSecretKey,
    AuthAwsSessionToken,
    AuthAwsRegion,
    AuthAwsService,
    McpClientUrl,
    McpClientToken,
    McpClientToolArgs,
    AiEvalPrompt,
    AiEvalTargetLabel(usize),
    AiEvalTargetUrl(usize),
    AiEvalTargetKey(usize),
    AiEvalTargetModel(usize),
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
    ScriptPromptInput,
    NewWorkspaceName,
    RenameWorkspaceName,
    FlowCondition(usize),
    GqlVars,
    WsMessageInput,
    CookieDomain,
    CookieName,
    CookieValue,
    GrpcMethod,
    RespJsonPath,
    SaveRenameFolder,
    WatermarkText,
    WatermarkSubtitle,
    WatermarkCustomSvg,
    WatermarkPluginName,
}

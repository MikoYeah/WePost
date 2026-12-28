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

pub const AUTH_TYPES: [(&str, &str); 6] = [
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
    BodyMode,
    SidebarAdd,
    PluginPicker,
    RespFilter,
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
    NewWorkspaceName,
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

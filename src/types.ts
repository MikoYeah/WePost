export type Method = 'GET' | 'POST' | 'PUT' | 'DELETE' | 'PATCH' | 'WS' | 'GRPC' | 'PLUGIN';

export const HTTP_METHODS: Method[] = ['GET', 'POST', 'PUT', 'DELETE', 'PATCH', 'WS', 'GRPC'];

export interface PluginExecutorConfig {
  command: string;
  defaultCommand?: string;
  args: string[];
}

export interface PluginFieldDef {
  key: string;
  label: string;
  type: 'text' | 'number' | 'boolean' | 'json' | 'jar-list' | 'textarea';
  required?: boolean;
  default?: unknown;
  placeholder?: string;
  description?: string;
}

export interface PluginManifest {
  id: string;
  name: string;
  version: string;
  description: string;
  protocolId: string;
  protocolLabel: string;
  protocolBadge?: string;
  executor: PluginExecutorConfig;
  configFields: PluginFieldDef[];
  requestFields: PluginFieldDef[];
}

export interface InstalledPlugin {
  manifest: PluginManifest;
  enabled: boolean;
  config: Record<string, unknown>;
  pluginDir: string;
  installedAt: number;
}

export interface PluginExecutionOutput {
  ok: boolean;
  status: number;
  durationMs: number;
  headers: Record<string, string>;
  body: unknown;
  rawError?: string | null;
  stderr?: string | null;
}

export type BodyType = 'none' | 'json' | 'graphql' | 'form' | 'multipart' | 'text';

export type AuthType =
  | 'inherit'
  | 'none'
  | 'bearer'
  | 'basic'
  | 'apikey'
  | 'digest'
  | 'oauth2'
  | 'awsv4';

export type OAuth2GrantType = 'client_credentials' | 'password' | 'authorization_code';

export interface OAuth2Config {
  grantType: OAuth2GrantType;
  authUrl?: string;
  tokenUrl: string;
  clientId: string;
  clientSecret?: string;
  username?: string;
  password?: string;
  redirectUri?: string;
  scope?: string;
  usePkce?: boolean;
  headerPrefix?: string;
  accessToken?: string;
  refreshToken?: string;
  expiresAt?: number;
}

export interface AwsSigV4Config {
  accessKeyId: string;
  secretAccessKey: string;
  sessionToken?: string;
  region: string;
  service: string;
}

export interface AuthConfig {
  type: AuthType;
  token?: string;
  username?: string;
  password?: string;
  apiKeyName?: string;
  apiKeyValue?: string;
  apiKeyIn?: 'header' | 'query';
  oauth2?: OAuth2Config;
  awsv4?: AwsSigV4Config;
}

export type AssertionOperator =
  | 'eq'
  | 'neq'
  | 'gt'
  | 'gte'
  | 'lt'
  | 'lte'
  | 'contains'
  | 'notContains'
  | 'matches'
  | 'isDefined'
  | 'isUndefined'
  | 'isNumber'
  | 'isString'
  | 'isBoolean'
  | 'isArray';

export interface AssertionRule {
  id: string;
  expression: string;
  operator: AssertionOperator;
  expected: string;
  enabled: boolean;
}

export interface MtlsConfig {
  enabled: boolean;
  certPath: string;
  keyPath: string;
  caPath?: string;
  hostPattern?: string;
}

export type ProxyMode = 'direct' | 'auto' | 'custom';

export type Language = 'zh' | 'en';

export type ThemeMode = 'system' | 'light' | 'dark';

export type ColorTheme = 'graphite' | 'ocean' | 'violet' | 'emerald' | 'amber' | 'rose';

export type LogoPreset = 'sail' | 'origami' | 'bolt' | 'compass' | 'prism' | 'terminal';

export type UiFontPreset = 'system' | 'pingfang' | 'inter' | 'mono';

export type EditorFontPreset = 'sf-mono' | 'menlo' | 'jetbrains' | 'fira';

export type UiDensity = 'compact' | 'default' | 'comfortable';

export type BackgroundScope = 'window' | 'sidebar' | 'workspace' | 'response';
export type BackgroundFit = 'cover' | 'contain' | 'repeat';
export type BackgroundPosition = 'center' | 'top' | 'bottom' | 'left' | 'right';

export interface CustomBackgroundConfig {
  enabled: boolean;
  imageDataUrl: string;
  fileName?: string;
  scope: BackgroundScope;
  opacity: number;
  blur: number;
  fit: BackgroundFit;
  position?: BackgroundPosition;
}

export interface KVItem {
  id: string;
  key: string;
  value: string;
  description?: string;
  enabled: boolean;
}

export interface MultipartField {
  id: string;
  key: string;
  value: string;
  description?: string;
  kind: 'text' | 'file';
  enabled: boolean;
}

export interface StoredCookie {
  id: string;
  domain: string;
  path: string;
  name: string;
  value: string;
  expiresAt?: number;
  httpOnly?: boolean;
  secure?: boolean;
  sameSite?: 'Strict' | 'Lax' | 'None';
}

export interface SseEventItem {
  id?: string;
  event: string;
  data: string;
  retry?: number;
  receivedAtMs?: number;
}

export interface WsMessage {
  id: string;
  direction: 'sent' | 'received' | 'system';
  data: string;
  timestamp: number;
}

export interface TreeNode {
  id: string;
  name: string;
  type: 'collection' | 'folder' | 'request';
  parentId: string | null;
  method?: Method;
  url?: string;
  headers?: KVItem[];
  params?: KVItem[];
  body?: string;
  bodyType?: BodyType;
  graphqlQuery?: string;
  graphqlVariables?: string;
  grpcProto?: string;
  grpcMethod?: string;
  grpcTls?: boolean;
  pluginProtocol?: string;
  pluginPayload?: Record<string, unknown>;
  formParams?: KVItem[];
  multipartFields?: MultipartField[];
  auth?: AuthConfig;
  assertions?: AssertionRule[];
  preScript?: string;
  postScript?: string;
  docs?: string;
  filePath?: string;
  isDraft?: boolean;
}

export interface EnvConfig {
  id: string;
  name: string;
  vars: Record<string, string>;
}

export interface ScriptLogEntry {
  phase: 'pre' | 'post';
  level: 'log' | 'info' | 'warn' | 'error';
  message: string;
}

export interface TestAssertionResult {
  name: string;
  passed: boolean;
  error?: string;
}

export interface ScriptExecutionReport {
  logs: ScriptLogEntry[];
  tests: TestAssertionResult[];
  preError?: string;
  postError?: string;
  envUpdates: { key: string; value: string | null }[];
}

export interface RequestTimeline {
  prepare_ms: number;
  dns_ms?: number;
  ttfb_ms: number;
  download_ms: number;
  total_ms: number;
  http_version: string;
  remote_addr?: string;
  proxy_used: string;
  tls: boolean;
  final_url: string;
  redirected: boolean;
  request_method: string;
  request_url: string;
  request_headers: [string, string][];
  request_body_preview?: string;
  request_body_bytes: number;
  response_headers_bytes: number;
}

export interface ApiResponse {
  status: number;
  status_text: string;
  duration_ms: number;
  size_bytes: number;
  headers: [string, string][];
  body: string;
  content_type?: string;
  body_base64?: string;
  is_sse?: boolean;
  streaming?: boolean;
  redirect_cookies?: [string, string][];
  scriptReport?: ScriptExecutionReport;
  timeline?: RequestTimeline;
}

export interface RequestErrorMeta {
  url?: string;
  method?: Method;
  elapsedMs?: number;
  timeoutMs?: number;
  proxyMode?: ProxyMode;
  proxyUrl?: string;
  verifySsl?: boolean;
}

export type ResponseState = ApiResponse | { error: string; meta?: RequestErrorMeta };

export interface RunnerItemResult {
  requestId: string;
  requestName: string;
  method: Method;
  url: string;
  iteration?: number;
  rowLabel?: string;
  status: 'pending' | 'running' | 'passed' | 'failed';
  httpStatus?: number;
  durationMs?: number;
  testsPassed?: number;
  testsTotal?: number;
  error?: string;
}

export interface HistoryEntry {
  id: string;
  timestamp: number;
  requestId: string;
  requestName: string;
  method: Method;
  rawUrl: string;
  resolvedUrl: string;
  headers: KVItem[];
  params: KVItem[];
  body: string;
  bodyType?: BodyType;
  formParams?: KVItem[];
  auth?: AuthConfig;
  status?: number;
  statusText?: string;
  durationMs?: number;
  sizeBytes?: number;
  error?: string;
  response?: ApiResponse;
}

export interface WorkspaceSnapshot {
  workspacePath: string;
  workspaceName: string;
  nodes: TreeNode[];
  envs: EnvConfig[];
}

export interface WorkspaceRecord {
  id: string;
  name: string;
  diskPath: string | null;
  nodes: TreeNode[];
  envs: EnvConfig[];
  activeEnvId: string;
  expanded?: Record<string, boolean>;
  openTabs?: string[];
  activeId?: string;
}

export type SyncStatus = 'local' | 'synced' | 'saving' | 'error';

export interface UpdateCheckResult {
  currentVersion: string;
  latestVersion: string;
  hasUpdate: boolean;
  releaseName: string;
  releaseNotes: string;
  htmlUrl: string;
  publishedAt: string;
  platform: string;
  recommendedAssetName?: string;
  recommendedAssetUrl?: string;
  recommendedAssetSize?: number;
  checksumsUrl?: string;
}

export interface UpdateDownloadResult {
  savedPath: string;
  sizeBytes: number;
}

export interface BrunoImportResult {
  collectionName: string;
  nodes: TreeNode[];
  envs: EnvConfig[];
  requestCount: number;
  envCount: number;
}

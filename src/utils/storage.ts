import type {
  ColorTheme,
  CustomBackgroundConfig,
  EditorFontPreset,
  EnvConfig,
  HistoryEntry,
  Language,
  LogoPreset,
  MtlsConfig,
  ProxyMode,
  StoredCookie,
  ThemeMode,
  TreeNode,
  UiDensity,
  UiFontPreset,
  WorkspaceRecord,
} from '../types';

const STARTER_GRPC_PROTO = `syntax = "proto3";

package hello;

service HelloService {
  rpc SayHello (HelloRequest) returns (HelloResponse);
  rpc LotsOfReplies (HelloRequest) returns (stream HelloResponse);
}

message HelloRequest {
  string greeting = 1;
}

message HelloResponse {
  string reply = 1;
}
`;

export const INITIAL_NODES: TreeNode[] = [
  { id: 'c1', name: 'WePost Starter', type: 'collection', parentId: null },
  { id: 'f1', name: 'REST API', type: 'folder', parentId: 'c1' },
  {
    id: 'r1',
    name: 'Get Post & Assertions',
    type: 'request',
    parentId: 'f1',
    method: 'GET',
    url: '{{baseUrl}}/posts/1',
    headers: [{ id: 'h1', key: 'Accept', value: 'application/json', enabled: true }],
    params: [],
    body: '',
    bodyType: 'none',
    formParams: [],
    auth: { type: 'none' },
    assertions: [
      { id: 'as1', expression: 'res.status', operator: 'eq', expected: '200', enabled: true },
      { id: 'as2', expression: 'res.time', operator: 'lt', expected: '3000', enabled: true },
      { id: 'as3', expression: 'res.body.id', operator: 'eq', expected: '1', enabled: true },
    ],
    docs: '# Get Post & Assertions\n\nUses JSONPlaceholder to test native Rust HTTP requests.\n\n- Resolves `{{baseUrl}}` from the active environment\n- Includes 3 declarative assertions (check the **Assert** & **Console** tabs)\n- Click the latency pill in the response bar to open the **Timeline** waterfall',
  },
  {
    id: 'r2',
    name: 'Create Post (JSON)',
    type: 'request',
    parentId: 'f1',
    method: 'POST',
    url: '{{baseUrl}}/posts',
    headers: [{ id: 'h2', key: 'Content-Type', value: 'application/json', enabled: true }],
    params: [],
    body: JSON.stringify(
      {
        title: 'Hello WePost',
        body: 'Fast, lightweight native API debugging.',
        userId: 1,
      },
      null,
      2
    ),
    bodyType: 'json',
    formParams: [],
    auth: { type: 'none' },
    assertions: [
      { id: 'as4', expression: 'res.status', operator: 'eq', expected: '201', enabled: true },
      { id: 'as5', expression: 'res.body.id', operator: 'isDefined', expected: '', enabled: true },
    ],
    docs: '# Create Post (JSON)\n\nSends a JSON payload and validates the `201 Created` response.\n\nTry clicking **`</>`** in the URL bar to generate client code in 14 languages.',
  },
  {
    id: 'r3',
    name: 'Echo Params & Auth',
    type: 'request',
    parentId: 'f1',
    method: 'GET',
    url: 'https://postman-echo.com/get?client=wepost&version=0.7.5',
    headers: [{ id: 'h3', key: 'Accept', value: 'application/json', enabled: true }],
    params: [
      { id: 'p1', key: 'client', value: 'wepost', description: 'Client identifier', enabled: true },
      { id: 'p2', key: 'version', value: '0.7.5', description: 'App version', enabled: true },
    ],
    body: '',
    bodyType: 'none',
    formParams: [],
    auth: { type: 'bearer', token: '{{token}}' },
    assertions: [
      { id: 'as6', expression: 'res.status', operator: 'eq', expected: '200', enabled: true },
      { id: 'as7', expression: 'res.body.args.client', operator: 'eq', expected: 'wepost', enabled: true },
    ],
    docs: '# Echo Params & Auth\n\nEchoes query parameters and the injected `Authorization: Bearer {{token}}` header back for inspection.',
  },
  { id: 'f2', name: 'Modern Protocols', type: 'folder', parentId: 'c1' },
  {
    id: 'r4',
    name: 'GraphQL Countries',
    type: 'request',
    parentId: 'f2',
    method: 'POST',
    url: 'https://countries.trevorblades.com/graphql',
    headers: [{ id: 'h4', key: 'Content-Type', value: 'application/json', enabled: true }],
    params: [],
    body: '',
    bodyType: 'graphql',
    graphqlQuery: `query GetCountry($code: ID!) {
  country(code: $code) {
    code
    name
    capital
    currency
    emoji
  }
}`,
    graphqlVariables: JSON.stringify({ code: 'CN' }, null, 2),
    formParams: [],
    auth: { type: 'none' },
    assertions: [
      { id: 'as8', expression: 'res.status', operator: 'eq', expected: '200', enabled: true },
      {
        id: 'as9',
        expression: 'res.body.data.country.name',
        operator: 'isDefined',
        expected: '',
        enabled: true,
      },
    ],
    docs: '# GraphQL Countries API\n\nPublic zero-auth GraphQL endpoint.\n\n- Open the **Body** tab and click **Fetch Schema** to introspect Queries, Mutations, and Types live\n- Edit `code` in Variables (e.g. `US`, `JP`, `GB`) and press `⌘↵`',
  },
  {
    id: 'r5',
    name: 'WebSocket Echo',
    type: 'request',
    parentId: 'f2',
    method: 'WS',
    url: 'wss://ws.postman-echo.com/raw',
    headers: [],
    params: [],
    body: JSON.stringify({ event: 'ping', client: 'WePost' }, null, 2),
    bodyType: 'json',
    formParams: [],
    auth: { type: 'none' },
    docs: '# WebSocket Echo\n\nClick **Connect** to open a live WebSocket session and send/receive real-time messages.',
  },
  {
    id: 'r6',
    name: 'gRPC HelloService',
    type: 'request',
    parentId: 'f2',
    method: 'GRPC',
    url: 'grpcb.in:9001',
    grpcTls: true,
    grpcMethod: 'hello.HelloService/SayHello',
    grpcProto: STARTER_GRPC_PROTO,
    headers: [],
    params: [],
    body: JSON.stringify({ greeting: 'WePost' }, null, 2),
    bodyType: 'json',
    formParams: [],
    auth: { type: 'none' },
    docs: '# gRPC HelloService\n\nCalls the public TLS gRPC sandbox `grpcb.in:9001` (`hello.HelloService/SayHello`) over native Rust HTTP/2 with built-in Protobuf encoding & decoding.',
  },
];

export const INITIAL_ENVS: EnvConfig[] = [
  {
    id: 'env-local',
    name: 'Sandbox',
    vars: {
      baseUrl: 'https://jsonplaceholder.typicode.com',
      token: 'wepost_demo_token',
    },
  },
  {
    id: 'env-staging',
    name: 'Echo / Inspect',
    vars: {
      baseUrl: 'https://postman-echo.com',
      token: 'wepost_staging_token',
    },
  },
  { id: 'env-none', name: 'No Environment', vars: {} },
];

const KEYS = {
  NODES: 'wepost.v2.nodes',
  ENVS: 'wepost.v2.envs',
  ACTIVE_ENV: 'wepost.v2.activeEnv',
  HISTORY: 'wepost.v2.history',
  COOKIES: 'wepost.v2.cookies',
  WORKSPACE_PATH: 'wepost.v2.workspacePath',
  WORKSPACES: 'wepost.v3.workspaces',
  ACTIVE_WORKSPACE: 'wepost.v3.activeWorkspace',
  PREFS: 'wepost.v2.prefs',
} as const;

export interface UserPrefs {
  prefsVersion?: number;
  language: Language;
  themeMode: ThemeMode;
  colorTheme: ColorTheme;
  logoPreset: LogoPreset;
  uiFontFamily: UiFontPreset;
  uiFontCustom: string;
  uiFontSize: number;
  uiDensity: UiDensity;
  treeIndent: number;
  editorFontFamily: EditorFontPreset;
  editorFontSize: number;
  sidebarOpen: boolean;
  sidebarWidth: number;
  splitHorizontal: boolean;
  splitRatio: number;
  proxyMode: ProxyMode;
  customProxyUrl: string;
  noProxy: string;
  defaultWordWrap: boolean;
  showInlineTabAdd: boolean;
  showKvFooterBulk: boolean;
  timeoutMs: number;
  connectTimeoutMs: number;
  verifySsl: boolean;
  followRedirects: boolean;
  cookieJarEnabled: boolean;
  mtls: MtlsConfig;
  customBackground: CustomBackgroundConfig;
}

function detectDefaultLanguage(): Language {
  if (typeof navigator !== 'undefined' && navigator.language.toLowerCase().startsWith('zh')) {
    return 'zh';
  }
  return 'en';
}

export const DEFAULT_PREFS: UserPrefs = {
  prefsVersion: 2,
  language: detectDefaultLanguage(),
  themeMode: 'light',
  colorTheme: 'graphite',
  logoPreset: 'origami',
  uiFontFamily: 'system',
  uiFontCustom: '',
  uiFontSize: 13,
  uiDensity: 'default',
  treeIndent: 14,
  editorFontFamily: 'sf-mono',
  editorFontSize: 12.5,
  sidebarOpen: true,
  sidebarWidth: 252,
  splitHorizontal: true,
  splitRatio: 0.48,
  proxyMode: 'direct',
  customProxyUrl: 'http://127.0.0.1:7890',
  noProxy: 'localhost, 127.0.0.1, ::1, *.local',
  defaultWordWrap: true,
  showInlineTabAdd: false,
  showKvFooterBulk: false,
  timeoutMs: 30000,
  connectTimeoutMs: 5000,
  verifySsl: false,
  followRedirects: true,
  cookieJarEnabled: true,
  mtls: {
    enabled: false,
    certPath: '',
    keyPath: '',
    caPath: '',
    hostPattern: '',
  },
  customBackground: {
    enabled: false,
    imageDataUrl: '',
    fileName: '',
    scope: 'workspace',
    opacity: 0.14,
    blur: 0,
    fit: 'cover',
    position: 'center',
  },
};

function readJson<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return fallback;
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

function writeJson(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // ignore quota errors
  }
}

export const storage = {
  loadNodes: () => readJson<TreeNode[]>(KEYS.NODES, INITIAL_NODES),
  saveNodes: (nodes: TreeNode[]) => writeJson(KEYS.NODES, nodes),

  loadEnvs: () => readJson<EnvConfig[]>(KEYS.ENVS, INITIAL_ENVS),
  saveEnvs: (envs: EnvConfig[]) => writeJson(KEYS.ENVS, envs),

  loadActiveEnv: () => readJson<string>(KEYS.ACTIVE_ENV, 'env-local'),
  saveActiveEnv: (id: string) => writeJson(KEYS.ACTIVE_ENV, id),

  loadHistory: () => readJson<HistoryEntry[]>(KEYS.HISTORY, []),
  saveHistory: (entries: HistoryEntry[]) => writeJson(KEYS.HISTORY, entries.slice(0, 80)),

  loadCookies: () => readJson<StoredCookie[]>(KEYS.COOKIES, []),
  saveCookies: (cookies: StoredCookie[]) => writeJson(KEYS.COOKIES, cookies),

  loadWorkspacePath: () => readJson<string | null>(KEYS.WORKSPACE_PATH, null),
  saveWorkspacePath: (path: string | null) => writeJson(KEYS.WORKSPACE_PATH, path),

  loadWorkspaces: (): WorkspaceRecord[] => {
    const existing = readJson<WorkspaceRecord[] | null>(KEYS.WORKSPACES, null);
    if (existing && existing.length > 0) return existing;
    // Seamless migration from v2 single-workspace storage
    const legacyNodes = readJson<TreeNode[]>(KEYS.NODES, INITIAL_NODES);
    const legacyEnvs = readJson<EnvConfig[]>(KEYS.ENVS, INITIAL_ENVS);
    const legacyActiveEnv = readJson<string>(KEYS.ACTIVE_ENV, 'env-local');
    const legacyPath = readJson<string | null>(KEYS.WORKSPACE_PATH, null);
    const name = legacyPath
      ? legacyPath.split('/').filter(Boolean).pop() || 'My Workspace'
      : 'My Workspace';
    return [
      {
        id: 'ws_default',
        name,
        diskPath: legacyPath,
        nodes: legacyNodes,
        envs: legacyEnvs,
        activeEnvId: legacyActiveEnv,
      },
    ];
  },
  saveWorkspaces: (workspaces: WorkspaceRecord[]) => writeJson(KEYS.WORKSPACES, workspaces),

  loadActiveWorkspaceId: () => readJson<string>(KEYS.ACTIVE_WORKSPACE, 'ws_default'),
  saveActiveWorkspaceId: (id: string) => writeJson(KEYS.ACTIVE_WORKSPACE, id),

  loadPrefs: (): UserPrefs => {
    const raw = readJson<Partial<UserPrefs> & { dark?: boolean }>(KEYS.PREFS, {});
    const themeMode: ThemeMode =
      raw.themeMode ?? (typeof raw.dark === 'boolean' ? (raw.dark ? 'dark' : 'light') : DEFAULT_PREFS.themeMode);
    const merged: UserPrefs = {
      ...DEFAULT_PREFS,
      ...raw,
      themeMode,
    };
    // One-time upgrade of legacy 12.5px/12px typography defaults to the refined 13px/14px grid
    if ((raw.prefsVersion ?? 1) < 2) {
      merged.prefsVersion = 2;
      merged.uiFontSize = DEFAULT_PREFS.uiFontSize;
      merged.treeIndent = DEFAULT_PREFS.treeIndent;
    }
    return merged;
  },
  savePrefs: (prefs: UserPrefs) => writeJson(KEYS.PREFS, { ...prefs, prefsVersion: 2 }),
};

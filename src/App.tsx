import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { isMac } from './utils/platform';
import {
  Check,
  ChevronDown,
  Code2,
  Columns2,
  Copy,
  Edit3,
  FilePlus,
  FolderPlus,
  Moon,
  Play,
  Plus,
  Rows2,
  Settings,
  Sun,
  Terminal,
  Trash2,
  X,
} from 'lucide-react';
import type {
  ApiResponse,
  BrunoImportResult,
  ColorTheme,
  CustomBackgroundConfig,
  EditorFontPreset,
  EnvConfig,
  HistoryEntry,
  InstalledPlugin,
  KVItem,
  Language,
  LogoPreset,
  MtlsConfig,
  PluginExecutionOutput,
  ProxyMode,
  ResponseState,
  RunnerItemResult,
  ScriptExecutionReport,
  StoredCookie,
  SyncStatus,
  ThemeMode,
  TreeNode,
  UiDensity,
  UiFontPreset,
  UpdateCheckResult,
  WorkspaceRecord,
  WorkspaceSnapshot,
} from './types';
import { DEFAULT_PREFS, INITIAL_ENVS, storage } from './utils/storage';
import { I18nContext, translate, type MessageKey } from './utils/i18n';
import {
  buildFinalUrl,
  buildResolvedBody,
  buildResolvedHeaders,
  getBreadcrumbPath,
  getEffectiveBodyType,
  isDescendant,
  resolveTemplate,
  syncParamsFromUrl,
  syncUrlFromParams,
} from './utils/format';
import { generateCurlCommand, type ParsedCurl } from './utils/curl';
import { parseExternalCollectionJson } from './utils/importers';
import {
  getMatchingCookieHeader,
  mergeCookies,
  parseSetCookieHeader,
} from './utils/cookies';
import { runPostResponseScript, runPreRequestScript } from './utils/scriptRunner';
import { buildDigestAuthHeader, resolveEffectiveAuth, signAwsSigV4 } from './utils/authEngine';
import { evaluateAssertions } from './utils/assertions';
import type { RunnerDataset } from './utils/dataset';
import {
  GRAPHQL_INTROSPECTION_QUERY,
  parseIntrospectionSchema,
  type ParsedGraphqlSchema,
} from './utils/graphql';
import { Sidebar, type DropPosition } from './components/Sidebar';
import { CodeGenModal } from './components/CodeGenModal';
import { StatusBar } from './components/StatusBar';
import { WorkspaceSwitcher } from './components/WorkspaceSwitcher';
import { UrlInput } from './components/UrlInput';
import { RequestEditor, type ReqSubTab } from './components/RequestEditor';
import { ResponseViewer } from './components/ResponseViewer';
import { WebSocketWorkspace } from './components/WebSocketWorkspace';
import { GrpcWorkspace } from './components/GrpcWorkspace';
import { PluginWorkspace } from './components/PluginWorkspace';
import { BackgroundLayer } from './components/BackgroundLayer';
import { resolvePluginInheritance } from './utils/pluginInheritance';
import { UpdateModal } from './components/UpdateModal';
import { MockServerModal } from './components/MockServerModal';
import { FlowRunnerModal } from './components/FlowRunnerModal';
import { WsdlImportModal } from './components/WsdlImportModal';
import pkg from '../package.json';

const APP_VERSION = pkg.version;
const SKIPPED_UPDATE_KEY = 'wepost.v2.skippedUpdate';
import { CollectionOverview } from './components/CollectionOverview';
import { EnvModal } from './components/EnvModal';
import { CookiesModal } from './components/CookiesModal';
import { CurlImportModal } from './components/CurlImportModal';
import { CommandPalette } from './components/CommandPalette';
import { SettingsModal, type SettingsTab } from './components/SettingsModal';
import { SaveRequestModal } from './components/SaveRequestModal';
import { MethodText } from './components/MethodBadge';

export default function App() {
  const initialPrefs = useMemo(() => storage.loadPrefs(), []);

  const [language, setLanguage] = useState<Language>(initialPrefs.language);
  const [themeMode, setThemeMode] = useState<ThemeMode>(initialPrefs.themeMode);
  const [colorTheme, setColorTheme] = useState<ColorTheme>(initialPrefs.colorTheme);
  const [logoPreset, setLogoPreset] = useState<LogoPreset>(initialPrefs.logoPreset);
  const [uiFontFamily, setUiFontFamily] = useState<UiFontPreset>(initialPrefs.uiFontFamily);
  const [uiFontCustom, setUiFontCustom] = useState<string>(initialPrefs.uiFontCustom);
  const [uiFontSize, setUiFontSize] = useState<number>(initialPrefs.uiFontSize);
  const [uiDensity, setUiDensity] = useState<UiDensity>(initialPrefs.uiDensity);
  const [treeIndent, setTreeIndent] = useState<number>(initialPrefs.treeIndent);
  const [editorFontFamily, setEditorFontFamily] = useState<EditorFontPreset>(
    initialPrefs.editorFontFamily
  );
  const [systemDark, setSystemDark] = useState<boolean>(() =>
    typeof window !== 'undefined' && window.matchMedia('(prefers-color-scheme: dark)').matches
  );
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [sidebarOpen, setSidebarOpen] = useState(initialPrefs.sidebarOpen);
  const [sidebarSection, setSidebarSection] = useState<'collections' | 'history'>('collections');
  const [sidebarWidth, setSidebarWidth] = useState(initialPrefs.sidebarWidth);
  const [splitHorizontal, setSplitHorizontal] = useState(initialPrefs.splitHorizontal);
  const [splitRatio, setSplitRatio] = useState(initialPrefs.splitRatio);
  const [collapsedPane, setCollapsedPane] = useState<'none' | 'request' | 'response'>('none');
  const [proxyMode, setProxyMode] = useState<ProxyMode>(initialPrefs.proxyMode);
  const [customProxyUrl, setCustomProxyUrl] = useState<string>(initialPrefs.customProxyUrl);
  const [noProxy, setNoProxy] = useState<string>(initialPrefs.noProxy);
  const [editorFontSize, setEditorFontSize] = useState<number>(initialPrefs.editorFontSize);
  const [customBackground, setCustomBackground] = useState<CustomBackgroundConfig>(
    initialPrefs.customBackground || DEFAULT_PREFS.customBackground
  );
  const [defaultWordWrap, setDefaultWordWrap] = useState<boolean>(initialPrefs.defaultWordWrap);
  const [showInlineTabAdd, setShowInlineTabAdd] = useState<boolean>(initialPrefs.showInlineTabAdd);
  const [showKvFooterBulk, setShowKvFooterBulk] = useState<boolean>(initialPrefs.showKvFooterBulk);
  const [timeoutMs, setTimeoutMs] = useState<number>(initialPrefs.timeoutMs);
  const [connectTimeoutMs, setConnectTimeoutMs] = useState<number>(
    initialPrefs.connectTimeoutMs ?? 5000
  );
  const [verifySsl, setVerifySsl] = useState<boolean>(initialPrefs.verifySsl);
  const [followRedirects, setFollowRedirects] = useState<boolean>(initialPrefs.followRedirects);
  const [cookieJarEnabled, setCookieJarEnabled] = useState<boolean>(initialPrefs.cookieJarEnabled);
  const [mtls, setMtls] = useState<MtlsConfig>(initialPrefs.mtls);
  const [graphqlSchemas, setGraphqlSchemas] = useState<Record<string, ParsedGraphqlSchema>>({});
  const [graphqlIntrospecting, setGraphqlIntrospecting] = useState(false);

  const dark = themeMode === 'system' ? systemDark : themeMode === 'dark';

  const t = useCallback(
    (key: MessageKey, vars?: Record<string, string | number>) => translate(language, key, vars),
    [language]
  );

  const i18nValue = useMemo(() => ({ lang: language, t }), [language, t]);

  const initialWorkspaces = useMemo(() => storage.loadWorkspaces(), []);
  const initialActiveWsId = useMemo(() => {
    const saved = storage.loadActiveWorkspaceId();
    return initialWorkspaces.some((w) => w.id === saved) ? saved : initialWorkspaces[0].id;
  }, [initialWorkspaces]);
  const initialWs = useMemo(
    () => initialWorkspaces.find((w) => w.id === initialActiveWsId) || initialWorkspaces[0],
    [initialWorkspaces, initialActiveWsId]
  );

  const [workspaces, setWorkspaces] = useState<WorkspaceRecord[]>(initialWorkspaces);
  const [activeWorkspaceId, setActiveWorkspaceId] = useState<string>(initialWs.id);

  const [nodes, setNodes] = useState<TreeNode[]>(initialWs.nodes);
  const [envs, setEnvs] = useState<EnvConfig[]>(initialWs.envs);
  const [activeEnvId, setActiveEnvId] = useState<string>(initialWs.activeEnvId);
  const [history, setHistory] = useState<HistoryEntry[]>(() => storage.loadHistory());
  const [cookies, setCookies] = useState<StoredCookie[]>(() => storage.loadCookies());

  const [workspacePath, setWorkspacePath] = useState<string | null>(initialWs.diskPath);
  const [workspaceName, setWorkspaceName] = useState<string | null>(
    initialWs.diskPath ? initialWs.name : null
  );
  const [syncStatus, setSyncStatus] = useState<SyncStatus>(
    initialWs.diskPath ? 'synced' : 'local'
  );

  const [expanded, setExpanded] = useState<Record<string, boolean>>(() => {
    if (initialWs.expanded) {
      return { ...initialWs.expanded };
    }
    const initial: Record<string, boolean> = {};
    for (const n of initialWs.nodes) {
      if (n.type !== 'request') initial[n.id] = true;
    }
    return initial;
  });

  const [openTabs, setOpenTabs] = useState<string[]>(() => {
    const validIds = new Set(initialWs.nodes.map((n) => n.id));
    if (Array.isArray(initialWs.openTabs)) {
      return initialWs.openTabs.filter((id) => validIds.has(id));
    }
    const reqs = initialWs.nodes.filter((n) => n.type === 'request');
    return reqs.slice(0, 2).map((r) => r.id);
  });
  const [activeId, setActiveId] = useState<string>(() => {
    const validIds = new Set(initialWs.nodes.map((n) => n.id));
    if (initialWs.activeId && validIds.has(initialWs.activeId)) {
      return initialWs.activeId;
    }
    if (Array.isArray(initialWs.openTabs)) {
      const firstValid = initialWs.openTabs.find((id) => validIds.has(id));
      if (firstValid) return firstValid;
    }
    const reqs = initialWs.nodes.filter((n) => n.type === 'request');
    return reqs[0]?.id || '';
  });

  const [reqSubTab, setReqSubTab] = useState<ReqSubTab>('Params');
  const [envModalOpen, setEnvModalOpen] = useState(false);
  const [cookiesModalOpen, setCookiesModalOpen] = useState(false);
  const [curlModalOpen, setCurlModalOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>('general');
  const [runnerResults, setRunnerResults] = useState<RunnerItemResult[]>([]);
  const [isRunnerActive, setIsRunnerActive] = useState(false);
  const runnerAbortRef = useRef(false);

  const [contextMenu, setContextMenu] = useState<{ x: number; y: number; nodeId: string | null } | null>(null);
  const [tabContextMenu, setTabContextMenu] = useState<{ x: number; y: number; tabId: string } | null>(null);
  const [saveModalNodeId, setSaveModalNodeId] = useState<string | null>(null);
  const [codeGenNodeId, setCodeGenNodeId] = useState<string | null>(null);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const [mockModalOpen, setMockModalOpen] = useState(false);
  const [mockRunning, setMockRunning] = useState(false);
  const [flowModalOpen, setFlowModalOpen] = useState(false);
  const [wsdlModalOpen, setWsdlModalOpen] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [skippedUpdateVersion, setSkippedUpdateVersion] = useState<string>(() => {
    try {
      return localStorage.getItem(SKIPPED_UPDATE_KEY) || '';
    } catch {
      return '';
    }
  });
  const [pendingDeleteId, setPendingDeleteId] = useState<string | null>(null);
  const [pendingCloseTabs, setPendingCloseTabs] = useState<string[] | null>(null);
  const closeAfterSaveTabIdRef = useRef<string | null>(null);
  const [dirtySnapshots, setDirtySnapshots] = useState<Record<string, TreeNode>>({});
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameText, setRenameText] = useState('');
  const [editingBreadcrumb, setEditingBreadcrumb] = useState(false);
  const [breadcrumbDraft, setBreadcrumbDraft] = useState('');
  const [editingTabId, setEditingTabId] = useState<string | null>(null);
  const [tabRenameDraft, setTabRenameDraft] = useState('');
  const [draggedTabId, setDraggedTabId] = useState<string | null>(null);
  const [tabsMenuOpen, setTabsMenuOpen] = useState(false);

  const [loadingMap, setLoadingMap] = useState<Record<string, boolean>>({});
  const [responses, setResponses] = useState<Record<string, ResponseState>>({});
  const [toast, setToast] = useState<string | null>(null);

  const splitContainerRef = useRef<HTMLDivElement | null>(null);
  const tabElRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const collectionImportInputRef = useRef<HTMLInputElement | null>(null);
  const skipNextDiskSaveRef = useRef(false);

  const showToast = useCallback((msg: string) => {
    setToast(msg);
  }, []);

  const [plugins, setPlugins] = useState<InstalledPlugin[]>([]);
  const enabledPlugins = useMemo(() => plugins.filter((p) => p.enabled), [plugins]);

  const getPluginBadge = useCallback(
    (node?: Pick<TreeNode, 'method' | 'pluginProtocol'>) => {
      if (!node || node.method !== 'PLUGIN') return undefined;
      const proto = node.pluginProtocol || '';
      const found = plugins.find((p) => p.manifest.protocolId === proto);
      return found?.manifest.protocolBadge || found?.manifest.protocolLabel || proto || 'PLUG';
    },
    [plugins]
  );

  const reloadPlugins = useCallback(async () => {
    try {
      const list = await invoke<InstalledPlugin[]>('list_plugins');
      setPlugins(list);
    } catch {
      // ignore outside Tauri runtime
    }
  }, []);

  useEffect(() => {
    void reloadPlugins();
  }, [reloadPlugins]);

  const handleImportPluginFromSource = useCallback(
    async (sourcePath: string) => {
      try {
        const installed = await invoke<InstalledPlugin>('import_plugin', { sourcePath });
        await reloadPlugins();
        showToast(
          t('pluginsInstalled', {
            name: installed.manifest.name,
            version: installed.manifest.version,
          })
        );
      } catch (err) {
        showToast(`${t('pluginsImportFailed')}: ${String(err)}`);
      }
    },
    [reloadPlugins, showToast, t]
  );

  const handleImportPluginZip = useCallback(async () => {
    const picked = await invoke<string | null>('pick_plugin_zip');
    if (picked) {
      await handleImportPluginFromSource(picked);
    }
  }, [handleImportPluginFromSource]);

  const handleImportPluginFolder = useCallback(async () => {
    const picked = await invoke<string | null>('pick_workspace_folder');
    if (picked) {
      await handleImportPluginFromSource(picked);
    }
  }, [handleImportPluginFromSource]);

  const handleTogglePluginEnabled = useCallback(
    async (pluginId: string, enabled: boolean) => {
      try {
        const list = await invoke<InstalledPlugin[]>('set_plugin_enabled', {
          pluginId,
          enabled,
        });
        setPlugins(list);
        const found = list.find((p) => p.manifest.id === pluginId);
        const name = found?.manifest.name || pluginId;
        showToast(
          enabled ? t('pluginsEnabledToast', { name }) : t('pluginsDisabledToast', { name })
        );
      } catch (err) {
        showToast(String(err));
      }
    },
    [showToast, t]
  );

  const handleSavePluginConfig = useCallback(
    async (pluginId: string, config: Record<string, unknown>) => {
      try {
        const list = await invoke<InstalledPlugin[]>('update_plugin_config', {
          pluginId,
          config,
        });
        setPlugins(list);
        showToast(t('pluginsConfigSaved'));
      } catch (err) {
        showToast(String(err));
      }
    },
    [showToast, t]
  );

  const handleUninstallPlugin = useCallback(
    async (pluginId: string) => {
      try {
        const target = plugins.find((p) => p.manifest.id === pluginId);
        const list = await invoke<InstalledPlugin[]>('uninstall_plugin', { pluginId });
        setPlugins(list);
        showToast(t('pluginsUninstalled', { name: target?.manifest.name || pluginId }));
      } catch (err) {
        showToast(String(err));
      }
    },
    [plugins, showToast, t]
  );

  const handleCheckUpdate = useCallback(
    async (silent = false) => {
      if (!silent) {
        setUpdateModalOpen(true);
      }
      setCheckingUpdate(true);
      setUpdateError(null);
      try {
        const res = await invoke<UpdateCheckResult>('check_app_update', {
          proxyMode,
          proxyUrl: proxyMode === 'custom' ? customProxyUrl : null,
        });
        setUpdateInfo(res);
      } catch (err) {
        if (!silent) {
          setUpdateError(String(err));
        }
      } finally {
        setCheckingUpdate(false);
      }
    },
    [proxyMode, customProxyUrl]
  );

  // Silent background check for GitHub Releases shortly after startup
  const didAutoCheckRef = useRef(false);
  useEffect(() => {
    if (didAutoCheckRef.current) return;
    didAutoCheckRef.current = true;
    const timer = setTimeout(() => {
      void handleCheckUpdate(true);
    }, 3500);
    return () => clearTimeout(timer);
  }, [handleCheckUpdate]);

  const handleSkipUpdateVersion = useCallback((version: string) => {
    setSkippedUpdateVersion(version);
    try {
      localStorage.setItem(SKIPPED_UPDATE_KEY, version);
    } catch {
      // ignore
    }
  }, []);

  const hasVisibleUpdate = Boolean(
    updateInfo?.hasUpdate && updateInfo.latestVersion !== skippedUpdateVersion
  );

  useEffect(() => {
    if (!toast) return;
    const timer = setTimeout(() => setToast(null), 2200);
    return () => clearTimeout(timer);
  }, [toast]);

  // Smoothly keep the active browser tab visible in the horizontal tab strip
  useEffect(() => {
    if (!activeId) return;
    const raf = requestAnimationFrame(() => {
      tabElRefs.current[activeId]?.scrollIntoView({
        behavior: 'smooth',
        inline: 'nearest',
        block: 'nearest',
      });
    });
    return () => cancelAnimationFrame(raf);
  }, [activeId, openTabs.length]);

  // Listen to macOS system appearance changes
  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const handler = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener('change', handler);
    return () => mq.removeEventListener('change', handler);
  }, []);

  // Track macOS native fullscreen state with instant exit-start detection
  // (avoids traffic lights briefly overlapping the Space switcher while exiting fullscreen)
  useEffect(() => {
    let unlistenResize: (() => void) | undefined;
    let active = true;
    let fsHeight: number | null = null;

    const syncFullscreen = async () => {
      try {
        const fs = await getCurrentWindow().isFullscreen();
        if (!active) return;
        if (fs) {
          fsHeight = window.innerHeight;
          setIsFullscreen(true);
        } else {
          fsHeight = null;
          setIsFullscreen(false);
        }
      } catch {
        // outside Tauri runtime
      }
    };

    const onWindowResize = () => {
      if (fsHeight !== null && window.innerHeight < fsHeight - 4) {
        fsHeight = null;
        setIsFullscreen(false);
      }
    };

    window.addEventListener('resize', onWindowResize);
    void syncFullscreen();
    void (async () => {
      try {
        const u = await getCurrentWindow().onResized(() => {
          void syncFullscreen();
        });
        if (!active) u();
        else unlistenResize = u;
      } catch {
        // outside Tauri runtime
      }
    })();

    return () => {
      active = false;
      window.removeEventListener('resize', onWindowResize);
      unlistenResize?.();
    };
  }, []);

  // Sync dark class & editor font size on root html element
  useEffect(() => {
    document.documentElement.classList.toggle('dark', dark);
    if (colorTheme === 'graphite') {
      delete document.documentElement.dataset.colorTheme;
    } else {
      document.documentElement.dataset.colorTheme = colorTheme;
    }
  }, [dark, colorTheme]);

  useEffect(() => {
    const root = document.documentElement.style;
    const uiFontStacks: Record<UiFontPreset, string> = {
      system: '-apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", "Helvetica Neue", sans-serif',
      pingfang: '"PingFang SC", "Hiragino Sans GB", -apple-system, BlinkMacSystemFont, sans-serif',
      inter: '"Inter", -apple-system, BlinkMacSystemFont, "PingFang SC", sans-serif',
      mono: '"SF Mono", ui-monospace, Menlo, "PingFang SC", monospace',
    };
    const editorFontStacks: Record<EditorFontPreset, string> = {
      'sf-mono': '"SF Mono", ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace',
      menlo: 'Menlo, Monaco, "SF Mono", ui-monospace, monospace',
      jetbrains: '"JetBrains Mono", "SF Mono", Menlo, ui-monospace, monospace',
      fira: '"Fira Code", "SF Mono", Menlo, ui-monospace, monospace',
    };
    const customTrimmed = uiFontCustom.trim();
    const resolvedUiFont = customTrimmed
      ? `"${customTrimmed.replace(/"/g, '')}", ${uiFontStacks[uiFontFamily]}`
      : uiFontStacks[uiFontFamily];

    const densityMap: Record<
      UiDensity,
      { treeRow: number; tab: number; tabStrip: number; kvRow: number; kvPy: number }
    > = {
      compact: { treeRow: 24, tab: 24, tabStrip: 32, kvRow: 29, kvPy: 0 },
      default: { treeRow: 27, tab: 27, tabStrip: 35, kvRow: 33, kvPy: 0 },
      comfortable: { treeRow: 30, tab: 30, tabStrip: 38, kvRow: 37, kvPy: 0 },
    };
    const d = densityMap[uiDensity];

    root.setProperty('--ui-font-family', resolvedUiFont);
    root.setProperty('--ui-font-size', `${uiFontSize}px`);
    root.setProperty('--editor-font-family', editorFontStacks[editorFontFamily]);
    root.setProperty('--editor-font-size', `${editorFontSize}px`);
    root.setProperty('--tree-row-height', `${d.treeRow}px`);
    root.setProperty('--tree-indent', `${treeIndent}px`);
    root.setProperty('--tab-height', `${d.tab}px`);
    root.setProperty('--tab-strip-height', `${d.tabStrip}px`);
    root.setProperty('--kv-row-height', `${d.kvRow}px`);
    root.setProperty('--kv-row-py', `${d.kvPy}px`);
  }, [
    uiFontFamily,
    uiFontCustom,
    uiFontSize,
    uiDensity,
    treeIndent,
    editorFontFamily,
    editorFontSize,
    customBackground,
  ]);

  // Persist prefs & state to localStorage
  useEffect(() => {
    storage.savePrefs({
      language,
      themeMode,
      colorTheme,
      logoPreset,
      uiFontFamily,
      uiFontCustom,
      uiFontSize,
      uiDensity,
      treeIndent,
      editorFontFamily,
      editorFontSize,
      customBackground,
      sidebarOpen,
      sidebarWidth,
      splitHorizontal,
      splitRatio,
      proxyMode,
      customProxyUrl,
      noProxy,
      defaultWordWrap,
      showInlineTabAdd,
      showKvFooterBulk,
      timeoutMs,
      connectTimeoutMs,
      verifySsl,
      followRedirects,
      cookieJarEnabled,
      mtls,
    });
  }, [
    language,
    themeMode,
    colorTheme,
    logoPreset,
    uiFontFamily,
    uiFontCustom,
    uiFontSize,
    uiDensity,
    treeIndent,
    editorFontFamily,
    editorFontSize,
    customBackground,
    sidebarOpen,
    sidebarWidth,
    splitHorizontal,
    splitRatio,
    proxyMode,
    customProxyUrl,
    noProxy,
    defaultWordWrap,
    showInlineTabAdd,
    showKvFooterBulk,
    timeoutMs,
    connectTimeoutMs,
    verifySsl,
    followRedirects,
    cookieJarEnabled,
    mtls,
  ]);

  useEffect(() => {
    const persistedNodes = nodes.filter((n) => !n.isDraft);
    const persistedIds = new Set(persistedNodes.map((n) => n.id));
    const persistedTabs = openTabs.filter((id) => persistedIds.has(id));
    const persistedActiveId = persistedIds.has(activeId) ? activeId : persistedTabs[0] || '';
    storage.saveNodes(persistedNodes);
    storage.saveEnvs(envs);
    storage.saveActiveEnv(activeEnvId);
    storage.saveWorkspacePath(workspacePath);
    const updated = workspaces.map((ws) =>
      ws.id === activeWorkspaceId
        ? {
            ...ws,
            nodes: persistedNodes,
            envs,
            activeEnvId,
            diskPath: workspacePath,
            name: workspaceName || ws.name,
            expanded,
            openTabs: persistedTabs,
            activeId: persistedActiveId,
          }
        : ws
    );
    storage.saveWorkspaces(updated);
    storage.saveActiveWorkspaceId(activeWorkspaceId);
  }, [
    nodes,
    envs,
    activeEnvId,
    workspacePath,
    workspaceName,
    activeWorkspaceId,
    workspaces,
    expanded,
    openTabs,
    activeId,
  ]);

  const activeWorkspace = useMemo<WorkspaceRecord>(() => {
    const found = workspaces.find((w) => w.id === activeWorkspaceId) || workspaces[0];
    return {
      ...found,
      name: workspaceName || found.name,
      diskPath: workspacePath,
      nodes,
      envs,
      activeEnvId,
      expanded,
      openTabs,
      activeId,
    };
  }, [
    workspaces,
    activeWorkspaceId,
    workspaceName,
    workspacePath,
    nodes,
    envs,
    activeEnvId,
    expanded,
    openTabs,
    activeId,
  ]);

  const commitCurrentWorkspaceSnapshot = useCallback(
    (list: WorkspaceRecord[]): WorkspaceRecord[] => {
      const persistedNodes = nodes.filter((n) => !n.isDraft);
      const persistedIds = new Set(persistedNodes.map((n) => n.id));
      const persistedTabs = openTabs.filter((id) => persistedIds.has(id));
      const persistedActiveId = persistedIds.has(activeId) ? activeId : persistedTabs[0] || '';
      return list.map((ws) =>
        ws.id === activeWorkspaceId
          ? {
              ...ws,
              name: workspaceName || ws.name,
              diskPath: workspacePath,
              nodes: persistedNodes,
              envs,
              activeEnvId,
              expanded,
              openTabs: persistedTabs,
              activeId: persistedActiveId,
            }
          : ws
      );
    },
    [
      activeWorkspaceId,
      workspaceName,
      workspacePath,
      nodes,
      envs,
      activeEnvId,
      expanded,
      openTabs,
      activeId,
    ]
  );

  const activateWorkspaceRecord = useCallback((ws: WorkspaceRecord) => {
    skipNextDiskSaveRef.current = true;
    setActiveWorkspaceId(ws.id);
    setNodes(ws.nodes);
    setEnvs(ws.envs);
    setActiveEnvId(ws.activeEnvId);
    setWorkspacePath(ws.diskPath);
    setWorkspaceName(ws.diskPath ? ws.name : null);
    setSyncStatus(ws.diskPath ? 'synced' : 'local');
    if (ws.expanded) {
      setExpanded({ ...ws.expanded });
    } else {
      const nextExpanded: Record<string, boolean> = {};
      ws.nodes.forEach((n) => {
        if (n.type !== 'request') nextExpanded[n.id] = true;
      });
      setExpanded(nextExpanded);
    }
    const validIds = new Set(ws.nodes.map((n) => n.id));
    const reqs = ws.nodes.filter((n) => n.type === 'request');
    const restoredTabs = Array.isArray(ws.openTabs)
      ? ws.openTabs.filter((id) => validIds.has(id))
      : reqs.slice(0, 2).map((r) => r.id);
    setOpenTabs(restoredTabs);
    const restoredActive =
      ws.activeId && validIds.has(ws.activeId)
        ? ws.activeId
        : restoredTabs[0] || reqs[0]?.id || ws.nodes[0]?.id || '';
    setActiveId(restoredActive);
    setRunnerResults([]);
  }, []);

  const handleSelectWorkspace = useCallback(
    (id: string) => {
      if (id === activeWorkspaceId) return;
      const synced = commitCurrentWorkspaceSnapshot(workspaces);
      setWorkspaces(synced);
      const target = synced.find((w) => w.id === id);
      if (target) activateWorkspaceRecord(target);
    },
    [activeWorkspaceId, workspaces, commitCurrentWorkspaceSnapshot, activateWorkspaceRecord]
  );

  const handleCreateWorkspace = useCallback(
    (name: string) => {
      const synced = commitCurrentWorkspaceSnapshot(workspaces);
      const newWs: WorkspaceRecord = {
        id: `ws_${Date.now()}`,
        name,
        diskPath: null,
        nodes: [
          { id: `c_${Date.now()}`, name: `${name} API`, type: 'collection', parentId: null },
        ],
        envs: INITIAL_ENVS.map((e) => ({ ...e, vars: { ...e.vars } })),
        activeEnvId: 'env-local',
      };
      const nextList = [...synced, newWs];
      setWorkspaces(nextList);
      activateWorkspaceRecord(newWs);
    },
    [workspaces, commitCurrentWorkspaceSnapshot, activateWorkspaceRecord]
  );

  const handleRenameWorkspace = useCallback((id: string, name: string) => {
    setWorkspaces((prev) => prev.map((w) => (w.id === id ? { ...w, name } : w)));
  }, []);

  const handleDeleteWorkspace = useCallback(
    (id: string) => {
      if (workspaces.length <= 1) return;
      const synced = commitCurrentWorkspaceSnapshot(workspaces);
      const nextList = synced.filter((w) => w.id !== id);
      setWorkspaces(nextList);
      if (id === activeWorkspaceId && nextList[0]) {
        activateWorkspaceRecord(nextList[0]);
      }
    },
    [workspaces, activeWorkspaceId, commitCurrentWorkspaceSnapshot, activateWorkspaceRecord]
  );

  useEffect(() => {
    storage.saveHistory(history);
  }, [history]);

  useEffect(() => {
    storage.saveCookies(cookies);
  }, [cookies]);

  // Listen for live SSE streaming events from Rust backend
  useEffect(() => {
    let unlistenStart: (() => void) | undefined;
    let unlistenChunk: (() => void) | undefined;
    let active = true;

    void (async () => {
      try {
        const u1 = await listen<{
          requestId: string;
          status: number;
          statusText: string;
          headers: [string, string][];
          contentType: string;
        }>('wepost:sse-start', (event) => {
          const p = event.payload;
          setResponses((prev) => ({
            ...prev,
            [p.requestId]: {
              status: p.status,
              status_text: p.statusText,
              duration_ms: 0,
              size_bytes: 0,
              headers: p.headers,
              body: '',
              content_type: p.contentType,
              is_sse: true,
              streaming: true,
            },
          }));
        });
        const u2 = await listen<{
          requestId: string;
          chunk: string;
          elapsedMs: number;
        }>('wepost:sse-chunk', (event) => {
          const p = event.payload;
          setResponses((prev) => {
            const existing = prev[p.requestId];
            if (!existing || 'error' in existing) return prev;
            const nextBody = existing.body + p.chunk;
            return {
              ...prev,
              [p.requestId]: {
                ...existing,
                body: nextBody,
                duration_ms: p.elapsedMs,
                size_bytes: nextBody.length,
                is_sse: true,
                streaming: true,
              },
            };
          });
        });
        if (!active) {
          u1();
          u2();
        } else {
          unlistenStart = u1;
          unlistenChunk = u2;
        }
      } catch {
        // Ignore when running outside Tauri runtime
      }
    })();

    return () => {
      active = false;
      unlistenStart?.();
      unlistenChunk?.();
    };
  }, []);

  useEffect(() => {
    storage.saveWorkspacePath(workspacePath);
  }, [workspacePath]);

  // macOS-style auto-hiding overlay scrollbars: show thumb while scrolling, hide 750ms after scroll stops
  useEffect(() => {
    const timers = new WeakMap<Element, number>();
    const onScroll = (e: Event) => {
      const target = e.target;
      if (!(target instanceof Element)) return;
      target.classList.add('is-scrolling');
      const prev = timers.get(target);
      if (prev !== undefined) window.clearTimeout(prev);
      const id = window.setTimeout(() => {
        target.classList.remove('is-scrolling');
        timers.delete(target);
      }, 1400);
      timers.set(target, id);
    };
    document.addEventListener('scroll', onScroll, { capture: true, passive: true });
    return () => {
      document.removeEventListener('scroll', onScroll, { capture: true });
    };
  }, []);

  const openSettings = useCallback((initialTab: SettingsTab = 'general') => {
    setSettingsTab(initialTab);
    setSettingsOpen(true);
  }, []);

  const loadWorkspaceFromPath = useCallback(
    async (path: string, notify = false) => {
      try {
        const snapshot = await invoke<WorkspaceSnapshot>('load_workspace', { path });
        skipNextDiskSaveRef.current = true;
        setWorkspacePath(snapshot.workspacePath);
        setWorkspaceName(snapshot.workspaceName);
        if (snapshot.nodes.length > 0) {
          setNodes(snapshot.nodes);
          const validIds = new Set(snapshot.nodes.map((n) => n.id));
          setExpanded((prev) => {
            const hasOverlap = snapshot.nodes.some(
              (n) => n.type !== 'request' && Object.prototype.hasOwnProperty.call(prev, n.id)
            );
            const nextExpanded: Record<string, boolean> = {};
            snapshot.nodes.forEach((n) => {
              if (n.type !== 'request') {
                nextExpanded[n.id] = hasOverlap ? Boolean(prev[n.id]) : true;
              }
            });
            return nextExpanded;
          });
          setOpenTabs((prev) => {
            const kept = prev.filter((id) => validIds.has(id));
            if (kept.length > 0) return kept;
            const firstReq = snapshot.nodes.find((n) => n.type === 'request');
            return firstReq ? [firstReq.id] : [];
          });
          setActiveId((prev) => {
            if (prev && validIds.has(prev)) return prev;
            const firstReq = snapshot.nodes.find((n) => n.type === 'request');
            return firstReq?.id || snapshot.nodes[0]?.id || '';
          });
        }
        if (snapshot.envs.length > 0) {
          setEnvs(snapshot.envs);
          if (!snapshot.envs.some((e) => e.id === activeEnvId)) {
            setActiveEnvId(snapshot.envs[0].id);
          }
        }
        setSyncStatus('synced');
        if (notify) showToast(`Loaded “${snapshot.workspaceName}”`);
      } catch (err) {
        setSyncStatus('error');
        if (notify) showToast(`Load failed: ${String(err)}`);
      }
    },
    [activeEnvId, showToast]
  );

  useEffect(() => {
    const initialPath = storage.loadWorkspacePath();
    if (!initialPath) return;
    let cancelled = false;
    void (async () => {
      try {
        const snapshot = await invoke<WorkspaceSnapshot>('load_workspace', { path: initialPath });
        if (cancelled) return;
        skipNextDiskSaveRef.current = true;
        setWorkspacePath(snapshot.workspacePath);
        setWorkspaceName(snapshot.workspaceName);
        if (snapshot.nodes.length > 0) {
          setNodes(snapshot.nodes);
          const validIds = new Set(snapshot.nodes.map((n) => n.id));
          setExpanded((prev) => {
            const hasOverlap = snapshot.nodes.some(
              (n) => n.type !== 'request' && Object.prototype.hasOwnProperty.call(prev, n.id)
            );
            const nextExpanded: Record<string, boolean> = {};
            snapshot.nodes.forEach((n) => {
              if (n.type !== 'request') {
                nextExpanded[n.id] = hasOverlap ? Boolean(prev[n.id]) : true;
              }
            });
            return nextExpanded;
          });
          setOpenTabs((prev) => {
            const kept = prev.filter((id) => validIds.has(id));
            if (kept.length > 0) return kept;
            const firstReq = snapshot.nodes.find((n) => n.type === 'request');
            return firstReq ? [firstReq.id] : [];
          });
          setActiveId((prev) => {
            if (prev && validIds.has(prev)) return prev;
            const firstReq = snapshot.nodes.find((n) => n.type === 'request');
            return firstReq?.id || snapshot.nodes[0]?.id || '';
          });
        }
        if (snapshot.envs.length > 0) {
          setEnvs(snapshot.envs);
        }
        setSyncStatus('synced');
      } catch {
        if (!cancelled) setSyncStatus('error');
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  // Debounced auto-save to connected .wepost folder
  useEffect(() => {
    if (!workspacePath) return;
    if (skipNextDiskSaveRef.current) {
      skipNextDiskSaveRef.current = false;
      return;
    }
    const timer = setTimeout(async () => {
      setSyncStatus('saving');
      try {
        await invoke('save_workspace', {
          path: workspacePath,
          nodes: nodes.filter((n) => !n.isDraft),
          envs,
        });
        setSyncStatus('synced');
      } catch {
        setSyncStatus('error');
      }
    }, 600);
    return () => clearTimeout(timer);
  }, [workspacePath, nodes, envs]);

  const effectiveSyncStatus: SyncStatus = workspacePath ? syncStatus : 'local';

  const activeNode = useMemo(() => nodes.find((n) => n.id === activeId), [nodes, activeId]);
  const activeEnv = useMemo(
    () =>
      envs.find((e) => e.id === activeEnvId) ||
      envs[0] || { id: 'env-none', name: 'No Environment', vars: {} },
    [envs, activeEnvId]
  );
  const breadcrumbs = useMemo(
    () => (activeNode ? getBreadcrumbPath(nodes, activeNode.id) : []),
    [nodes, activeNode]
  );

  const markNodeDirtyIfSaved = useCallback((node: TreeNode) => {
    if (node.isDraft || node.type !== 'request') return;
    setDirtySnapshots((prev) => (prev[node.id] ? prev : { ...prev, [node.id]: node }));
  }, []);

  const updateActiveNode = useCallback(
    (patch: Partial<TreeNode>) => {
      setNodes((prev) =>
        prev.map((n) => {
          if (n.id !== activeId) return n;
          markNodeDirtyIfSaved(n);
          return { ...n, ...patch };
        })
      );
    },
    [activeId, markNodeDirtyIfSaved]
  );

  // Bidirectional URL <-> Params sync
  const handleUrlChange = useCallback(
    (nextUrl: string) => {
      setNodes((prev) =>
        prev.map((n) => {
          if (n.id !== activeId) return n;
          markNodeDirtyIfSaved(n);
          const nextParams = syncParamsFromUrl(nextUrl, n.params || []);
          return { ...n, url: nextUrl, params: nextParams };
        })
      );
    },
    [activeId, markNodeDirtyIfSaved]
  );

  const handleParamsChange = useCallback(
    (nextParams: KVItem[]) => {
      setNodes((prev) =>
        prev.map((n) => {
          if (n.id !== activeId) return n;
          markNodeDirtyIfSaved(n);
          const nextUrl = syncUrlFromParams(n.url || '', nextParams);
          return { ...n, params: nextParams, url: nextUrl };
        })
      );
    },
    [activeId, markNodeDirtyIfSaved]
  );

  const handlePasteCurlInActive = useCallback(
    (parsed: ParsedCurl) => {
      const nextUrl = syncUrlFromParams(parsed.url, parsed.params);
      const bodyType = parsed.body
        ? parsed.body.trim().startsWith('{') || parsed.body.trim().startsWith('[')
          ? 'json'
          : 'text'
        : 'none';
      updateActiveNode({
        method: parsed.method,
        url: nextUrl,
        params: parsed.params,
        headers: parsed.headers,
        body: parsed.body,
        bodyType,
      });
      showToast(t('toastFilledCurl'));
    },
    [updateActiveNode, showToast, t]
  );

  const handleManualSave = useCallback(async () => {
    if (activeNode?.isDraft) {
      setSaveModalNodeId(activeNode.id);
      return;
    }
    if (activeNode) {
      setDirtySnapshots((prev) => {
        if (!prev[activeNode.id]) return prev;
        const next = { ...prev };
        delete next[activeNode.id];
        return next;
      });
    }
    const persisted = nodes.filter((n) => !n.isDraft);
    storage.saveNodes(persisted);
    storage.saveEnvs(envs);
    if (workspacePath) {
      setSyncStatus('saving');
      try {
        await invoke('save_workspace', { path: workspacePath, nodes: persisted, envs });
        setSyncStatus('synced');
        showToast(t('toastSavedTo', { name: workspaceName || 'Workspace' }));
      } catch (err) {
        setSyncStatus('error');
        showToast(`Save failed: ${String(err)}`);
      }
    } else {
      showToast(t('toastSaved'));
    }
  }, [activeNode, nodes, envs, workspacePath, workspaceName, showToast, t]);

  const handleConfirmSaveDraft = useCallback(
    (nodeId: string, name: string, parentId: string | null) => {
      setNodes((prev) =>
        prev.map((n) =>
          n.id === nodeId ? { ...n, name, parentId, isDraft: false } : n
        )
      );
      if (parentId) {
        setExpanded((prev) => ({ ...prev, [parentId]: true }));
      }
      setDirtySnapshots((prev) => {
        if (!prev[nodeId]) return prev;
        const next = { ...prev };
        delete next[nodeId];
        return next;
      });
      if (closeAfterSaveTabIdRef.current === nodeId) {
        closeAfterSaveTabIdRef.current = null;
        setOpenTabs((prev) => {
          const activeIdx = prev.indexOf(activeId);
          const next = prev.filter((tId) => tId !== nodeId);
          if (activeId === nodeId) {
            setActiveId(next[Math.min(activeIdx, next.length - 1)] || '');
          }
          return next;
        });
      }
      showToast(t('toastSaved'));
    },
    [activeId, showToast, t]
  );

  const handleRevertTab = useCallback(
    (tabId: string) => {
      const snap = dirtySnapshots[tabId];
      if (!snap) return;
      setNodes((prev) => prev.map((n) => (n.id === tabId ? snap : n)));
      setDirtySnapshots((prev) => {
        const next = { ...prev };
        delete next[tabId];
        return next;
      });
      showToast(t('toastReverted'));
    },
    [dirtySnapshots, showToast, t]
  );

  const handleCreateFolderFromSaveModal = useCallback(
    (parentId: string | null, name: string): string => {
      const type = parentId === null ? 'collection' : 'folder';
      const id = `${type[0]}_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`;
      const folderNode: TreeNode = { id, name, type, parentId };
      setNodes((prev) => [...prev, folderNode]);
      if (parentId) setExpanded((prev) => ({ ...prev, [parentId]: true }));
      setExpanded((prev) => ({ ...prev, [id]: true }));
      return id;
    },
    []
  );

  const handleResetAppearance = useCallback(() => {
    setColorTheme(DEFAULT_PREFS.colorTheme);
    setLogoPreset(DEFAULT_PREFS.logoPreset);
    setUiFontFamily(DEFAULT_PREFS.uiFontFamily);
    setUiFontCustom(DEFAULT_PREFS.uiFontCustom);
    setUiFontSize(DEFAULT_PREFS.uiFontSize);
    setUiDensity(DEFAULT_PREFS.uiDensity);
    setTreeIndent(DEFAULT_PREFS.treeIndent);
    setEditorFontFamily(DEFAULT_PREFS.editorFontFamily);
    setEditorFontSize(DEFAULT_PREFS.editorFontSize);
    showToast(t('toastAppearanceReset'));
  }, [showToast, t]);

  const handleExportBackup = useCallback(() => {
    const payload = {
      version: 2,
      exportedAt: new Date().toISOString(),
      nodes: nodes.filter((n) => !n.isDraft),
      envs,
    };
    const blob = new Blob([JSON.stringify(payload, null, 2)], {
      type: 'application/json;charset=utf-8',
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `wepost-backup-${new Date().toISOString().slice(0, 10)}.json`;
    a.click();
    URL.revokeObjectURL(url);
    showToast(t('toastExportedBackup'));
  }, [nodes, envs, showToast, t]);

  const applyImportedCollection = useCallback(
    (imported: {
      collectionName: string;
      nodes: TreeNode[];
      requestCount: number;
      baseUrlVar?: string;
    }) => {
      setNodes((prev) => [...prev, ...imported.nodes]);
      const nextExpanded: Record<string, boolean> = {};
      imported.nodes.forEach((n) => {
        if (n.type !== 'request') nextExpanded[n.id] = true;
      });
      setExpanded((prev) => ({ ...prev, ...nextExpanded }));
      if (imported.baseUrlVar) {
        setEnvs((prev) =>
          prev.map((e) =>
            e.id === activeEnvId && !e.vars.baseUrl
              ? { ...e, vars: { ...e.vars, baseUrl: imported.baseUrlVar! } }
              : e
          )
        );
      }
      const firstReq = imported.nodes.find((n) => n.type === 'request');
      if (firstReq) {
        setOpenTabs((prev) => (prev.includes(firstReq.id) ? prev : [...prev, firstReq.id]));
        setActiveId(firstReq.id);
      }
      showToast(
        t('toastImportedCollection', {
          name: imported.collectionName,
          count: imported.requestCount,
        })
      );
    },
    [activeEnvId, showToast, t]
  );

  const handleImportExternalCollection = useCallback(
    (file: File) => {
      const reader = new FileReader();
      reader.onload = () => {
        const text = String(reader.result || '');
        const imported = parseExternalCollectionJson(text, file.name);
        if (!imported) {
          showToast(t('toastImportUnsupported'));
          return;
        }
        applyImportedCollection(imported);
      };
      reader.readAsText(file);
    },
    [applyImportedCollection, showToast, t]
  );

  const handleImportBrunoFolder = useCallback(async () => {
    try {
      const picked = await invoke<string | null>('pick_bruno_folder');
      if (!picked) return;
      const result = await invoke<BrunoImportResult>('import_bruno_folder', { path: picked });
      if (result.nodes.length > 0) {
        setNodes((prev) => [...prev, ...result.nodes]);
        const nextExpanded: Record<string, boolean> = {};
        result.nodes.forEach((n) => {
          if (n.type !== 'request') nextExpanded[n.id] = true;
        });
        setExpanded((prev) => ({ ...prev, ...nextExpanded }));
        const firstReq = result.nodes.find((n) => n.type === 'request');
        if (firstReq) {
          setOpenTabs((prev) => (prev.includes(firstReq.id) ? prev : [...prev, firstReq.id]));
          setActiveId(firstReq.id);
        }
      }
      if (result.envs.length > 0) {
        setEnvs((prev) => {
          const existingNames = new Set(prev.map((e) => e.name.toLowerCase()));
          const merged = [...prev];
          for (const impEnv of result.envs) {
            if (existingNames.has(impEnv.name.toLowerCase())) {
              const idx = merged.findIndex(
                (e) => e.name.toLowerCase() === impEnv.name.toLowerCase()
              );
              if (idx >= 0) {
                merged[idx] = { ...merged[idx], vars: { ...merged[idx].vars, ...impEnv.vars } };
              }
            } else {
              merged.push(impEnv);
            }
          }
          return merged;
        });
      }
      showToast(
        t('toastImportedBruno', {
          name: result.collectionName,
          count: result.requestCount,
          envs: result.envCount,
        })
      );
    } catch (err) {
      showToast(String(err));
    }
  }, [showToast, t]);

  const handleImportBackup = useCallback(
    (file: File) => {
      const reader = new FileReader();
      reader.onload = () => {
        const text = String(reader.result || '');
        // Also gracefully accept Postman / OpenAPI files dropped into Backup import
        const external = parseExternalCollectionJson(text, file.name);
        if (external) {
          setNodes((prev) => [...prev, ...external.nodes]);
          const nextExpanded: Record<string, boolean> = {};
          external.nodes.forEach((n) => {
            if (n.type !== 'request') nextExpanded[n.id] = true;
          });
          setExpanded((prev) => ({ ...prev, ...nextExpanded }));
          showToast(
            t('toastImportedCollection', {
              name: external.collectionName,
              count: external.requestCount,
            })
          );
          return;
        }
        try {
          const parsed = JSON.parse(text) as {
            nodes?: TreeNode[];
            envs?: EnvConfig[];
          };
          if (!Array.isArray(parsed.nodes)) {
            showToast(t('toastInvalidBackup'));
            return;
          }
          setNodes(parsed.nodes);
          const nextExpanded: Record<string, boolean> = {};
          parsed.nodes.forEach((n) => {
            if (n.type !== 'request') nextExpanded[n.id] = true;
          });
          setExpanded(nextExpanded);
          const firstReq = parsed.nodes.find((n) => n.type === 'request');
          if (firstReq) {
            setOpenTabs([firstReq.id]);
            setActiveId(firstReq.id);
          }
          if (Array.isArray(parsed.envs) && parsed.envs.length > 0) {
            setEnvs(parsed.envs);
            setActiveEnvId(parsed.envs[0].id);
          }
          showToast(t('toastImportedBackup'));
        } catch {
          showToast(t('toastInvalidBackup'));
        }
      };
      reader.readAsText(file);
    },
    [showToast, t]
  );

  const selectNode = useCallback(
    (id: string) => {
      const target = nodes.find((n) => n.id === id);
      if (!target) return;
      if (target.type === 'request') {
        setOpenTabs((prev) => (prev.includes(id) ? prev : [...prev, id]));
      }
      setActiveId(id);
      setEditingBreadcrumb(false);
    },
    [nodes]
  );

  const isTabMeaningfullyUnsaved = useCallback(
    (tabId: string): boolean => {
      const node = nodes.find((n) => n.id === tabId);
      if (!node) return false;
      if (!node.isDraft) {
        return Boolean(dirtySnapshots[tabId]);
      }
      // Untouched brand-new draft closes immediately without prompting
      if (node.url?.trim()) return true;
      if (node.body?.trim()) return true;
      if (node.graphqlQuery?.trim()) return true;
      if (node.docs?.trim()) return true;
      if (node.preScript?.trim() || node.postScript?.trim()) return true;
      if (node.auth && node.auth.type !== 'none' && node.auth.type !== 'inherit') return true;
      if ((node.params || []).some((p) => p.key.trim() || p.value.trim())) return true;
      if ((node.formParams || []).some((p) => p.key.trim() || p.value.trim())) return true;
      if ((node.multipartFields || []).some((f) => f.key.trim() || f.value.trim())) return true;
      if ((node.assertions || []).length > 0) return true;
      const nonDefaultHeaders = (node.headers || []).filter(
        (h) =>
          (h.key.trim() || h.value.trim()) &&
          !(h.key.trim().toLowerCase() === 'accept' && h.value.trim() === 'application/json')
      );
      if (nonDefaultHeaders.length > 0) return true;
      return false;
    },
    [nodes, dirtySnapshots]
  );

  const forceCloseTabs = useCallback(
    (idsToClose: string[], revertDirty = false) => {
      if (idsToClose.length === 0) return;
      const closeSet = new Set(idsToClose);
      setNodes((prev) =>
        prev
          .filter((n) => !(n.isDraft && closeSet.has(n.id)))
          .map((n) => (revertDirty && closeSet.has(n.id) && dirtySnapshots[n.id] ? dirtySnapshots[n.id] : n))
      );
      setDirtySnapshots((prev) => {
        const next = { ...prev };
        idsToClose.forEach((id) => delete next[id]);
        return next;
      });
      setOpenTabs((prev) => {
        const activeIdx = prev.indexOf(activeId);
        const next = prev.filter((tId) => !closeSet.has(tId));
        if (closeSet.has(activeId)) {
          const fallback = next[Math.min(activeIdx, next.length - 1)] || '';
          setActiveId(fallback);
        }
        return next;
      });
    },
    [activeId, dirtySnapshots]
  );

  const closeTabs = useCallback(
    (idsToClose: string[]) => {
      if (idsToClose.length === 0) return;
      const hasUnsaved = idsToClose.some((id) => isTabMeaningfullyUnsaved(id));
      if (hasUnsaved) {
        setPendingCloseTabs(idsToClose);
        return;
      }
      forceCloseTabs(idsToClose, false);
    },
    [isTabMeaningfullyUnsaved, forceCloseTabs]
  );

  const closeTab = useCallback(
    (id: string) => {
      closeTabs([id]);
    },
    [closeTabs]
  );

  const createDraftRequest = useCallback(() => {
    const existingDrafts = nodes.filter((n) => n.isDraft).length;
    const id = `draft_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`;
    const draftNode: TreeNode = {
      id,
      name: `${t('untitledPrefix')} ${existingDrafts + 1}`,
      type: 'request',
      parentId: null,
      isDraft: true,
      method: 'GET',
      url: '',
      headers: [{ id: `h_${Date.now()}`, key: 'Accept', value: 'application/json', enabled: true }],
      params: [],
      body: '',
      bodyType: 'none',
      formParams: [],
      auth: { type: 'none' },
      docs: '',
    };
    setNodes((prev) => [...prev, draftNode]);
    setOpenTabs((prev) => [...prev, id]);
    setActiveId(id);
  }, [nodes, t]);

  const getDefaultParentForNewRequest = useCallback((): string | null => {
    if (activeNode) {
      if (activeNode.type !== 'request') return activeNode.id;
      if (activeNode.parentId) return activeNode.parentId;
    }
    const firstFolder = nodes.find((n) => n.type === 'folder');
    if (firstFolder) return firstFolder.id;
    const firstCollection = nodes.find((n) => n.type === 'collection');
    if (firstCollection) return firstCollection.id;
    return null;
  }, [activeNode, nodes]);

  const createNode = useCallback(
    (parentId: string | null, type: 'collection' | 'folder' | 'request') => {
      const id = `${type[0]}_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`;
      const newNode: TreeNode = {
        id,
        name:
          type === 'collection'
            ? t('newCollection')
            : type === 'folder'
            ? t('newFolder')
            : t('newRequest'),
        type,
        parentId,
        ...(type === 'request'
          ? {
              method: 'GET',
              url: '{{baseUrl}}/get',
              headers: [{ id: `h_${Date.now()}`, key: 'Accept', value: 'application/json', enabled: true }],
              params: [],
              body: '',
              bodyType: 'none',
              formParams: [],
              auth: { type: 'none' },
              docs: '',
            }
          : {}),
      };
      setNodes((prev) => [...prev, newNode]);
      if (parentId) setExpanded((prev) => ({ ...prev, [parentId]: true }));
      if (type !== 'request') setExpanded((prev) => ({ ...prev, [id]: true }));
      if (type === 'request') {
        setOpenTabs((prev) => [...prev, id]);
      }
      setActiveId(id);
      setContextMenu(null);
    },
    [t]
  );

  const duplicateNode = useCallback(
    (id: string) => {
      const orig = nodes.find((n) => n.id === id);
      if (!orig || orig.type !== 'request') return;
      const newId = `r_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`;
      const copy: TreeNode = {
        ...orig,
        id: newId,
        name: `${orig.name} Copy`,
        headers: orig.headers?.map((h, i) => ({ ...h, id: `h_${Date.now()}_${i}` })),
        params: orig.params?.map((p, i) => ({ ...p, id: `p_${Date.now()}_${i}` })),
        formParams: orig.formParams?.map((f, i) => ({ ...f, id: `f_${Date.now()}_${i}` })),
        auth: orig.auth ? { ...orig.auth } : undefined,
      };
      setNodes((prev) => [...prev, copy]);
      setOpenTabs((prev) => [...prev, newId]);
      setActiveId(newId);
      setContextMenu(null);
      showToast(t('toastDuplicated'));
    },
    [nodes, showToast, t]
  );

  const deleteNode = useCallback(
    (id: string) => {
      const toDelete = new Set<string>([id]);
      let added = true;
      while (added) {
        added = false;
        nodes.forEach((n) => {
          if (n.parentId && toDelete.has(n.parentId) && !toDelete.has(n.id)) {
            toDelete.add(n.id);
            added = true;
          }
        });
      }
      const targetName = nodes.find((n) => n.id === id)?.name;
      setNodes((prev) => prev.filter((n) => !toDelete.has(n.id)));
      setOpenTabs((prev) => {
        const next = prev.filter((tId) => !toDelete.has(tId));
        if (toDelete.has(activeId)) {
          setActiveId(next[next.length - 1] || '');
        }
        return next;
      });
      setContextMenu(null);
      setPendingDeleteId(null);
      if (targetName) {
        showToast(t('toastDeleted', { name: targetName }));
      }
    },
    [nodes, activeId, showToast, t]
  );

  const adjustEditorFontSize = useCallback((delta: number) => {
    setEditorFontSize((prev) => {
      const next = Math.round((prev + delta) * 2) / 2;
      return Math.min(22, Math.max(10, next));
    });
  }, []);

  const resetEditorFontSize = useCallback(() => {
    setEditorFontSize(DEFAULT_PREFS.editorFontSize);
  }, []);

  const handleDropOnNode = useCallback(
    (draggedNodeId: string, targetId: string, position: DropPosition) => {
      if (!draggedNodeId || draggedNodeId === targetId) return;
      const dragged = nodes.find((n) => n.id === draggedNodeId);
      const target = nodes.find((n) => n.id === targetId);
      if (!dragged || !target) return;

      // Root collections only reorder relative to other root collections
      if (dragged.type === 'collection' && target.type !== 'collection') {
        return;
      }

      const isIntoContainer = position === 'inside' && target.type !== 'request';
      const newParentId = isIntoContainer ? target.id : target.parentId;

      if (newParentId === draggedNodeId || isDescendant(nodes, draggedNodeId, newParentId)) {
        return;
      }

      setNodes((prev) => {
        const moving = prev.find((n) => n.id === draggedNodeId);
        if (!moving) return prev;
        const updatedNode: TreeNode = { ...moving, parentId: newParentId };
        const withoutMoving = prev.filter((n) => n.id !== draggedNodeId);

        if (isIntoContainer) {
          return [...withoutMoving, updatedNode];
        }

        const targetIdx = withoutMoving.findIndex((n) => n.id === targetId);
        if (targetIdx === -1) return [...withoutMoving, updatedNode];
        const insertAt = position === 'before' ? targetIdx : targetIdx + 1;
        const next = [...withoutMoving];
        next.splice(insertAt, 0, updatedNode);
        return next;
      });

      if (newParentId) {
        setExpanded((prev) => ({ ...prev, [newParentId]: true }));
      }
    },
    [nodes]
  );

  const executeRequestNode = useCallback(
    async (
      targetNode: TreeNode,
      startingEnv: EnvConfig,
      startingCookies: StoredCookie[],
      overrides?: { timeoutMs?: number; proxyMode?: ProxyMode; verifySsl?: boolean }
    ): Promise<{
      response?: ApiResponse;
      error?: string;
      elapsedMs: number;
      nextEnv: EnvConfig;
      nextCookies: StoredCookie[];
      resolvedUrl: string;
    }> => {
      const startedAt = performance.now();
      const effectiveTimeoutMs = overrides?.timeoutMs ?? timeoutMs;
      const effectiveProxyMode = overrides?.proxyMode ?? proxyMode;
      const effectiveVerifySsl = overrides?.verifySsl ?? verifySsl;
      const reqId = targetNode.id;
      const method = targetNode.method || 'GET';
      const bodyType = getEffectiveBodyType(targetNode);
      const { effectiveAuth } = resolveEffectiveAuth(targetNode, nodes);

      let workingEnv: EnvConfig = { ...startingEnv, vars: { ...startingEnv.vars } };
      let workingCookies = startingCookies;

      let resolvedUrl = buildFinalUrl(
        targetNode.url || '',
        targetNode.params,
        workingEnv,
        effectiveAuth
      );
      let headersObj = buildResolvedHeaders(
        targetNode.headers,
        workingEnv,
        effectiveAuth,
        bodyType
      );
      let resolvedBody = buildResolvedBody(targetNode, workingEnv);

      const scriptReport: ScriptExecutionReport = {
        logs: [],
        tests: [],
        envUpdates: [],
      };

      // 1. Pre-Request Script
      if (targetNode.preScript?.trim()) {
        const pre = await runPreRequestScript({
          script: targetNode.preScript,
          method,
          url: resolvedUrl,
          headers: headersObj,
          body: resolvedBody,
          envVars: workingEnv.vars,
        });
        scriptReport.logs.push(...pre.logs);
        scriptReport.envUpdates.push(...pre.envUpdates);
        if (pre.error) scriptReport.preError = pre.error;

        workingEnv = { ...workingEnv, vars: pre.envVars };

        resolvedUrl = resolveTemplate(pre.url, workingEnv);
        headersObj = {};
        for (const [hk, hv] of Object.entries(pre.headers)) {
          headersObj[hk] = resolveTemplate(hv, workingEnv);
        }
        resolvedBody = pre.body !== null ? resolveTemplate(pre.body, workingEnv) : null;
      }

      // 2. Cookie Jar auto-injection
      if (cookieJarEnabled) {
        const hasCookieHdr = Object.keys(headersObj).some((k) => k.toLowerCase() === 'cookie');
        if (!hasCookieHdr) {
          const cookieStr = getMatchingCookieHeader(workingCookies, resolvedUrl);
          if (cookieStr) headersObj['Cookie'] = cookieStr;
        }
      }

      // 2.5 AWS Signature Version 4 signing (computed over final resolved URL, headers & body)
      if (effectiveAuth.type === 'awsv4' && effectiveAuth.awsv4) {
        const awsHeaders = await signAwsSigV4({
          method,
          url: resolvedUrl,
          headers: headersObj,
          body: resolvedBody,
          config: effectiveAuth.awsv4,
          env: workingEnv,
        });
        headersObj = { ...headersObj, ...awsHeaders };
      }

      // 3. Multipart payload (if bodyType === 'multipart')
      const multipartPayload =
        method !== 'GET' && bodyType === 'multipart'
          ? (targetNode.multipartFields || [])
              .filter((f) => f.enabled && f.key.trim() && (f.kind === 'text' || f.value.trim()))
              .map((f) => ({
                key: resolveTemplate(f.key.trim(), workingEnv),
                value: f.kind === 'file' ? f.value : resolveTemplate(f.value, workingEnv),
                kind: f.kind,
              }))
          : null;

      try {
        let res = await invoke<ApiResponse>('send_http_request', {
          payload: {
            requestId: reqId,
            method,
            url: resolvedUrl,
            headers: headersObj,
            body: resolvedBody,
            multipart: multipartPayload && multipartPayload.length > 0 ? multipartPayload : null,
            timeoutMs: effectiveTimeoutMs,
            connectTimeoutMs,
            proxyMode: effectiveProxyMode,
            proxyUrl: effectiveProxyMode === 'custom' ? customProxyUrl : null,
            noProxy,
            verifySsl: effectiveVerifySsl,
            followRedirects,
            clientCertPath: mtls.enabled && mtls.certPath.trim() ? mtls.certPath.trim() : null,
            clientKeyPath: mtls.enabled && mtls.keyPath.trim() ? mtls.keyPath.trim() : null,
            caCertPath: mtls.enabled && mtls.caPath?.trim() ? mtls.caPath.trim() : null,
            mtlsHostPattern: mtls.enabled && mtls.hostPattern?.trim() ? mtls.hostPattern.trim() : null,
          },
        });

        // 3.5 HTTP Digest Auth automatic 401 challenge-response retry (RFC 7616 / 2617)
        if (effectiveAuth.type === 'digest' && res.status === 401) {
          const wwwAuth = res.headers.find(([k]) => k.toLowerCase() === 'www-authenticate')?.[1];
          if (wwwAuth) {
            const digestHdr = await buildDigestAuthHeader({
              wwwAuthenticate: wwwAuth,
              method,
              url: resolvedUrl,
              username: resolveTemplate(effectiveAuth.username || '', workingEnv),
              password: resolveTemplate(effectiveAuth.password || '', workingEnv),
            });
            if (digestHdr) {
              headersObj = { ...headersObj, Authorization: digestHdr };
              res = await invoke<ApiResponse>('send_http_request', {
                payload: {
                  requestId: reqId,
                  method,
                  url: resolvedUrl,
                  headers: headersObj,
                  body: resolvedBody,
                  multipart:
                    multipartPayload && multipartPayload.length > 0 ? multipartPayload : null,
                  timeoutMs: effectiveTimeoutMs,
                  connectTimeoutMs,
                  proxyMode: effectiveProxyMode,
                  proxyUrl: effectiveProxyMode === 'custom' ? customProxyUrl : null,
                  noProxy,
                  verifySsl: effectiveVerifySsl,
                  followRedirects,
                  clientCertPath:
                    mtls.enabled && mtls.certPath.trim() ? mtls.certPath.trim() : null,
                  clientKeyPath: mtls.enabled && mtls.keyPath.trim() ? mtls.keyPath.trim() : null,
                  caCertPath: mtls.enabled && mtls.caPath?.trim() ? mtls.caPath.trim() : null,
                  mtlsHostPattern:
                    mtls.enabled && mtls.hostPattern?.trim() ? mtls.hostPattern.trim() : null,
                },
              });
            }
          }
        }

        // 4. Capture Set-Cookie headers (including intermediate 30x redirect hops) into Cookie Jar
        if (cookieJarEnabled) {
          const incoming: StoredCookie[] = [];
          if (res.redirect_cookies) {
            for (const [hopUrl, rawSetCookie] of res.redirect_cookies) {
              const parsed = parseSetCookieHeader(rawSetCookie, hopUrl);
              if (parsed) incoming.push(parsed);
            }
          }
          const cookieBaseUrl = res.timeline?.final_url || resolvedUrl;
          for (const [hk, hv] of res.headers) {
            if (hk.toLowerCase() === 'set-cookie') {
              const parsed = parseSetCookieHeader(hv, cookieBaseUrl);
              if (parsed) incoming.push(parsed);
            }
          }
          if (incoming.length > 0) {
            workingCookies = mergeCookies(workingCookies, incoming);
          }
        }

        // 4.5 Evaluate Declarative Assertions (Assert tab)
        const declarativeResults = evaluateAssertions(targetNode.assertions, res, workingEnv);
        if (declarativeResults.length > 0) {
          scriptReport.tests.push(...declarativeResults);
        }

        // 5. Post-Response Script
        if (targetNode.postScript?.trim()) {
          const post = await runPostResponseScript({
            script: targetNode.postScript,
            method,
            url: resolvedUrl,
            headers: headersObj,
            body: resolvedBody,
            response: res,
            envVars: workingEnv.vars,
          });
          scriptReport.logs.push(...post.logs);
          scriptReport.tests.push(...post.tests);
          scriptReport.envUpdates.push(...post.envUpdates);
          if (post.error) scriptReport.postError = post.error;
          workingEnv = { ...workingEnv, vars: post.envVars };
        }

        const enrichedRes: ApiResponse = {
          ...res,
          streaming: false,
          scriptReport,
        };

        return {
          response: enrichedRes,
          elapsedMs: Math.round(performance.now() - startedAt),
          nextEnv: workingEnv,
          nextCookies: workingCookies,
          resolvedUrl,
        };
      } catch (err) {
        return {
          error: String(err),
          elapsedMs: Math.round(performance.now() - startedAt),
          nextEnv: workingEnv,
          nextCookies: workingCookies,
          resolvedUrl,
        };
      }
    },
    [nodes, cookieJarEnabled, timeoutMs, connectTimeoutMs, proxyMode, customProxyUrl, noProxy, verifySsl, followRedirects, mtls]
  );

  const handleSendPlugin = useCallback(async () => {
    if (!activeNode || activeNode.type !== 'request' || activeNode.method !== 'PLUGIN') return;
    const reqId = activeNode.id;
    const protocolId = activeNode.pluginProtocol || '';
    const matchedPlugin = plugins.find((p) => p.manifest.protocolId === protocolId);
    const inherited = resolvePluginInheritance(activeNode, nodes, matchedPlugin);
    const resolvedUrl = resolveTemplate(inherited.effectiveUrl, activeEnv);
    const headersObj: Record<string, string> = {};
    for (const h of activeNode.headers || []) {
      if (h.enabled && h.key.trim()) {
        headersObj[resolveTemplate(h.key.trim(), activeEnv)] = resolveTemplate(h.value, activeEnv);
      }
    }
    const rawPayload = inherited.effectivePayload;
    const resolvedPayload: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(rawPayload)) {
      if (typeof v === 'string') {
        resolvedPayload[k] = resolveTemplate(v, activeEnv);
      } else if (Array.isArray(v)) {
        resolvedPayload[k] = v.map((item) =>
          typeof item === 'string' ? resolveTemplate(item, activeEnv) : item
        );
      } else {
        resolvedPayload[k] = v;
      }
    }
    const started = performance.now();
    setLoadingMap((prev) => ({ ...prev, [reqId]: true }));
    try {
      const out = await invoke<PluginExecutionOutput>('execute_plugin_request', {
        payload: {
          requestId: reqId,
          protocolId,
          url: resolvedUrl,
          headers: headersObj,
          timeoutMs,
          payload: resolvedPayload,
        },
      });
      if (!out.ok) {
        setResponses((prev) => ({
          ...prev,
          [reqId]: {
            error: out.rawError || 'Plugin execution failed',
            meta: {
              url: resolvedUrl,
              method: 'PLUGIN',
              elapsedMs: out.durationMs || Math.round(performance.now() - started),
              timeoutMs,
            },
          },
        }));
      } else {
        const bodyText =
          typeof out.body === 'string' ? out.body : JSON.stringify(out.body, null, 2);
        const respHeaders: [string, string][] = Object.entries(out.headers || {});
        if (!respHeaders.some(([k]) => k.toLowerCase() === 'content-type')) {
          respHeaders.push(['Content-Type', 'application/json; charset=utf-8']);
        }
        const totalMs = Math.max(1, Math.round(performance.now() - started));
        const execMs = out.durationMs > 0 ? Math.min(out.durationMs, totalMs) : totalMs;
        const prepareMs = Math.max(0, totalMs - execMs);
        const ttfbMs = Math.max(1, Math.round(execMs * 0.85));
        const downloadMs = Math.max(0, execMs - ttfbMs);
        const reqPreviewText = JSON.stringify(resolvedPayload, null, 2);
        const reqBodyBytes = new TextEncoder().encode(reqPreviewText).length;
        const respHeadersBytes = respHeaders.reduce(
          (acc, [k, v]) => acc + k.length + v.length + 4,
          0
        );
        const stderrLines = (out.stderr || '')
          .split('\n')
          .map((l) => l.trim())
          .filter(Boolean);
        const apiResp: ApiResponse = {
          status: out.status || 200,
          status_text: out.status === 200 || !out.status ? 'OK' : `HTTP ${out.status}`,
          duration_ms: totalMs,
          size_bytes: new TextEncoder().encode(bodyText).length,
          headers: respHeaders,
          body: bodyText,
          content_type: 'application/json',
          scriptReport:
            stderrLines.length > 0
              ? {
                  logs: stderrLines.map((message) => ({
                    phase: 'post' as const,
                    level: 'info' as const,
                    message,
                  })),
                  tests: [],
                  envUpdates: [],
                }
              : undefined,
          timeline: {
            prepare_ms: prepareMs,
            ttfb_ms: ttfbMs,
            download_ms: downloadMs,
            total_ms: totalMs,
            http_version: matchedPlugin?.manifest.protocolLabel || 'Plugin',
            proxy_used: matchedPlugin
              ? `${matchedPlugin.manifest.name} v${matchedPlugin.manifest.version}`
              : protocolId,
            tls: resolvedUrl.toLowerCase().startsWith('https://'),
            final_url: resolvedUrl,
            redirected: false,
            request_method: matchedPlugin?.manifest.protocolBadge || 'PLUGIN',
            request_url: resolvedUrl,
            request_headers: Object.entries(headersObj),
            request_body_preview: reqPreviewText.slice(0, 4000),
            request_body_bytes: reqBodyBytes,
            response_headers_bytes: respHeadersBytes,
          },
        };
        setResponses((prev) => ({ ...prev, [reqId]: apiResp }));
        const entry: HistoryEntry = {
          id: `hist_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`,
          timestamp: Date.now(),
          requestId: reqId,
          requestName: activeNode.name,
          method: 'PLUGIN',
          rawUrl: activeNode.url || '',
          resolvedUrl,
          headers: activeNode.headers || [],
          params: [],
          body: '',
          bodyType: 'json',
          status: apiResp.status,
          statusText: apiResp.status_text,
          durationMs: apiResp.duration_ms,
          sizeBytes: apiResp.size_bytes,
          response: apiResp,
        };
        setHistory((prev) => [entry, ...prev].slice(0, 80));
      }
    } catch (err) {
      setResponses((prev) => ({
        ...prev,
        [reqId]: {
          error: String(err),
          meta: {
            url: resolvedUrl,
            method: 'PLUGIN',
            elapsedMs: Math.round(performance.now() - started),
            timeoutMs,
          },
        },
      }));
    } finally {
      setLoadingMap((prev) => ({ ...prev, [reqId]: false }));
    }
  }, [activeNode, plugins, nodes, activeEnv, timeoutMs]);

  const handleSend = useCallback(
    async (overrides?: { timeoutMs?: number; proxyMode?: ProxyMode; verifySsl?: boolean }) => {
    if (
      !activeNode ||
      activeNode.type !== 'request' ||
      activeNode.method === 'WS' ||
      activeNode.method === 'GRPC' ||
      activeNode.method === 'PLUGIN' ||
      !activeNode.url?.trim()
    ) {
      return;
    }
    setCollapsedPane((p) => (p === 'response' ? 'none' : p));
    const reqId = activeNode.id;
    const method = activeNode.method || 'GET';
    const bodyType = getEffectiveBodyType(activeNode);
    const effectiveTimeoutMs = overrides?.timeoutMs ?? timeoutMs;
    const effectiveProxyMode = overrides?.proxyMode ?? proxyMode;
    const effectiveVerifySsl = overrides?.verifySsl ?? verifySsl;

    setLoadingMap((prev) => ({ ...prev, [reqId]: true }));
    try {
      const outcome = await executeRequestNode(activeNode, activeEnv, cookies, overrides);

      if (activeEnv.id !== 'env-none') {
        setEnvs((prev) =>
          prev.map((env) => (env.id === activeEnv.id ? { ...env, vars: outcome.nextEnv.vars } : env))
        );
      }
      if (outcome.nextCookies !== cookies) {
        setCookies(outcome.nextCookies);
      }

      if (outcome.response) {
        setResponses((prev) => ({ ...prev, [reqId]: outcome.response! }));
        const entry: HistoryEntry = {
          id: `hist_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`,
          timestamp: Date.now(),
          requestId: reqId,
          requestName: activeNode.name,
          method,
          rawUrl: activeNode.url,
          resolvedUrl: outcome.resolvedUrl,
          headers: activeNode.headers || [],
          params: activeNode.params || [],
          body: activeNode.body || '',
          bodyType,
          formParams: activeNode.formParams,
          auth: activeNode.auth,
          status: outcome.response.status,
          statusText: outcome.response.status_text,
          durationMs: outcome.response.duration_ms,
          sizeBytes: outcome.response.size_bytes,
          response: outcome.response,
        };
        setHistory((prev) => [entry, ...prev].slice(0, 80));
      } else if (outcome.error) {
        setResponses((prev) => ({
          ...prev,
          [reqId]: {
            error: outcome.error!,
            meta: {
              url: outcome.resolvedUrl,
              method,
              elapsedMs: outcome.elapsedMs,
              timeoutMs: effectiveTimeoutMs,
              proxyMode: effectiveProxyMode,
              proxyUrl: effectiveProxyMode === 'custom' ? customProxyUrl : undefined,
              verifySsl: effectiveVerifySsl,
            },
          },
        }));
        if (outcome.error !== 'Request cancelled') {
          const entry: HistoryEntry = {
            id: `hist_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`,
            timestamp: Date.now(),
            requestId: reqId,
            requestName: activeNode.name,
            method,
            rawUrl: activeNode.url,
            resolvedUrl: outcome.resolvedUrl,
            headers: activeNode.headers || [],
            params: activeNode.params || [],
            body: activeNode.body || '',
            bodyType,
            formParams: activeNode.formParams,
            auth: activeNode.auth,
            error: outcome.error,
          };
          setHistory((prev) => [entry, ...prev].slice(0, 80));
        }
      }
    } finally {
      setLoadingMap((prev) => ({ ...prev, [reqId]: false }));
    }
  }, [activeNode, activeEnv, cookies, executeRequestNode, timeoutMs, proxyMode, customProxyUrl, verifySsl]);

  const handleIntrospectGraphql = useCallback(async () => {
    if (!activeNode || activeNode.type !== 'request' || !activeNode.url?.trim()) return;
    const { effectiveAuth } = resolveEffectiveAuth(activeNode, nodes);
    const resolvedUrl = buildFinalUrl(
      activeNode.url,
      activeNode.params,
      activeEnv,
      effectiveAuth
    );
    let headersObj = buildResolvedHeaders(activeNode.headers, activeEnv, effectiveAuth, 'graphql');
    const body = JSON.stringify({ query: GRAPHQL_INTROSPECTION_QUERY });
    if (effectiveAuth.type === 'awsv4' && effectiveAuth.awsv4) {
      const awsHeaders = await signAwsSigV4({
        method: 'POST',
        url: resolvedUrl,
        headers: headersObj,
        body,
        config: effectiveAuth.awsv4,
        env: activeEnv,
      });
      headersObj = { ...headersObj, ...awsHeaders };
    }
    setGraphqlIntrospecting(true);
    try {
      const res = await invoke<ApiResponse>('send_http_request', {
        payload: {
          method: 'POST',
          url: resolvedUrl,
          headers: headersObj,
          body,
          timeoutMs,
          proxyMode,
          proxyUrl: proxyMode === 'custom' ? customProxyUrl : null,
          noProxy,
          verifySsl,
          followRedirects,
          clientCertPath: mtls.enabled && mtls.certPath.trim() ? mtls.certPath.trim() : null,
          clientKeyPath: mtls.enabled && mtls.keyPath.trim() ? mtls.keyPath.trim() : null,
          caCertPath: mtls.enabled && mtls.caPath?.trim() ? mtls.caPath.trim() : null,
          mtlsHostPattern: mtls.enabled && mtls.hostPattern?.trim() ? mtls.hostPattern.trim() : null,
        },
      });
      const parsed = parseIntrospectionSchema(res.body);
      if (parsed) {
        setGraphqlSchemas((prev) => ({ ...prev, [activeNode.id]: parsed }));
        showToast(
          `Schema loaded (${parsed.queries.length} queries, ${parsed.mutations.length} mutations)`
        );
      } else {
        showToast(`Introspection failed (HTTP ${res.status})`);
      }
    } catch (err) {
      showToast(`Introspection failed: ${String(err)}`);
    } finally {
      setGraphqlIntrospecting(false);
    }
  }, [activeNode, nodes, activeEnv, timeoutMs, proxyMode, customProxyUrl, noProxy, verifySsl, followRedirects, mtls, showToast]);

  const handleRunCollection = useCallback(
    async (containerId: string, dataset?: RunnerDataset | null) => {
      const collectReqs = (pid: string): TreeNode[] => {
        const list: TreeNode[] = [];
        for (const n of nodes) {
          if (n.parentId === pid) {
            if (
              n.type === 'request' &&
              (n.method || 'GET') !== 'WS' &&
              (n.method || 'GET') !== 'GRPC' &&
              (n.method || 'GET') !== 'PLUGIN'
            ) {
              list.push(n);
            } else if (n.type !== 'request') {
              list.push(...collectReqs(n.id));
            }
          }
        }
        return list;
      };

      const targets = collectReqs(containerId);
      if (targets.length === 0) return;

      runnerAbortRef.current = false;
      setIsRunnerActive(true);
      setActiveId(containerId);

      const dataRows = dataset && dataset.rows.length > 0 ? dataset.rows : [{}];
      const initialResults: RunnerItemResult[] = [];
      for (let i = 0; i < dataRows.length; i++) {
        for (const req of targets) {
          initialResults.push({
            requestId: req.id,
            requestName: req.name,
            method: req.method || 'GET',
            url: req.url || '',
            iteration: i + 1,
            status: 'pending',
          });
        }
      }
      setRunnerResults(initialResults);

      let chainEnv: EnvConfig = { ...activeEnv, vars: { ...activeEnv.vars } };
      let chainCookies = cookies;
      let cursorIdx = 0;

      for (let iter = 0; iter < dataRows.length; iter++) {
        if (runnerAbortRef.current) break;
        const rowVars = dataRows[iter];

        for (const req of targets) {
          if (runnerAbortRef.current) break;
          const resultIndex = cursorIdx++;

          setRunnerResults((prev) =>
            prev.map((item, idx) => (idx === resultIndex ? { ...item, status: 'running' } : item))
          );

          const iterEnv: EnvConfig = {
            ...chainEnv,
            vars: { ...chainEnv.vars, ...rowVars },
          };
          const outcome = await executeRequestNode(req, iterEnv, chainCookies);
          chainEnv = { ...chainEnv, vars: outcome.nextEnv.vars };
          chainCookies = outcome.nextCookies;

          if (outcome.response) {
            setResponses((prev) => ({ ...prev, [req.id]: outcome.response! }));
            const tests = outcome.response.scriptReport?.tests || [];
            const testsPassed = tests.filter((tr) => tr.passed).length;
            const allTestsOk = testsPassed === tests.length;
            const httpOk = outcome.response.status >= 200 && outcome.response.status < 400;
            const scriptErr =
              outcome.response.scriptReport?.preError || outcome.response.scriptReport?.postError;
            const failedAssertMsg = tests
              .filter((tr) => !tr.passed)
              .map((tr) => tr.error || tr.name)
              .join('; ');
            const passed = httpOk && allTestsOk && !scriptErr;

            setRunnerResults((prev) =>
              prev.map((item, idx) =>
                idx === resultIndex
                  ? {
                      ...item,
                      url: outcome.resolvedUrl,
                      status: passed ? 'passed' : 'failed',
                      httpStatus: outcome.response!.status,
                      durationMs: outcome.response!.duration_ms,
                      testsPassed,
                      testsTotal: tests.length,
                      error: scriptErr || failedAssertMsg || undefined,
                    }
                  : item
              )
            );
          } else {
            setRunnerResults((prev) =>
              prev.map((item, idx) =>
                idx === resultIndex
                  ? {
                      ...item,
                      url: outcome.resolvedUrl,
                      status: 'failed',
                      error: outcome.error || 'Request failed',
                    }
                  : item
              )
            );
          }
        }
      }

      if (activeEnv.id !== 'env-none') {
        setEnvs((prev) =>
          prev.map((env) => (env.id === activeEnv.id ? { ...env, vars: chainEnv.vars } : env))
        );
      }
      setCookies(chainCookies);
      setIsRunnerActive(false);
    },
    [nodes, activeEnv, cookies, executeRequestNode]
  );

  const handleStopRunner = useCallback(() => {
    runnerAbortRef.current = true;
    setIsRunnerActive(false);
  }, []);

  const handleCancelRequest = useCallback(async () => {
    if (!activeNode) return;
    try {
      await invoke('cancel_http_request', { requestId: activeNode.id });
    } catch {
      // ignore
    }
  }, [activeNode]);

  const handleCopyCurlForNode = useCallback(
    (node: TreeNode) => {
      if (node.type !== 'request') return;
      const cmd = generateCurlCommand(node, activeEnv);
      navigator.clipboard.writeText(cmd).catch(() => {});
      showToast(t('toastCopiedCurl'));
    },
    [activeEnv, showToast, t]
  );

  const handleImportCurl = useCallback(
    (parsed: ParsedCurl) => {
      const parentId = getDefaultParentForNewRequest();
      const id = `r_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`;
      const syncedUrl = syncUrlFromParams(parsed.url, parsed.params);
      const bodyType = parsed.body
        ? parsed.body.trim().startsWith('{') || parsed.body.trim().startsWith('[')
          ? 'json'
          : 'text'
        : 'none';
      const newNode: TreeNode = {
        id,
        name: parsed.name,
        type: 'request',
        parentId,
        method: parsed.method,
        url: syncedUrl,
        headers: parsed.headers,
        params: parsed.params,
        body: parsed.body,
        bodyType,
        formParams: [],
        auth: { type: 'none' },
        docs: '',
      };
      setNodes((prev) => [...prev, newNode]);
      if (parentId) setExpanded((prev) => ({ ...prev, [parentId]: true }));
      setOpenTabs((prev) => [...prev, id]);
      setActiveId(id);
      showToast(`Imported “${parsed.name}”`);
    },
    [getDefaultParentForNewRequest, showToast]
  );

  const handleSelectHistory = useCallback(
    (entry: HistoryEntry) => {
      const existing = nodes.find((n) => n.id === entry.requestId);
      if (existing) {
        if (!openTabs.includes(existing.id)) setOpenTabs((prev) => [...prev, existing.id]);
        setActiveId(existing.id);
        if (entry.response) {
          setResponses((prev) => ({ ...prev, [existing.id]: entry.response! }));
        }
        return;
      }
      const parentId = getDefaultParentForNewRequest();
      const id = `r_${Date.now()}`;
      const restored: TreeNode = {
        id,
        name: entry.requestName,
        type: 'request',
        parentId,
        method: entry.method,
        url: entry.rawUrl,
        headers: entry.headers,
        params: entry.params,
        body: entry.body,
        bodyType: entry.bodyType,
        formParams: entry.formParams,
        auth: entry.auth,
        docs: '',
      };
      setNodes((prev) => [...prev, restored]);
      setOpenTabs((prev) => [...prev, id]);
      setActiveId(id);
      if (entry.response) {
        setResponses((prev) => ({ ...prev, [id]: entry.response! }));
      }
      showToast(t('toastRestoredHistory'));
    },
    [nodes, openTabs, getDefaultParentForNewRequest, showToast, t]
  );

  const handleOpenWorkspaceFolder = useCallback(async () => {
    try {
      const picked = await invoke<string | null>('pick_workspace_folder');
      if (!picked) return;
      const snapshot = await invoke<WorkspaceSnapshot>('load_workspace', { path: picked });
      if (snapshot.nodes.length === 0) {
        setWorkspacePath(snapshot.workspacePath);
        setWorkspaceName(snapshot.workspaceName);
        await invoke('save_workspace', { path: snapshot.workspacePath, nodes, envs });
        setSyncStatus('synced');
        showToast(t('toastSavedTo', { name: snapshot.workspaceName }));
      } else {
        await loadWorkspaceFromPath(picked, true);
      }
    } catch (err) {
      showToast(`Folder error: ${String(err)}`);
    }
  }, [nodes, envs, loadWorkspaceFromPath, showToast, t]);

  const handleRevealWorkspace = useCallback(async () => {
    if (!workspacePath) return;
    try {
      await invoke('reveal_in_finder', { path: workspacePath });
    } catch {
      // ignore
    }
  }, [workspacePath]);

  const toggleLightDark = useCallback(() => {
    setThemeMode(dark ? 'light' : 'dark');
  }, [dark]);

  // Global keyboard shortcuts + bulletproof Escape to close any open modal/menu
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (paletteOpen) {
          e.preventDefault();
          setPaletteOpen(false);
          return;
        }
        if (settingsOpen) {
          e.preventDefault();
          setSettingsOpen(false);
          return;
        }
        if (envModalOpen) {
          e.preventDefault();
          setEnvModalOpen(false);
          return;
        }
        if (cookiesModalOpen) {
          e.preventDefault();
          setCookiesModalOpen(false);
          return;
        }
        if (curlModalOpen) {
          e.preventDefault();
          setCurlModalOpen(false);
          return;
        }
        if (pendingCloseTabs) {
          e.preventDefault();
          setPendingCloseTabs(null);
          return;
        }
        if (pendingDeleteId) {
          e.preventDefault();
          setPendingDeleteId(null);
          return;
        }
        if (codeGenNodeId) {
          e.preventDefault();
          setCodeGenNodeId(null);
          return;
        }
        if (saveModalNodeId) {
          e.preventDefault();
          closeAfterSaveTabIdRef.current = null;
          setSaveModalNodeId(null);
          return;
        }
        if (tabsMenuOpen) {
          e.preventDefault();
          setTabsMenuOpen(false);
          return;
        }
        if (tabContextMenu) {
          e.preventDefault();
          setTabContextMenu(null);
          return;
        }
        if (contextMenu) {
          e.preventDefault();
          setContextMenu(null);
          return;
        }
      }

      if (e.key === 'Enter' && pendingDeleteId) {
        e.preventDefault();
        deleteNode(pendingDeleteId);
        return;
      }

      const meta = e.metaKey || e.ctrlKey;
      if (!meta) return;

      const key = e.key.toLowerCase();
      if (key === 'k') {
        e.preventDefault();
        setPaletteOpen((o) => !o);
      } else if (key === ',') {
        e.preventDefault();
        setSettingsTab('general');
        setSettingsOpen((o) => !o);
      } else if (key === 'enter') {
        e.preventDefault();
        if (activeNode?.type === 'request' && activeNode.method === 'PLUGIN') {
          void handleSendPlugin();
        } else {
          void handleSend();
        }
      } else if (key === 's') {
        e.preventDefault();
        void handleManualSave();
      } else if (key === 'b') {
        e.preventDefault();
        setSidebarOpen((o) => !o);
      } else if (key === 'i') {
        e.preventDefault();
        setCurlModalOpen(true);
      } else if (key === 'n') {
        e.preventDefault();
        createDraftRequest();
      } else if (key === 'w' && openTabs.includes(activeId)) {
        e.preventDefault();
        closeTab(activeId);
      } else if (key === 'l') {
        e.preventDefault();
        const urlEl = document.querySelector<HTMLInputElement>('[data-url-input="true"]');
        if (urlEl) {
          urlEl.focus();
          urlEl.select();
        }
      } else if (/^[1-9]$/.test(key) && openTabs.length > 0) {
        e.preventDefault();
        const num = Number(key);
        const targetTab = num === 9 ? openTabs[openTabs.length - 1] : openTabs[num - 1];
        if (targetTab) setActiveId(targetTab);
      } else if (e.key === '\\') {
        e.preventDefault();
        setSplitHorizontal((s) => !s);
      } else if (e.key === '=' || e.key === '+') {
        e.preventDefault();
        adjustEditorFontSize(1);
      } else if (e.key === '-' || e.key === '_') {
        e.preventDefault();
        adjustEditorFontSize(-1);
      } else if (e.key === '0') {
        e.preventDefault();
        resetEditorFontSize();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    paletteOpen,
    settingsOpen,
    envModalOpen,
    cookiesModalOpen,
    curlModalOpen,
    pendingCloseTabs,
    pendingDeleteId,
    codeGenNodeId,
    saveModalNodeId,
    tabsMenuOpen,
    tabContextMenu,
    contextMenu,
    deleteNode,
    handleSend,
    handleSendPlugin,
    activeNode,
    handleManualSave,
    createDraftRequest,
    openTabs,
    activeId,
    closeTab,
    adjustEditorFontSize,
    resetEditorFontSize,
  ]);

  // Resizable Sidebar drag
  const startSidebarResize = (e: React.MouseEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = sidebarWidth;
    const onMove = (ev: MouseEvent) => {
      const next = Math.min(380, Math.max(200, startWidth + (ev.clientX - startX)));
      setSidebarWidth(next);
    };
    const onUp = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  // Resizable Request / Response Split drag
  const startSplitResize = (e: React.MouseEvent) => {
    e.preventDefault();
    const container = splitContainerRef.current;
    if (!container) return;
    const rect = container.getBoundingClientRect();
    const onMove = (ev: MouseEvent) => {
      const ratio = splitHorizontal
        ? (ev.clientX - rect.left) / rect.width
        : (ev.clientY - rect.top) / rect.height;
      setSplitRatio(Math.min(0.75, Math.max(0.25, ratio)));
    };
    const onUp = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  const currentResp = activeNode ? responses[activeNode.id] : undefined;
  const isCurrentLoading = activeNode ? !!loadingMap[activeNode.id] : false;

  return (
    <I18nContext.Provider value={i18nValue}>
      <div
        onClick={() => {
          setContextMenu(null);
          setTabContextMenu(null);
          setTabsMenuOpen(false);
        }}
        className="relative h-screen w-screen flex flex-col overflow-hidden"
        style={{ backgroundColor: 'var(--shell-bg)', color: 'var(--text-primary)' }}
      >
        <BackgroundLayer
          config={customBackground}
          active={customBackground.scope === 'window'}
          dark={dark}
        />
        {/* Unified Native macOS Overlay Topbar (38px crisp proportion + Structural bottom border) */}
        <header
          data-tauri-drag-region
          className="h-[38px] shrink-0 flex items-center justify-between pr-2.5 select-none border-b"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          {/* Left: Smooth enter / snappy exit fullscreen transition + WePost Space Switcher */}
          <div
            data-tauri-drag-region
            className={`shrink-0 h-full flex items-center pr-2 transition-[padding] ${
              isFullscreen || !isMac
                ? 'pl-2.5 duration-300 ease-[cubic-bezier(0.22,1,0.36,1)]'
                : 'pl-[76px] duration-150 ease-out'
            }`}
            style={{
              width: sidebarOpen ? `${sidebarWidth}px` : 'auto',
            }}
          >
            <WorkspaceSwitcher
              workspaces={workspaces}
              activeWorkspace={activeWorkspace}
              syncStatus={effectiveSyncStatus}
              logoPreset={logoPreset}
              onSelectWorkspace={handleSelectWorkspace}
              onCreateWorkspace={handleCreateWorkspace}
              onRenameWorkspace={handleRenameWorkspace}
              onDeleteWorkspace={handleDeleteWorkspace}
              onOpenFolderWorkspace={handleOpenWorkspaceFolder}
              onReloadWorkspace={() =>
                workspacePath && loadWorkspaceFromPath(workspacePath, true)
              }
              onRevealWorkspace={handleRevealWorkspace}
              onDisconnectWorkspace={() => {
                setWorkspacePath(null);
                setWorkspaceName(null);
                setSyncStatus('local');
                showToast(t('disconnectFolder'));
              }}
            />
            {!sidebarOpen && (
              <div
                className="h-3.5 w-px ml-2"
                style={{ backgroundColor: 'var(--border-subtle)' }}
              />
            )}
          </div>

          {/* Center-Left: Clean Breadcrumb aligned directly with workspace boundary */}
          <div
            data-tauri-drag-region
            className={`flex-1 h-full flex items-center gap-1.5 min-w-0 pr-3 text-[12.5px] ${
              sidebarOpen ? 'pl-3 border-l' : 'pl-1'
            }`}
            style={sidebarOpen ? { borderColor: 'var(--border-hairline)' } : undefined}
          >
            {activeNode?.isDraft ? (
              <>
                <span className="text-[var(--text-muted)]">{t('draftLabel')}</span>
                <span className="text-[var(--text-muted)] opacity-50">/</span>
                <span className="text-[var(--text-primary)] font-medium truncate max-w-[220px]">
                  {activeNode.name}
                </span>
              </>
            ) : breadcrumbs.length > 0 ? (
              breadcrumbs.map((crumb, idx) => {
                const isLast = idx === breadcrumbs.length - 1;
                return (
                  <React.Fragment key={crumb.id}>
                    {idx > 0 && <span className="text-[var(--text-muted)] opacity-50">/</span>}
                    {isLast && editingBreadcrumb ? (
                      <input
                        autoFocus
                        value={breadcrumbDraft}
                        onChange={(e) => setBreadcrumbDraft(e.target.value)}
                        onBlur={() => {
                          if (breadcrumbDraft.trim()) {
                            updateActiveNode({ name: breadcrumbDraft.trim() });
                          }
                          setEditingBreadcrumb(false);
                        }}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') e.currentTarget.blur();
                          if (e.key === 'Escape') setEditingBreadcrumb(false);
                        }}
                        className="px-1.5 py-0.5 rounded-md text-[12.5px] font-medium outline-none text-[var(--text-primary)] min-w-[120px] max-w-[260px]"
                        style={{
                          backgroundColor: 'var(--surface-bg)',
                          border: '1px solid var(--border-focus)',
                        }}
                      />
                    ) : (
                      <button
                        type="button"
                        title={isLast ? t('clickToRename') : undefined}
                        onClick={() => {
                          if (isLast) {
                            setBreadcrumbDraft(crumb.name);
                            setEditingBreadcrumb(true);
                          } else {
                            selectNode(crumb.id);
                          }
                        }}
                        className={`truncate max-w-[220px] px-1 py-0.5 rounded-md transition-colors cursor-pointer ${
                          isLast
                            ? 'text-[var(--text-primary)] font-medium hover:bg-[var(--surface-hover)]'
                            : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
                        }`}
                      >
                        {crumb.name}
                      </button>
                    )}
                  </React.Fragment>
                );
              })
            ) : (
              <span className="text-[var(--text-muted)] font-medium">WePost</span>
            )}
          </div>

          {/* Right: Whisper-quiet minimal view controls */}
          <div className="flex items-center gap-0.5 shrink-0">
            <button
              type="button"
              title={t('toggleSplit')}
              onClick={() => setSplitHorizontal((s) => !s)}
              className="w-6 h-6 rounded-md flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
            >
              {splitHorizontal ? <Columns2 size={14.5} /> : <Rows2 size={14.5} />}
            </button>
            <button
              type="button"
              title={t('toggleAppearance')}
              onClick={toggleLightDark}
              className="w-6 h-6 rounded-md flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
            >
              {dark ? <Sun size={14.5} /> : <Moon size={14.5} />}
            </button>
            <button
              type="button"
              title={`${t('settings')} (⌘,)`}
              onClick={() => {
                setSettingsTab('general');
                setSettingsOpen(true);
              }}
              className="w-6 h-6 rounded-md flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
            >
              <Settings size={14.5} />
            </button>
          </div>
        </header>

        {/* Main Content Area: Structured Edge-to-Edge Split with Crisp 1px Boundaries */}
        <div className="flex-1 flex min-h-0">
          {sidebarOpen && (
            <>
              <Sidebar
                width={sidebarWidth}
                section={sidebarSection}
                onChangeSection={setSidebarSection}
                nodes={nodes}
                expanded={expanded}
                activeId={activeId}
                history={history}
                renamingId={renamingId}
                renameText={renameText}
                onRenameTextChange={setRenameText}
                onCommitRename={(id) => {
                  if (renameText.trim()) {
                    setNodes((prev) =>
                      prev.map((n) => (n.id === id ? { ...n, name: renameText.trim() } : n))
                    );
                  }
                  setRenamingId(null);
                }}
                onCancelRename={() => setRenamingId(null)}
                onToggleExpand={(id) =>
                  setExpanded((prev) => ({ ...prev, [id]: !prev[id] }))
                }
                onToggleAllExpanded={(expand) => {
                  const next: Record<string, boolean> = {};
                  for (const n of nodes) {
                    if (n.type !== 'request') next[n.id] = expand;
                  }
                  setExpanded(next);
                }}
                onLocateActive={() => {
                  const target = nodes.find((n) => n.id === activeId && !n.isDraft);
                  if (!target) return;
                  const ancestors: Record<string, boolean> = {};
                  let pid = target.parentId;
                  while (pid) {
                    ancestors[pid] = true;
                    const parent = nodes.find((n) => n.id === pid);
                    pid = parent?.parentId ?? null;
                  }
                  if (Object.keys(ancestors).length > 0) {
                    setExpanded((prev) => ({ ...prev, ...ancestors }));
                  }
                  requestAnimationFrame(() => {
                    const el = document.querySelector(
                      `[data-tree-node-id="${CSS.escape(target.id)}"]`
                    );
                    el?.scrollIntoView({ block: 'center', behavior: 'smooth' });
                  });
                }}
                onSelectNode={selectNode}
                onCreateNode={createNode}
                onNewDraftRequest={createDraftRequest}
                onOpenCurlImport={() => setCurlModalOpen(true)}
                onOpenCollectionImport={() => collectionImportInputRef.current?.click()}
                onOpenBrunoImport={() => void handleImportBrunoFolder()}
                onOpenWsdlImport={() => setWsdlModalOpen(true)}
                onOpenContextMenu={(e, nodeId) => {
                  setTabContextMenu(null);
                  setContextMenu({ x: e.clientX, y: e.clientY, nodeId });
                }}
                onDropOnNode={handleDropOnNode}
                onSelectHistory={handleSelectHistory}
                onClearHistory={() => {
                  setHistory([]);
                  showToast(t('toastHistoryCleared'));
                }}
                customBackground={customBackground}
                dark={dark}
              />

              {/* Crisp 1px Structural Sidebar Divider with Seamless Drag Hit Area */}
              <div
                onMouseDown={startSidebarResize}
                onDoubleClick={() => setSidebarWidth(252)}
                className="relative w-px shrink-0 cursor-col-resize hover:bg-[var(--border-focus)] transition-colors"
                style={{ backgroundColor: 'var(--border-hairline)' }}
              >
                <div className="absolute inset-y-0 -left-1 -right-1 z-10" />
              </div>
            </>
          )}

          {/* Clean Structured Main Workspace */}
          <main
            className="relative flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden"
            style={{
              backgroundColor: 'var(--surface-bg)',
            }}
          >
            <BackgroundLayer
              config={customBackground}
              active={customBackground.scope === 'workspace'}
              dark={dark}
            />
            {/* Browser-Style Seamless Tab Strip: Recessed well + concave attached active tab + pinned actions */}
            {openTabs.length > 0 && (
              <div
                className="relative flex items-end shrink-0 select-none"
                style={{
                  height: 'var(--tab-strip-height, 38px)',
                  backgroundColor: 'var(--tab-bar-bg)',
                }}
              >
                {/* Continuous bottom hairline sitting behind active tab so active tab merges seamlessly */}
                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute inset-x-0 bottom-0 h-px z-0"
                  style={{ backgroundColor: 'var(--border-hairline)' }}
                />

                {/* Horizontally Scrollable Tab Track (No Ugly Scrollbar) */}
                <div
                  onWheel={(e) => {
                    if (
                      e.currentTarget.scrollWidth > e.currentTarget.clientWidth &&
                      Math.abs(e.deltaY) > Math.abs(e.deltaX)
                    ) {
                      e.currentTarget.scrollLeft += e.deltaY;
                    }
                  }}
                  onDoubleClick={(e) => {
                    if (e.target === e.currentTarget) {
                      createDraftRequest();
                    }
                  }}
                  className="relative z-10 flex-1 min-w-0 h-full flex items-end overflow-x-auto no-scrollbar pl-2 pr-2 pt-[4px]"
                >
                  {openTabs.map((tabId, idx) => {
                    const item = nodes.find((n) => n.id === tabId);
                    if (!item) return null;
                    const isActive = tabId === activeId;
                    const isEditing = editingTabId === tabId;
                    const isUnsaved = Boolean(item.isDraft || dirtySnapshots[tabId]);
                    const nextTabId = openTabs[idx + 1];
                    const showDivider = !isActive && nextTabId !== activeId && idx < openTabs.length - 1;

                    return (
                      <React.Fragment key={tabId}>
                        <div
                          ref={(el) => {
                            tabElRefs.current[tabId] = el;
                          }}
                          draggable={!isEditing}
                          onDragStart={() => setDraggedTabId(tabId)}
                          onDragOver={(e) => {
                            if (draggedTabId && draggedTabId !== tabId) {
                              e.preventDefault();
                            }
                          }}
                          onDrop={(e) => {
                            e.preventDefault();
                            if (!draggedTabId || draggedTabId === tabId) return;
                            setOpenTabs((prev) => {
                              const from = prev.indexOf(draggedTabId);
                              const to = prev.indexOf(tabId);
                              if (from === -1 || to === -1) return prev;
                              const next = [...prev];
                              const [moved] = next.splice(from, 1);
                              next.splice(to, 0, moved);
                              return next;
                            });
                            setDraggedTabId(null);
                          }}
                          onDragEnd={() => setDraggedTabId(null)}
                          onClick={() => setActiveId(tabId)}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            window.getSelection()?.removeAllRanges();
                            setContextMenu(null);
                            setTabsMenuOpen(false);
                            setTabContextMenu({ x: e.clientX, y: e.clientY, tabId });
                          }}
                          onDoubleClick={(e) => {
                            e.stopPropagation();
                            setEditingTabId(tabId);
                            setTabRenameDraft(item.name);
                          }}
                          onMouseDown={(e) => {
                            if (e.button === 1) {
                              e.preventDefault();
                              closeTab(tabId);
                            } else if (e.button === 2) {
                              window.getSelection()?.removeAllRanges();
                            }
                          }}
                          title={item.name}
                          style={{ fontSize: 'var(--ui-font-size, 12.5px)' }}
                          className={`group min-w-[104px] max-w-[188px] pl-2.5 pr-1.5 flex items-center gap-1.5 cursor-pointer shrink-0 select-none ${
                            isActive
                              ? 'wepost-browser-tab-active mx-[6px] h-full text-[var(--text-primary)] font-medium'
                              : 'mx-[2px] h-[calc(100%-6px)] mb-[3px] rounded-[5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--tab-inactive-hover)] transition-colors'
                          } ${draggedTabId === tabId ? 'opacity-45' : ''}`}
                        >
                          {item.type === 'request' && (
                            <MethodText
                              method={item.method || 'GET'}
                              pluginLabel={getPluginBadge(item)}
                              compact
                              inline
                            />
                          )}
                          {isEditing ? (
                            <input
                              autoFocus
                              value={tabRenameDraft}
                              onClick={(e) => e.stopPropagation()}
                              onChange={(e) => setTabRenameDraft(e.target.value)}
                              onBlur={() => {
                                if (tabRenameDraft.trim()) {
                                  setNodes((prev) =>
                                    prev.map((n) =>
                                      n.id === tabId ? { ...n, name: tabRenameDraft.trim() } : n
                                    )
                                  );
                                }
                                setEditingTabId(null);
                              }}
                              onKeyDown={(e) => {
                                if (e.key === 'Enter') e.currentTarget.blur();
                                if (e.key === 'Escape') setEditingTabId(null);
                              }}
                              style={{
                                fontSize: 'var(--ui-font-size, 12.5px)',
                                backgroundColor: 'var(--surface-bg)',
                                border: '1px solid var(--border-focus)',
                              }}
                              className="w-28 px-1 py-px rounded outline-none text-[var(--text-primary)]"
                            />
                          ) : (
                            <span className="flex-1 min-w-0 truncate select-none">{item.name}</span>
                          )}
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              closeTab(tabId);
                            }}
                            className="relative w-4 h-4 rounded-md flex items-center justify-center hover:bg-[var(--surface-active)] transition-opacity cursor-pointer shrink-0"
                          >
                            {isUnsaved && (
                              <span className="w-1.5 h-1.5 rounded-full bg-amber-500 group-hover:opacity-0 transition-opacity" />
                            )}
                            <X
                              size={11}
                              className={`${
                                isUnsaved
                                  ? 'absolute opacity-0 group-hover:opacity-85'
                                  : isActive
                                  ? 'opacity-45 group-hover:opacity-80'
                                  : 'opacity-0 group-hover:opacity-75'
                              } hover:!opacity-100`}
                            />
                          </button>
                        </div>

                        {showDivider && (
                          <span
                            aria-hidden="true"
                            className="w-px h-3.5 mb-[8px] shrink-0 pointer-events-none"
                            style={{ backgroundColor: 'var(--border-subtle)' }}
                          />
                        )}
                      </React.Fragment>
                    );
                  })}

                  {showInlineTabAdd && (
                    <button
                      type="button"
                      title={`${t('newRequest')} (⌘N)`}
                      onClick={(e) => {
                        e.stopPropagation();
                        createDraftRequest();
                      }}
                      className="ml-1.5 mb-[4px] w-[24px] h-[24px] rounded-[6px] flex items-center justify-center shrink-0 text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--tab-inactive-hover)] transition-colors cursor-pointer"
                    >
                      <Plus size={13.5} />
                    </button>
                  )}
                </div>

                {/* Pinned Right Action Rail: Always-Visible + New Tab & Open Tabs Switcher */}
                <div
                  className="relative z-20 shrink-0 h-[calc(100%-1px)] mb-px flex items-center gap-0.5 pl-1.5 pr-2"
                  style={{
                    background:
                      'linear-gradient(to right, transparent, var(--tab-bar-bg) 10px)',
                  }}
                >
                  <button
                    type="button"
                    title={`${t('newRequest')} (⌘N)`}
                    onClick={createDraftRequest}
                    className="w-[26px] h-[26px] rounded-[7px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--tab-inactive-hover)] transition-colors cursor-pointer"
                  >
                    <Plus size={14} />
                  </button>

                  {openTabs.length >= 2 && (
                    <div className="relative" onClick={(e) => e.stopPropagation()}>
                      <button
                        type="button"
                        title={t('allOpenTabs')}
                        onClick={() => {
                          setContextMenu(null);
                          setTabContextMenu(null);
                          setTabsMenuOpen((o) => !o);
                        }}
                        className={`w-[24px] h-[26px] rounded-[7px] flex items-center justify-center transition-colors cursor-pointer ${
                          tabsMenuOpen
                            ? 'text-[var(--text-primary)] bg-[var(--surface-active)]'
                            : 'text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--tab-inactive-hover)]'
                        }`}
                      >
                        <ChevronDown size={13} />
                      </button>

                      {tabsMenuOpen && (
                        <div
                          className="animate-wepost-pop absolute right-0 top-8 w-64 max-h-72 overflow-y-auto rounded-xl p-1 z-50"
                          style={{
                            backgroundColor: 'var(--surface-elevated)',
                            boxShadow: 'var(--popover-shadow)',
                          }}
                        >
                          <div className="px-2.5 py-1 text-[10.5px] font-medium text-[var(--text-muted)] flex items-center justify-between">
                            <span>{t('allOpenTabs')}</span>
                            <span className="font-mono-code tabular-nums">{openTabs.length}</span>
                          </div>
                          {openTabs.map((tid) => {
                            const n = nodes.find((x) => x.id === tid);
                            if (!n) return null;
                            const isCur = tid === activeId;
                            const unsaved = Boolean(n.isDraft || dirtySnapshots[tid]);
                            return (
                              <div
                                key={tid}
                                onClick={() => {
                                  setActiveId(tid);
                                  setTabsMenuOpen(false);
                                }}
                                className="group px-2.5 py-1.5 rounded-lg flex items-center justify-between gap-2 text-xs hover:bg-[var(--surface-hover)] cursor-pointer"
                                style={{
                                  backgroundColor: isCur ? 'var(--surface-active)' : undefined,
                                }}
                              >
                                <span className="flex items-center gap-1.5 min-w-0">
                                  {n.type === 'request' && (
                                    <MethodText
                                      method={n.method || 'GET'}
                                      pluginLabel={getPluginBadge(n)}
                                      compact
                                      inline
                                    />
                                  )}
                                  <span
                                    className={`truncate ${
                                      isCur
                                        ? 'text-[var(--text-primary)] font-medium'
                                        : 'text-[var(--text-secondary)]'
                                    }`}
                                  >
                                    {n.name}
                                  </span>
                                  {unsaved && (
                                    <span className="w-1.5 h-1.5 rounded-full bg-amber-500 shrink-0" />
                                  )}
                                </span>
                                <span className="flex items-center gap-1 shrink-0">
                                  {isCur && (
                                    <Check
                                      size={11.5}
                                      className="text-[var(--text-muted)] group-hover:hidden"
                                    />
                                  )}
                                  <button
                                    type="button"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      closeTab(tid);
                                    }}
                                    className="w-4 h-4 rounded hidden group-hover:flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-active)] cursor-pointer"
                                  >
                                    <X size={10.5} />
                                  </button>
                                </span>
                              </div>
                            );
                          })}
                        </div>
                      )}
                    </div>
                  )}
                </div>
              </div>
            )}

            {/* Active View */}
            {activeNode && activeNode.type === 'request' && activeNode.method === 'WS' ? (
              <WebSocketWorkspace
                key={activeNode.id}
                node={activeNode}
                activeEnv={activeEnv}
                dark={dark}
                splitHorizontal={splitHorizontal}
                defaultWordWrap={defaultWordWrap}
                onUpdate={updateActiveNode}
              />
            ) : activeNode && activeNode.type === 'request' && activeNode.method === 'GRPC' ? (
              <GrpcWorkspace
                key={activeNode.id}
                node={activeNode}
                activeEnv={activeEnv}
                dark={dark}
                splitHorizontal={splitHorizontal}
                defaultWordWrap={defaultWordWrap}
                timeoutMs={timeoutMs}
                proxyMode={proxyMode}
                customProxyUrl={customProxyUrl}
                noProxy={noProxy}
                verifySsl={verifySsl}
                mtls={mtls}
                showKvFooterBulk={showKvFooterBulk}
                onUpdate={updateActiveNode}
                onNotify={showToast}
              />
            ) : activeNode && activeNode.type === 'request' && activeNode.method === 'PLUGIN' ? (
              <PluginWorkspace
                key={activeNode.id}
                node={activeNode}
                nodes={nodes}
                plugins={plugins}
                activeEnv={activeEnv}
                response={currentResp}
                loading={isCurrentLoading}
                dark={dark}
                logoPreset={logoPreset}
                defaultWordWrap={defaultWordWrap}
                splitHorizontal={splitHorizontal}
                editorFontSize={editorFontSize}
                isUnsaved={Boolean(activeNode.isDraft || dirtySnapshots[activeNode.id])}
                onChangeNode={updateActiveNode}
                onSelectPluginProtocol={(protocolId) => {
                  const target = plugins.find((p) => p.manifest.protocolId === protocolId);
                  const nextPayload: Record<string, unknown> = {
                    ...(activeNode.pluginPayload || {}),
                  };
                  if (target) {
                    for (const f of target.manifest.requestFields) {
                      if (nextPayload[f.key] === undefined && f.default !== undefined) {
                        nextPayload[f.key] = f.default;
                      }
                    }
                  }
                  updateActiveNode({
                    method: 'PLUGIN',
                    pluginProtocol: protocolId,
                    pluginPayload: nextPayload,
                  });
                }}
                onSend={() => void handleSendPlugin()}
                onCancel={handleCancelRequest}
                onSave={() => void handleManualSave()}
                onZoomFontSize={adjustEditorFontSize}
                onResetFontSize={resetEditorFontSize}
                onOpenPluginsSettings={() => {
                  setSettingsTab('plugins');
                  setSettingsOpen(true);
                }}
                onEnablePlugin={(pid) => void handleTogglePluginEnabled(pid, true)}
                onSavePluginConfig={handleSavePluginConfig}
                onOpenNetworkSettings={() => {
                  setSettingsTab('network');
                  setSettingsOpen(true);
                }}
                onNotify={showToast}
                customBackground={customBackground}
              />
            ) : activeNode && activeNode.type === 'request' ? (
              <div className="flex-1 flex flex-col min-h-0">
                <UrlInput
                  method={activeNode.method || 'GET'}
                  pluginProtocol={activeNode.pluginProtocol}
                  enabledPlugins={enabledPlugins}
                  url={activeNode.url || ''}
                  activeEnv={activeEnv}
                  loading={isCurrentLoading}
                  isUnsaved={Boolean(activeNode.isDraft || dirtySnapshots[activeNode.id])}
                  onMethodChange={(method) => updateActiveNode({ method })}
                  onSelectPluginProtocol={(protocolId) => {
                    const target = plugins.find((p) => p.manifest.protocolId === protocolId);
                    const nextPayload: Record<string, unknown> = {
                      ...(activeNode.pluginPayload || {}),
                    };
                    if (target) {
                      for (const f of target.manifest.requestFields) {
                        if (nextPayload[f.key] === undefined && f.default !== undefined) {
                          nextPayload[f.key] = f.default;
                        }
                      }
                    }
                    updateActiveNode({
                      method: 'PLUGIN',
                      pluginProtocol: protocolId,
                      pluginPayload: nextPayload,
                    });
                  }}
                  onUrlChange={handleUrlChange}
                  onPasteCurl={handlePasteCurlInActive}
                  onSend={handleSend}
                  onCancel={handleCancelRequest}
                  onOpenCodeGen={() => setCodeGenNodeId(activeNode.id)}
                  onSave={() => void handleManualSave()}
                />

                {/* Resizable & Independently Collapsible Request / Response Split */}
                <div
                  ref={splitContainerRef}
                  className={`flex-1 flex min-h-0 ${
                    splitHorizontal ? 'flex-row' : 'flex-col'
                  }`}
                >
                  <div
                    className={`flex flex-col min-w-0 min-h-0 ${
                      collapsedPane === 'response'
                        ? 'flex-1'
                        : collapsedPane === 'request'
                        ? 'shrink-0'
                        : ''
                    }`}
                    style={
                      collapsedPane !== 'none'
                        ? undefined
                        : splitHorizontal
                        ? { width: `${splitRatio * 100}%` }
                        : { height: `${splitRatio * 100}%` }
                    }
                  >
                    <RequestEditor
                      node={activeNode}
                      allNodes={nodes}
                      activeEnv={activeEnv}
                      dark={dark}
                      defaultWordWrap={defaultWordWrap}
                      splitHorizontal={splitHorizontal}
                      collapsed={collapsedPane === 'request'}
                      onToggleCollapse={() =>
                        setCollapsedPane((p) => (p === 'request' ? 'none' : 'request'))
                      }
                      activeTab={reqSubTab}
                      onTabChange={setReqSubTab}
                      onUpdate={updateActiveNode}
                      onParamsChange={handleParamsChange}
                      onSend={handleSend}
                      graphqlSchema={graphqlSchemas[activeNode.id] || null}
                      graphqlIntrospecting={graphqlIntrospecting}
                      onIntrospectGraphql={() => void handleIntrospectGraphql()}
                      showKvFooterBulk={showKvFooterBulk}
                      onNotify={showToast}
                    />
                  </div>

                  {/* Crisp Structural Split Divider between Request & Response */}
                  <div
                    onMouseDown={collapsedPane === 'none' ? startSplitResize : undefined}
                    onDoubleClick={() => {
                      setCollapsedPane('none');
                      setSplitRatio(0.48);
                    }}
                    className={`group shrink-0 relative flex items-center justify-center ${
                      splitHorizontal
                        ? `w-px ${collapsedPane === 'none' ? 'cursor-col-resize hover:bg-[var(--border-focus)]' : ''}`
                        : `h-px ${collapsedPane === 'none' ? 'cursor-row-resize hover:bg-[var(--border-focus)]' : ''}`
                    }`}
                    style={{ backgroundColor: 'var(--border-subtle)' }}
                  >
                    {collapsedPane === 'none' && (
                      <div
                        className={`absolute ${
                          splitHorizontal
                            ? 'inset-y-0 -left-1.5 -right-1.5'
                            : 'inset-x-0 -top-1.5 -bottom-1.5'
                        } z-10`}
                      />
                    )}
                  </div>

                  <div
                    className={`flex flex-col min-w-0 min-h-0 ${
                      collapsedPane === 'response' ? 'shrink-0' : 'flex-1'
                    }`}
                  >
                    <ResponseViewer
                      response={currentResp}
                      loading={isCurrentLoading}
                      dark={dark}
                      logoPreset={logoPreset}
                      defaultWordWrap={defaultWordWrap}
                      splitHorizontal={splitHorizontal}
                      collapsed={collapsedPane === 'response'}
                      onToggleCollapse={() =>
                        setCollapsedPane((p) => (p === 'response' ? 'none' : 'response'))
                      }
                      editorFontSize={editorFontSize}
                      onZoomFontSize={adjustEditorFontSize}
                      onResetFontSize={resetEditorFontSize}
                      onCancelRequest={handleCancelRequest}
                      onRetryRequest={() => void handleSend()}
                      onRetryDirect={() => {
                        setProxyMode('direct');
                        void handleSend({ proxyMode: 'direct' });
                      }}
                      onRetryWithTimeout={(nextMs) => {
                        setTimeoutMs(nextMs);
                        void handleSend({ timeoutMs: nextMs });
                      }}
                      onDisableSslAndRetry={() => {
                        setVerifySsl(false);
                        void handleSend({ verifySsl: false });
                      }}
                      onOpenNetworkSettings={() => {
                        setSettingsTab('network');
                        setSettingsOpen(true);
                      }}
                      onOpenCookies={() => setCookiesModalOpen(true)}
                      onNotify={showToast}
                      customBackground={customBackground}
                    />
                  </div>
                </div>
              </div>
            ) : activeNode ? (
              <CollectionOverview
                key={activeNode.id}
                node={activeNode}
                nodes={nodes}
                plugins={plugins}
                activeEnv={activeEnv}
                runnerResults={runnerResults}
                isRunning={isRunnerActive}
                onSelectNode={selectNode}
                onCreateNode={(parentId, type) => createNode(parentId, type)}
                onUpdateNode={(id, patch) =>
                  setNodes((prev) => prev.map((n) => (n.id === id ? { ...n, ...patch } : n)))
                }
                onRunCollection={(id, dataset) => void handleRunCollection(id, dataset)}
                onStopRunner={handleStopRunner}
                onNotify={showToast}
              />
            ) : (
              <div className="flex-1 flex flex-col items-center justify-center gap-3 text-center px-6">
                <div className="text-sm font-medium text-[var(--text-primary)]">
                  {t('noRequestSelected')}
                </div>
                <p className="text-xs text-[var(--text-muted)] max-w-xs">
                  {t('noRequestSelectedSub')}
                </p>
                <div className="flex items-center gap-2 pt-1">
                  <button
                    type="button"
                    onClick={createDraftRequest}
                    className="h-8 px-3.5 rounded-xl text-xs font-medium cursor-pointer"
                    style={{
                      backgroundColor: 'var(--accent-solid)',
                      color: 'var(--accent-solid-fg)',
                    }}
                  >
                    + {t('newRequest')}
                  </button>
                  <button
                    type="button"
                    onClick={() => setCurlModalOpen(true)}
                    className="h-8 px-3.5 rounded-xl text-xs font-medium text-[var(--text-primary)] cursor-pointer"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {t('importCurl')}
                  </button>
                </div>
              </div>
            )}
          </main>
        </div>

        {/* Full-Width Refined 28px Bottom Status Bar */}
        <StatusBar
          sidebarOpen={sidebarOpen}
          sidebarSection={sidebarSection}
          historyCount={history.length}
          envs={envs}
          activeEnv={activeEnv}
          proxyMode={proxyMode}
          cookieCount={cookies.length}
          appVersion={APP_VERSION}
          hasUpdate={hasVisibleUpdate}
          latestVersion={updateInfo?.latestVersion}
          mockRunning={mockRunning}
          onToggleSidebar={() => setSidebarOpen((o) => !o)}
          onToggleHistory={() => {
            if (!sidebarOpen) {
              setSidebarOpen(true);
              setSidebarSection('history');
            } else {
              setSidebarSection((s) => (s === 'history' ? 'collections' : 'history'));
            }
          }}
          onSelectEnv={setActiveEnvId}
          onOpenEnvModal={() => setEnvModalOpen(true)}
          onOpenCookies={() => setCookiesModalOpen(true)}
          onOpenCurlImport={() => setCurlModalOpen(true)}
          onOpenMockServer={() => setMockModalOpen(true)}
          onOpenFlowRunner={() => setFlowModalOpen(true)}
          onOpenSettings={openSettings}
          onOpenPalette={() => setPaletteOpen(true)}
          onOpenUpdate={() => {
            setUpdateModalOpen(true);
            if (!updateInfo && !checkingUpdate) {
              void handleCheckUpdate(false);
            }
          }}
        />

        {/* Tab Right-Click Context Menu */}
        {tabContextMenu && (
          <div
            onClick={(e) => e.stopPropagation()}
            style={{
              top: Math.min(tabContextMenu.y, window.innerHeight - 300),
              left: Math.min(tabContextMenu.x, window.innerWidth - 190),
              backgroundColor: 'var(--surface-elevated)',
              boxShadow: 'var(--popover-shadow)',
            }}
            className="animate-wepost-pop fixed w-44 rounded-xl p-1 text-xs z-50"
          >
            {(() => {
              const target = nodes.find((n) => n.id === tabContextMenu.tabId);
              if (!target) return null;
              const idx = openTabs.indexOf(tabContextMenu.tabId);
              const isDirty = Boolean(dirtySnapshots[target.id]);
              const hasLeft = idx > 0;
              const hasRight = idx >= 0 && idx < openTabs.length - 1;
              const hasOthers = openTabs.length > 1;
              const savedTabIds = openTabs.filter((tid) => {
                const n = nodes.find((x) => x.id === tid);
                return n && !n.isDraft && !dirtySnapshots[tid];
              });

              return (
                <>
                  <button
                    type="button"
                    onClick={() => {
                      setTabContextMenu(null);
                      createDraftRequest();
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                  >
                    {t('newRequest')}
                  </button>
                  {(target.isDraft || isDirty) && (
                    <button
                      type="button"
                      onClick={() => {
                        setTabContextMenu(null);
                        if (target.isDraft) {
                          setSaveModalNodeId(target.id);
                        } else {
                          setActiveId(target.id);
                          setDirtySnapshots((prev) => {
                            const next = { ...prev };
                            delete next[target.id];
                            return next;
                          });
                          showToast(t('toastSaved'));
                        }
                      }}
                      className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                    >
                      {t('saveRequestAction')}
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => {
                      setTabContextMenu(null);
                      setEditingTabId(target.id);
                      setTabRenameDraft(target.name);
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                  >
                    {t('rename')}
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setTabContextMenu(null);
                      duplicateNode(target.id);
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                  >
                    {t('cloneRequest')}
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setTabContextMenu(null);
                      setCodeGenNodeId(target.id);
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                  >
                    {t('codeGenAction')}
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setTabContextMenu(null);
                      handleCopyCurlForNode(target);
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                  >
                    {t('copyAsCurl')}
                  </button>
                  <button
                    type="button"
                    disabled={!isDirty}
                    onClick={() => {
                      setTabContextMenu(null);
                      handleRevertTab(target.id);
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] disabled:opacity-40 disabled:pointer-events-none cursor-pointer"
                  >
                    {t('revertChanges')}
                  </button>
                  <div className="my-1 h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />
                  <button
                    type="button"
                    onClick={() => {
                      setTabContextMenu(null);
                      closeTab(target.id);
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                  >
                    {t('closeTab')}
                  </button>
                  <button
                    type="button"
                    disabled={!hasOthers}
                    onClick={() => {
                      setTabContextMenu(null);
                      closeTabs(openTabs.filter((tid) => tid !== target.id));
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] disabled:opacity-40 disabled:pointer-events-none cursor-pointer"
                  >
                    {t('closeOthers')}
                  </button>
                  <button
                    type="button"
                    disabled={!hasLeft}
                    onClick={() => {
                      setTabContextMenu(null);
                      closeTabs(openTabs.slice(0, idx));
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] disabled:opacity-40 disabled:pointer-events-none cursor-pointer"
                  >
                    {t('closeLeft')}
                  </button>
                  <button
                    type="button"
                    disabled={!hasRight}
                    onClick={() => {
                      setTabContextMenu(null);
                      closeTabs(openTabs.slice(idx + 1));
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] disabled:opacity-40 disabled:pointer-events-none cursor-pointer"
                  >
                    {t('closeRight')}
                  </button>
                  <button
                    type="button"
                    disabled={savedTabIds.length === 0}
                    onClick={() => {
                      setTabContextMenu(null);
                      closeTabs(savedTabIds);
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left hover:bg-[var(--surface-hover)] text-[var(--text-primary)] disabled:opacity-40 disabled:pointer-events-none cursor-pointer"
                  >
                    {t('closeSaved')}
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setTabContextMenu(null);
                      closeTabs([...openTabs]);
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left text-rose-500 hover:bg-rose-500/10 cursor-pointer"
                  >
                    {t('closeAll')}
                  </button>
                </>
              );
            })()}
          </div>
        )}

        {/* Sidebar Context Menu (Node or Blank Area) */}
        {contextMenu && (
          <div
            onClick={(e) => e.stopPropagation()}
            style={{
              top: Math.min(contextMenu.y, window.innerHeight - 250),
              left: Math.min(contextMenu.x, window.innerWidth - 180),
              backgroundColor: 'var(--surface-elevated)',
              boxShadow: 'var(--popover-shadow)',
            }}
            className="animate-wepost-pop fixed w-44 rounded-xl p-1 text-xs z-50 select-none"
          >
            {(() => {
              if (contextMenu.nodeId === null) {
                return (
                  <>
                    <button
                      type="button"
                      onClick={() => createNode(null, 'collection')}
                      className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                    >
                      <FolderPlus size={12.5} className="text-[var(--text-muted)]" /> {t('newCollection')}
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setContextMenu(null);
                        createDraftRequest();
                      }}
                      className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                    >
                      <FilePlus size={12.5} className="text-[var(--text-muted)]" /> {t('newRequest')}
                    </button>
                    <div className="my-1 h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />
                    <button
                      type="button"
                      onClick={() => {
                        setContextMenu(null);
                        setCurlModalOpen(true);
                      }}
                      className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                    >
                      <Terminal size={12.5} className="text-[var(--text-muted)]" /> {t('importCurl')}
                    </button>
                  </>
                );
              }
              const target = nodes.find((n) => n.id === contextMenu.nodeId);
              if (!target) return null;
              const parentForNew = target.type === 'request' ? target.parentId : target.id;
              return (
                <>
                  <button
                    type="button"
                    onClick={() => createNode(parentForNew, 'request')}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                  >
                    <FilePlus size={12.5} className="text-[var(--text-muted)]" /> {t('newRequest')}
                  </button>
                  {target.type !== 'request' && (
                    <>
                      <button
                        type="button"
                        onClick={() => {
                          setContextMenu(null);
                          void handleRunCollection(target.id);
                        }}
                        className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                      >
                        <Play size={12.5} className="text-[var(--text-muted)]" /> {t('runCollection')}
                      </button>
                      <button
                        type="button"
                        onClick={() => createNode(target.id, 'folder')}
                        className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                      >
                        <FolderPlus size={12.5} className="text-[var(--text-muted)]" /> {t('newFolder')}
                      </button>
                      {target.type === 'collection' && (
                        <button
                          type="button"
                          onClick={() => createNode(null, 'collection')}
                          className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                        >
                          <FolderPlus size={12.5} className="text-[var(--text-muted)]" /> {t('newCollection')}
                        </button>
                      )}
                    </>
                  )}
                  {target.type === 'request' && (
                    <>
                      <button
                        type="button"
                        onClick={() => duplicateNode(target.id)}
                        className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                      >
                        <Copy size={12.5} className="text-[var(--text-muted)]" /> {t('duplicate')}
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setCodeGenNodeId(target.id);
                          setContextMenu(null);
                        }}
                        className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                      >
                        <Code2 size={12.5} className="text-[var(--text-muted)]" /> {t('codeGenAction')}
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          handleCopyCurlForNode(target);
                          setContextMenu(null);
                        }}
                        className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                      >
                        <Terminal size={12.5} className="text-[var(--text-muted)]" /> {t('copyAsCurl')}
                      </button>
                    </>
                  )}
                  <button
                    type="button"
                    onClick={() => {
                      setRenamingId(target.id);
                      setRenameText(target.name);
                      setContextMenu(null);
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                  >
                    <Edit3 size={12.5} className="text-[var(--text-muted)]" /> {t('rename')}
                  </button>
                  <div className="my-1 h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />
                  <button
                    type="button"
                    onClick={() => {
                      setContextMenu(null);
                      setPendingDeleteId(target.id);
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 text-rose-500 hover:bg-rose-500/10 cursor-pointer"
                  >
                    <Trash2 size={12.5} /> {t('delete')}
                  </button>
                </>
              );
            })()}
          </div>
        )}

        {/* Modals */}
        {envModalOpen && (
          <EnvModal
            open={envModalOpen}
            envs={envs}
            activeEnvId={activeEnvId}
            onChangeEnvs={setEnvs}
            onSelectActiveEnv={setActiveEnvId}
            onClose={() => setEnvModalOpen(false)}
          />
        )}

        {cookiesModalOpen && (
          <CookiesModal
            open={cookiesModalOpen}
            cookies={cookies}
            enabled={cookieJarEnabled}
            onToggleEnabled={setCookieJarEnabled}
            onChangeCookies={setCookies}
            onClose={() => setCookiesModalOpen(false)}
          />
        )}

        {curlModalOpen && (
          <CurlImportModal
            open={curlModalOpen}
            onImport={handleImportCurl}
            onClose={() => setCurlModalOpen(false)}
          />
        )}

        {paletteOpen && (
          <CommandPalette
            open={paletteOpen}
            dark={dark}
            nodes={nodes}
            envs={envs}
            activeEnvId={activeEnvId}
            onClose={() => setPaletteOpen(false)}
            onSelectRequest={selectNode}
            onNewRequest={createDraftRequest}
            onImportCurl={() => setCurlModalOpen(true)}
            onImportCollection={() => collectionImportInputRef.current?.click()}
            onImportBrunoFolder={() => void handleImportBrunoFolder()}
            onOpenFolder={handleOpenWorkspaceFolder}
            onOpenEnvs={() => setEnvModalOpen(true)}
            onOpenCookies={() => setCookiesModalOpen(true)}
            onOpenSettings={() => openSettings('general')}
            onSelectEnv={setActiveEnvId}
            onToggleTheme={toggleLightDark}
            onToggleSidebar={() => setSidebarOpen((o) => !o)}
            onToggleSplit={() => setSplitHorizontal((s) => !s)}
          />
        )}

        {settingsOpen && (
          <SettingsModal
            open={settingsOpen}
            initialTab={settingsTab}
            language={language}
            themeMode={themeMode}
            colorTheme={colorTheme}
            logoPreset={logoPreset}
            uiFontFamily={uiFontFamily}
            uiFontCustom={uiFontCustom}
            uiFontSize={uiFontSize}
            uiDensity={uiDensity}
            treeIndent={treeIndent}
            editorFontFamily={editorFontFamily}
            editorFontSize={editorFontSize}
            customBackground={customBackground}
            defaultWordWrap={defaultWordWrap}
            showInlineTabAdd={showInlineTabAdd}
            showKvFooterBulk={showKvFooterBulk}
            cookieJarEnabled={cookieJarEnabled}
            timeoutMs={timeoutMs}
            connectTimeoutMs={connectTimeoutMs}
            verifySsl={verifySsl}
            followRedirects={followRedirects}
            proxyMode={proxyMode}
            customProxyUrl={customProxyUrl}
            noProxy={noProxy}
            mtls={mtls}
            workspacePath={workspacePath}
            workspaceName={workspaceName}
            historyCount={history.length}
            appVersion={APP_VERSION}
            updateInfo={updateInfo}
            checkingUpdate={checkingUpdate}
            onCheckUpdate={() => {
              setSettingsOpen(false);
              void handleCheckUpdate(false);
            }}
            onChangeLanguage={setLanguage}
            onChangeThemeMode={setThemeMode}
            onChangeColorTheme={setColorTheme}
            onChangeLogoPreset={setLogoPreset}
            onChangeUiFontFamily={setUiFontFamily}
            onChangeUiFontCustom={setUiFontCustom}
            onChangeUiFontSize={setUiFontSize}
            onChangeUiDensity={setUiDensity}
            onChangeTreeIndent={setTreeIndent}
            onChangeEditorFontFamily={setEditorFontFamily}
            onChangeEditorFontSize={setEditorFontSize}
            onChangeCustomBackground={setCustomBackground}
            onResetAppearance={handleResetAppearance}
            onChangeDefaultWordWrap={setDefaultWordWrap}
            onChangeShowInlineTabAdd={setShowInlineTabAdd}
            onChangeShowKvFooterBulk={setShowKvFooterBulk}
            onChangeCookieJarEnabled={setCookieJarEnabled}
            onChangeTimeoutMs={setTimeoutMs}
            onChangeConnectTimeoutMs={setConnectTimeoutMs}
            onChangeVerifySsl={setVerifySsl}
            onChangeFollowRedirects={setFollowRedirects}
            onChangeProxyMode={setProxyMode}
            onChangeCustomProxyUrl={setCustomProxyUrl}
            onChangeNoProxy={setNoProxy}
            onChangeMtls={setMtls}
            onOpenWorkspaceFolder={handleOpenWorkspaceFolder}
            onRevealWorkspace={handleRevealWorkspace}
            onDisconnectWorkspace={() => {
              setWorkspacePath(null);
              setWorkspaceName(null);
              setSyncStatus('local');
              showToast(t('disconnectFolder'));
            }}
            onExportBackup={handleExportBackup}
            onImportBackup={handleImportBackup}
            onClearHistory={() => {
              setHistory([]);
              showToast(t('toastHistoryCleared'));
            }}
            plugins={plugins}
            onImportPluginZip={handleImportPluginZip}
            onImportPluginFolder={handleImportPluginFolder}
            onTogglePluginEnabled={handleTogglePluginEnabled}
            onSavePluginConfig={handleSavePluginConfig}
            onUninstallPlugin={handleUninstallPlugin}
            onClose={() => setSettingsOpen(false)}
          />
        )}

        {saveModalNodeId && (() => {
          const target = nodes.find((n) => n.id === saveModalNodeId);
          if (!target) return null;
          return (
            <SaveRequestModal
              open={true}
              initialName={target.name}
              nodes={nodes}
              onSave={(name, parentId) => handleConfirmSaveDraft(target.id, name, parentId)}
              onCreateFolder={handleCreateFolderFromSaveModal}
              onClose={() => {
                closeAfterSaveTabIdRef.current = null;
                setSaveModalNodeId(null);
              }}
            />
          );
        })()}

        {/* Unsaved Tab Close Confirmation Dialog */}
        {pendingCloseTabs && (() => {
          const unsavedIds = pendingCloseTabs.filter((id) => isTabMeaningfullyUnsaved(id));
          const firstUnsavedNode = nodes.find((n) => n.id === unsavedIds[0]);
          const singleDraftToSave =
            unsavedIds.length === 1 && firstUnsavedNode?.isDraft ? firstUnsavedNode : null;

          const handleSaveAndClose = () => {
            const targetIds = pendingCloseTabs;
            setPendingCloseTabs(null);
            if (singleDraftToSave) {
              const otherIds = targetIds.filter((id) => id !== singleDraftToSave.id);
              if (otherIds.length > 0) forceCloseTabs(otherIds, false);
              closeAfterSaveTabIdRef.current = singleDraftToSave.id;
              setActiveId(singleDraftToSave.id);
              setSaveModalNodeId(singleDraftToSave.id);
              return;
            }
            // Save all modified saved tabs & close them; keep any remaining unsaved drafts open for explicit save
            const unsavedDraftIds = targetIds.filter((id) => {
              const n = nodes.find((item) => item.id === id);
              return n?.isDraft && isTabMeaningfullyUnsaved(id);
            });
            const closableIds = targetIds.filter((id) => !unsavedDraftIds.includes(id));
            if (closableIds.length > 0) {
              forceCloseTabs(closableIds, false);
              showToast(t('toastSaved'));
            }
            if (unsavedDraftIds.length > 0) {
              closeAfterSaveTabIdRef.current = unsavedDraftIds[0];
              setActiveId(unsavedDraftIds[0]);
              setSaveModalNodeId(unsavedDraftIds[0]);
            }
          };

          const handleDontSaveAndClose = () => {
            const targetIds = pendingCloseTabs;
            setPendingCloseTabs(null);
            forceCloseTabs(targetIds, true);
          };

          return (
            <div
              onMouseDown={(e) => {
                if (e.target === e.currentTarget) {
                  e.preventDefault();
                  setPendingCloseTabs(null);
                }
              }}
              className="animate-wepost-backdrop fixed inset-0 bg-black/35 backdrop-blur-[2px] flex items-center justify-center z-50 p-4 select-none"
            >
              <div
                className="animate-wepost-modal w-full max-w-[370px] rounded-[10px] p-5 space-y-4 border"
                style={{
                  backgroundColor: 'var(--surface-elevated)',
                  borderColor: 'var(--border-subtle)',
                  boxShadow: 'var(--popover-shadow)',
                }}
              >
                <div className="space-y-1.5">
                  <div className="text-[13.5px] font-semibold text-[var(--text-primary)]">
                    {t('unsavedCloseTitle')}
                  </div>
                  <p className="text-[12.5px] leading-relaxed text-[var(--text-secondary)]">
                    {unsavedIds.length <= 1
                      ? t('unsavedCloseSingleDesc', {
                          name: firstUnsavedNode?.name || t('untitledPrefix'),
                        })
                      : t('unsavedCloseMultiDesc', { count: unsavedIds.length })}
                  </p>
                </div>
                <div className="flex items-center justify-between gap-2 pt-1">
                  <button
                    type="button"
                    onClick={handleDontSaveAndClose}
                    className="h-7 px-3 rounded-[6px] text-xs font-medium text-rose-600 dark:text-rose-400 hover:bg-rose-500/10 transition-colors cursor-pointer"
                  >
                    {t('dontSaveBtn')}
                  </button>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => setPendingCloseTabs(null)}
                      className="h-7 px-3 rounded-[6px] text-xs font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                    >
                      {t('cancel')}
                    </button>
                    <button
                      type="button"
                      autoFocus
                      onClick={handleSaveAndClose}
                      className="h-7 px-3.5 rounded-[6px] text-xs font-medium transition-colors cursor-pointer"
                      style={{
                        backgroundColor: 'var(--accent-solid)',
                        color: 'var(--accent-solid-fg)',
                      }}
                    >
                      {t('saveAndCloseBtn')}
                    </button>
                  </div>
                </div>
              </div>
            </div>
          );
        })()}

        {/* Multi-Language Code Generation Modal */}
        <CodeGenModal
          open={Boolean(codeGenNodeId)}
          node={codeGenNodeId ? nodes.find((n) => n.id === codeGenNodeId) || null : null}
          activeEnv={activeEnv}
          dark={dark}
          onClose={() => setCodeGenNodeId(null)}
          onNotify={showToast}
        />

        {/* Software Update Modal */}
        {updateModalOpen && (
          <UpdateModal
            open={updateModalOpen}
            currentVersion={APP_VERSION}
            updateInfo={updateInfo}
            checking={checkingUpdate}
            error={updateError}
            proxyMode={proxyMode}
            customProxyUrl={customProxyUrl}
            onCheckNow={() => void handleCheckUpdate(false)}
            onSkipVersion={handleSkipUpdateVersion}
            onClose={() => setUpdateModalOpen(false)}
            onNotify={showToast}
          />
        )}

        {/* Local Rust Mock Server Modal */}
        <MockServerModal
          open={mockModalOpen}
          tree={nodes}
          onClose={() => setMockModalOpen(false)}
          onStatusChange={(s) => setMockRunning(s.running)}
          onNotify={showToast}
        />

        {/* Multi-Step Test Flow Orchestration Modal */}
        <FlowRunnerModal
          open={flowModalOpen}
          nodes={nodes}
          activeEnv={activeEnv}
          proxyMode={proxyMode}
          customProxyUrl={customProxyUrl}
          noProxy={noProxy}
          timeoutMs={timeoutMs}
          connectTimeoutMs={connectTimeoutMs}
          verifySsl={verifySsl}
          followRedirects={followRedirects}
          onClose={() => setFlowModalOpen(false)}
        />

        {/* Delete Confirmation Dialog */}
        {pendingDeleteId && (() => {
          const target = nodes.find((n) => n.id === pendingDeleteId);
          if (!target) return null;
          const descIds = new Set<string>([target.id]);
          let foundMore = true;
          while (foundMore) {
            foundMore = false;
            for (const n of nodes) {
              if (!n.isDraft && n.parentId && descIds.has(n.parentId) && !descIds.has(n.id)) {
                descIds.add(n.id);
                foundMore = true;
              }
            }
          }
          const childCount = descIds.size - 1;
          return (
            <div
              onMouseDown={(e) => {
                if (e.target === e.currentTarget) {
                  e.preventDefault();
                  setPendingDeleteId(null);
                }
              }}
              className="animate-wepost-backdrop fixed inset-0 bg-black/35 backdrop-blur-[2px] flex items-center justify-center z-50 p-4 select-none"
            >
              <div
                className="animate-wepost-modal w-full max-w-[350px] rounded-[10px] p-5 space-y-4 border"
                style={{
                  backgroundColor: 'var(--surface-elevated)',
                  borderColor: 'var(--border-subtle)',
                  boxShadow: 'var(--popover-shadow)',
                }}
              >
                <div className="space-y-1.5">
                  <div className="text-[13.5px] font-semibold text-[var(--text-primary)]">
                    {t('confirmDeleteTitle', { name: target.name })}
                  </div>
                  <p className="text-[12.5px] leading-relaxed text-[var(--text-secondary)]">
                    {childCount > 0
                      ? t('confirmDeleteWithChildren', { count: childCount })
                      : t('confirmDeleteLeaf')}
                  </p>
                </div>
                <div className="flex items-center justify-end gap-2 pt-1">
                  <button
                    type="button"
                    onMouseDown={(e) => {
                      e.preventDefault();
                      setPendingDeleteId(null);
                    }}
                    onClick={() => setPendingDeleteId(null)}
                    className="h-7 px-3 rounded-[6px] text-xs font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                  >
                    {t('cancel')}
                  </button>
                  <button
                    type="button"
                    autoFocus
                    onMouseDown={(e) => {
                      e.preventDefault();
                      deleteNode(target.id);
                    }}
                    onClick={() => deleteNode(target.id)}
                    className="h-7 px-3 rounded-[6px] text-xs font-medium bg-rose-600 hover:bg-rose-500 text-white transition-colors cursor-pointer"
                  >
                    {t('confirmDeleteBtn')}
                  </button>
                </div>
              </div>
            </div>
          );
        })()}

        {/* WSDL / SOAP Import Modal */}
        <WsdlImportModal
          open={wsdlModalOpen}
          proxyMode={proxyMode}
          customProxyUrl={customProxyUrl}
          noProxy={noProxy}
          verifySsl={verifySsl}
          onImport={applyImportedCollection}
          onClose={() => setWsdlModalOpen(false)}
        />

        {/* Hidden file input for Postman / OpenAPI / WSDL / single .bru import */}
        <input
          ref={collectionImportInputRef}
          type="file"
          accept=".json,.bru,.wsdl,.xml,application/json,application/xml,text/xml,text/plain"
          onChange={(e) => {
            const file = e.target.files?.[0];
            if (file) {
              handleImportExternalCollection(file);
              e.target.value = '';
            }
          }}
          className="hidden"
        />

        {/* Minimal Floating Toast */}
        {toast && (
          <div
            className="animate-wepost-toast fixed bottom-5 right-5 px-3.5 py-2 rounded-[8px] text-xs font-medium z-50"
            style={{
              backgroundColor: 'var(--accent-solid)',
              color: 'var(--accent-solid-fg)',
              boxShadow: '0 8px 24px -4px rgba(0, 0, 0, 0.25)',
            }}
          >
            {toast}
          </div>
        )}
      </div>
    </I18nContext.Provider>
  );
}

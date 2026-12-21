import React, { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  Check,
  Copy,
  Download,
  ExternalLink,
  FileArchive,
  FolderOpen,
  FolderSync,
  Globe,
  Image,
  Keyboard,
  Palette,
  Plug,
  RotateCcw,
  Settings2,
  Sliders,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import type {
  BackgroundFit,
  BackgroundPosition,
  BackgroundScope,
  ColorTheme,
  CustomBackgroundConfig,
  EditorFontPreset,
  InstalledPlugin,
  Language,
  LogoPreset,
  MtlsConfig,
  ProxyMode,
  ThemeMode,
  UiDensity,
  UiFontPreset,
  UpdateCheckResult,
} from '../types';
import { useI18n } from '../utils/i18n';
import { formatShortcut } from '../utils/platform';
import { WePostLogo } from './WePostLogo';

export type SettingsTab = 'general' | 'appearance' | 'network' | 'plugins' | 'workspace' | 'shortcuts';

interface SettingsModalProps {
  open: boolean;
  initialTab?: SettingsTab;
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
  customBackground: CustomBackgroundConfig;
  defaultWordWrap: boolean;
  showInlineTabAdd: boolean;
  showKvFooterBulk: boolean;
  cookieJarEnabled: boolean;
  timeoutMs: number;
  connectTimeoutMs: number;
  verifySsl: boolean;
  followRedirects: boolean;
  proxyMode: ProxyMode;
  customProxyUrl: string;
  noProxy: string;
  mtls: MtlsConfig;
  workspacePath: string | null;
  workspaceName: string | null;
  historyCount: number;
  appVersion: string;
  updateInfo: UpdateCheckResult | null;
  checkingUpdate: boolean;
  onCheckUpdate: () => void;
  onChangeLanguage: (lang: Language) => void;
  onChangeThemeMode: (mode: ThemeMode) => void;
  onChangeColorTheme: (theme: ColorTheme) => void;
  onChangeLogoPreset: (logo: LogoPreset) => void;
  onChangeUiFontFamily: (font: UiFontPreset) => void;
  onChangeUiFontCustom: (font: string) => void;
  onChangeUiFontSize: (size: number) => void;
  onChangeUiDensity: (density: UiDensity) => void;
  onChangeTreeIndent: (indent: number) => void;
  onChangeEditorFontFamily: (font: EditorFontPreset) => void;
  onChangeEditorFontSize: (size: number) => void;
  onChangeCustomBackground: (bg: CustomBackgroundConfig) => void;
  onResetAppearance: () => void;
  onChangeDefaultWordWrap: (wrap: boolean) => void;
  onChangeShowInlineTabAdd: (v: boolean) => void;
  onChangeShowKvFooterBulk: (v: boolean) => void;
  onChangeCookieJarEnabled: (enabled: boolean) => void;
  onChangeTimeoutMs: (ms: number) => void;
  onChangeConnectTimeoutMs: (ms: number) => void;
  onChangeVerifySsl: (v: boolean) => void;
  onChangeFollowRedirects: (v: boolean) => void;
  onChangeProxyMode: (mode: ProxyMode) => void;
  onChangeCustomProxyUrl: (url: string) => void;
  onChangeNoProxy: (val: string) => void;
  onChangeMtls: (mtls: MtlsConfig) => void;
  onOpenWorkspaceFolder: () => void;
  onRevealWorkspace: () => void;
  onDisconnectWorkspace: () => void;
  onExportBackup: () => void;
  onImportBackup: (file: File) => void;
  onClearHistory: () => void;
  plugins: InstalledPlugin[];
  onImportPluginZip: () => Promise<void>;
  onImportPluginFolder: () => Promise<void>;
  onTogglePluginEnabled: (pluginId: string, enabled: boolean) => Promise<void>;
  onSavePluginConfig: (pluginId: string, config: Record<string, unknown>) => Promise<void>;
  onUninstallPlugin: (pluginId: string) => Promise<void>;
  onClose: () => void;
}

function Switch({ checked, onChange }: { checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      onClick={() => onChange(!checked)}
      className="w-9 h-5 rounded-full p-0.5 transition-colors cursor-pointer shrink-0 flex items-center"
      style={{
        backgroundColor: checked ? 'var(--accent-solid)' : 'var(--surface-active)',
      }}
    >
      <span
        className={`w-4 h-4 rounded-full transition-transform shadow-xs ${
          checked ? 'translate-x-4' : 'translate-x-0'
        }`}
        style={{
          backgroundColor: checked ? 'var(--accent-solid-fg)' : 'var(--surface-bg)',
        }}
      />
    </button>
  );
}

export function SettingsModal({
  open,
  initialTab = 'general',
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
  defaultWordWrap,
  showInlineTabAdd,
  showKvFooterBulk,
  cookieJarEnabled,
  timeoutMs,
  connectTimeoutMs,
  verifySsl,
  followRedirects,
  proxyMode,
  customProxyUrl,
  noProxy,
  mtls,
  workspacePath,
  workspaceName,
  historyCount,
  appVersion,
  updateInfo,
  checkingUpdate,
  onCheckUpdate,
  onChangeLanguage,
  onChangeThemeMode,
  onChangeColorTheme,
  onChangeLogoPreset,
  onChangeUiFontFamily,
  onChangeUiFontCustom,
  onChangeUiFontSize,
  onChangeUiDensity,
  onChangeTreeIndent,
  onChangeEditorFontFamily,
  onChangeEditorFontSize,
  onChangeCustomBackground,
  onResetAppearance,
  onChangeDefaultWordWrap,
  onChangeShowInlineTabAdd,
  onChangeShowKvFooterBulk,
  onChangeCookieJarEnabled,
  onChangeTimeoutMs,
  onChangeConnectTimeoutMs,
  onChangeVerifySsl,
  onChangeFollowRedirects,
  onChangeProxyMode,
  onChangeCustomProxyUrl,
  onChangeNoProxy,
  onChangeMtls,
  onOpenWorkspaceFolder,
  onRevealWorkspace,
  onDisconnectWorkspace,
  onExportBackup,
  onImportBackup,
  onClearHistory,
  plugins,
  onImportPluginZip,
  onImportPluginFolder,
  onTogglePluginEnabled,
  onSavePluginConfig,
  onUninstallPlugin,
  onClose,
}: SettingsModalProps) {
  const { t } = useI18n();
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const [copiedMcp, setCopiedMcp] = useState(false);
  const [editingPluginId, setEditingPluginId] = useState<string | null>(null);
  const [pluginConfigDraft, setPluginConfigDraft] = useState<Record<string, unknown>>({});
  const [confirmUninstallId, setConfirmUninstallId] = useState<string | null>(null);
  const [importingPlugin, setImportingPlugin] = useState(false);
  const [bgError, setBgError] = useState<string | null>(null);
  const [bgDragging, setBgDragging] = useState(false);
  const [velaDetect, setVelaDetect] = useState<{
    found: boolean;
    hasLocalStorage: boolean;
    pluginCount: number;
  } | null>(null);
  const [velaMigrating, setVelaMigrating] = useState(false);
  const [velaMigrateMsg, setVelaMigrateMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const bgImageInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!open || tab !== 'workspace') return;
    invoke<{ found: boolean; hasLocalStorage: boolean; pluginCount: number }>('detect_vela_data')
      .then((res) => setVelaDetect(res))
      .catch(() => setVelaDetect({ found: false, hasLocalStorage: false, pluginCount: 0 }));
  }, [open, tab]);

  const handleImportFromVela = async () => {
    setVelaMigrating(true);
    setVelaMigrateMsg(null);
    try {
      const res = await invoke<{
        items: Record<string, string>;
        importedKeys: string[];
        importedPlugins: number;
      }>('import_vela_data', { includePlugins: true });

      const entries = Object.entries(res.items || {});
      const hasV3Workspaces = Boolean(res.items?.['wepost.v3.workspaces']);

      // Prioritize core workspace/env/cookie/prefs keys first so quota is never wasted on legacy duplicates
      const priorityOrder = [
        'wepost.v3.workspaces',
        'wepost.v3.activeWorkspace',
        'wepost.v2.envs',
        'wepost.v2.activeEnv',
        'wepost.v2.cookies',
        'wepost.v2.workspacePath',
        'wepost.v2.prefs',
        'wepost.v2.history',
        'wepost_codegen_target_v1',
        'wepost.v2.nodes',
      ];
      entries.sort(([a], [b]) => {
        const ia = priorityOrder.indexOf(a);
        const ib = priorityOrder.indexOf(b);
        return (ia === -1 ? 999 : ia) - (ib === -1 ? 999 : ib);
      });

      let written = 0;
      for (const [k, v] of entries) {
        if (k === 'wepost.v2.nodes' && hasV3Workspaces) {
          continue;
        }
        try {
          localStorage.setItem(k, v);
          written++;
        } catch {
          // If prefs contains a large custom background image that exceeds quota, retry without imageDataUrl
          if (k === 'wepost.v2.prefs') {
            try {
              const parsed = JSON.parse(v) as Record<string, unknown>;
              if (parsed.customBackground && typeof parsed.customBackground === 'object') {
                (parsed.customBackground as Record<string, unknown>).imageDataUrl = '';
                (parsed.customBackground as Record<string, unknown>).enabled = false;
              }
              localStorage.setItem(k, JSON.stringify(parsed));
              written++;
            } catch {
              // skip if still over quota
            }
          }
        }
      }

      if (written === 0 && res.importedPlugins === 0) {
        setVelaMigrateMsg({
          ok: false,
          text:
            language === 'zh'
              ? '未读取到可导入的 Vela 数据'
              : 'No importable Vela data was found',
        });
        setVelaMigrating(false);
        return;
      }

      setVelaMigrateMsg({
        ok: true,
        text:
          language === 'zh'
            ? `已成功导入 ${written} 项本地数据${res.importedPlugins > 0 ? `及 ${res.importedPlugins} 个插件` : ''}，正在刷新应用...`
            : `Imported ${written} data item(s)${res.importedPlugins > 0 ? ` and ${res.importedPlugins} plugin(s)` : ''}. Reloading...`,
      });
      setTimeout(() => {
        window.location.reload();
      }, 650);
    } catch (e) {
      setVelaMigrateMsg({
        ok: false,
        text:
          language === 'zh' ? `导入失败：${String(e)}` : `Import failed: ${String(e)}`,
      });
      setVelaMigrating(false);
    }
  };

  const handleBackgroundFile = (file: File) => {
    setBgError(null);
    if (!file.type.startsWith('image/')) {
      setBgError(language === 'zh' ? '请选择图片文件（PNG / JPG / WebP 等）' : 'Please select an image file');
      return;
    }
    const reader = new FileReader();
    reader.onerror = () => {
      setBgError(language === 'zh' ? '读取图片失败，请重试' : 'Failed to read image file');
    };
    reader.onload = () => {
      const rawUrl = typeof reader.result === 'string' ? reader.result : '';
      if (!rawUrl.startsWith('data:image/')) {
        setBgError(language === 'zh' ? '不支持的图片格式' : 'Unsupported image format');
        return;
      }
      const img = new window.Image();
      img.onload = () => {
        const maxDim = 1920;
        let finalUrl = rawUrl;
        if (img.width > maxDim || img.height > maxDim || file.size > 600_000) {
          const scale = Math.min(1, maxDim / Math.max(img.width, img.height));
          const canvas = document.createElement('canvas');
          canvas.width = Math.max(1, Math.round(img.width * scale));
          canvas.height = Math.max(1, Math.round(img.height * scale));
          const ctx = canvas.getContext('2d');
          if (ctx) {
            ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
            finalUrl = canvas.toDataURL('image/webp', 0.84);
          }
        }
        if (finalUrl.length > 2_500_000) {
          setBgError(
            language === 'zh'
              ? '图片体积过大，请选择更小的图片（压缩后需小于 2.5 MB）'
              : 'Image is too large even after compression (max 2.5 MB)'
          );
          return;
        }
        onChangeCustomBackground({
          ...customBackground,
          enabled: true,
          imageDataUrl: finalUrl,
          fileName: file.name,
        });
      };
      img.onerror = () => {
        setBgError(language === 'zh' ? '图片解析失败，请更换其他图片' : 'Could not decode image');
      };
      img.src = rawUrl;
    };
    reader.readAsDataURL(file);
  };

  const handlePickBackgroundImage = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (file) handleBackgroundFile(file);
  };

  if (!open) return null;

  const navItems: { id: SettingsTab; label: string; icon: React.ReactNode }[] = [
    { id: 'general', label: t('settingsGeneral'), icon: <Sliders size={13.5} /> },
    { id: 'appearance', label: t('settingsAppearance'), icon: <Palette size={13.5} /> },
    { id: 'network', label: t('settingsNetwork'), icon: <Globe size={13.5} /> },
    { id: 'plugins', label: t('settingsPlugins'), icon: <Plug size={13.5} /> },
    { id: 'workspace', label: t('settingsWorkspace'), icon: <FolderSync size={13.5} /> },
    { id: 'shortcuts', label: t('settingsShortcuts'), icon: <Keyboard size={13.5} /> },
  ];

  const shortcuts: { keys: string; desc: string }[] = [
    { keys: formatShortcut('↵'), desc: t('send') },
    { keys: formatShortcut('K'), desc: t('quickSwitcher') },
    { keys: formatShortcut('S'), desc: t('shortcutSave') },
    { keys: formatShortcut(','), desc: t('openSettings') },
    { keys: formatShortcut('N'), desc: t('newRequest') },
    { keys: formatShortcut('I'), desc: t('importCurl') },
    { keys: formatShortcut('B'), desc: t('toggleSidebar') },
    { keys: formatShortcut('\\'), desc: t('toggleSplit') },
    { keys: formatShortcut('W'), desc: language === 'zh' ? '关闭当前标签页' : 'Close active tab' },
    { keys: formatShortcut('F'), desc: t('searchResponse') },
    {
      keys: formatShortcut('+ / - / 0'),
      desc: language === 'zh' ? '放大 / 缩小 / 重置响应与代码字号' : 'Zoom in / out / reset code font size',
    },
  ];

  const handleFileChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (file) {
      onImportBackup(file);
      e.target.value = '';
    }
  };

  return (
    <div
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          e.preventDefault();
          onClose();
        }
      }}
      className="animate-wepost-backdrop fixed inset-0 bg-black/15 flex items-center justify-center z-50 p-4"
    >
      <div
        className="animate-wepost-modal w-full max-w-[720px] h-[520px] rounded-[10px] overflow-hidden flex flex-col border"
        style={{
          backgroundColor: 'var(--surface-elevated)',
          borderColor: 'var(--border-subtle)',
          boxShadow: 'var(--popover-shadow)',
        }}
      >
        {/* Header */}
        <div
          className="h-11 px-4 border-b flex items-center justify-between shrink-0"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <span className="text-[13px] font-semibold text-[var(--text-primary)]">
            {t('settingsTitle')}
          </span>
          <button
            type="button"
            onMouseDown={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onClose();
            }}
            onClick={onClose}
            className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <X size={14} />
          </button>
        </div>

        {/* Two-pane body */}
        <div className="flex-1 flex min-h-0">
          {/* Left nav */}
          <nav
            className="w-44 shrink-0 border-r p-2.5 space-y-0.5 select-none"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--shell-bg)',
            }}
          >
            {navItems.map((item) => {
              const active = tab === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  onMouseDown={(e) => {
                    e.preventDefault();
                    setTab(item.id);
                  }}
                  onClick={() => setTab(item.id)}
                  className={`w-full h-8 px-2.5 rounded-lg flex items-center gap-2 text-xs transition-colors cursor-pointer ${
                    active
                      ? 'text-[var(--text-primary)] font-medium'
                      : 'text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
                  }`}
                  style={{
                    backgroundColor: active ? 'var(--surface-active)' : undefined,
                  }}
                >
                  <span className="text-[var(--text-muted)]">{item.icon}</span>
                  <span className="truncate">{item.label}</span>
                </button>
              );
            })}
          </nav>

          {/* Right settings content */}
          <div className="flex-1 overflow-y-auto p-5 space-y-5">
            {tab === 'general' && (
              <>
                {/* Language */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('languageLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('languageDesc')}
                    </div>
                  </div>
                  <div
                    className="inline-flex p-0.5 rounded-[6px] shrink-0"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {(
                      [
                        { id: 'zh', label: '简体中文' },
                        { id: 'en', label: 'English' },
                      ] as const
                    ).map((opt) => {
                      const sel = language === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          onClick={() => onChangeLanguage(opt.id)}
                          className={`h-7 px-3 rounded-[4px] text-xs transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium shadow-xs'
                              : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                          }`}
                          style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Default Word Wrap */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('wordWrapLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('wordWrapDesc')}
                    </div>
                  </div>
                  <Switch checked={defaultWordWrap} onChange={onChangeDefaultWordWrap} />
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Auto-manage Cookies */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('cookieJarSettingLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('cookieJarSettingDesc')}
                    </div>
                  </div>
                  <Switch checked={cookieJarEnabled} onChange={onChangeCookieJarEnabled} />
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Inline New Tab + Button */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('inlineTabAddLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('inlineTabAddDesc')}
                    </div>
                  </div>
                  <Switch checked={showInlineTabAdd} onChange={onChangeShowInlineTabAdd} />
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* KV Table Footer Bulk Edit Button */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('kvFooterBulkLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('kvFooterBulkDesc')}
                    </div>
                  </div>
                  <Switch checked={showKvFooterBulk} onChange={onChangeShowKvFooterBulk} />
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Software Updates */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)] flex items-center gap-2">
                      <span>{t('updateSettingLabel')}</span>
                      <span className="font-mono-code text-[11px] text-[var(--text-muted)] font-normal">
                        v{appVersion}
                      </span>
                      {updateInfo?.hasUpdate && (
                        <span className="px-1.5 py-px rounded-full text-[10px] font-mono-code bg-emerald-500/12 text-emerald-700 dark:text-emerald-300">
                          → v{updateInfo.latestVersion}
                        </span>
                      )}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('updateSettingDesc')}
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={checkingUpdate}
                    onClick={onCheckUpdate}
                    className="h-7 px-3 rounded-[6px] border text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50 transition-colors cursor-pointer shrink-0"
                    style={{
                      borderColor: 'var(--border-subtle)',
                      backgroundColor: 'var(--surface-bg)',
                    }}
                  >
                    {checkingUpdate ? t('updateChecking') : t('updateCheckNow')}
                  </button>
                </div>
              </>
            )}

            {tab === 'appearance' && (
              <>
                {/* Theme */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('appearanceLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('appearanceDesc')}
                    </div>
                  </div>
                  <div
                    className="inline-flex p-0.5 rounded-[6px] shrink-0"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {(
                      [
                        { id: 'system', label: t('themeSystem') },
                        { id: 'light', label: t('themeLight') },
                        { id: 'dark', label: t('themeDark') },
                      ] as const
                    ).map((opt) => {
                      const sel = themeMode === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          onClick={() => onChangeThemeMode(opt.id)}
                          className={`h-7 px-2.5 rounded-[4px] text-xs transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium shadow-xs'
                              : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                          }`}
                          style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Color Theme Swatches */}
                <div className="space-y-2.5">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('colorThemeLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('colorThemeDesc')}
                    </div>
                  </div>
                  <div className="grid grid-cols-3 gap-2">
                    {(
                      [
                        { id: 'graphite', label: t('themeColorGraphite'), swatch: '#18181b', tint: '#f1f2f5' },
                        { id: 'ocean', label: t('themeColorOcean'), swatch: '#2563eb', tint: '#eaf0f7' },
                        { id: 'violet', label: t('themeColorViolet'), swatch: '#7c3aed', tint: '#eeecf7' },
                        { id: 'emerald', label: t('themeColorEmerald'), swatch: '#059669', tint: '#e9f2ee' },
                        { id: 'amber', label: t('themeColorAmber'), swatch: '#d97706', tint: '#f2ede4' },
                        { id: 'rose', label: t('themeColorRose'), swatch: '#e11d48', tint: '#f3eaec' },
                      ] as const
                    ).map((opt) => {
                      const sel = colorTheme === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          onClick={() => onChangeColorTheme(opt.id)}
                          className={`h-9 px-2.5 rounded-[7px] border flex items-center justify-between gap-2 text-xs transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium'
                              : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                          }`}
                          style={{
                            borderColor: sel ? 'var(--accent-solid)' : 'var(--border-subtle)',
                            backgroundColor: sel ? 'var(--surface-subtle)' : 'var(--surface-bg)',
                          }}
                        >
                          <span className="flex items-center gap-2 min-w-0">
                            <span
                              className="w-4 h-4 rounded-full shrink-0 flex items-center justify-center border"
                              style={{
                                backgroundColor: opt.tint,
                                borderColor: 'var(--border-subtle)',
                              }}
                            >
                              <span
                                className="w-2.5 h-2.5 rounded-full"
                                style={{ backgroundColor: opt.swatch }}
                              />
                            </span>
                            <span className="truncate">{opt.label}</span>
                          </span>
                          {sel && (
                            <Check size={12} className="shrink-0" style={{ color: opt.swatch }} />
                          )}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* App Logo Style Picker */}
                <div className="space-y-2.5">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('logoPresetLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('logoPresetDesc')}
                    </div>
                  </div>
                  <div className="grid grid-cols-3 gap-2">
                    {(
                      [
                        { id: 'sail', label: t('logoSail') },
                        { id: 'origami', label: t('logoOrigami') },
                        { id: 'bolt', label: t('logoBolt') },
                        { id: 'compass', label: t('logoCompass') },
                        { id: 'prism', label: t('logoPrism') },
                        { id: 'terminal', label: t('logoTerminal') },
                      ] as const
                    ).map((opt) => {
                      const sel = logoPreset === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          onClick={() => onChangeLogoPreset(opt.id)}
                          className={`h-9 px-2.5 rounded-[7px] border flex items-center justify-between gap-2 text-xs transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium'
                              : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                          }`}
                          style={{
                            borderColor: sel ? 'var(--accent-solid)' : 'var(--border-subtle)',
                            backgroundColor: sel ? 'var(--surface-subtle)' : 'var(--surface-bg)',
                          }}
                        >
                          <span className="flex items-center gap-2 min-w-0">
                            <span
                              className="w-5 h-5 rounded-[5px] shrink-0 flex items-center justify-center"
                              style={{
                                backgroundColor: sel ? 'var(--accent-solid)' : 'var(--surface-subtle)',
                                color: sel ? 'var(--accent-solid-fg)' : 'var(--text-secondary)',
                              }}
                            >
                              <WePostLogo preset={opt.id} size={12.5} />
                            </span>
                            <span className="truncate">{opt.label}</span>
                          </span>
                          {sel && <Check size={12} className="shrink-0 text-[var(--text-primary)]" />}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* UI Font Family + Custom Font */}
                <div className="space-y-3">
                  <div className="flex items-center justify-between gap-4">
                    <div>
                      <div className="text-[13px] font-medium text-[var(--text-primary)]">
                        {t('uiFontLabel')}
                      </div>
                      <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                        {t('uiFontDesc')}
                      </div>
                    </div>
                    <div
                      className="inline-flex p-0.5 rounded-[6px] shrink-0"
                      style={{ backgroundColor: 'var(--surface-subtle)' }}
                    >
                      {(
                        [
                          { id: 'system', label: t('uiFontSystem') },
                          { id: 'pingfang', label: t('uiFontPingFang') },
                          { id: 'inter', label: t('uiFontInter') },
                          { id: 'mono', label: t('uiFontMono') },
                        ] as const
                      ).map((opt) => {
                        const sel = uiFontFamily === opt.id;
                        return (
                          <button
                            key={opt.id}
                            type="button"
                            onClick={() => onChangeUiFontFamily(opt.id)}
                            className={`h-7 px-2.5 rounded-[4px] text-xs transition-all cursor-pointer ${
                              sel
                                ? 'text-[var(--text-primary)] font-medium shadow-xs'
                                : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                            }`}
                            style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                          >
                            {opt.label}
                          </button>
                        );
                      })}
                    </div>
                  </div>

                  <label className="block space-y-1">
                    <span className="text-[11px] text-[var(--text-muted)]">
                      {t('customFontLabel')}
                    </span>
                    <input
                      value={uiFontCustom}
                      onChange={(e) => onChangeUiFontCustom(e.target.value)}
                      placeholder={t('customFontPlaceholder')}
                      spellCheck={false}
                      className="w-full h-8 px-3 rounded-xl text-xs outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                      style={{
                        backgroundColor: 'var(--surface-subtle)',
                        border: '1px solid var(--border-subtle)',
                      }}
                    />
                  </label>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* UI Font Size */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('uiFontSizeLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('uiFontSizeDesc')}
                    </div>
                  </div>
                  <div
                    className="inline-flex p-0.5 rounded-[6px] shrink-0"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {[11.5, 12, 12.5, 13, 13.5, 14].map((sz) => {
                      const sel = uiFontSize === sz;
                      return (
                        <button
                          key={sz}
                          type="button"
                          onClick={() => onChangeUiFontSize(sz)}
                          className={`h-7 px-2 rounded-[4px] font-mono-code text-[11px] transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium shadow-xs'
                              : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                          }`}
                          style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                        >
                          {sz}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* UI Spacing Density */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('uiDensityLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('uiDensityDesc')}
                    </div>
                  </div>
                  <div
                    className="inline-flex p-0.5 rounded-[6px] shrink-0"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {(
                      [
                        { id: 'compact', label: t('densityCompact') },
                        { id: 'default', label: t('densityDefault') },
                        { id: 'comfortable', label: t('densityComfortable') },
                      ] as const
                    ).map((opt) => {
                      const sel = uiDensity === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          onClick={() => onChangeUiDensity(opt.id)}
                          className={`h-7 px-2.5 rounded-[4px] text-xs transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium shadow-xs'
                              : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                          }`}
                          style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Sidebar Tree Indent */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('treeIndentLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('treeIndentDesc')}
                    </div>
                  </div>
                  <div
                    className="inline-flex p-0.5 rounded-[6px] shrink-0"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {[8, 10, 12, 14, 16].map((px) => {
                      const sel = treeIndent === px;
                      return (
                        <button
                          key={px}
                          type="button"
                          onClick={() => onChangeTreeIndent(px)}
                          className={`h-7 px-2 rounded-[4px] font-mono-code text-[11px] transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium shadow-xs'
                              : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                          }`}
                          style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                        >
                          {px}px
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Editor Font Family */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('editorFontLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('editorFontDesc')}
                    </div>
                  </div>
                  <div
                    className="inline-flex p-0.5 rounded-[6px] shrink-0"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {(
                      [
                        { id: 'sf-mono', label: 'SF Mono' },
                        { id: 'menlo', label: 'Menlo' },
                        { id: 'jetbrains', label: 'JetBrains' },
                        { id: 'fira', label: 'Fira' },
                      ] as const
                    ).map((opt) => {
                      const sel = editorFontFamily === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          onClick={() => onChangeEditorFontFamily(opt.id)}
                          className={`h-7 px-2 rounded-[4px] font-mono-code text-[11px] transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium shadow-xs'
                              : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                          }`}
                          style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Editor Font Size */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('editorFontSizeLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('editorFontSizeDesc')}
                    </div>
                  </div>
                  <div
                    className="inline-flex p-0.5 rounded-[6px] shrink-0"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {[11.5, 12.5, 13.5, 14.5].map((sz) => {
                      const sel = editorFontSize === sz;
                      return (
                        <button
                          key={sz}
                          type="button"
                          onClick={() => onChangeEditorFontSize(sz)}
                          className={`h-7 px-2.5 rounded-[4px] font-mono-code text-[11.5px] transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium shadow-xs'
                              : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                          }`}
                          style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                        >
                          {sz}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Custom Background Image */}
                <div className="space-y-3">
                  <div className="flex items-center justify-between gap-4">
                    <div>
                      <div className="text-[13px] font-medium text-[var(--text-primary)]">
                        {language === 'zh' ? '自定义背景图' : 'Custom Background Image'}
                      </div>
                      <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                        {language === 'zh'
                          ? '选择本地图片并自定义覆盖区域、不透明度与模糊度，浅/深色自动混合保证文字清晰'
                          : 'Pick a local image and customize coverage area, opacity, and blur with crisp text contrast'}
                      </div>
                    </div>
                    <Switch
                      checked={customBackground.enabled && Boolean(customBackground.imageDataUrl)}
                      onChange={(checked) => {
                        if (checked && !customBackground.imageDataUrl) {
                          bgImageInputRef.current?.click();
                        } else {
                          onChangeCustomBackground({ ...customBackground, enabled: checked });
                        }
                      }}
                    />
                  </div>

                  <input
                    ref={bgImageInputRef}
                    type="file"
                    accept="image/*"
                    className="hidden"
                    onChange={handlePickBackgroundImage}
                  />

                  <div
                    onDragOver={(e) => {
                      e.preventDefault();
                      setBgDragging(true);
                    }}
                    onDragLeave={() => setBgDragging(false)}
                    onDrop={(e) => {
                      e.preventDefault();
                      setBgDragging(false);
                      const file = e.dataTransfer.files?.[0];
                      if (file) handleBackgroundFile(file);
                    }}
                    className="flex items-center gap-3 p-2 rounded-[8px] border border-dashed transition-colors hover:border-[var(--border-focus)]"
                    style={{
                      borderColor: bgDragging ? 'var(--accent)' : 'var(--border-subtle)',
                      backgroundColor: bgDragging ? 'var(--surface-subtle)' : undefined,
                    }}
                  >
                    {customBackground.imageDataUrl ? (
                      <div
                        className="w-16 h-10 rounded-[6px] border bg-cover bg-center shrink-0"
                        style={{
                          backgroundImage: `url("${customBackground.imageDataUrl}")`,
                          borderColor: 'var(--border-subtle)',
                        }}
                      />
                    ) : (
                      <div
                        className="w-16 h-10 rounded-[6px] border border-dashed flex items-center justify-center text-[var(--text-muted)] shrink-0"
                        style={{
                          borderColor: 'var(--border-subtle)',
                          backgroundColor: 'var(--surface-subtle)',
                        }}
                      >
                        <Image size={15} />
                      </div>
                    )}
                    <div className="min-w-0 flex-1 flex items-center gap-2 flex-wrap">
                      <button
                        type="button"
                        onClick={() => bgImageInputRef.current?.click()}
                        className="h-7 px-2.5 rounded-[6px] border text-[11.5px] font-medium text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer flex items-center gap-1.5"
                        style={{ borderColor: 'var(--border-subtle)' }}
                      >
                        <Upload size={12} />
                        <span>
                          {customBackground.imageDataUrl
                            ? language === 'zh'
                              ? '更换图片'
                              : 'Change Image'
                            : language === 'zh'
                            ? '选择本地图片'
                            : 'Choose Image'}
                        </span>
                      </button>
                      {customBackground.imageDataUrl && (
                        <button
                          type="button"
                          onClick={() =>
                            onChangeCustomBackground({
                              ...customBackground,
                              enabled: false,
                              imageDataUrl: '',
                              fileName: '',
                            })
                          }
                          className="h-7 px-2.5 rounded-[6px] text-[11.5px] text-rose-500 hover:bg-rose-500/10 cursor-pointer flex items-center gap-1"
                        >
                          <Trash2 size={11.5} />
                          <span>{language === 'zh' ? '清除' : 'Clear'}</span>
                        </button>
                      )}
                      {customBackground.fileName && (
                        <span className="text-[11px] font-mono-code text-[var(--text-muted)] truncate max-w-[180px]">
                          {customBackground.fileName}
                        </span>
                      )}
                    </div>
                  </div>

                  {bgError && (
                    <p className="text-[11px] text-rose-500">{bgError}</p>
                  )}

                  {customBackground.imageDataUrl && (
                    <div
                      className="rounded-lg border p-3 space-y-3"
                      style={{
                        borderColor: 'var(--border-hairline)',
                        backgroundColor: 'var(--shell-bg)',
                      }}
                    >
                      {/* Scope */}
                      <div className="flex items-center justify-between gap-3 flex-wrap">
                        <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                          {language === 'zh' ? '覆盖区域' : 'Coverage Area'}
                        </span>
                        <div
                          className="inline-flex p-0.5 rounded-[6px]"
                          style={{ backgroundColor: 'var(--surface-subtle)' }}
                        >
                          {(
                            [
                              { id: 'window' as BackgroundScope, zh: '全局窗口', en: 'Window' },
                              { id: 'sidebar' as BackgroundScope, zh: '仅侧边栏', en: 'Sidebar' },
                              { id: 'workspace' as BackgroundScope, zh: '主工作区', en: 'Workspace' },
                              { id: 'response' as BackgroundScope, zh: '仅响应区', en: 'Response' },
                            ]
                          ).map((opt) => {
                            const sel = customBackground.scope === opt.id;
                            return (
                              <button
                                key={opt.id}
                                type="button"
                                onClick={() =>
                                  onChangeCustomBackground({ ...customBackground, scope: opt.id })
                                }
                                className={`h-6 px-2 rounded-[4px] text-[11px] transition-all cursor-pointer ${
                                  sel
                                    ? 'text-[var(--text-primary)] font-medium shadow-xs'
                                    : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                                }`}
                                style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                              >
                                {language === 'zh' ? opt.zh : opt.en}
                              </button>
                            );
                          })}
                        </div>
                      </div>

                      {/* Fit */}
                      <div className="flex items-center justify-between gap-3 flex-wrap">
                        <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                          {language === 'zh' ? '填充方式' : 'Image Fit'}
                        </span>
                        <div
                          className="inline-flex p-0.5 rounded-[6px]"
                          style={{ backgroundColor: 'var(--surface-subtle)' }}
                        >
                          {(
                            [
                              { id: 'cover' as BackgroundFit, zh: '铺满裁剪', en: 'Cover' },
                              { id: 'contain' as BackgroundFit, zh: '完整适应', en: 'Contain' },
                              { id: 'repeat' as BackgroundFit, zh: '平铺', en: 'Tile' },
                            ]
                          ).map((opt) => {
                            const sel = customBackground.fit === opt.id;
                            return (
                              <button
                                key={opt.id}
                                type="button"
                                onClick={() =>
                                  onChangeCustomBackground({ ...customBackground, fit: opt.id })
                                }
                                className={`h-6 px-2 rounded-[4px] text-[11px] transition-all cursor-pointer ${
                                  sel
                                    ? 'text-[var(--text-primary)] font-medium shadow-xs'
                                    : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                                }`}
                                style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                              >
                                {language === 'zh' ? opt.zh : opt.en}
                              </button>
                            );
                          })}
                        </div>
                      </div>

                      {/* Position */}
                      <div className="flex items-center justify-between gap-3 flex-wrap">
                        <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                          {language === 'zh' ? '对齐位置' : 'Position'}
                        </span>
                        <div
                          className="inline-flex p-0.5 rounded-[6px]"
                          style={{ backgroundColor: 'var(--surface-subtle)' }}
                        >
                          {(
                            [
                              { id: 'center' as BackgroundPosition, zh: '居中', en: 'Center' },
                              { id: 'top' as BackgroundPosition, zh: '顶部', en: 'Top' },
                              { id: 'bottom' as BackgroundPosition, zh: '底部', en: 'Bottom' },
                              { id: 'left' as BackgroundPosition, zh: '左侧', en: 'Left' },
                              { id: 'right' as BackgroundPosition, zh: '右侧', en: 'Right' },
                            ]
                          ).map((opt) => {
                            const sel = (customBackground.position || 'center') === opt.id;
                            return (
                              <button
                                key={opt.id}
                                type="button"
                                onClick={() =>
                                  onChangeCustomBackground({ ...customBackground, position: opt.id })
                                }
                                className={`h-6 px-2 rounded-[4px] text-[11px] transition-all cursor-pointer ${
                                  sel
                                    ? 'text-[var(--text-primary)] font-medium shadow-xs'
                                    : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                                }`}
                                style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                              >
                                {language === 'zh' ? opt.zh : opt.en}
                              </button>
                            );
                          })}
                        </div>
                      </div>

                      {/* Opacity slider */}
                      <div className="flex items-center justify-between gap-3">
                        <span className="text-[11.5px] font-medium text-[var(--text-secondary)] shrink-0">
                          {language === 'zh' ? '不透明度' : 'Opacity'}
                        </span>
                        <div className="flex items-center gap-2.5 flex-1 max-w-[220px]">
                          <input
                            type="range"
                            min={4}
                            max={50}
                            step={1}
                            value={Math.round(customBackground.opacity * 100)}
                            onChange={(e) =>
                              onChangeCustomBackground({
                                ...customBackground,
                                opacity: Number(e.target.value) / 100,
                              })
                            }
                            className="flex-1 accent-[var(--accent-solid)] cursor-pointer"
                          />
                          <span className="w-8 text-right font-mono-code text-[11px] text-[var(--text-secondary)] tabular-nums">
                            {Math.round(customBackground.opacity * 100)}%
                          </span>
                        </div>
                      </div>

                      {/* Blur slider */}
                      <div className="flex items-center justify-between gap-3">
                        <span className="text-[11.5px] font-medium text-[var(--text-secondary)] shrink-0">
                          {language === 'zh' ? '模糊度' : 'Blur'}
                        </span>
                        <div className="flex items-center gap-2.5 flex-1 max-w-[220px]">
                          <input
                            type="range"
                            min={0}
                            max={24}
                            step={1}
                            value={customBackground.blur}
                            onChange={(e) =>
                              onChangeCustomBackground({
                                ...customBackground,
                                blur: Number(e.target.value),
                              })
                            }
                            className="flex-1 accent-[var(--accent-solid)] cursor-pointer"
                          />
                          <span className="w-8 text-right font-mono-code text-[11px] text-[var(--text-secondary)] tabular-nums">
                            {customBackground.blur}px
                          </span>
                        </div>
                      </div>
                    </div>
                  )}
                </div>

                <div className="pt-1 flex justify-end">
                  <button
                    type="button"
                    onClick={onResetAppearance}
                    className="h-7 px-2.5 rounded-lg flex items-center gap-1.5 text-[11.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                  >
                    <RotateCcw size={12} />
                    <span>{t('resetAppearanceBtn')}</span>
                  </button>
                </div>
              </>
            )}

            {tab === 'network' && (
              <>
                {/* Request Timeout */}
                <div className="space-y-2.5">
                  <div className="flex items-center justify-between gap-4">
                    <div>
                      <div className="text-[13px] font-medium text-[var(--text-primary)]">
                        {t('timeoutLabel')}
                      </div>
                      <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                        {t('timeoutDesc')}
                      </div>
                    </div>
                    <div className="flex items-center gap-1.5 shrink-0">
                      <input
                        type="number"
                        min={0}
                        max={3600}
                        step={1}
                        value={Math.round(timeoutMs / 1000)}
                        onChange={(e) => {
                          const raw = Number(e.target.value);
                          if (!Number.isFinite(raw) || raw < 0) return;
                          const clamped = Math.min(3600, Math.floor(raw));
                          onChangeTimeoutMs(clamped * 1000);
                        }}
                        aria-label={t('timeoutLabel')}
                        placeholder={t('timeoutCustomPlaceholder')}
                        className="w-[74px] h-7 px-2 rounded-[6px] border font-mono-code text-[11.5px] text-right text-[var(--text-primary)] outline-none focus:border-[var(--accent-solid)] transition-colors"
                        style={{
                          backgroundColor: 'var(--surface-bg)',
                          borderColor: 'var(--border-subtle)',
                        }}
                      />
                      <span className="text-[11.5px] text-[var(--text-muted)] font-mono-code">s</span>
                    </div>
                  </div>
                  <div
                    className="inline-flex flex-wrap p-0.5 rounded-[6px]"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {[
                      { ms: 5000, label: '5s' },
                      { ms: 10000, label: '10s' },
                      { ms: 30000, label: '30s' },
                      { ms: 60000, label: '60s' },
                      { ms: 120000, label: '120s' },
                      { ms: 0, label: t('timeoutUnlimited') },
                    ].map((opt) => {
                      const sel = timeoutMs === opt.ms;
                      return (
                        <button
                          key={opt.ms}
                          type="button"
                          onClick={() => onChangeTimeoutMs(opt.ms)}
                          className={`h-7 px-2.5 rounded-[4px] font-mono-code text-[11.5px] transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium shadow-xs'
                              : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                          }`}
                          style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* TCP Connect Timeout */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('connectTimeoutLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('connectTimeoutDesc')}
                    </div>
                  </div>
                  <div
                    className="inline-flex p-0.5 rounded-[6px] shrink-0"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {[
                      { ms: 3000, label: '3s' },
                      { ms: 5000, label: '5s' },
                      { ms: 10000, label: '10s' },
                      { ms: 15000, label: '15s' },
                      { ms: 30000, label: '30s' },
                    ].map((opt) => {
                      const sel = connectTimeoutMs === opt.ms;
                      return (
                        <button
                          key={opt.ms}
                          type="button"
                          onClick={() => onChangeConnectTimeoutMs(opt.ms)}
                          className={`h-7 px-2.5 rounded-[4px] font-mono-code text-[11.5px] transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium shadow-xs'
                              : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                          }`}
                          style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Verify SSL */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('verifySslLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('verifySslDesc')}
                    </div>
                  </div>
                  <Switch checked={verifySsl} onChange={onChangeVerifySsl} />
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Follow Redirects */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('followRedirectsLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('followRedirectsDesc')}
                    </div>
                  </div>
                  <Switch checked={followRedirects} onChange={onChangeFollowRedirects} />
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Proxy Mode */}
                <div className="space-y-3">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('proxyModeLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('proxyModeDesc')}
                    </div>
                  </div>
                  <div
                    className="inline-flex p-0.5 rounded-xl"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {(
                      [
                        { id: 'direct', label: t('proxyDirect') },
                        { id: 'auto', label: t('proxyAuto') },
                        { id: 'custom', label: t('proxyCustom') },
                      ] as const
                    ).map((opt) => {
                      const sel = proxyMode === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          onClick={() => onChangeProxyMode(opt.id)}
                          className={`h-7 px-3 rounded-[4px] text-xs transition-all cursor-pointer ${
                            sel
                              ? 'text-[var(--text-primary)] font-medium shadow-xs'
                              : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                          }`}
                          style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>

                  {proxyMode === 'custom' && (
                    <label className="block space-y-1.5">
                      <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                        {t('customProxyUrlLabel')}
                      </span>
                      <input
                        value={customProxyUrl}
                        onChange={(e) => onChangeCustomProxyUrl(e.target.value)}
                        placeholder="http://127.0.0.1:7890"
                        spellCheck={false}
                        className="w-full h-8 px-3 rounded-xl font-mono-code text-xs outline-none text-[var(--text-primary)]"
                        style={{
                          backgroundColor: 'var(--surface-subtle)',
                          border: '1px solid var(--border-subtle)',
                        }}
                      />
                    </label>
                  )}

                  {proxyMode !== 'direct' && (
                    <label className="block space-y-1.5">
                      <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                        {t('noProxyLabel')}
                      </span>
                      <input
                        value={noProxy}
                        onChange={(e) => onChangeNoProxy(e.target.value)}
                        placeholder="localhost, 127.0.0.1, ::1, *.local"
                        spellCheck={false}
                        className="w-full h-8 px-3 rounded-xl font-mono-code text-xs outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                        style={{
                          backgroundColor: 'var(--surface-subtle)',
                          border: '1px solid var(--border-subtle)',
                        }}
                      />
                      <span className="block text-[11px] text-[var(--text-muted)]">
                        {t('noProxyDesc')}
                      </span>
                    </label>
                  )}
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Client Certificates (mTLS) & Custom CA */}
                <div className="space-y-3">
                  <div className="flex items-center justify-between gap-4">
                    <div>
                      <div className="text-[13px] font-medium text-[var(--text-primary)]">
                        {t('mtlsLabel')}
                      </div>
                      <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                        {t('mtlsDesc')}
                      </div>
                    </div>
                    <Switch
                      checked={mtls.enabled}
                      onChange={(enabled) => onChangeMtls({ ...mtls, enabled })}
                    />
                  </div>

                  {mtls.enabled && (
                    <div className="space-y-2.5 pt-0.5">
                      {(
                        [
                          { field: 'certPath', label: t('mtlsCertPath'), placeholder: '/path/to/client.pem' },
                          { field: 'keyPath', label: t('mtlsKeyPath'), placeholder: '/path/to/client.key' },
                          { field: 'caPath', label: t('mtlsCaPath'), placeholder: '/path/to/ca-root.pem' },
                        ] as const
                      ).map((row) => (
                        <div key={row.field} className="space-y-1">
                          <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                            {row.label}
                          </span>
                          <div className="flex items-center gap-1.5">
                            <input
                              value={mtls[row.field] || ''}
                              onChange={(e) =>
                                onChangeMtls({ ...mtls, [row.field]: e.target.value })
                              }
                              placeholder={row.placeholder}
                              spellCheck={false}
                              className="flex-1 h-7 px-2.5 rounded-[6px] font-mono-code text-[11.5px] outline-none text-[var(--text-primary)]"
                              style={{
                                backgroundColor: 'var(--surface-subtle)',
                                border: '1px solid var(--border-subtle)',
                              }}
                            />
                            <button
                              type="button"
                              onClick={async () => {
                                try {
                                  const picked = await invoke<string | null>('pick_upload_file');
                                  if (picked) {
                                    onChangeMtls({ ...mtls, [row.field]: picked });
                                  }
                                } catch {
                                  // ignore outside Tauri
                                }
                              }}
                              className="h-7 px-2.5 rounded-[6px] text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] border cursor-pointer shrink-0"
                              style={{
                                borderColor: 'var(--border-subtle)',
                                backgroundColor: 'var(--surface-bg)',
                              }}
                            >
                              {t('mtlsBrowse')}
                            </button>
                            {mtls[row.field] && (
                              <button
                                type="button"
                                onClick={() => onChangeMtls({ ...mtls, [row.field]: '' })}
                                className="h-7 px-2 rounded-[6px] text-[11px] text-[var(--text-muted)] hover:text-rose-500 hover:bg-[var(--surface-hover)] cursor-pointer shrink-0"
                              >
                                {t('mtlsClear')}
                              </button>
                            )}
                          </div>
                        </div>
                      ))}

                      <div className="space-y-1">
                        <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                          {t('mtlsHostPatternLabel')}
                        </span>
                        <input
                          value={mtls.hostPattern || ''}
                          onChange={(e) =>
                            onChangeMtls({ ...mtls, hostPattern: e.target.value })
                          }
                          placeholder={t('mtlsHostPatternPlaceholder')}
                          spellCheck={false}
                          className="w-full h-7 px-2.5 rounded-[6px] font-mono-code text-[11.5px] outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                          style={{
                            backgroundColor: 'var(--surface-subtle)',
                            border: '1px solid var(--border-subtle)',
                          }}
                        />
                      </div>
                    </div>
                  )}
                </div>
              </>
            )}

            {tab === 'plugins' && (
              <div className="space-y-4">
                <div className="flex items-start justify-between gap-3 flex-wrap">
                  <div className="min-w-0 flex-1">
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('pluginsTitle')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5 leading-relaxed">
                      {t('pluginsDesc')}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      type="button"
                      disabled={importingPlugin}
                      onClick={async () => {
                        setImportingPlugin(true);
                        try {
                          await onImportPluginZip();
                        } finally {
                          setImportingPlugin(false);
                        }
                      }}
                      className="h-7 px-2.5 rounded-[6px] text-[11.5px] font-medium flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
                      style={{
                        backgroundColor: 'var(--accent-solid)',
                        color: 'var(--accent-solid-fg)',
                      }}
                    >
                      <FileArchive size={12} />
                      <span>{t('pluginsImportZip')}</span>
                    </button>
                    <button
                      type="button"
                      disabled={importingPlugin}
                      onClick={async () => {
                        setImportingPlugin(true);
                        try {
                          await onImportPluginFolder();
                        } finally {
                          setImportingPlugin(false);
                        }
                      }}
                      className="h-7 px-2.5 rounded-[6px] border text-[11.5px] flex items-center gap-1.5 text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer disabled:opacity-50"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    >
                      <FolderOpen size={12} />
                      <span>{t('pluginsImportFolder')}</span>
                    </button>
                  </div>
                </div>

                {plugins.length === 0 ? (
                  <div
                    className="rounded-xl border border-dashed py-10 px-6 text-center space-y-2"
                    style={{
                      borderColor: 'var(--border-subtle)',
                      backgroundColor: 'var(--surface-bg)',
                    }}
                  >
                    <div
                      className="w-9 h-9 rounded-lg mx-auto flex items-center justify-center text-[var(--text-muted)]"
                      style={{ backgroundColor: 'var(--surface-subtle)' }}
                    >
                      <Plug size={16} />
                    </div>
                    <div className="text-[12.5px] font-medium text-[var(--text-primary)]">
                      {t('pluginsEmptyTitle')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] max-w-sm mx-auto leading-relaxed">
                      {t('pluginsEmptyDesc')}
                    </div>
                  </div>
                ) : (
                  <div className="space-y-2.5">
                    {plugins.map((plugin) => {
                      const isEditing = editingPluginId === plugin.manifest.id;
                      const isConfirming = confirmUninstallId === plugin.manifest.id;
                      return (
                        <div
                          key={plugin.manifest.id}
                          className="rounded-xl border overflow-hidden"
                          style={{
                            borderColor: 'var(--border-hairline)',
                            backgroundColor: 'var(--surface-bg)',
                          }}
                        >
                          <div className="p-3.5 flex items-start justify-between gap-3">
                            <div className="min-w-0 flex-1 space-y-1">
                              <div className="flex items-center gap-2 flex-wrap">
                                <span className="text-[13px] font-semibold text-[var(--text-primary)]">
                                  {plugin.manifest.name}
                                </span>
                                <span
                                  className="px-1.5 py-0.5 rounded-[4px] font-mono-code text-[10px] text-[var(--text-muted)]"
                                  style={{ backgroundColor: 'var(--surface-subtle)' }}
                                >
                                  v{plugin.manifest.version}
                                </span>
                                <span className="px-1.5 py-0.5 rounded-[4px] bg-orange-500/12 text-orange-600 dark:text-orange-400 font-mono-code text-[10px] font-medium">
                                  {t('pluginsProtocolTag')}: {plugin.manifest.protocolLabel}
                                </span>
                              </div>
                              {plugin.manifest.description && (
                                <p className="text-[11.5px] text-[var(--text-secondary)] leading-relaxed">
                                  {plugin.manifest.description}
                                </p>
                              )}
                            </div>

                            <div className="flex items-center gap-2 shrink-0">
                              <Switch
                                checked={plugin.enabled}
                                onChange={(next) => void onTogglePluginEnabled(plugin.manifest.id, next)}
                              />
                              {plugin.manifest.configFields.length > 0 && (
                                <button
                                  type="button"
                                  onClick={() => {
                                    if (isEditing) {
                                      setEditingPluginId(null);
                                    } else {
                                      setEditingPluginId(plugin.manifest.id);
                                      setPluginConfigDraft({ ...plugin.config });
                                    }
                                  }}
                                  className="h-7 px-2 rounded-[6px] border text-[11px] flex items-center gap-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                                  style={{ borderColor: 'var(--border-subtle)' }}
                                >
                                  <Settings2 size={11.5} />
                                  <span>{t('pluginsConfig')}</span>
                                </button>
                              )}
                              {isConfirming ? (
                                <button
                                  type="button"
                                  onClick={() => {
                                    setConfirmUninstallId(null);
                                    if (isEditing) setEditingPluginId(null);
                                    void onUninstallPlugin(plugin.manifest.id);
                                  }}
                                  className="h-7 px-2 rounded-[6px] bg-rose-500 text-white text-[11px] font-medium cursor-pointer"
                                >
                                  {t('pluginsUninstallConfirm')}
                                </button>
                              ) : (
                                <button
                                  type="button"
                                  onClick={() => setConfirmUninstallId(plugin.manifest.id)}
                                  title={t('pluginsUninstall')}
                                  className="h-7 w-7 rounded-[6px] flex items-center justify-center text-[var(--text-muted)] hover:text-rose-500 hover:bg-rose-500/10 cursor-pointer"
                                >
                                  <Trash2 size={12.5} />
                                </button>
                              )}
                            </div>
                          </div>

                          {isEditing && plugin.manifest.configFields.length > 0 && (
                            <div
                              className="px-3.5 py-3 border-t space-y-2.5"
                              style={{
                                borderColor: 'var(--border-hairline)',
                                backgroundColor: 'var(--shell-bg)',
                              }}
                            >
                              {plugin.manifest.configFields.map((field) => {
                                const val = pluginConfigDraft[field.key] ?? field.default ?? '';
                                if (field.type === 'jar-list') {
                                  const lines = Array.isArray(val)
                                    ? val.map(String).join('\n')
                                    : String(val || '');
                                  return (
                                    <div key={field.key} className="space-y-1">
                                      <label className="text-[11px] font-medium text-[var(--text-secondary)]">
                                        {field.label}
                                      </label>
                                      <textarea
                                        rows={3}
                                        value={lines}
                                        onChange={(e) =>
                                          setPluginConfigDraft((prev) => ({
                                            ...prev,
                                            [field.key]: e.target.value
                                              .split('\n')
                                              .map((s) => s.trim())
                                              .filter(Boolean),
                                          }))
                                        }
                                        placeholder={field.placeholder}
                                        spellCheck={false}
                                        className="w-full p-2 rounded-[6px] border font-mono-code text-[11px] text-[var(--text-primary)] outline-none focus:border-[var(--border-focus)]"
                                        style={{
                                          backgroundColor: 'var(--surface-bg)',
                                          borderColor: 'var(--border-subtle)',
                                        }}
                                      />
                                    </div>
                                  );
                                }
                                return (
                                  <div key={field.key} className="space-y-1">
                                    <label className="text-[11px] font-medium text-[var(--text-secondary)]">
                                      {field.label}
                                    </label>
                                    <input
                                      type={field.type === 'number' ? 'number' : 'text'}
                                      value={String(val)}
                                      onChange={(e) =>
                                        setPluginConfigDraft((prev) => ({
                                          ...prev,
                                          [field.key]:
                                            field.type === 'number'
                                              ? Number(e.target.value)
                                              : e.target.value,
                                        }))
                                      }
                                      placeholder={field.placeholder}
                                      spellCheck={false}
                                      className="w-full h-7.5 px-2.5 rounded-[6px] border font-mono-code text-[11.5px] text-[var(--text-primary)] outline-none focus:border-[var(--border-focus)]"
                                      style={{
                                        backgroundColor: 'var(--surface-bg)',
                                        borderColor: 'var(--border-subtle)',
                                      }}
                                    />
                                  </div>
                                );
                              })}
                              <div className="flex justify-end pt-1">
                                <button
                                  type="button"
                                  onClick={async () => {
                                    await onSavePluginConfig(plugin.manifest.id, pluginConfigDraft);
                                    setEditingPluginId(null);
                                  }}
                                  className="h-7 px-3 rounded-[6px] text-[11.5px] font-medium cursor-pointer"
                                  style={{
                                    backgroundColor: 'var(--accent-solid)',
                                    color: 'var(--accent-solid-fg)',
                                  }}
                                >
                                  {t('pluginsSaveConfig')}
                                </button>
                              </div>
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            )}

            {tab === 'workspace' && (
              <>
                {/* .wepost Workspace Folder */}
                <div className="space-y-2.5">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('workspaceSyncLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5 font-mono-code truncate">
                      {workspacePath ? `${workspaceName} · ${workspacePath}` : t('workspaceSyncLocal')}
                    </div>
                  </div>
                  <div className="flex items-center gap-2 flex-wrap">
                    <button
                      type="button"
                      onClick={onOpenWorkspaceFolder}
                      className="h-8 px-3 rounded-lg text-xs font-medium cursor-pointer"
                      style={{
                        backgroundColor: 'var(--accent-solid)',
                        color: 'var(--accent-solid-fg)',
                      }}
                    >
                      {workspacePath ? t('switchFolder') : t('openWePostFolder')}
                    </button>
                    {workspacePath && (
                      <>
                        <button
                          type="button"
                          onClick={onRevealWorkspace}
                          className="h-8 px-3 rounded-lg text-xs text-[var(--text-primary)] flex items-center gap-1.5 cursor-pointer"
                          style={{ backgroundColor: 'var(--surface-subtle)' }}
                        >
                          <ExternalLink size={12} />
                          <span>{t('revealInFinder')}</span>
                        </button>
                        <button
                          type="button"
                          onClick={onDisconnectWorkspace}
                          className="h-8 px-3 rounded-lg text-xs text-rose-500 hover:bg-rose-500/10 cursor-pointer"
                        >
                          {t('disconnectFolder')}
                        </button>
                      </>
                    )}
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* AI Agent MCP Server Integration */}
                <div className="space-y-2.5">
                  <div className="flex items-start justify-between gap-3">
                    <div>
                      <div className="text-[13px] font-medium text-[var(--text-primary)]">
                        AI Agent MCP Server (wepost-mcp)
                      </div>
                      <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                        Expose this .wepost workspace to Antigravity, Claude Code, or Cursor via stdio MCP
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => {
                        const cfg = JSON.stringify(
                          {
                            mcpServers: {
                              wepost: {
                                command: 'node',
                                args: [
                                  '/path/to/wepost/cli/wepost-mcp.mjs',
                                  '--workspace',
                                  workspacePath || '/path/to/your/.wepost-workspace',
                                ],
                              },
                            },
                          },
                          null,
                          2
                        );
                        navigator.clipboard.writeText(cfg).catch(() => {});
                        setCopiedMcp(true);
                        setTimeout(() => setCopiedMcp(false), 1500);
                      }}
                      className="h-7 px-2.5 rounded-[6px] border flex items-center gap-1.5 text-[11.5px] font-medium text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer shrink-0"
                      style={{
                        borderColor: 'var(--border-subtle)',
                        backgroundColor: 'var(--surface-bg)',
                      }}
                    >
                      {copiedMcp ? <Check size={11.5} className="text-emerald-500" /> : <Copy size={11.5} />}
                      <span>{copiedMcp ? t('copied') : 'Copy Config'}</span>
                    </button>
                  </div>
                  <pre
                    className="p-2.5 rounded-[6px] border font-mono-code text-[10.5px] leading-relaxed text-[var(--text-secondary)] overflow-x-auto m-0 select-text"
                    style={{
                      borderColor: 'var(--border-hairline)',
                      backgroundColor: 'var(--shell-bg)',
                    }}
                  >{`node cli/wepost-mcp.mjs --workspace "${workspacePath || './my-workspace'}"`}</pre>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* One-Click Migrate from Vela */}
                <div className="space-y-2.5">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {language === 'zh' ? '从原 Vela 一键导入数据' : 'One-Click Import from Vela'}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {velaDetect?.found
                        ? language === 'zh'
                          ? `已检测到本机原 Vela 数据（${[
                              velaDetect.hasLocalStorage ? '工作区 / 接口 / 环境 / 历史 / 设置' : '',
                              velaDetect.pluginCount > 0 ? `${velaDetect.pluginCount} 个插件` : '',
                            ]
                              .filter(Boolean)
                              .join(' + ')}），点击即可完整迁移到 WePost（不会修改或删除原 Vela）。`
                          : `Detected local Vela data (${[
                              velaDetect.hasLocalStorage ? 'workspaces, requests, envs, history & prefs' : '',
                              velaDetect.pluginCount > 0 ? `${velaDetect.pluginCount} plugin(s)` : '',
                            ]
                              .filter(Boolean)
                              .join(' + ')}). Original Vela data will remain untouched.`
                        : language === 'zh'
                        ? '自动读取本机原 Vela 的工作区、接口、环境变量、Cookie、偏好设置及插件。未检测到本机 Vela 数据时，也可使用下方 JSON 备份导入。'
                        : 'Automatically migrate workspaces, requests, environments, cookies, preferences, and plugins from a local Vela installation.'}
                    </div>
                  </div>
                  <div className="flex items-center gap-2.5 flex-wrap">
                    <button
                      type="button"
                      disabled={velaMigrating || (velaDetect !== null && !velaDetect.found)}
                      onClick={() => void handleImportFromVela()}
                      className="h-8 px-3 rounded-lg text-xs font-medium flex items-center gap-1.5 transition-opacity disabled:opacity-45 cursor-pointer"
                      style={{
                        backgroundColor: 'var(--accent-solid)',
                        color: 'var(--accent-solid-fg)',
                      }}
                    >
                      <Download size={12.5} />
                      <span>
                        {velaMigrating
                          ? language === 'zh'
                            ? '正在迁移...'
                            : 'Importing...'
                          : language === 'zh'
                          ? '一键导入原 Vela 数据'
                          : 'Import from Vela'}
                      </span>
                    </button>
                    {velaDetect && !velaDetect.found && (
                      <span className="text-[11px] text-[var(--text-muted)]">
                        {language === 'zh' ? '未检测到本机 Vela 数据' : 'No local Vela data detected'}
                      </span>
                    )}
                  </div>
                  {velaMigrateMsg && (
                    <div
                      className={`text-[11.5px] ${
                        velaMigrateMsg.ok ? 'text-emerald-600 dark:text-emerald-400' : 'text-rose-500'
                      }`}
                    >
                      {velaMigrateMsg.text}
                    </div>
                  )}
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* JSON Backup Export / Import */}
                <div className="space-y-2.5">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('backupLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('backupDesc')}
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={onExportBackup}
                      className="h-8 px-3 rounded-lg text-xs font-medium text-[var(--text-primary)] flex items-center gap-1.5 hover:bg-[var(--surface-active)] transition-colors cursor-pointer"
                      style={{ backgroundColor: 'var(--surface-subtle)' }}
                    >
                      <Download size={12.5} />
                      <span>{t('exportBackup')}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => fileInputRef.current?.click()}
                      className="h-8 px-3 rounded-lg text-xs font-medium text-[var(--text-primary)] flex items-center gap-1.5 hover:bg-[var(--surface-active)] transition-colors cursor-pointer"
                      style={{ backgroundColor: 'var(--surface-subtle)' }}
                    >
                      <Upload size={12.5} />
                      <span>{t('importBackup')}</span>
                    </button>
                    <input
                      ref={fileInputRef}
                      type="file"
                      accept=".json,application/json"
                      onChange={handleFileChange}
                      className="hidden"
                    />
                  </div>
                </div>

                <div className="h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

                {/* Clear History */}
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <div className="text-[13px] font-medium text-[var(--text-primary)]">
                      {t('clearHistoryLabel')}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                      {t('clearHistoryDesc', { count: historyCount })}
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={historyCount === 0}
                    onClick={onClearHistory}
                    className="h-8 px-3 rounded-lg text-xs font-medium text-rose-500 hover:bg-rose-500/10 disabled:opacity-40 flex items-center gap-1.5 cursor-pointer shrink-0"
                  >
                    <Trash2 size={12.5} />
                    <span>{t('clearNow')}</span>
                  </button>
                </div>
              </>
            )}

            {tab === 'shortcuts' && (
              <div
                className="divide-y rounded-xl border overflow-hidden"
                style={{ borderColor: 'var(--border-hairline)' }}
              >
                {shortcuts.map((s) => (
                  <div
                    key={s.keys}
                    className="px-3.5 py-2.5 flex items-center justify-between text-xs"
                    style={{ borderColor: 'var(--border-hairline)' }}
                  >
                    <span className="text-[var(--text-secondary)]">{s.desc}</span>
                    <kbd
                      className="px-2 py-0.5 rounded-md font-mono-code text-[11px] text-[var(--text-primary)]"
                      style={{ backgroundColor: 'var(--surface-subtle)' }}
                    >
                      {s.keys}
                    </kbd>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

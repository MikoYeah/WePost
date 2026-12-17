import { useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  AlertTriangle,
  Bookmark,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Eye,
  FileArchive,
  FolderOpen,
  Pencil,
  Plug,
  Plus,
  Settings,
  Sparkles,
  Trash2,
  X,
} from 'lucide-react';
import type {
  CustomBackgroundConfig,
  EnvConfig,
  InstalledPlugin,
  LogoPreset,
  Method,
  PluginFieldDef,
  ResponseState,
  TreeNode,
} from '../types';
import { useI18n } from '../utils/i18n';
import { renderSimpleMarkdown } from '../utils/markdown';
import { resolvePluginInheritance } from '../utils/pluginInheritance';
import { CodeEditor } from './CodeEditor';
import { KVEditor } from './KVEditor';
import { ResponseViewer } from './ResponseViewer';
import { UrlInput } from './UrlInput';

interface PluginWorkspaceProps {
  node: TreeNode;
  nodes: TreeNode[];
  plugins: InstalledPlugin[];
  activeEnv: EnvConfig;
  response?: ResponseState;
  loading: boolean;
  dark: boolean;
  logoPreset?: LogoPreset;
  defaultWordWrap: boolean;
  splitHorizontal: boolean;
  editorFontSize: number;
  isUnsaved?: boolean;
  onChangeNode: (patch: Partial<TreeNode>) => void;
  onSelectPluginProtocol: (protocolId: string) => void;
  onSend: () => void;
  onCancel: () => void;
  onSave: () => void;
  onZoomFontSize: (delta: number) => void;
  onResetFontSize: () => void;
  onOpenPluginsSettings: () => void;
  onEnablePlugin: (pluginId: string) => void;
  onSavePluginConfig: (pluginId: string, config: Record<string, unknown>) => Promise<void>;
  onOpenNetworkSettings: () => void;
  onNotify?: (msg: string) => void;
  customBackground?: CustomBackgroundConfig;
}

interface JarProfile {
  id: string;
  name: string;
  paths: string[];
}

function parseJarProfiles(raw: unknown): JarProfile[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((item): item is Record<string, unknown> => Boolean(item && typeof item === 'object'))
    .map((item, idx) => ({
      id: typeof item.id === 'string' && item.id ? item.id : `prof_${idx}`,
      name: typeof item.name === 'string' ? item.name.trim() : '',
      paths: Array.isArray(item.paths)
        ? item.paths.map(String).filter((s) => s.trim().length > 0)
        : [],
    }))
    .filter((p) => p.name.length > 0);
}

export function PluginWorkspace({
  node,
  nodes,
  plugins,
  activeEnv,
  response,
  loading,
  dark,
  logoPreset = 'sail',
  defaultWordWrap,
  splitHorizontal,
  editorFontSize,
  isUnsaved = false,
  onChangeNode,
  onSelectPluginProtocol,
  onSend,
  onCancel,
  onSave,
  onZoomFontSize,
  onResetFontSize,
  onOpenPluginsSettings,
  onEnablePlugin,
  onSavePluginConfig,
  onOpenNetworkSettings,
  onNotify,
  customBackground,
}: PluginWorkspaceProps) {
  const { lang, t } = useI18n();
  const [reqTab, setReqTab] = useState<'form' | 'headers' | 'config' | 'docs'>('form');
  const [docsPreview, setDocsPreview] = useState(() => Boolean(node.docs?.trim()));
  const [collapsedPane, setCollapsedPane] = useState<'none' | 'request' | 'response'>('none');
  const [splitRatio, setSplitRatio] = useState(0.5);
  const [profileEditorOpen, setProfileEditorOpen] = useState(false);
  const [editingProfileId, setEditingProfileId] = useState<string | null>(null);
  const [profileNameDraft, setProfileNameDraft] = useState('');
  const splitContainerRef = useRef<HTMLDivElement | null>(null);

  const enabledPlugins = useMemo(() => plugins.filter((p) => p.enabled), [plugins]);
  const protocolId = node.pluginProtocol || '';
  const matchedPlugin = useMemo(
    () => plugins.find((p) => p.manifest.protocolId === protocolId),
    [plugins, protocolId]
  );

  const inheritance = useMemo(
    () => resolvePluginInheritance(node, nodes, matchedPlugin),
    [node, nodes, matchedPlugin]
  );

  const payload = useMemo<Record<string, unknown>>(
    () => (node.pluginPayload && typeof node.pluginPayload === 'object' ? node.pluginPayload : {}),
    [node.pluginPayload]
  );

  const ownJarCount = Array.isArray(payload.jarPaths)
    ? payload.jarPaths.filter((v) => String(v).trim().length > 0).length
    : 0;
  const effectiveJarCount = ownJarCount > 0 ? ownJarCount : inheritance.inheritedJarPaths.length;

  const updatePayloadField = (key: string, value: unknown) => {
    onChangeNode({
      pluginPayload: {
        ...payload,
        [key]: value,
      },
    });
  };

  const handleMethodChange = (nextMethod: Method) => {
    onChangeNode({
      method: nextMethod,
      pluginProtocol: nextMethod === 'PLUGIN' ? node.pluginProtocol : undefined,
    });
  };

  const startSplitResize = (e: React.MouseEvent) => {
    e.preventDefault();
    const container = splitContainerRef.current;
    if (!container) return;
    const rect = container.getBoundingClientRect();
    const onMove = (ev: MouseEvent) => {
      if (splitHorizontal) {
        const ratio = (ev.clientX - rect.left) / rect.width;
        setSplitRatio(Math.min(0.8, Math.max(0.2, ratio)));
      } else {
        const ratio = (ev.clientY - rect.top) / rect.height;
        setSplitRatio(Math.min(0.8, Math.max(0.2, ratio)));
      }
    };
    const onUp = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  const renderField = (field: PluginFieldDef) => {
    const curVal = payload[field.key] ?? field.default;

    if (field.type === 'boolean') {
      const checked = Boolean(curVal);
      return (
        <div
          key={field.key}
          className="flex items-center justify-between gap-3 py-1.5 px-2.5 rounded-[6px] border"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--surface-bg)',
          }}
        >
          <div className="min-w-0">
            <div className="text-[12px] font-medium text-[var(--text-primary)]">{field.label}</div>
            {field.description && (
              <div className="text-[11px] text-[var(--text-muted)] mt-0.5">{field.description}</div>
            )}
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={checked}
            onClick={() => updatePayloadField(field.key, !checked)}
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
        </div>
      );
    }

    if (field.type === 'jar-list') {
      const ownList = Array.isArray(curVal)
        ? curVal.map((v) => String(v)).filter((s) => s.trim().length > 0)
        : [];
      const isUsingInherited = ownList.length === 0 && inheritance.inheritedJarPaths.length > 0;

      const presetJars = Array.isArray(matchedPlugin?.config?.presetJarPaths)
        ? (matchedPlugin.config.presetJarPaths as unknown[])
            .map((v) => String(v))
            .filter((s) => s.trim().length > 0)
        : [];

      const addPaths = (incoming: string[]) => {
        const merged = Array.from(
          new Set([...ownList, ...incoming.map((s) => s.trim()).filter(Boolean)])
        );
        updatePayloadField(field.key, merged);
      };

      const profiles = parseJarProfiles(matchedPlugin?.config?.jarProfiles);

      const persistProfiles = async (nextProfiles: JarProfile[]) => {
        if (!matchedPlugin) return;
        await onSavePluginConfig(matchedPlugin.manifest.id, {
          ...matchedPlugin.config,
          jarProfiles: nextProfiles,
        });
      };

      const activeProfile = profiles.find(
        (p) =>
          p.paths.length > 0 &&
          p.paths.length === ownList.length &&
          p.paths.every((x, i) => x === ownList[i])
      );

      const handleSaveProfile = async () => {
        const trimmed = profileNameDraft.trim();
        if (!trimmed) return;
        const pathsToSave = ownList.length > 0 ? ownList : inheritance.inheritedJarPaths;
        if (pathsToSave.length === 0) {
          onNotify?.(lang === 'zh' ? '请先添加至少一个 JAR 文件或目录' : 'Add at least one JAR or folder first');
          return;
        }
        let nextProfiles: JarProfile[];
        if (editingProfileId) {
          nextProfiles = profiles.map((p) =>
            p.id === editingProfileId ? { ...p, name: trimmed, paths: pathsToSave } : p
          );
        } else {
          nextProfiles = [
            ...profiles,
            { id: `prof_${Date.now()}`, name: trimmed, paths: pathsToSave },
          ];
        }
        await persistProfiles(nextProfiles);
        setProfileEditorOpen(false);
        setEditingProfileId(null);
        setProfileNameDraft('');
      };

      return (
        <div key={field.key} className="space-y-3 shrink-0">
          {/* Named Profiles Selector + CRUD */}
          <div
            className="rounded-[6px] border p-2.5 space-y-2"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--surface-bg)',
            }}
          >
            <div className="flex items-center justify-between gap-2 flex-wrap">
              <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                {lang === 'zh' ? '依赖配置方案' : 'Dependency Profiles'}
              </span>
              <div className="flex items-center gap-1">
                {activeProfile && (
                  <>
                    <button
                      type="button"
                      onClick={() => {
                        setEditingProfileId(activeProfile.id);
                        setProfileNameDraft(activeProfile.name);
                        setProfileEditorOpen(true);
                      }}
                      title={lang === 'zh' ? '编辑当前方案名称' : 'Rename profile'}
                      className="h-6 px-2 rounded-[5px] border text-[11px] flex items-center gap-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    >
                      <Pencil size={10.5} />
                      <span>{lang === 'zh' ? '重命名' : 'Rename'}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        void persistProfiles(profiles.filter((p) => p.id !== activeProfile.id));
                      }}
                      title={lang === 'zh' ? '删除当前方案' : 'Delete profile'}
                      className="h-6 w-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-rose-500 hover:bg-rose-500/10 cursor-pointer"
                    >
                      <Trash2 size={11.5} />
                    </button>
                  </>
                )}
                <button
                  type="button"
                  onClick={() => {
                    setEditingProfileId(null);
                    setProfileNameDraft('');
                    setProfileEditorOpen((v) => !v);
                  }}
                  className="h-6 px-2 rounded-[5px] border text-[11px] flex items-center gap-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                  style={{ borderColor: 'var(--border-subtle)' }}
                >
                  <Plus size={11} />
                  <span>{lang === 'zh' ? '存为方案' : 'Save Profile'}</span>
                </button>
              </div>
            </div>

            {profiles.length > 0 ? (
              <div className="flex items-center gap-1.5 flex-wrap">
                {profiles.map((prof) => {
                  const selected = activeProfile?.id === prof.id;
                  return (
                    <button
                      key={prof.id}
                      type="button"
                      onClick={() => updatePayloadField(field.key, prof.paths)}
                      title={prof.paths.join('\n')}
                      className={`h-6 px-2.5 rounded-[5px] text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer border ${
                        selected
                          ? 'border-[var(--accent-solid)] text-[var(--text-primary)]'
                          : 'border-transparent text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                      }`}
                      style={{
                        backgroundColor: selected
                          ? 'var(--surface-active)'
                          : 'var(--surface-subtle)',
                      }}
                    >
                      <Bookmark size={10.5} className={selected ? 'text-orange-500' : 'opacity-60'} />
                      <span>{prof.name}</span>
                      <span className="font-mono-code text-[10px] text-[var(--text-muted)]">
                        {prof.paths.length}
                      </span>
                    </button>
                  );
                })}
              </div>
            ) : (
              <div className="text-[11px] text-[var(--text-muted)]">
                {lang === 'zh'
                  ? '暂无已保存方案，添加下方依赖路径后可点击「存为方案」以便跨接口快速切换。'
                  : 'No saved profiles yet. Add paths below and click Save Profile to reuse across requests.'}
              </div>
            )}

            {profileEditorOpen && (
              <div className="flex items-center gap-1.5 pt-1">
                <input
                  type="text"
                  autoFocus
                  value={profileNameDraft}
                  onChange={(e) => setProfileNameDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') void handleSaveProfile();
                    if (e.key === 'Escape') {
                      setProfileEditorOpen(false);
                      setEditingProfileId(null);
                    }
                  }}
                  placeholder={lang === 'zh' ? '输入方案名称，例如：中心服务 API' : 'Profile name, e.g. Center Service API'}
                  className="flex-1 h-7 px-2.5 rounded-[5px] border text-[11.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none focus:border-[var(--border-focus)]"
                  style={{
                    backgroundColor: 'var(--shell-bg)',
                    borderColor: 'var(--border-subtle)',
                  }}
                />
                <button
                  type="button"
                  onClick={() => void handleSaveProfile()}
                  className="h-7 px-2.5 rounded-[5px] text-[11px] font-medium flex items-center gap-1 cursor-pointer"
                  style={{
                    backgroundColor: 'var(--accent-solid)',
                    color: 'var(--accent-solid-fg)',
                  }}
                >
                  <Check size={11.5} />
                  <span>{t('saveBtn')}</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setProfileEditorOpen(false);
                    setEditingProfileId(null);
                  }}
                  className="h-7 w-7 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                >
                  <X size={12} />
                </button>
              </div>
            )}
          </div>

          {/* Current Request Dependency Paths */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2 flex-wrap">
              <div className="flex items-center gap-1.5 min-w-0">
                <label className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                  {lang === 'zh' ? '依赖 JAR / 目录' : 'Dependency JARs / Folders'}
                  {field.required && <span className="text-rose-500 ml-0.5">*</span>}
                </label>
                {isUsingInherited && (
                  <span className="px-1.5 py-0.5 rounded-[4px] bg-emerald-500/10 text-emerald-700 dark:text-emerald-300 text-[10.5px]">
                    {lang === 'zh'
                      ? `继承自「${inheritance.inheritedJarSource}」`
                      : `Inherited from "${inheritance.inheritedJarSource}"`}
                  </span>
                )}
              </div>
              <div className="flex items-center gap-1.5 shrink-0">
                {presetJars.length > 0 && (
                  <button
                    type="button"
                    onClick={() => addPaths(presetJars)}
                    className="h-6 px-2 rounded-[5px] border text-[11px] flex items-center gap-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                    style={{ borderColor: 'var(--border-subtle)' }}
                  >
                    <Bookmark size={11} />
                    {t('pluginsLoadPresetJars')}
                  </button>
                )}
                <button
                  type="button"
                  onClick={async () => {
                    try {
                      const picked = await invoke<string[]>('pick_jar_files');
                      if (picked.length > 0) addPaths(picked);
                    } catch (e) {
                      onNotify?.(String(e));
                    }
                  }}
                  className="h-6 px-2 rounded-[5px] border text-[11px] flex items-center gap-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                  style={{ borderColor: 'var(--border-subtle)' }}
                >
                  <FileArchive size={11} />
                  {t('pluginsAddJars')}
                </button>
                <button
                  type="button"
                  onClick={async () => {
                    try {
                      const picked = await invoke<string | null>('pick_workspace_folder');
                      if (picked) addPaths([picked]);
                    } catch (e) {
                      onNotify?.(String(e));
                    }
                  }}
                  className="h-6 px-2 rounded-[5px] border text-[11px] flex items-center gap-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                  style={{ borderColor: 'var(--border-subtle)' }}
                >
                  <FolderOpen size={11} />
                  {t('pluginsAddJarDir')}
                </button>
              </div>
            </div>

            <div
              className="rounded-[6px] border p-2 space-y-1"
              style={{
                borderColor: 'var(--border-hairline)',
                backgroundColor: 'var(--surface-bg)',
              }}
            >
              {ownList.length === 0 && isUsingInherited ? (
                <div className="space-y-1">
                  <div className="text-[11px] text-[var(--text-muted)]">
                    {lang === 'zh'
                      ? '当前自动使用继承的依赖路径（如需此接口单独覆盖，点击上方按钮添加即可）：'
                      : 'Using inherited dependency paths (add entries above to override for this request):'}
                  </div>
                  {inheritance.inheritedJarPaths.map((p) => (
                    <div
                      key={p}
                      className="px-2 py-1 rounded-[4px] font-mono-code text-[11px] text-[var(--text-secondary)] truncate"
                      style={{ backgroundColor: 'var(--surface-subtle)' }}
                      title={p}
                    >
                      {p}
                    </div>
                  ))}
                </div>
              ) : ownList.length === 0 ? (
                <div className="text-[11px] text-[var(--text-muted)] py-0.5 px-1">
                  {t('pluginsNoJars')}
                </div>
              ) : (
                ownList.map((p) => (
                  <div
                    key={p}
                    className="flex items-center justify-between gap-2 px-2 py-1 rounded-[4px] font-mono-code text-[11px] text-[var(--text-primary)]"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    <span className="truncate" title={p}>
                      {p}
                    </span>
                    <button
                      type="button"
                      onClick={() => updatePayloadField(field.key, ownList.filter((x) => x !== p))}
                      className="text-[var(--text-muted)] hover:text-rose-500 cursor-pointer shrink-0"
                    >
                      <Trash2 size={12} />
                    </button>
                  </div>
                ))
              )}
            </div>
          </div>
        </div>
      );
    }

    if (field.type === 'json') {
      const textVal =
        typeof curVal === 'string'
          ? curVal
          : curVal !== undefined
          ? JSON.stringify(curVal, null, 2)
          : '[]';
      const handleFormatJson = () => {
        try {
          const parsed = JSON.parse(textVal);
          updatePayloadField(field.key, JSON.stringify(parsed, null, 2));
        } catch {
          onNotify?.(lang === 'zh' ? 'JSON 格式无效，无法格式化' : 'Invalid JSON');
        }
      };
      return (
        <div key={field.key} className="space-y-1 flex-1 flex flex-col min-h-[150px]">
          <div className="flex items-center justify-between gap-2 shrink-0">
            <label className="text-[11.5px] font-medium text-[var(--text-secondary)]">
              {field.label}
              {field.required && <span className="text-rose-500 ml-0.5">*</span>}
            </label>
            <button
              type="button"
              onClick={handleFormatJson}
              className="h-5 px-1.5 rounded-[4px] text-[10.5px] flex items-center gap-1 text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
            >
              <Sparkles size={10.5} />
              <span>{t('format')}</span>
            </button>
          </div>
          <div
            className="flex-1 min-h-[120px] rounded-[6px] border overflow-hidden"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            <CodeEditor
              value={textVal}
              onChange={(v) => updatePayloadField(field.key, v)}
              language="json"
              dark={dark}
              wordWrap={defaultWordWrap}
              placeholder={field.placeholder || '[]'}
              onMetaEnter={onSend}
            />
          </div>
        </div>
      );
    }

    return (
      <div key={field.key} className="space-y-1 min-w-0">
        <label className="text-[11.5px] font-medium text-[var(--text-secondary)] block truncate">
          {field.label}
          {field.required && <span className="text-rose-500 ml-0.5">*</span>}
        </label>
        <input
          type={field.type === 'number' ? 'number' : 'text'}
          value={curVal === undefined || curVal === null ? '' : String(curVal)}
          title={curVal === undefined || curVal === null ? undefined : String(curVal)}
          onChange={(e) =>
            updatePayloadField(
              field.key,
              field.type === 'number' ? Number(e.target.value) : e.target.value
            )
          }
          placeholder={field.placeholder}
          spellCheck={false}
          className="w-full h-8 px-2.5 rounded-[6px] border font-mono-code text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none focus:border-[var(--border-focus)] transition-colors"
          style={{
            backgroundColor: 'var(--surface-bg)',
            borderColor: 'var(--border-subtle)',
          }}
        />
      </div>
    );
  };

  // Safe degradation view if plugin is missing or disabled
  if (!matchedPlugin || !matchedPlugin.enabled) {
    const isDisabled = Boolean(matchedPlugin && !matchedPlugin.enabled);
    return (
      <div className="h-full flex flex-col min-h-0 overflow-hidden">
        <UrlInput
          method="PLUGIN"
          pluginProtocol={protocolId}
          enabledPlugins={enabledPlugins}
          url={node.url || ''}
          activeEnv={activeEnv}
          loading={false}
          isUnsaved={isUnsaved}
          onMethodChange={handleMethodChange}
          onSelectPluginProtocol={onSelectPluginProtocol}
          onUrlChange={(url) => onChangeNode({ url })}
          onPasteCurl={() => {}}
          onSend={() => {}}
          onCancel={() => {}}
          onSave={onSave}
        />
        <div className="flex-1 overflow-y-auto p-5 space-y-4">
          <div
            className="max-w-[680px] rounded-[8px] border p-4 space-y-3"
            style={{
              borderColor: 'rgba(245, 158, 11, 0.35)',
              backgroundColor: 'rgba(245, 158, 11, 0.06)',
            }}
          >
            <div className="flex items-start gap-2.5">
              <AlertTriangle size={17} className="text-amber-500 shrink-0 mt-0.5" />
              <div className="min-w-0 flex-1">
                <div className="text-[13.5px] font-semibold text-[var(--text-primary)]">
                  {isDisabled ? t('pluginsDisabledTitle') : t('pluginsMissingTitle')}
                </div>
                <p className="text-[12px] text-[var(--text-secondary)] leading-relaxed mt-1">
                  {isDisabled
                    ? t('pluginsDisabledDesc', {
                        protocol: protocolId || 'unknown',
                        name: matchedPlugin?.manifest.name || protocolId,
                      })
                    : t('pluginsMissingDesc', { protocol: protocolId || 'unknown' })}
                </p>
              </div>
            </div>
            <div className="flex items-center gap-2 pt-1">
              {isDisabled && matchedPlugin && (
                <button
                  type="button"
                  onClick={() => onEnablePlugin(matchedPlugin.manifest.id)}
                  className="h-7 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 cursor-pointer"
                  style={{
                    backgroundColor: 'var(--accent-solid)',
                    color: 'var(--accent-solid-fg)',
                  }}
                >
                  <Plug size={12} />
                  {t('pluginsEnableNow')}
                </button>
              )}
              <button
                type="button"
                onClick={onOpenPluginsSettings}
                className="h-7 px-3 rounded-[6px] border text-[12px] flex items-center gap-1.5 text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                style={{ borderColor: 'var(--border-subtle)' }}
              >
                <Settings size={12} />
                {t('pluginsOpenManager')}
              </button>
            </div>
          </div>

          <div className="max-w-[680px] space-y-1.5">
            <div className="text-[11.5px] font-medium text-[var(--text-muted)]">
              {t('pluginsSavedConfigReadonly')}
            </div>
            <pre
              className="p-3 rounded-[6px] border font-mono-code text-[11.5px] text-[var(--text-secondary)] overflow-x-auto select-text"
              style={{
                borderColor: 'var(--border-hairline)',
                backgroundColor: 'var(--surface-subtle)',
              }}
            >
              {JSON.stringify(
                {
                  protocol: protocolId,
                  url: node.url || '',
                  headers: node.headers || [],
                  payload,
                },
                null,
                2
              )}
            </pre>
          </div>
        </div>
      </div>
    );
  }

  // Split fields cleanly:
  // - Primary tab ("协议参数"): serviceName, methodName, params (text/number/json/textarea)
  // - Config tab ("契约与选项"): jar-list & boolean options so they never crowd the main editor
  const allFields = matchedPlugin.manifest.requestFields;
  const primaryFields = allFields.filter((f) => f.type !== 'jar-list' && f.type !== 'boolean');
  const configFields = allFields.filter((f) => f.type === 'jar-list' || f.type === 'boolean');

  const renderedPrimaryFields: React.ReactNode[] = [];
  for (let i = 0; i < primaryFields.length; i++) {
    const f = primaryFields[i];
    const next = primaryFields[i + 1];
    if (f.type === 'text' && next && next.type === 'text') {
      renderedPrimaryFields.push(
        <div
          key={`${f.key}_${next.key}`}
          className="grid grid-cols-1 md:grid-cols-[1.45fr_1fr] gap-2.5 shrink-0"
        >
          {renderField(f)}
          {renderField(next)}
        </div>
      );
      i++;
    } else {
      renderedPrimaryFields.push(renderField(f));
    }
  }

  const reqCollapsed = collapsedPane === 'request';
  const respCollapsed = collapsedPane === 'response';
  const toggleReqCollapse = () =>
    setCollapsedPane((p) => (p === 'request' ? 'none' : 'request'));
  const toggleRespCollapse = () =>
    setCollapsedPane((p) => (p === 'response' ? 'none' : 'response'));

  return (
    <div className="h-full flex flex-col min-h-0 overflow-hidden">
      <UrlInput
        method="PLUGIN"
        pluginProtocol={protocolId}
        enabledPlugins={enabledPlugins}
        url={node.url || ''}
        activeEnv={activeEnv}
        loading={loading}
        isUnsaved={isUnsaved}
        onMethodChange={handleMethodChange}
        onSelectPluginProtocol={onSelectPluginProtocol}
        onUrlChange={(url) => onChangeNode({ url })}
        onPasteCurl={() => {}}
        onSend={onSend}
        onCancel={onCancel}
        onSave={onSave}
      />

      <div
        ref={splitContainerRef}
        className={`flex-1 flex min-h-0 overflow-hidden ${
          splitHorizontal ? 'flex-row' : 'flex-col'
        }`}
      >
        {/* Request Form / Headers Pane */}
        <div
          className={`flex flex-col min-w-0 min-h-0 overflow-hidden ${
            respCollapsed ? 'flex-1' : reqCollapsed ? 'shrink-0' : ''
          }`}
          style={
            collapsedPane !== 'none'
              ? undefined
              : splitHorizontal
              ? { width: `${splitRatio * 100}%` }
              : { height: `${splitRatio * 100}%` }
          }
        >
          {reqCollapsed ? (
            splitHorizontal ? (
              <div
                onClick={toggleReqCollapse}
                title={lang === 'zh' ? '展开请求面板' : 'Expand Request Pane'}
                className="h-full w-9 border-r flex flex-col items-center py-2.5 gap-3 cursor-pointer hover:bg-[var(--surface-hover)] transition-colors select-none"
                style={{ borderColor: 'var(--border-hairline)' }}
              >
                <ChevronRight size={14} className="text-[var(--text-muted)]" />
                <span
                  className="text-[11px] font-medium text-[var(--text-muted)] tracking-wider"
                  style={{ writingMode: 'vertical-rl' }}
                >
                  {t('pluginsRequestForm')}
                </span>
              </div>
            ) : (
              <div
                onClick={toggleReqCollapse}
                title={lang === 'zh' ? '展开请求面板' : 'Expand Request Pane'}
                className="h-9 px-3 border-b flex items-center justify-between cursor-pointer hover:bg-[var(--surface-hover)] transition-colors select-none"
                style={{ borderColor: 'var(--border-hairline)' }}
              >
                <span className="text-[12px] font-medium text-[var(--text-muted)]">
                  {t('pluginsRequestForm')}
                </span>
                <ChevronDown size={14} className="text-[var(--text-muted)]" />
              </div>
            )
          ) : (
            <>
              <div
                className="h-9 px-3 flex items-center justify-between gap-2 border-b shrink-0"
                style={{ borderColor: 'var(--border-hairline)' }}
              >
                <div className="flex items-center gap-4 h-full">
                  {(
                    [
                      {
                        id: 'form' as const,
                        label: t('pluginsRequestForm'),
                        count: 0,
                        warn: false,
                        dot: false,
                      },
                      {
                        id: 'headers' as const,
                        label: t('headers'),
                        count: (node.headers || []).filter((h) => h.enabled && h.key.trim()).length,
                        warn: false,
                        dot: false,
                      },
                      {
                        id: 'config' as const,
                        label: lang === 'zh' ? '插件' : 'Plugin',
                        count: configFields.length > 0 ? effectiveJarCount : 0,
                        warn: configFields.some((f) => f.type === 'jar-list') && effectiveJarCount === 0,
                        dot: false,
                      },
                      {
                        id: 'docs' as const,
                        label: t('docs'),
                        count: 0,
                        warn: false,
                        dot: Boolean(node.docs?.trim()),
                      },
                    ]
                  ).map((tab) => {
                    const active = reqTab === tab.id;
                    return (
                      <button
                        key={tab.id}
                        type="button"
                        onClick={() => setReqTab(tab.id)}
                        className={`relative h-full text-[12px] flex items-center gap-1.5 cursor-pointer transition-colors shrink-0 ${
                          active
                            ? 'text-[var(--text-primary)] font-medium'
                            : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                        }`}
                      >
                        <span>{tab.label}</span>
                        {tab.warn ? (
                          <span className="px-1.5 py-0.2 rounded-full text-[10px] font-mono-code bg-amber-500/15 text-amber-600 dark:text-amber-400">
                            !
                          </span>
                        ) : tab.count > 0 ? (
                          <span
                            className="px-1.5 py-0.2 rounded-full text-[10px] font-mono-code"
                            style={{ backgroundColor: 'var(--surface-subtle)' }}
                          >
                            {tab.count}
                          </span>
                        ) : tab.dot ? (
                          <span className="w-1.5 h-1.5 rounded-full bg-[var(--text-muted)]" />
                        ) : null}
                        {active && (
                          <span
                            className="absolute bottom-0 left-0 right-0 h-[1.5px] rounded-full"
                            style={{ backgroundColor: 'var(--accent-solid)' }}
                          />
                        )}
                      </button>
                    );
                  })}
                </div>

                <div className="flex items-center gap-1 min-w-0">
                  {reqTab === 'docs' && (
                    <button
                      type="button"
                      onClick={() => setDocsPreview((v) => !v)}
                      className="h-6 px-2 rounded-[5px] text-[11px] flex items-center gap-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer shrink-0"
                    >
                      {docsPreview ? <Pencil size={11} /> : <Eye size={11} />}
                      <span>{docsPreview ? t('edit') : t('preview')}</span>
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={toggleReqCollapse}
                    title={lang === 'zh' ? '收起请求面板' : 'Collapse Request Pane'}
                    className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer shrink-0"
                  >
                    {splitHorizontal ? <ChevronLeft size={13.5} /> : <ChevronUp size={13.5} />}
                  </button>
                </div>
              </div>

              <div className="flex-1 min-h-0 overflow-y-auto p-3 flex flex-col gap-3">
                {reqTab === 'form' ? (
                  renderedPrimaryFields
                ) : reqTab === 'config' ? (
                  <div className="space-y-3">
                    {/* Active Plugin Switcher Card */}
                    <div
                      className="rounded-[6px] border p-2.5 flex items-center justify-between gap-2.5 flex-wrap"
                      style={{
                        borderColor: 'var(--border-hairline)',
                        backgroundColor: 'var(--surface-bg)',
                      }}
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        <Plug size={13.5} className="text-orange-500 shrink-0" />
                        <span className="text-[11.5px] font-medium text-[var(--text-secondary)] shrink-0">
                          {lang === 'zh' ? '当前插件' : 'Active Plugin'}
                        </span>
                        <select
                          value={protocolId}
                          onChange={(e) => onSelectPluginProtocol(e.target.value)}
                          className="h-7 px-2 rounded-[5px] border font-mono-code text-[11.5px] text-[var(--text-primary)] outline-none focus:border-[var(--border-focus)] cursor-pointer"
                          style={{
                            backgroundColor: 'var(--shell-bg)',
                            borderColor: 'var(--border-subtle)',
                          }}
                        >
                          {enabledPlugins.map((p) => (
                            <option key={p.manifest.id} value={p.manifest.protocolId}>
                              {p.manifest.name} (v{p.manifest.version})
                            </option>
                          ))}
                        </select>
                      </div>
                      <button
                        type="button"
                        onClick={onOpenPluginsSettings}
                        className="h-7 px-2.5 rounded-[5px] border text-[11px] flex items-center gap-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer shrink-0"
                        style={{ borderColor: 'var(--border-subtle)' }}
                      >
                        <Settings size={11.5} />
                        <span>{t('pluginsOpenManager')}</span>
                      </button>
                    </div>

                    {configFields.map(renderField)}
                  </div>
                ) : reqTab === 'docs' ? (
                  docsPreview ? (
                    node.docs?.trim() ? (
                      <div className="p-1">{renderSimpleMarkdown(node.docs)}</div>
                    ) : (
                      <div className="text-xs text-[var(--text-muted)] p-1">{t('noDocs')}</div>
                    )
                  ) : (
                    <textarea
                      value={node.docs || ''}
                      onChange={(e) => onChangeNode({ docs: e.target.value })}
                      placeholder={t('docsPlaceholder')}
                      className="w-full flex-1 min-h-[200px] bg-transparent text-[12.5px] leading-relaxed text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none resize-none font-mono-code p-1"
                    />
                  )
                ) : (
                  <KVEditor
                    items={node.headers || []}
                    activeEnv={activeEnv}
                    mode="headers"
                    onChange={(headers) => onChangeNode({ headers })}
                    keyPlaceholder={t('headerPlaceholder')}
                    valuePlaceholder={t('valVarPlaceholder')}
                    onNotify={onNotify}
                  />
                )}
              </div>
            </>
          )}
        </div>

        {/* Clean 1px Split Resizer (transparent hit target, subtle 1px hairline highlight only) */}
        {collapsedPane === 'none' && (
          <div
            onMouseDown={startSplitResize}
            className={`shrink-0 relative z-10 transition-colors hover:bg-[var(--border-focus)] ${
              splitHorizontal ? 'w-px cursor-col-resize' : 'h-px cursor-row-resize'
            }`}
            style={{ backgroundColor: 'var(--border-hairline)' }}
          >
            <div
              className={`absolute ${
                splitHorizontal ? 'inset-y-0 -left-1 -right-1' : 'inset-x-0 -top-1 -bottom-1'
              }`}
            />
          </div>
        )}

        {/* Response Pane — reuses standard WePost ResponseViewer */}
        <div
          className={`flex flex-col min-w-0 min-h-0 overflow-hidden ${
            respCollapsed ? 'shrink-0' : 'flex-1'
          }`}
        >
          <ResponseViewer
            response={response}
            loading={loading}
            dark={dark}
            logoPreset={logoPreset}
            defaultWordWrap={defaultWordWrap}
            splitHorizontal={splitHorizontal}
            collapsed={respCollapsed}
            onToggleCollapse={toggleRespCollapse}
            editorFontSize={editorFontSize}
            onZoomFontSize={onZoomFontSize}
            onResetFontSize={onResetFontSize}
            onCancelRequest={onCancel}
            onRetryRequest={onSend}
            onOpenNetworkSettings={onOpenNetworkSettings}
            onNotify={onNotify}
            customBackground={customBackground}
          />
        </div>
      </div>
    </div>
  );
}

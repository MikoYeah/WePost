import { useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Download,
  FileArchive,
  FileCode2,
  FilePlus,
  FileText,
  Folder,
  FolderOpen,
  FolderPlus,
  Loader2,
  Play,
  Plug,
  ShieldCheck,
  Square,
  Table2,
  Trash2,
  X,
  XCircle,
} from 'lucide-react';
import type { EnvConfig, InstalledPlugin, RunnerItemResult, TreeNode } from '../types';
import {
  buildRunnerHtmlReport,
  parseDatasetContent,
  type RunnerDataset,
} from '../utils/dataset';
import { formatDuration } from '../utils/format';
import {
  exportCollectionToHtmlDoc,
  exportCollectionToOpenApi,
  triggerTextDownload,
} from '../utils/docExport';
import { useI18n } from '../utils/i18n';
import { AuthPanel } from './AuthPanel';
import { MethodText } from './MethodBadge';

interface CollectionOverviewProps {
  node: TreeNode;
  nodes: TreeNode[];
  plugins?: InstalledPlugin[];
  activeEnv: EnvConfig;
  runnerResults: RunnerItemResult[];
  isRunning: boolean;
  onSelectNode: (id: string) => void;
  onCreateNode: (parentId: string, type: 'folder' | 'request') => void;
  onUpdateNode: (id: string, patch: Partial<TreeNode>) => void;
  onRunCollection: (containerId: string, dataset?: RunnerDataset | null) => void;
  onStopRunner: () => void;
  onNotify?: (msg: string) => void;
}

export function CollectionOverview({
  node,
  nodes,
  plugins = [],
  activeEnv,
  runnerResults,
  isRunning,
  onSelectNode,
  onCreateNode,
  onUpdateNode,
  onRunCollection,
  onStopRunner,
  onNotify,
}: CollectionOverviewProps) {
  const { lang, t } = useI18n();
  const [dataset, setDataset] = useState<RunnerDataset | null>(null);
  const [authExpanded, setAuthExpanded] = useState(
    Boolean(node.auth && node.auth.type !== 'none')
  );
  const folderJarPaths = Array.isArray(node.pluginPayload?.jarPaths)
    ? (node.pluginPayload.jarPaths as unknown[]).map(String).filter((s) => s.trim().length > 0)
    : [];
  const hasPluginDefaults = folderJarPaths.length > 0 || Boolean(node.url?.trim());
  const [pluginDefaultsExpanded, setPluginDefaultsExpanded] = useState(hasPluginDefaults);
  const datasetInputRef = useRef<HTMLInputElement | null>(null);

  const collectRequests = (parentId: string): TreeNode[] => {
    const out: TreeNode[] = [];
    for (const n of nodes) {
      if (n.parentId === parentId) {
        if (n.type === 'request') {
          out.push(n);
        } else {
          out.push(...collectRequests(n.id));
        }
      }
    }
    return out;
  };

  const requests = collectRequests(node.id);
  const httpRequests = requests.filter(
    (r) =>
      (r.method || 'GET') !== 'WS' &&
      (r.method || 'GET') !== 'GRPC' &&
      (r.method || 'GET') !== 'PLUGIN'
  );
  const directFolders = nodes.filter((n) => n.parentId === node.id && n.type !== 'request');

  const countText =
    lang === 'zh'
      ? `${requests.length} 个接口${directFolders.length > 0 ? ` · ${directFolders.length} 个子文件夹` : ''}`
      : `${requests.length} ${requests.length === 1 ? 'request' : 'requests'}${
          directFolders.length > 0 ? ` · ${directFolders.length} subfolders` : ''
        }`;

  const reqIds = new Set(requests.map((r) => r.id));
  const relevantResults = runnerResults.filter((r) => reqIds.has(r.requestId));
  const isMultiIteration = relevantResults.some((r) => (r.iteration ?? 1) > 1);

  const completedCount = relevantResults.filter(
    (r) => r.status === 'passed' || r.status === 'failed'
  ).length;
  const passedCount = relevantResults.filter((r) => r.status === 'passed').length;
  const totalDuration = relevantResults.reduce((acc, r) => acc + (r.durationMs || 0), 0);
  const progressPct =
    relevantResults.length > 0 ? Math.round((completedCount / relevantResults.length) * 100) : 0;

  const latestResultMap = new Map<string, RunnerItemResult>();
  for (const r of relevantResults) latestResultMap.set(r.requestId, r);

  const handleLoadDataset = (file: File) => {
    const reader = new FileReader();
    reader.onload = () => {
      const parsed = parseDatasetContent(file.name, String(reader.result || ''));
      if (parsed) {
        setDataset(parsed);
        onNotify?.(t('runnerDatasetLoaded', { name: parsed.name, count: parsed.rows.length }));
      } else {
        onNotify?.('Invalid CSV / JSON dataset');
      }
    };
    reader.readAsText(file);
  };

  const handleExportReport = (format: 'json' | 'html') => {
    if (relevantResults.length === 0) return;
    const now = new Date();
    const stamp = `${now.getFullYear()}${String(now.getMonth() + 1).padStart(2, '0')}${String(now.getDate()).padStart(2, '0')}-${String(now.getHours()).padStart(2, '0')}${String(now.getMinutes()).padStart(2, '0')}${String(now.getSeconds()).padStart(2, '0')}`;
    const content =
      format === 'html'
        ? buildRunnerHtmlReport(node.name, relevantResults)
        : JSON.stringify(
            {
              collection: node.name,
              generatedAt: now.toISOString(),
              summary: {
                total: relevantResults.length,
                passed: passedCount,
                failed: completedCount - passedCount,
                durationMs: totalDuration,
              },
              results: relevantResults,
            },
            null,
            2
          );
    const mime = format === 'html' ? 'text/html;charset=utf-8' : 'application/json;charset=utf-8';
    const blob = new Blob([content], { type: mime });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `wepost-report-${stamp}.${format}`;
    a.click();
    URL.revokeObjectURL(url);
    onNotify?.(`Exported .${format} report`);
  };

  const containerAuth = node.auth || { type: 'none' as const };
  const hasContainerAuth = containerAuth.type !== 'none' && containerAuth.type !== 'inherit';

  return (
    <div className="flex-1 overflow-y-auto px-8 py-7">
      <div className="max-w-3xl mx-auto space-y-5">
        <div className="flex items-end justify-between gap-4 flex-wrap">
          <div className="space-y-0.5">
            <div className="flex items-center gap-1.5 text-[11px] text-[var(--text-muted)] font-medium">
              <Folder size={12} />
              <span>{node.type === 'collection' ? t('collectionLabel') : t('folderLabel')}</span>
            </div>
            <h1 className="text-[18px] font-semibold tracking-tight text-[var(--text-primary)]">
              {node.name}
            </h1>
            <p className="text-[11.5px] text-[var(--text-muted)] tabular-nums">{countText}</p>
          </div>

          <div className="flex items-center gap-1.5 flex-wrap shrink-0">
            {httpRequests.length > 0 && (
              <>
                <button
                  type="button"
                  onClick={() => {
                    const html = exportCollectionToHtmlDoc(node, nodes, activeEnv);
                    const safe = node.name.replace(/[^a-zA-Z0-9\u4e00-\u9fa5_-]+/g, '_');
                    triggerTextDownload(`${safe}-api-docs.html`, html, 'text/html;charset=utf-8');
                    onNotify?.(
                      lang === 'zh'
                        ? `已导出离线交互式 HTML 文档：${safe}-api-docs.html`
                        : `Exported HTML API docs: ${safe}-api-docs.html`
                    );
                  }}
                  className="h-7 px-2.5 rounded-lg text-xs font-medium flex items-center gap-1.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-active)] transition-colors cursor-pointer"
                  style={{ backgroundColor: 'var(--surface-subtle)' }}
                  title={lang === 'zh' ? '导出单文件离线 HTML API 文档' : 'Export offline interactive HTML docs'}
                >
                  <FileText size={12.5} />
                  <span>{lang === 'zh' ? 'HTML 文档' : 'HTML Docs'}</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    const spec = exportCollectionToOpenApi(node, nodes, activeEnv);
                    const safe = node.name.replace(/[^a-zA-Z0-9\u4e00-\u9fa5_-]+/g, '_');
                    triggerTextDownload(`${safe}-openapi.json`, spec, 'application/json;charset=utf-8');
                    onNotify?.(
                      lang === 'zh'
                        ? `已导出 OpenAPI 3.0 规范：${safe}-openapi.json`
                        : `Exported OpenAPI 3.0 spec: ${safe}-openapi.json`
                    );
                  }}
                  className="h-7 px-2.5 rounded-lg text-xs font-medium flex items-center gap-1.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-active)] transition-colors cursor-pointer"
                  style={{ backgroundColor: 'var(--surface-subtle)' }}
                  title={lang === 'zh' ? '导出 OpenAPI 3.0 JSON' : 'Export OpenAPI 3.0 JSON'}
                >
                  <FileCode2 size={12.5} />
                  <span>OpenAPI</span>
                </button>
                <button
                  type="button"
                  onClick={() => datasetInputRef.current?.click()}
                  className="h-7 px-2.5 rounded-lg text-xs font-medium flex items-center gap-1.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-active)] transition-colors cursor-pointer"
                  style={{ backgroundColor: 'var(--surface-subtle)' }}
                >
                  <Table2 size={12.5} />
                  <span>{t('runnerDatasetBtn')}</span>
                </button>
                <input
                  ref={datasetInputRef}
                  type="file"
                  accept=".csv,.json,text/csv,application/json"
                  onChange={(e) => {
                    const f = e.target.files?.[0];
                    if (f) {
                      handleLoadDataset(f);
                      e.target.value = '';
                    }
                  }}
                  className="hidden"
                />
              </>
            )}

            {httpRequests.length > 0 &&
              (isRunning ? (
                <button
                  type="button"
                  onClick={onStopRunner}
                  className="h-7 px-3 rounded-lg text-xs font-medium flex items-center gap-1.5 bg-rose-500/15 text-rose-600 dark:text-rose-400 hover:bg-rose-500/25 transition-colors cursor-pointer"
                >
                  <Square size={10} className="fill-current" />
                  <span>{t('stopRun')}</span>
                </button>
              ) : (
                <button
                  type="button"
                  onClick={() => onRunCollection(node.id, dataset)}
                  className="h-7 px-3 rounded-lg text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer"
                  style={{
                    backgroundColor: 'var(--accent-solid)',
                    color: 'var(--accent-solid-fg)',
                  }}
                >
                  <Play size={11} className="fill-current" />
                  <span>{t('runCollection')}</span>
                </button>
              ))}
            <button
              type="button"
              onClick={() => onCreateNode(node.id, 'folder')}
              className="h-7 px-2.5 rounded-lg text-xs font-medium flex items-center gap-1.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
              style={{ backgroundColor: 'var(--surface-subtle)' }}
            >
              <FolderPlus size={12.5} />
              <span>{t('folderBtn')}</span>
            </button>
            <button
              type="button"
              onClick={() => onCreateNode(node.id, 'request')}
              className="h-7 px-2.5 rounded-lg text-xs font-medium flex items-center gap-1.5 text-[var(--text-primary)] hover:bg-[var(--surface-active)] transition-colors cursor-pointer"
              style={{ backgroundColor: 'var(--surface-subtle)' }}
            >
              <FilePlus size={12.5} />
              <span>{t('newRequest')}</span>
            </button>
          </div>
        </div>

        {/* Loaded CSV/JSON Dataset Pill */}
        {dataset && (
          <div
            className="inline-flex items-center gap-2 px-2.5 py-1 rounded-[6px] border text-[11.5px]"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--shell-bg)',
            }}
          >
            <Table2 size={12} className="text-emerald-500" />
            <span className="text-[var(--text-primary)] font-medium">
              {t('runnerDatasetLoaded', { name: dataset.name, count: dataset.rows.length })}
            </span>
            <button
              type="button"
              onClick={() => setDataset(null)}
              className="w-4 h-4 rounded flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
            >
              <X size={11} />
            </button>
          </div>
        )}

        {/* Collapsible Collection / Folder Default Auth Card (for child inheritance) */}
        <div
          className="rounded-[8px] border overflow-hidden"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--surface-bg)',
          }}
        >
          <button
            type="button"
            onClick={() => setAuthExpanded((o) => !o)}
            className="w-full px-3.5 py-2.5 flex items-center justify-between gap-2 text-left hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
            style={{ backgroundColor: 'var(--shell-bg)' }}
          >
            <div className="flex items-center gap-2 text-xs font-medium text-[var(--text-primary)]">
              <ShieldCheck
                size={13.5}
                className={hasContainerAuth ? 'text-emerald-500' : 'text-[var(--text-muted)]'}
              />
              <span>{t('collectionAuthTitle')}</span>
              {hasContainerAuth && (
                <span className="px-1.5 py-px rounded text-[10px] font-mono-code uppercase bg-emerald-500/12 text-emerald-600 dark:text-emerald-400">
                  {containerAuth.type}
                </span>
              )}
            </div>
            <ChevronDown
              size={13}
              className={`text-[var(--text-muted)] transition-transform ${
                authExpanded ? 'rotate-180' : ''
              }`}
            />
          </button>
          {authExpanded && (
            <div className="p-3.5 border-t" style={{ borderColor: 'var(--border-hairline)' }}>
              <AuthPanel
                auth={containerAuth}
                activeEnv={activeEnv}
                allowInherit={false}
                onChange={(nextAuth) => onUpdateNode(node.id, { auth: nextAuth })}
                onNotify={onNotify}
              />
            </div>
          )}
        </div>

        {/* Collapsible Collection / Folder Plugin Defaults Card (inherited by child plugin requests) */}
        {plugins.length > 0 && (
          <div
            className="rounded-[8px] border overflow-hidden"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--surface-bg)',
            }}
          >
            <button
              type="button"
              onClick={() => setPluginDefaultsExpanded((o) => !o)}
              className="w-full px-3.5 py-2.5 flex items-center justify-between gap-2 text-left hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
              style={{ backgroundColor: 'var(--shell-bg)' }}
            >
              <div className="flex items-center gap-2 text-xs font-medium text-[var(--text-primary)]">
                <Plug
                  size={13.5}
                  className={hasPluginDefaults ? 'text-orange-500' : 'text-[var(--text-muted)]'}
                />
                <span>
                  {lang === 'zh'
                    ? '协议插件默认配置（子请求自动继承）'
                    : 'Protocol Plugin Defaults (Inherited by Child Requests)'}
                </span>
                {folderJarPaths.length > 0 && (
                  <span className="px-1.5 py-px rounded text-[10px] font-mono-code bg-orange-500/12 text-orange-600 dark:text-orange-400">
                    {lang === 'zh'
                      ? `${folderJarPaths.length} 个 JAR/目录`
                      : `${folderJarPaths.length} JAR(s)`}
                  </span>
                )}
              </div>
              <ChevronDown
                size={13}
                className={`text-[var(--text-muted)] transition-transform ${
                  pluginDefaultsExpanded ? 'rotate-180' : ''
                }`}
              />
            </button>
            {pluginDefaultsExpanded && (
              <div
                className="p-3.5 border-t space-y-3 text-xs"
                style={{ borderColor: 'var(--border-hairline)' }}
              >
                <div className="space-y-1">
                  <label className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                    {lang === 'zh' ? '默认请求地址（可选，子请求 URL 为空时继承）' : 'Default Endpoint URL (optional, inherited when child URL is empty)'}
                  </label>
                  <input
                    type="text"
                    value={node.url || ''}
                    onChange={(e) => onUpdateNode(node.id, { url: e.target.value })}
                    placeholder="http://10.x.x.x:8088/BlueSkyCenterService/centerinnerservice.svc"
                    spellCheck={false}
                    className="w-full h-8 px-2.5 rounded-[6px] border font-mono-code text-[11.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none focus:border-[var(--border-focus)]"
                    style={{
                      backgroundColor: 'var(--surface-bg)',
                      borderColor: 'var(--border-subtle)',
                    }}
                  />
                </div>

                <div className="space-y-1.5">
                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    <label className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                      {lang === 'zh' ? '默认契约 JAR / 目录（所有子请求自动继承）' : 'Default Contract JARs / Folders (inherited by all child requests)'}
                    </label>
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={async () => {
                          try {
                            const picked = await invoke<string[]>('pick_jar_files');
                            if (picked.length > 0) {
                              const merged = Array.from(new Set([...folderJarPaths, ...picked]));
                              onUpdateNode(node.id, {
                                pluginPayload: { ...(node.pluginPayload || {}), jarPaths: merged },
                              });
                            }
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
                            if (picked) {
                              const merged = Array.from(new Set([...folderJarPaths, picked]));
                              onUpdateNode(node.id, {
                                pluginPayload: { ...(node.pluginPayload || {}), jarPaths: merged },
                              });
                            }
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
                      backgroundColor: 'var(--shell-bg)',
                    }}
                  >
                    {folderJarPaths.length === 0 ? (
                      <div className="text-[11px] text-[var(--text-muted)] py-0.5 px-1">
                        {t('pluginsNoJars')}
                      </div>
                    ) : (
                      folderJarPaths.map((p) => (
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
                            onClick={() =>
                              onUpdateNode(node.id, {
                                pluginPayload: {
                                  ...(node.pluginPayload || {}),
                                  jarPaths: folderJarPaths.filter((x) => x !== p),
                                },
                              })
                            }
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
            )}
          </div>
        )}

        {/* Collection Runner Summary Bar + Report Export */}
        {relevantResults.length > 0 ? (
          <div
            className="rounded-[8px] p-3 space-y-2 border"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--shell-bg)',
            }}
          >
            <div className="flex items-center justify-between gap-2 flex-wrap text-xs">
              <span className="font-medium text-[var(--text-primary)] tabular-nums">
                {t('runnerSummary', { passed: passedCount, total: relevantResults.length })}
              </span>
              <div className="flex items-center gap-2">
                <span className="font-mono-code text-[11px] text-[var(--text-muted)] tabular-nums">
                  {progressPct}% · {formatDuration(totalDuration)}
                </span>
                {!isRunning && (
                  <>
                    <button
                      type="button"
                      onClick={() => handleExportReport('json')}
                      className="h-6 px-2 rounded-[5px] border flex items-center gap-1 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                      style={{
                        borderColor: 'var(--border-subtle)',
                        backgroundColor: 'var(--surface-bg)',
                      }}
                    >
                      <Download size={10.5} />
                      <span>{t('runnerExportJson')}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => handleExportReport('html')}
                      className="h-6 px-2 rounded-[5px] border flex items-center gap-1 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                      style={{
                        borderColor: 'var(--border-subtle)',
                        backgroundColor: 'var(--surface-bg)',
                      }}
                    >
                      <Download size={10.5} />
                      <span>{t('runnerExportHtml')}</span>
                    </button>
                  </>
                )}
              </div>
            </div>
            <div
              className="h-1.5 w-full rounded-full overflow-hidden"
              style={{ backgroundColor: 'var(--surface-active)' }}
            >
              <div
                className="h-full rounded-full transition-all duration-300"
                style={{
                  width: `${progressPct}%`,
                  backgroundColor: completedCount > passedCount ? '#e11d48' : '#10b981',
                }}
              />
            </div>
          </div>
        ) : httpRequests.length > 0 ? (
          <div className="text-[11.5px] text-[var(--text-muted)]">{t('runnerIdleHint')}</div>
        ) : null}

        {/* Multi-Iteration Data-Driven Results Table OR Single-Run Requests List */}
        <div
          className="rounded-[8px] border divide-y overflow-hidden"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          {requests.length === 0 ? (
            <div className="py-10 text-center text-xs text-[var(--text-muted)]">
              {t('noRequestsInContainer')}
            </div>
          ) : isMultiIteration ? (
            relevantResults.map((res, idx) => (
              <button
                key={`${res.requestId}_${res.iteration ?? 1}_${idx}`}
                type="button"
                onClick={() => onSelectNode(res.requestId)}
                className="group w-full min-h-10 px-3.5 py-2 flex items-center gap-3 text-left hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                style={{ borderColor: 'var(--border-hairline)' }}
              >
                <span className="shrink-0">
                  {res.status === 'running' ? (
                    <Loader2 size={13.5} className="animate-spin text-[var(--text-secondary)]" />
                  ) : res.status === 'passed' ? (
                    <CheckCircle2 size={13.5} className="text-emerald-500" />
                  ) : res.status === 'failed' ? (
                    <XCircle size={13.5} className="text-rose-500" />
                  ) : (
                    <span className="w-2 h-2 rounded-full bg-[var(--text-muted)] opacity-35 inline-block" />
                  )}
                </span>

                <span
                  className="px-1.5 py-px rounded font-mono-code text-[10px] text-[var(--text-secondary)] shrink-0"
                  style={{ backgroundColor: 'var(--surface-subtle)' }}
                >
                  {t('runnerIteration', { n: res.iteration ?? 1 })}
                </span>

                <MethodText method={res.method} compact />

                <span className="text-[12.5px] font-medium text-[var(--text-primary)] truncate shrink-0 max-w-[30%]">
                  {res.requestName}
                </span>

                <span className="flex-1 text-[11.5px] font-mono-code text-[var(--text-muted)] truncate">
                  {res.error ? <span className="text-rose-500">{res.error}</span> : res.url}
                </span>

                {(res.httpStatus || res.durationMs !== undefined) && (
                  <div className="flex items-center gap-2 font-mono-code text-[11px] tabular-nums shrink-0">
                    {res.testsTotal !== undefined && res.testsTotal > 0 && (
                      <span
                        className={`px-1.5 py-px rounded text-[10px] ${
                          res.testsPassed === res.testsTotal
                            ? 'bg-emerald-500/12 text-emerald-600 dark:text-emerald-400'
                            : 'bg-rose-500/12 text-rose-600 dark:text-rose-400'
                        }`}
                      >
                        {res.testsPassed}/{res.testsTotal}
                      </span>
                    )}
                    {res.httpStatus && (
                      <span
                        className={`px-1.5 py-px rounded font-semibold ${
                          res.httpStatus < 400
                            ? 'bg-emerald-500/12 text-emerald-700 dark:text-emerald-300'
                            : 'bg-rose-500/12 text-rose-700 dark:text-rose-300'
                        }`}
                      >
                        {res.httpStatus}
                      </span>
                    )}
                    {res.durationMs !== undefined && (
                      <span className="text-[var(--text-muted)]">
                        {formatDuration(res.durationMs)}
                      </span>
                    )}
                  </div>
                )}
              </button>
            ))
          ) : (
            requests.map((req) => {
              const res = latestResultMap.get(req.id);
              return (
                <button
                  key={req.id}
                  type="button"
                  onClick={() => onSelectNode(req.id)}
                  className="group w-full min-h-10 px-3.5 py-2 flex items-center gap-3 text-left hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                  style={{ borderColor: 'var(--border-hairline)' }}
                >
                  {res && (
                    <span className="shrink-0">
                      {res.status === 'running' ? (
                        <Loader2 size={13.5} className="animate-spin text-[var(--text-secondary)]" />
                      ) : res.status === 'passed' ? (
                        <CheckCircle2 size={13.5} className="text-emerald-500" />
                      ) : res.status === 'failed' ? (
                        <XCircle size={13.5} className="text-rose-500" />
                      ) : (
                        <span className="w-2 h-2 rounded-full bg-[var(--text-muted)] opacity-35 inline-block" />
                      )}
                    </span>
                  )}

                  <MethodText
                    method={req.method || 'GET'}
                    pluginLabel={
                      req.method === 'PLUGIN'
                        ? plugins.find((p) => p.manifest.protocolId === req.pluginProtocol)
                            ?.manifest.protocolBadge ||
                          req.pluginProtocol ||
                          'PLUG'
                        : undefined
                    }
                    compact
                  />

                  <span className="text-[12.5px] font-medium text-[var(--text-primary)] truncate shrink-0 max-w-[36%]">
                    {req.name}
                  </span>

                  <span className="flex-1 text-[11.5px] font-mono-code text-[var(--text-muted)] truncate">
                    {res?.error ? (
                      <span className="text-rose-500">{res.error}</span>
                    ) : (
                      req.url || '(no URL)'
                    )}
                  </span>

                  {res && (res.httpStatus || res.durationMs !== undefined) && (
                    <div className="flex items-center gap-2 font-mono-code text-[11px] tabular-nums shrink-0">
                      {res.testsTotal !== undefined && res.testsTotal > 0 && (
                        <span
                          className={`px-1.5 py-px rounded text-[10px] ${
                            res.testsPassed === res.testsTotal
                              ? 'bg-emerald-500/12 text-emerald-600 dark:text-emerald-400'
                              : 'bg-rose-500/12 text-rose-600 dark:text-rose-400'
                          }`}
                        >
                          {res.testsPassed}/{res.testsTotal}
                        </span>
                      )}
                      {res.httpStatus && (
                        <span
                          className={`px-1.5 py-px rounded font-semibold ${
                            res.httpStatus < 400
                              ? 'bg-emerald-500/12 text-emerald-700 dark:text-emerald-300'
                              : 'bg-rose-500/12 text-rose-700 dark:text-rose-300'
                          }`}
                        >
                          {res.httpStatus}
                        </span>
                      )}
                      {res.durationMs !== undefined && (
                        <span className="text-[var(--text-muted)]">
                          {formatDuration(res.durationMs)}
                        </span>
                      )}
                    </div>
                  )}

                  <ChevronRight
                    size={13}
                    className="text-[var(--text-muted)] opacity-0 group-hover:opacity-80 transition-opacity shrink-0"
                  />
                </button>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}

import { useEffect, useMemo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  Activity,
  Check,
  Copy,
  Import,
  Play,
  Plus,
  Server,
  Square,
  Trash2,
  X,
} from 'lucide-react';
import type { TreeNode } from '../types';
import { useI18n } from '../utils/i18n';

export interface MockRouteItem {
  id: string;
  name: string;
  enabled: boolean;
  method: string;
  path: string;
  status: number;
  delayMs: number;
  headers: { key: string; value: string }[];
  body: string;
}

export interface MockServerStatus {
  running: boolean;
  port: number;
  baseUrl: string;
  routeCount: number;
}

interface MockHitEvent {
  id: string;
  timestamp: number;
  method: string;
  path: string;
  matchedRouteName?: string;
  status: number;
  durationMs: number;
}

interface MockServerModalProps {
  open: boolean;
  tree: TreeNode[];
  onClose: () => void;
  onStatusChange?: (status: MockServerStatus) => void;
  onNotify?: (msg: string) => void;
}

const STORAGE_KEY = 'wepost_mock_routes_v1';
const PORT_STORAGE_KEY = 'wepost_mock_port_v1';

const DEFAULT_ROUTES: MockRouteItem[] = [
  {
    id: 'mock_demo_user',
    name: 'Get User Profile',
    enabled: true,
    method: 'GET',
    path: '/api/users/:id',
    status: 200,
    delayMs: 30,
    headers: [{ key: 'Content-Type', value: 'application/json; charset=utf-8' }],
    body: JSON.stringify(
      {
        code: 0,
        data: {
          id: '{{param.id}}',
          name: '{{randomName}}',
          email: '{{randomEmail}}',
          traceId: '{{uuid}}',
          timestamp: '{{timestamp}}',
        },
      },
      null,
      2
    ),
  },
];

function extractPathFromUrl(rawUrl: string): string {
  const trimmed = (rawUrl || '').trim();
  if (!trimmed) return '/api/example';
  const cleaned = trimmed.replace(/\{\{\s*([^}]+)\s*\}\}/g, ':$1');
  try {
    if (cleaned.includes('://')) {
      const u = new URL(cleaned);
      return u.pathname || '/';
    }
  } catch {
    // fall through
  }
  const idx = cleaned.indexOf('/');
  const pathOnly = idx >= 0 ? cleaned.slice(idx) : `/${cleaned}`;
  return pathOnly.split('?')[0] || '/';
}

function collectHttpNodes(nodes: TreeNode[]): TreeNode[] {
  return nodes.filter(
    (n) =>
      n.type === 'request' &&
      (n.method || 'GET') !== 'WS' &&
      (n.method || 'GET') !== 'GRPC' &&
      (n.method || 'GET') !== 'PLUGIN'
  );
}

const TEMPLATE_SNIPPETS = [
  '{{uuid}}',
  '{{timestamp}}',
  '{{randomInt}}',
  '{{randomName}}',
  '{{randomEmail}}',
  '{{param.id}}',
  '{{query.page}}',
];

export function MockServerModal({
  open,
  tree,
  onClose,
  onStatusChange,
  onNotify,
}: MockServerModalProps) {
  const { lang } = useI18n();
  const isZh = lang === 'zh';

  const [routes, setRoutes] = useState<MockRouteItem[]>(() => {
    try {
      const raw = localStorage.getItem(STORAGE_KEY);
      if (raw) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed) && parsed.length > 0) return parsed;
      }
    } catch {
      // ignore
    }
    return DEFAULT_ROUTES;
  });

  const [port, setPort] = useState<number>(() => {
    const saved = Number(localStorage.getItem(PORT_STORAGE_KEY) || '4523');
    return Number.isFinite(saved) && saved >= 1024 && saved <= 65535 ? saved : 4523;
  });

  const [status, setStatus] = useState<MockServerStatus>({
    running: false,
    port,
    baseUrl: `http://127.0.0.1:${port}`,
    routeCount: routes.filter((r) => r.enabled).length,
  });

  const [selectedId, setSelectedId] = useState<string>(routes[0]?.id ?? '');
  const [activeView, setActiveView] = useState<'routes' | 'logs'>('routes');
  const [hits, setHits] = useState<MockHitEvent[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [copiedUrl, setCopiedUrl] = useState(false);

  const selectedRoute = useMemo(
    () => routes.find((r) => r.id === selectedId) ?? routes[0] ?? null,
    [routes, selectedId]
  );

  useEffect(() => {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(routes));
    } catch {
      // ignore
    }
    if (status.running) {
      invoke<MockServerStatus>('update_mock_routes', { routes })
        .then((s) => {
          setStatus(s);
          onStatusChange?.(s);
        })
        .catch(() => {});
    }
  }, [routes, status.running, onStatusChange]);

  useEffect(() => {
    if (!open) return;
    invoke<MockServerStatus>('get_mock_server_status')
      .then((s) => {
        setStatus(s);
        onStatusChange?.(s);
      })
      .catch(() => {});
  }, [open, onStatusChange]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    listen<MockHitEvent>('wepost:mock-hit', (ev) => {
      setHits((prev) => [ev.payload, ...prev].slice(0, 100));
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  if (!open) return null;

  const handleToggleServer = async () => {
    setError(null);
    setBusy(true);
    try {
      if (status.running) {
        const next = await invoke<MockServerStatus>('stop_mock_server');
        setStatus(next);
        onStatusChange?.(next);
        onNotify?.(isZh ? '本地 Mock 服务已停止' : 'Local Mock Server stopped');
      } else {
        localStorage.setItem(PORT_STORAGE_KEY, String(port));
        const next = await invoke<MockServerStatus>('start_mock_server', { port, routes });
        setStatus(next);
        onStatusChange?.(next);
        onNotify?.(isZh ? `Mock 服务已启动：${next.baseUrl}` : `Mock Server started at ${next.baseUrl}`);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleImportFromCollection = () => {
    const httpNodes = collectHttpNodes(tree);
    if (httpNodes.length === 0) {
      onNotify?.(isZh ? '当前工作区没有可导入的 HTTP 请求' : 'No HTTP requests in workspace');
      return;
    }
    const existingKeys = new Set(routes.map((r) => `${r.method.toUpperCase()} ${r.path}`));
    const added: MockRouteItem[] = [];
    for (const node of httpNodes) {
      const method = node.method || 'GET';
      const path = extractPathFromUrl(node.url || '');
      const key = `${method.toUpperCase()} ${path}`;
      if (existingKeys.has(key)) continue;
      existingKeys.add(key);
      added.push({
        id: `mock_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`,
        name: node.name,
        enabled: true,
        method,
        path,
        status: 200,
        delayMs: 0,
        headers: [{ key: 'Content-Type', value: 'application/json; charset=utf-8' }],
        body: JSON.stringify(
          {
            code: 0,
            message: `Mock response for ${node.name}`,
            traceId: '{{uuid}}',
            timestamp: '{{timestamp}}',
          },
          null,
          2
        ),
      });
    }
    if (added.length === 0) {
      onNotify?.(isZh ? '集合中的接口已在 Mock 路由中' : 'All collection routes already exist');
      return;
    }
    setRoutes((prev) => [...prev, ...added]);
    setSelectedId(added[0].id);
    onNotify?.(
      isZh ? `已从集合导入 ${added.length} 条 Mock 路由` : `Imported ${added.length} mock route(s)`
    );
  };

  const handleAddRoute = () => {
    const item: MockRouteItem = {
      id: `mock_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
      name: isZh ? '新建 Mock 接口' : 'New Mock Route',
      enabled: true,
      method: 'GET',
      path: '/api/items/:id',
      status: 200,
      delayMs: 0,
      headers: [{ key: 'Content-Type', value: 'application/json; charset=utf-8' }],
      body: JSON.stringify({ code: 0, id: '{{param.id}}', ok: true }, null, 2),
    };
    setRoutes((prev) => [...prev, item]);
    setSelectedId(item.id);
    setActiveView('routes');
  };

  const updateSelected = (patch: Partial<MockRouteItem>) => {
    if (!selectedRoute) return;
    setRoutes((prev) => prev.map((r) => (r.id === selectedRoute.id ? { ...r, ...patch } : r)));
  };

  const handleDeleteRoute = (id: string) => {
    setRoutes((prev) => {
      const next = prev.filter((r) => r.id !== id);
      if (selectedId === id) setSelectedId(next[0]?.id ?? '');
      return next;
    });
  };

  const handleCopyBaseUrl = () => {
    navigator.clipboard.writeText(`http://127.0.0.1:${port}`).catch(() => {});
    setCopiedUrl(true);
    setTimeout(() => setCopiedUrl(false), 1500);
  };

  return (
    <div
      className="animate-wepost-backdrop fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/30 backdrop-blur-[2px] select-none"
      onClick={onClose}
    >
      <div
        className="animate-wepost-modal w-full max-w-[900px] h-[600px] max-h-[86vh] rounded-[12px] border flex flex-col overflow-hidden"
        style={{
          backgroundColor: 'var(--surface-bg)',
          borderColor: 'var(--border-subtle)',
          boxShadow: 'var(--popover-shadow)',
        }}
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div
          className="h-12 px-4 border-b flex items-center justify-between gap-3 shrink-0"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <div className="flex items-center gap-2.5 min-w-0">
            <Server size={15} className="text-[var(--text-primary)] shrink-0" />
            <span className="text-[13px] font-semibold text-[var(--text-primary)]">
              {isZh ? '本地 Mock 服务' : 'Local Mock Server'}
            </span>
            <span
              className={`inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full text-[11px] font-medium ${
                status.running
                  ? 'bg-emerald-500/15 text-emerald-600 dark:text-emerald-400'
                  : 'bg-[var(--surface-subtle)] text-[var(--text-muted)]'
              }`}
            >
              <span
                className={`w-1.5 h-1.5 rounded-full ${
                  status.running ? 'bg-emerald-500 animate-pulse' : 'bg-[var(--text-muted)]'
                }`}
              />
              {status.running ? (isZh ? '运行中' : 'Running') : isZh ? '已停止' : 'Stopped'}
            </span>
          </div>

          <div className="flex items-center gap-2">
            <div
              className="flex items-center rounded-[6px] border px-2 h-7 text-[11.5px] font-mono-code"
              style={{
                borderColor: 'var(--border-subtle)',
                backgroundColor: 'var(--surface-subtle)',
              }}
            >
              <span className="text-[var(--text-muted)]">http://127.0.0.1:</span>
              <input
                type="number"
                min={1024}
                max={65535}
                disabled={status.running}
                value={port}
                onChange={(e) => setPort(Number(e.target.value) || 4523)}
                className="w-14 bg-transparent text-[var(--text-primary)] focus:outline-none disabled:opacity-60"
              />
              <button
                type="button"
                onClick={handleCopyBaseUrl}
                className="ml-1 text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                title={isZh ? '复制地址' : 'Copy Base URL'}
              >
                {copiedUrl ? <Check size={12} className="text-emerald-500" /> : <Copy size={12} />}
              </button>
            </div>

            <button
              type="button"
              disabled={busy}
              onClick={handleToggleServer}
              className={`h-7 px-3 rounded-[6px] text-[11.5px] font-medium flex items-center gap-1.5 cursor-pointer transition-colors ${
                status.running
                  ? 'bg-rose-500/15 text-rose-600 dark:text-rose-400 hover:bg-rose-500/25'
                  : 'bg-[var(--accent-solid)] text-[var(--accent-solid-fg)] hover:opacity-90'
              }`}
            >
              {status.running ? <Square size={11} /> : <Play size={11} />}
              <span>{status.running ? (isZh ? '停止' : 'Stop') : isZh ? '启动' : 'Start'}</span>
            </button>

            <button
              type="button"
              onClick={onClose}
              className="w-7 h-7 rounded-md flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
            >
              <X size={14} />
            </button>
          </div>
        </div>

        {error && (
          <div className="px-4 py-2 text-[11.5px] bg-rose-500/10 text-rose-500 border-b border-rose-500/20">
            {error}
          </div>
        )}

        {/* Sub-toolbar */}
        <div
          className="h-9 px-4 border-b flex items-center justify-between gap-2 shrink-0 text-[11.5px]"
          style={{ borderColor: 'var(--border-hairline)', backgroundColor: 'var(--surface-subtle)' }}
        >
          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={() => setActiveView('routes')}
              className={`h-6 px-2.5 rounded-[5px] font-medium cursor-pointer transition-colors ${
                activeView === 'routes'
                  ? 'bg-[var(--surface-bg)] text-[var(--text-primary)] shadow-xs'
                  : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
              }`}
            >
              {isZh ? `路由规则 (${routes.length})` : `Routes (${routes.length})`}
            </button>
            <button
              type="button"
              onClick={() => setActiveView('logs')}
              className={`h-6 px-2.5 rounded-[5px] font-medium flex items-center gap-1.5 cursor-pointer transition-colors ${
                activeView === 'logs'
                  ? 'bg-[var(--surface-bg)] text-[var(--text-primary)] shadow-xs'
                  : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
              }`}
            >
              <Activity size={11.5} />
              <span>{isZh ? `实时请求日志 (${hits.length})` : `Live Logs (${hits.length})`}</span>
            </button>
          </div>

          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={handleImportFromCollection}
              className="h-6 px-2 rounded-[5px] border text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-bg)] flex items-center gap-1 cursor-pointer"
              style={{ borderColor: 'var(--border-subtle)' }}
            >
              <Import size={11} />
              <span>{isZh ? '从集合导入' : 'Import from Collection'}</span>
            </button>
            <button
              type="button"
              onClick={handleAddRoute}
              className="h-6 px-2 rounded-[5px] border text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-bg)] flex items-center gap-1 cursor-pointer"
              style={{ borderColor: 'var(--border-subtle)' }}
            >
              <Plus size={11} />
              <span>{isZh ? '新增路由' : 'Add Route'}</span>
            </button>
          </div>
        </div>

        {/* Body */}
        {activeView === 'routes' ? (
          <div className="flex-1 min-h-0 flex">
            {/* Left Route List */}
            <div
              className="w-[270px] shrink-0 border-r overflow-y-auto p-2 space-y-1"
              style={{ borderColor: 'var(--border-hairline)' }}
            >
              {routes.map((r) => {
                const sel = selectedRoute?.id === r.id;
                return (
                  <div
                    key={r.id}
                    onClick={() => setSelectedId(r.id)}
                    className={`group px-2.5 py-2 rounded-[7px] cursor-pointer flex items-center justify-between gap-2 transition-colors ${
                      sel
                        ? 'bg-[var(--surface-subtle)] text-[var(--text-primary)]'
                        : 'hover:bg-[var(--surface-hover)] text-[var(--text-secondary)]'
                    }`}
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <input
                          type="checkbox"
                          checked={r.enabled}
                          onClick={(e) => e.stopPropagation()}
                          onChange={(e) =>
                            setRoutes((prev) =>
                              prev.map((x) => (x.id === r.id ? { ...x, enabled: e.target.checked } : x))
                            )
                          }
                          className="accent-[var(--accent)] cursor-pointer"
                        />
                        <span className="text-[10px] font-mono-code font-semibold px-1 py-0.5 rounded bg-[var(--surface-bg)]">
                          {r.method}
                        </span>
                        <span className="text-[11.5px] font-medium truncate">{r.name}</span>
                      </div>
                      <div className="text-[10.5px] font-mono-code text-[var(--text-muted)] truncate mt-0.5 pl-5">
                        {r.path} · {r.status}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        handleDeleteRoute(r.id);
                      }}
                      className="opacity-0 group-hover:opacity-100 text-[var(--text-muted)] hover:text-rose-500 p-1 cursor-pointer"
                    >
                      <Trash2 size={12} />
                    </button>
                  </div>
                );
              })}
            </div>

            {/* Right Route Editor */}
            {selectedRoute ? (
              <div className="flex-1 min-w-0 overflow-y-auto p-4 space-y-3 select-text">
                <div className="grid grid-cols-12 gap-2">
                  <div className="col-span-5">
                    <label className="block text-[10.5px] text-[var(--text-muted)] mb-1">
                      {isZh ? '路由名称' : 'Route Name'}
                    </label>
                    <input
                      value={selectedRoute.name}
                      onChange={(e) => updateSelected({ name: e.target.value })}
                      className="w-full h-7 px-2 rounded-[6px] border text-[12px] bg-transparent text-[var(--text-primary)]"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    />
                  </div>
                  <div className="col-span-2">
                    <label className="block text-[10.5px] text-[var(--text-muted)] mb-1">
                      {isZh ? '方法' : 'Method'}
                    </label>
                    <select
                      value={selectedRoute.method}
                      onChange={(e) => updateSelected({ method: e.target.value })}
                      className="w-full h-7 px-1.5 rounded-[6px] border text-[12px] bg-[var(--surface-bg)] text-[var(--text-primary)]"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    >
                      {['GET', 'POST', 'PUT', 'PATCH', 'DELETE', '*'].map((m) => (
                        <option key={m} value={m}>
                          {m}
                        </option>
                      ))}
                    </select>
                  </div>
                  <div className="col-span-2">
                    <label className="block text-[10.5px] text-[var(--text-muted)] mb-1">
                      {isZh ? '状态码' : 'Status'}
                    </label>
                    <input
                      type="number"
                      value={selectedRoute.status}
                      onChange={(e) => updateSelected({ status: Number(e.target.value) || 200 })}
                      className="w-full h-7 px-2 rounded-[6px] border text-[12px] font-mono-code bg-transparent text-[var(--text-primary)]"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    />
                  </div>
                  <div className="col-span-3">
                    <label className="block text-[10.5px] text-[var(--text-muted)] mb-1">
                      {isZh ? '模拟延迟 (ms)' : 'Delay (ms)'}
                    </label>
                    <input
                      type="number"
                      min={0}
                      max={30000}
                      value={selectedRoute.delayMs}
                      onChange={(e) => updateSelected({ delayMs: Math.max(0, Number(e.target.value) || 0) })}
                      className="w-full h-7 px-2 rounded-[6px] border text-[12px] font-mono-code bg-transparent text-[var(--text-primary)]"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    />
                  </div>
                </div>

                <div>
                  <label className="block text-[10.5px] text-[var(--text-muted)] mb-1">
                    {isZh ? '匹配路径（支持 :id 或 {{id}} 路径参数）' : 'Match Path (supports :id or {{id}} params)'}
                  </label>
                  <input
                    value={selectedRoute.path}
                    onChange={(e) => updateSelected({ path: e.target.value })}
                    className="w-full h-7 px-2.5 rounded-[6px] border text-[12px] font-mono-code bg-transparent text-[var(--text-primary)]"
                    style={{ borderColor: 'var(--border-subtle)' }}
                  />
                </div>

                <div className="space-y-1.5">
                  <div className="flex items-center justify-between flex-wrap gap-1">
                    <label className="text-[10.5px] text-[var(--text-muted)]">
                      {isZh ? '响应体模板（支持动态变量）' : 'Response Body Template'}
                    </label>
                    <div className="flex items-center gap-1 flex-wrap">
                      {TEMPLATE_SNIPPETS.map((tpl) => (
                        <button
                          key={tpl}
                          type="button"
                          onClick={() => updateSelected({ body: `${selectedRoute.body}${tpl}` })}
                          className="px-1.5 py-0.5 rounded text-[10px] font-mono-code bg-[var(--surface-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
                        >
                          {tpl}
                        </button>
                      ))}
                    </div>
                  </div>
                  <textarea
                    value={selectedRoute.body}
                    onChange={(e) => updateSelected({ body: e.target.value })}
                    spellCheck={false}
                    className="w-full h-[270px] p-3 rounded-[8px] border text-[12px] font-mono-code bg-transparent text-[var(--text-primary)] focus:outline-none resize-none"
                    style={{ borderColor: 'var(--border-subtle)' }}
                  />
                </div>
              </div>
            ) : (
              <div className="flex-1 flex items-center justify-center text-xs text-[var(--text-muted)]">
                {isZh ? '点击「新增路由」或「从集合导入」开始配置 Mock' : 'Add or import a route to begin'}
              </div>
            )}
          </div>
        ) : (
          <div className="flex-1 min-h-0 overflow-y-auto p-3 select-text">
            {hits.length === 0 ? (
              <div className="h-full flex items-center justify-center text-xs text-[var(--text-muted)]">
                {isZh
                  ? `暂无请求记录。启动后访问 http://127.0.0.1:${port}/api/users/1 测试`
                  : `No requests yet. Start the server and hit http://127.0.0.1:${port}/api/users/1`}
              </div>
            ) : (
              <div className="space-y-1">
                <div className="flex justify-end mb-1">
                  <button
                    type="button"
                    onClick={() => setHits([])}
                    className="text-[11px] text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                  >
                    {isZh ? '清空日志' : 'Clear Logs'}
                  </button>
                </div>
                {hits.map((h) => (
                  <div
                    key={h.id}
                    className="px-3 py-1.5 rounded-[6px] border flex items-center justify-between gap-3 text-[11.5px] font-mono-code"
                    style={{ borderColor: 'var(--border-hairline)' }}
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="font-semibold text-[var(--text-primary)]">{h.method}</span>
                      <span className="truncate text-[var(--text-secondary)]">{h.path}</span>
                      {h.matchedRouteName && (
                        <span className="text-[10.5px] px-1.5 py-0.5 rounded bg-[var(--surface-subtle)] text-[var(--text-muted)] font-sans">
                          {h.matchedRouteName}
                        </span>
                      )}
                    </div>
                    <div className="flex items-center gap-2.5 shrink-0">
                      <span
                        className={
                          h.status < 400 ? 'text-emerald-500 font-semibold' : 'text-rose-500 font-semibold'
                        }
                      >
                        {h.status}
                      </span>
                      <span className="text-[var(--text-muted)]">{h.durationMs}ms</span>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  ArrowDown,
  ArrowUp,
  CheckCircle2,
  GitBranch,
  Loader2,
  Play,
  Plus,
  Square,
  Trash2,
  X,
  XCircle,
} from 'lucide-react';
import type { ApiResponse, EnvConfig, ProxyMode, TreeNode } from '../types';
import { evaluateAssertions } from '../utils/assertions';
import { formatDuration } from '../utils/format';
import { useI18n } from '../utils/i18n';

interface FlowExtractRule {
  id: string;
  varName: string;
  source: 'json' | 'header';
  path: string;
}

interface FlowStepConfig {
  id: string;
  requestId: string;
  enabled: boolean;
  extracts: FlowExtractRule[];
}

interface FlowStepResult {
  stepId: string;
  iteration: number;
  requestName: string;
  method: string;
  status: 'running' | 'passed' | 'failed';
  httpStatus?: number;
  durationMs?: number;
  extracted: Record<string, string>;
  assertionSummary?: string;
  error?: string;
}

interface FlowRunnerModalProps {
  open: boolean;
  nodes: TreeNode[];
  activeEnv: EnvConfig;
  proxyMode: ProxyMode;
  customProxyUrl: string;
  noProxy: string;
  timeoutMs: number;
  connectTimeoutMs: number;
  verifySsl: boolean;
  followRedirects: boolean;
  onClose: () => void;
}

const STORAGE_KEY = 'wepost_test_flow_steps_v1';

function resolveVars(input: string, vars: Record<string, string>): string {
  return input.replace(/\{\{\s*([^}]+?)\s*\}\}/g, (match, key) => {
    const k = String(key).trim();
    return Object.prototype.hasOwnProperty.call(vars, k) ? vars[k] : match;
  });
}

function getByJsonPath(obj: unknown, path: string): unknown {
  const clean = path.trim().replace(/^\$\.?/, '');
  if (!clean) return obj;
  const parts = clean.replace(/\[(\d+)\]/g, '.$1').split('.').filter(Boolean);
  let cur: unknown = obj;
  for (const part of parts) {
    if (cur == null || typeof cur !== 'object') return undefined;
    cur = (cur as Record<string, unknown>)[part];
  }
  return cur;
}

export function FlowRunnerModal({
  open,
  nodes,
  activeEnv,
  proxyMode,
  customProxyUrl,
  noProxy,
  timeoutMs,
  connectTimeoutMs,
  verifySsl,
  followRedirects,
  onClose,
}: FlowRunnerModalProps) {
  const { lang } = useI18n();
  const isZh = lang === 'zh';

  const httpRequests = useMemo(
    () =>
      nodes.filter(
        (n) =>
          n.type === 'request' &&
          (n.method || 'GET') !== 'WS' &&
          (n.method || 'GET') !== 'GRPC' &&
          (n.method || 'GET') !== 'PLUGIN'
      ),
    [nodes]
  );

  const reqMap = useMemo(() => new Map(httpRequests.map((r) => [r.id, r])), [httpRequests]);

  const [steps, setSteps] = useState<FlowStepConfig[]>(() => {
    try {
      const raw = localStorage.getItem(STORAGE_KEY);
      if (raw) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed)) return parsed;
      }
    } catch {
      // ignore
    }
    return [];
  });

  const [selectedStepId, setSelectedStepId] = useState<string>('');
  const [addReqId, setAddReqId] = useState<string>('');
  const [iterations, setIterations] = useState<number>(1);
  const [delayMs, setDelayMs] = useState<number>(0);
  const [stopOnError, setStopOnError] = useState<boolean>(true);
  const [running, setRunning] = useState<boolean>(false);
  const [results, setResults] = useState<FlowStepResult[]>([]);
  const [runtimeVars, setRuntimeVars] = useState<Record<string, string>>({});
  const abortRef = useRef<boolean>(false);

  useEffect(() => {
    if (!addReqId && httpRequests.length > 0) {
      setAddReqId(httpRequests[0].id);
    }
  }, [addReqId, httpRequests]);

  useEffect(() => {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(steps));
    } catch {
      // ignore
    }
  }, [steps]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !running) onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, running, onClose]);

  if (!open) return null;

  const validSteps = steps.filter((s) => reqMap.has(s.requestId));
  const selectedStep = validSteps.find((s) => s.id === selectedStepId) ?? validSteps[0] ?? null;

  const handleAddStep = () => {
    const targetId = addReqId || httpRequests[0]?.id;
    if (!targetId) return;
    const next: FlowStepConfig = {
      id: `step_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
      requestId: targetId,
      enabled: true,
      extracts: [],
    };
    setSteps((prev) => [...prev, next]);
    setSelectedStepId(next.id);
  };

  const handleMove = (idx: number, dir: -1 | 1) => {
    setSteps((prev) => {
      const next = [...prev];
      const swap = idx + dir;
      if (swap < 0 || swap >= next.length) return prev;
      [next[idx], next[swap]] = [next[swap], next[idx]];
      return next;
    });
  };

  const handleAddExtract = (stepId: string) => {
    setSteps((prev) =>
      prev.map((s) =>
        s.id === stepId
          ? {
              ...s,
              extracts: [
                ...s.extracts,
                {
                  id: `ex_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`,
                  varName: 'token',
                  source: 'json',
                  path: 'data.token',
                },
              ],
            }
          : s
      )
    );
  };

  const handleRunFlow = async () => {
    const activeSteps = validSteps.filter((s) => s.enabled);
    if (activeSteps.length === 0) return;

    abortRef.current = false;
    setRunning(true);
    setResults([]);
    const loopCount = Math.max(1, Math.min(50, iterations));
    const vars: Record<string, string> = { ...(activeEnv.vars || {}) };
    setRuntimeVars({ ...vars });

    outer: for (let iter = 1; iter <= loopCount; iter++) {
      for (let i = 0; i < activeSteps.length; i++) {
        if (abortRef.current) break outer;
        const step = activeSteps[i];
        const req = reqMap.get(step.requestId);
        if (!req) continue;

        const runningEntry: FlowStepResult = {
          stepId: `${step.id}_${iter}`,
          iteration: iter,
          requestName: req.name,
          method: req.method || 'GET',
          status: 'running',
          extracted: {},
        };
        setResults((prev) => [...prev, runningEntry]);

        try {
          const baseUrl = resolveVars(req.url || '', vars).trim();
          const urlObj = new URL(baseUrl.includes('://') ? baseUrl : `http://${baseUrl}`);
          for (const p of req.params || []) {
            if (p.enabled && p.key.trim()) {
              urlObj.searchParams.append(resolveVars(p.key, vars), resolveVars(p.value, vars));
            }
          }

          const headersObj: Record<string, string> = {};
          for (const h of req.headers || []) {
            if (h.enabled && h.key.trim()) {
              headersObj[resolveVars(h.key, vars)] = resolveVars(h.value, vars);
            }
          }

          let body: string | null = null;
          if (req.bodyType === 'json' || req.bodyType === 'text') {
            body = resolveVars(req.body || '', vars);
            if (req.bodyType === 'json' && !Object.keys(headersObj).some((k) => k.toLowerCase() === 'content-type')) {
              headersObj['Content-Type'] = 'application/json';
            }
          } else if (req.bodyType === 'graphql') {
            let parsedVars: unknown = undefined;
            if (req.graphqlVariables?.trim()) {
              try {
                parsedVars = JSON.parse(resolveVars(req.graphqlVariables, vars));
              } catch {
                // ignore
              }
            }
            body = JSON.stringify({
              query: resolveVars(req.graphqlQuery || '', vars),
              variables: parsedVars,
            });
            headersObj['Content-Type'] = 'application/json';
          }

          const res = await invoke<ApiResponse>('send_http_request', {
            payload: {
              requestId: `flow_${Date.now()}_${i}`,
              method: req.method || 'GET',
              url: urlObj.toString(),
              headers: headersObj,
              body,
              multipart: null,
              timeoutMs,
              connectTimeoutMs,
              proxyMode,
              proxyUrl: proxyMode === 'custom' ? customProxyUrl : null,
              noProxy,
              verifySsl,
              followRedirects,
              clientCertPath: null,
              clientKeyPath: null,
              caCertPath: null,
              mtlsHostPattern: null,
            },
          });

          // Extract variables for subsequent steps
          const extracted: Record<string, string> = {};
          let parsedJson: unknown = null;
          let jsonTried = false;

          for (const ex of step.extracts) {
            const vName = ex.varName.trim();
            const exPath = ex.path.trim();
            if (!vName || !exPath) continue;
            if (ex.source === 'header') {
              const found = res.headers.find(([k]) => k.toLowerCase() === exPath.toLowerCase());
              if (found) {
                extracted[vName] = found[1];
                vars[vName] = found[1];
              }
            } else {
              if (!jsonTried) {
                jsonTried = true;
                try {
                  parsedJson = JSON.parse(res.body);
                } catch {
                  parsedJson = null;
                }
              }
              if (parsedJson !== null) {
                const val = getByJsonPath(parsedJson, exPath);
                if (val !== undefined && val !== null) {
                  const strVal = typeof val === 'string' ? val : JSON.stringify(val);
                  extracted[vName] = strVal;
                  vars[vName] = strVal;
                }
              }
            }
          }
          setRuntimeVars({ ...vars });

          const assertions = req.assertions || [];
          const evalRes =
            assertions.length > 0
              ? evaluateAssertions(assertions, res, { ...activeEnv, vars })
              : [];
          const failedAssertions = evalRes.filter((a) => !a.passed);
          const ok = res.status >= 200 && res.status < 400 && failedAssertions.length === 0;

          setResults((prev) =>
            prev.map((item) =>
              item.stepId === runningEntry.stepId
                ? {
                    ...item,
                    status: ok ? 'passed' : 'failed',
                    httpStatus: res.status,
                    durationMs: res.duration_ms,
                    extracted,
                    assertionSummary:
                      evalRes.length > 0
                        ? `${evalRes.length - failedAssertions.length}/${evalRes.length} assertions`
                        : undefined,
                    error:
                      failedAssertions.length > 0
                        ? failedAssertions.map((a) => a.error || a.name).join('; ')
                        : res.status >= 400
                        ? `HTTP ${res.status}`
                        : undefined,
                  }
                : item
            )
          );

          if (!ok && stopOnError) break outer;
        } catch (err) {
          setResults((prev) =>
            prev.map((item) =>
              item.stepId === runningEntry.stepId
                ? { ...item, status: 'failed', error: String(err) }
                : item
            )
          );
          if (stopOnError) break outer;
        }

        if (delayMs > 0 && !abortRef.current) {
          await new Promise((r) => setTimeout(r, Math.min(delayMs, 10000)));
        }
      }
    }

    setRunning(false);
  };

  const passedCount = results.filter((r) => r.status === 'passed').length;
  const failedCount = results.filter((r) => r.status === 'failed').length;

  return (
    <div
      className="animate-wepost-backdrop fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/30 backdrop-blur-[2px] select-none"
      onClick={() => !running && onClose()}
    >
      <div
        className="animate-wepost-modal w-full max-w-[940px] h-[620px] max-h-[88vh] rounded-[12px] border flex flex-col overflow-hidden"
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
          <div className="flex items-center gap-2">
            <GitBranch size={15} className="text-[var(--text-primary)]" />
            <span className="text-[13px] font-semibold text-[var(--text-primary)]">
              {isZh ? '多接口场景编排（Test Flow）' : 'Test Flow Orchestration'}
            </span>
          </div>

          <div className="flex items-center gap-2 text-[11.5px]">
            <label className="flex items-center gap-1 text-[var(--text-muted)]">
              <span>{isZh ? '循环' : 'Loops'}</span>
              <input
                type="number"
                min={1}
                max={50}
                disabled={running}
                value={iterations}
                onChange={(e) => setIterations(Math.max(1, Number(e.target.value) || 1))}
                className="w-12 h-6 px-1.5 rounded border text-center font-mono-code bg-transparent text-[var(--text-primary)]"
                style={{ borderColor: 'var(--border-subtle)' }}
              />
            </label>
            <label className="flex items-center gap-1 text-[var(--text-muted)]">
              <span>{isZh ? '间隔(ms)' : 'Delay'}</span>
              <input
                type="number"
                min={0}
                max={10000}
                disabled={running}
                value={delayMs}
                onChange={(e) => setDelayMs(Math.max(0, Number(e.target.value) || 0))}
                className="w-16 h-6 px-1.5 rounded border text-center font-mono-code bg-transparent text-[var(--text-primary)]"
                style={{ borderColor: 'var(--border-subtle)' }}
              />
            </label>
            <label className="flex items-center gap-1 text-[var(--text-secondary)] cursor-pointer">
              <input
                type="checkbox"
                checked={stopOnError}
                disabled={running}
                onChange={(e) => setStopOnError(e.target.checked)}
                className="accent-[var(--accent)]"
              />
              <span>{isZh ? '遇错中断' : 'Stop on fail'}</span>
            </label>

            {running ? (
              <button
                type="button"
                onClick={() => {
                  abortRef.current = true;
                }}
                className="h-7 px-3 rounded-[6px] text-[11.5px] font-medium bg-rose-500/15 text-rose-500 flex items-center gap-1 cursor-pointer"
              >
                <Square size={11} />
                <span>{isZh ? '停止' : 'Stop'}</span>
              </button>
            ) : (
              <button
                type="button"
                disabled={validSteps.filter((s) => s.enabled).length === 0}
                onClick={handleRunFlow}
                className="h-7 px-3 rounded-[6px] text-[11.5px] font-medium bg-[var(--accent-solid)] text-[var(--accent-solid-fg)] disabled:opacity-40 flex items-center gap-1 cursor-pointer"
              >
                <Play size={11} />
                <span>{isZh ? '运行场景' : 'Run Flow'}</span>
              </button>
            )}

            <button
              type="button"
              disabled={running}
              onClick={onClose}
              className="w-7 h-7 rounded-md flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
            >
              <X size={14} />
            </button>
          </div>
        </div>

        {/* Main Split */}
        <div className="flex-1 min-h-0 flex">
          {/* Left: Step Chain */}
          <div
            className="w-[330px] shrink-0 border-r flex flex-col"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            <div
              className="p-2.5 border-b flex items-center gap-1.5"
              style={{ borderColor: 'var(--border-hairline)' }}
            >
              <select
                value={addReqId}
                onChange={(e) => setAddReqId(e.target.value)}
                className="flex-1 min-w-0 h-7 px-2 rounded-[6px] border text-[11.5px] bg-[var(--surface-bg)] text-[var(--text-primary)]"
                style={{ borderColor: 'var(--border-subtle)' }}
              >
                {httpRequests.map((r) => (
                  <option key={r.id} value={r.id}>
                    [{r.method || 'GET'}] {r.name}
                  </option>
                ))}
              </select>
              <button
                type="button"
                onClick={handleAddStep}
                disabled={httpRequests.length === 0}
                className="h-7 px-2.5 rounded-[6px] border text-[11.5px] text-[var(--text-primary)] hover:bg-[var(--surface-hover)] flex items-center gap-1 cursor-pointer shrink-0"
                style={{ borderColor: 'var(--border-subtle)' }}
              >
                <Plus size={12} />
                <span>{isZh ? '加入步骤' : 'Add'}</span>
              </button>
            </div>

            <div className="flex-1 overflow-y-auto p-2 space-y-1">
              {validSteps.length === 0 ? (
                <div className="h-full flex items-center justify-center text-center px-4 text-xs text-[var(--text-muted)]">
                  {isZh
                    ? '从上方选择接口加入步骤，可配置提取响应变量自动传递给后续步骤（如登录取 token → 调业务接口）'
                    : 'Add HTTP requests above to build a multi-step flow with variable chaining'}
                </div>
              ) : (
                validSteps.map((step, idx) => {
                  const req = reqMap.get(step.requestId)!;
                  const sel = selectedStep?.id === step.id;
                  return (
                    <div
                      key={step.id}
                      onClick={() => setSelectedStepId(step.id)}
                      className={`group px-2.5 py-2 rounded-[7px] cursor-pointer flex items-center justify-between gap-2 ${
                        sel ? 'bg-[var(--surface-subtle)]' : 'hover:bg-[var(--surface-hover)]'
                      }`}
                    >
                      <div className="min-w-0 flex-1 flex items-center gap-2">
                        <span className="text-[10.5px] font-mono-code text-[var(--text-muted)] w-4">
                          {idx + 1}.
                        </span>
                        <input
                          type="checkbox"
                          checked={step.enabled}
                          onClick={(e) => e.stopPropagation()}
                          onChange={(e) =>
                            setSteps((prev) =>
                              prev.map((s) =>
                                s.id === step.id ? { ...s, enabled: e.target.checked } : s
                              )
                            )
                          }
                          className="accent-[var(--accent)]"
                        />
                        <div className="min-w-0 flex-1">
                          <div className="text-[12px] font-medium text-[var(--text-primary)] truncate">
                            {req.name}
                          </div>
                          <div className="text-[10.5px] text-[var(--text-muted)] font-mono-code truncate">
                            {req.method || 'GET'} · {step.extracts.length}{' '}
                            {isZh ? '个提取变量' : 'extracts'}
                          </div>
                        </div>
                      </div>
                      <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100">
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            handleMove(idx, -1);
                          }}
                          className="p-1 text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                        >
                          <ArrowUp size={11} />
                        </button>
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            handleMove(idx, 1);
                          }}
                          className="p-1 text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                        >
                          <ArrowDown size={11} />
                        </button>
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            setSteps((prev) => prev.filter((s) => s.id !== step.id));
                          }}
                          className="p-1 text-[var(--text-muted)] hover:text-rose-500 cursor-pointer"
                        >
                          <Trash2 size={11} />
                        </button>
                      </div>
                    </div>
                  );
                })
              )}
            </div>
          </div>

          {/* Right: Variable Extraction Config + Live Execution Results */}
          <div className="flex-1 min-w-0 flex flex-col overflow-hidden select-text">
            {selectedStep && (
              <div
                className="p-3.5 border-b space-y-2 shrink-0"
                style={{ borderColor: 'var(--border-hairline)' }}
              >
                <div className="flex items-center justify-between">
                  <div className="text-[12px] font-semibold text-[var(--text-primary)]">
                    {isZh ? '变量提取规则：' : 'Extract Variables: '}
                    <span className="font-normal text-[var(--text-secondary)]">
                      {reqMap.get(selectedStep.requestId)?.name}
                    </span>
                  </div>
                  <button
                    type="button"
                    onClick={() => handleAddExtract(selectedStep.id)}
                    className="h-6 px-2 rounded border text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] flex items-center gap-1 cursor-pointer"
                    style={{ borderColor: 'var(--border-subtle)' }}
                  >
                    <Plus size={11} />
                    <span>{isZh ? '添加提取' : 'Add Extract'}</span>
                  </button>
                </div>

                {selectedStep.extracts.length === 0 ? (
                  <p className="text-[11px] text-[var(--text-muted)]">
                    {isZh
                      ? '可选：从当前步骤的 JSON 响应体或响应头提取值，后续步骤可直接用 {{变量名}} 引用。'
                      : 'Optional: extract JSONPath or Header values to pass as {{varName}} to subsequent steps.'}
                  </p>
                ) : (
                  <div className="space-y-1.5 max-h-[120px] overflow-y-auto">
                    {selectedStep.extracts.map((ex) => (
                      <div key={ex.id} className="flex items-center gap-1.5 text-[11.5px]">
                        <input
                          placeholder={isZh ? '变量名 (如 token)' : 'varName'}
                          value={ex.varName}
                          onChange={(e) =>
                            setSteps((prev) =>
                              prev.map((s) =>
                                s.id === selectedStep.id
                                  ? {
                                      ...s,
                                      extracts: s.extracts.map((x) =>
                                        x.id === ex.id ? { ...x, varName: e.target.value } : x
                                      ),
                                    }
                                  : s
                              )
                            )
                          }
                          className="w-32 h-7 px-2 rounded border font-mono-code bg-transparent text-[var(--text-primary)]"
                          style={{ borderColor: 'var(--border-subtle)' }}
                        />
                        <select
                          value={ex.source}
                          onChange={(e) =>
                            setSteps((prev) =>
                              prev.map((s) =>
                                s.id === selectedStep.id
                                  ? {
                                      ...s,
                                      extracts: s.extracts.map((x) =>
                                        x.id === ex.id
                                          ? { ...x, source: e.target.value as 'json' | 'header' }
                                          : x
                                      ),
                                    }
                                  : s
                              )
                            )
                          }
                          className="h-7 px-1.5 rounded border bg-[var(--surface-bg)] text-[var(--text-primary)]"
                          style={{ borderColor: 'var(--border-subtle)' }}
                        >
                          <option value="json">JSON Path</option>
                          <option value="header">Header</option>
                        </select>
                        <input
                          placeholder={ex.source === 'json' ? 'data.token' : 'X-Auth-Token'}
                          value={ex.path}
                          onChange={(e) =>
                            setSteps((prev) =>
                              prev.map((s) =>
                                s.id === selectedStep.id
                                  ? {
                                      ...s,
                                      extracts: s.extracts.map((x) =>
                                        x.id === ex.id ? { ...x, path: e.target.value } : x
                                      ),
                                    }
                                  : s
                              )
                            )
                          }
                          className="flex-1 h-7 px-2 rounded border font-mono-code bg-transparent text-[var(--text-primary)]"
                          style={{ borderColor: 'var(--border-subtle)' }}
                        />
                        <button
                          type="button"
                          onClick={() =>
                            setSteps((prev) =>
                              prev.map((s) =>
                                s.id === selectedStep.id
                                  ? { ...s, extracts: s.extracts.filter((x) => x.id !== ex.id) }
                                  : s
                              )
                            )
                          }
                          className="p-1 text-[var(--text-muted)] hover:text-rose-500 cursor-pointer"
                        >
                          <Trash2 size={12} />
                        </button>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {/* Execution Timeline */}
            <div className="flex-1 min-h-0 overflow-y-auto p-3.5 space-y-2">
              <div className="flex items-center justify-between text-[11.5px]">
                <span className="font-semibold text-[var(--text-primary)]">
                  {isZh ? '执行结果' : 'Execution Results'}
                </span>
                {results.length > 0 && (
                  <span className="text-[var(--text-muted)]">
                    <span className="text-emerald-500 font-medium">{passedCount} passed</span> ·{' '}
                    <span className={failedCount > 0 ? 'text-rose-500 font-medium' : ''}>
                      {failedCount} failed
                    </span>
                  </span>
                )}
              </div>

              {results.length === 0 ? (
                <div className="py-12 text-center text-xs text-[var(--text-muted)]">
                  {isZh ? '点击右上角「运行场景」开始串行执行' : 'Click "Run Flow" to execute steps sequentially'}
                </div>
              ) : (
                <div className="space-y-1.5">
                  {results.map((r) => (
                    <div
                      key={r.stepId}
                      className="p-2.5 rounded-[8px] border space-y-1"
                      style={{ borderColor: 'var(--border-hairline)' }}
                    >
                      <div className="flex items-center justify-between gap-2 text-[12px]">
                        <div className="flex items-center gap-2 min-w-0">
                          {r.status === 'running' ? (
                            <Loader2 size={13} className="animate-spin text-[var(--text-muted)] shrink-0" />
                          ) : r.status === 'passed' ? (
                            <CheckCircle2 size={13} className="text-emerald-500 shrink-0" />
                          ) : (
                            <XCircle size={13} className="text-rose-500 shrink-0" />
                          )}
                          <span className="font-mono-code text-[10.5px] text-[var(--text-muted)]">
                            #{r.iteration} {r.method}
                          </span>
                          <span className="font-medium text-[var(--text-primary)] truncate">
                            {r.requestName}
                          </span>
                        </div>
                        <div className="flex items-center gap-2 text-[11px] font-mono-code shrink-0">
                          {r.httpStatus && (
                            <span className={r.httpStatus < 400 ? 'text-emerald-500' : 'text-rose-500'}>
                              {r.httpStatus}
                            </span>
                          )}
                          {r.durationMs != null && (
                            <span className="text-[var(--text-muted)]">{formatDuration(r.durationMs)}</span>
                          )}
                          {r.assertionSummary && (
                            <span className="text-[var(--text-muted)]">{r.assertionSummary}</span>
                          )}
                        </div>
                      </div>
                      {Object.keys(r.extracted).length > 0 && (
                        <div className="flex items-center gap-1.5 flex-wrap pt-0.5">
                          {Object.entries(r.extracted).map(([k, v]) => (
                            <span
                              key={k}
                              className="px-1.5 py-0.5 rounded text-[10.5px] font-mono-code bg-emerald-500/10 text-emerald-600 dark:text-emerald-400 truncate max-w-[260px]"
                            >
                              {k} = {v}
                            </span>
                          ))}
                        </div>
                      )}
                      {r.error && (
                        <div className="text-[11px] text-rose-500 font-mono-code break-all">
                          {r.error}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              )}

              {Object.keys(runtimeVars).length > 0 && results.length > 0 && (
                <div
                  className="mt-3 p-2.5 rounded-[8px] border text-[11px]"
                  style={{ borderColor: 'var(--border-hairline)', backgroundColor: 'var(--surface-subtle)' }}
                >
                  <div className="font-medium text-[var(--text-secondary)] mb-1">
                    {isZh ? '当前会话变量池' : 'Active Runtime Variables'}
                  </div>
                  <div className="flex flex-wrap gap-1.5 font-mono-code text-[10.5px] text-[var(--text-muted)]">
                    {Object.entries(runtimeVars).map(([k, v]) => (
                      <span key={k} className="px-1.5 py-0.5 rounded bg-[var(--surface-bg)] truncate max-w-[220px]">
                        {k}: {v}
                      </span>
                    ))}
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

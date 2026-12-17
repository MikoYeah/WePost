import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  Check,
  ChevronDown,
  Copy,
  FileCode2,
  Loader2,
  Lock,
  LockOpen,
  Play,
  Radio,
  RefreshCw,
  Sparkles,
  Square,
  Upload,
} from 'lucide-react';
import type { EnvConfig, Method, MtlsConfig, ProxyMode, TreeNode } from '../types';
import {
  base64ToUint8,
  buildSampleMessageJson,
  decodeProtobufMessage,
  encodeProtobufMessage,
  GRPC_STATUS_LABELS,
  parseProtoSchema,
  SAMPLE_PROTO,
  uint8ToBase64,
  unwrapGrpcFrame,
  unwrapGrpcFrames,
  wrapGrpcFrame,
} from '../utils/grpcProto';
import { formatBytes, formatDuration, formatHexDump, resolveTemplate, tryPrettyJson } from '../utils/format';
import { useI18n } from '../utils/i18n';
import { CodeEditor } from './CodeEditor';
import { FriendlyErrorBanner } from './FriendlyErrorBanner';
import { KVEditor } from './KVEditor';
import { MethodSelector } from './MethodBadge';

interface GrpcResponsePayload {
  http_status: number;
  grpc_status: number;
  grpc_message: string;
  duration_ms: number;
  headers: [string, string][];
  frame_base64: string;
  frames_base64?: string[];
  size_bytes: number;
  cancelled?: boolean;
}

interface GrpcStreamMessage {
  index: number;
  json: string;
  sizeBytes: number;
  elapsedMs: number;
}

interface GrpcWorkspaceProps {
  node: TreeNode;
  activeEnv: EnvConfig;
  dark: boolean;
  splitHorizontal: boolean;
  defaultWordWrap: boolean;
  timeoutMs: number;
  proxyMode: ProxyMode;
  customProxyUrl: string;
  noProxy: string;
  verifySsl: boolean;
  mtls: MtlsConfig;
  showKvFooterBulk?: boolean;
  onUpdate: (patch: Partial<TreeNode>) => void;
  onNotify?: (msg: string) => void;
}

export function GrpcWorkspace({
  node,
  activeEnv,
  dark,
  splitHorizontal,
  defaultWordWrap,
  timeoutMs,
  proxyMode,
  customProxyUrl,
  noProxy,
  verifySsl,
  mtls,
  showKvFooterBulk = false,
  onUpdate,
  onNotify,
}: GrpcWorkspaceProps) {
  const { t } = useI18n();
  const [reqTab, setReqTab] = useState<'Message' | 'Metadata' | 'Proto'>('Message');
  const [respTab, setRespTab] = useState<'Response' | 'Headers' | 'Hex'>('Response');
  const [loading, setLoading] = useState(false);
  const [reflecting, setReflecting] = useState(false);
  const [methodMenuOpen, setMethodMenuOpen] = useState(false);
  const [reflectedMethods, setReflectedMethods] = useState<string[]>([]);
  const [liveFrames, setLiveFrames] = useState<GrpcStreamMessage[]>([]);
  const [copiedFrameIdx, setCopiedFrameIdx] = useState<number | null>(null);
  const activeReqKeyRef = useRef<string | null>(null);
  const [resp, setResp] = useState<{
    decodedJson: string;
    messages: GrpcStreamMessage[];
    rawHex: string;
    grpcStatus: number;
    grpcMessage: string;
    httpStatus: number;
    durationMs: number;
    sizeBytes: number;
    headers: [string, string][];
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const protoInputRef = useRef<HTMLInputElement | null>(null);
  const methodMenuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!methodMenuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (methodMenuRef.current && !methodMenuRef.current.contains(e.target as Node)) {
        setMethodMenuOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setMethodMenuOpen(false);
    };
    window.addEventListener('mousedown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [methodMenuOpen]);

  const protoText = node.grpcProto ?? SAMPLE_PROTO;
  const schema = useMemo(() => parseProtoSchema(protoText), [protoText]);
  const allRpcs = useMemo(
    () => schema.services.flatMap((s) => s.methods),
    [schema]
  );

  const selectedMethod = node.grpcMethod || allRpcs[0]?.fullMethod || reflectedMethods[0] || '';
  const activeRpc = allRpcs.find((r) => r.fullMethod === selectedMethod) || allRpcs[0];
  const tls = node.grpcTls ?? (node.url?.startsWith('https://') || false);
  const activeOutputTypeRef = useRef<string>(activeRpc?.outputType || '');
  const schemaRef = useRef(schema);
  useEffect(() => {
    activeOutputTypeRef.current = activeRpc?.outputType || '';
    schemaRef.current = schema;
  }, [activeRpc, schema]);

  useEffect(() => {
    let mounted = true;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const u = await listen<{
          requestId: string;
          index: number;
          frameBase64: string;
          sizeBytes: number;
          elapsedMs: number;
        }>('wepost:grpc-frame', (event) => {
          const p = event.payload;
          if (!activeReqKeyRef.current || p.requestId !== activeReqKeyRef.current) return;
          const rawBytes = base64ToUint8(p.frameBase64);
          const payloadBytes = unwrapGrpcFrame(rawBytes);
          const decoded =
            payloadBytes.length > 0
              ? decodeProtobufMessage(payloadBytes, activeOutputTypeRef.current, schemaRef.current)
              : {};
          const msg: GrpcStreamMessage = {
            index: p.index,
            json: JSON.stringify(decoded, null, 2),
            sizeBytes: p.sizeBytes,
            elapsedMs: p.elapsedMs,
          };
          setLiveFrames((prev) => [...prev, msg]);
        });
        if (!mounted) u();
        else unlisten = u;
      } catch {
        // Ignore outside Tauri runtime
      }
    })();
    return () => {
      mounted = false;
      unlisten?.();
    };
  }, []);

  const handleStopStream = async () => {
    const key = activeReqKeyRef.current;
    if (!key) return;
    try {
      await invoke('cancel_http_request', { requestId: key });
    } catch {
      // ignore
    }
  };

  const handleLoadProtoFile = (file: File) => {
    const reader = new FileReader();
    reader.onload = () => {
      const content = String(reader.result || '');
      const parsed = parseProtoSchema(content);
      const firstRpc = parsed.services.flatMap((s) => s.methods)[0];
      const patch: Partial<TreeNode> = { grpcProto: content };
      if (firstRpc) {
        patch.grpcMethod = firstRpc.fullMethod;
        patch.body = JSON.stringify(
          buildSampleMessageJson(firstRpc.inputType, parsed),
          null,
          2
        );
      }
      onUpdate(patch);
      onNotify?.(`Loaded ${file.name} (${parsed.services.length} services)`);
    };
    reader.readAsText(file);
  };

  const handleGenerateSample = () => {
    if (!activeRpc) return;
    const sample = buildSampleMessageJson(activeRpc.inputType, schema);
    onUpdate({ body: JSON.stringify(sample, null, 2) });
  };

  const handleReflect = async () => {
    const endpoint = resolveTemplate(node.url || '', activeEnv).trim();
    if (!endpoint) return;
    setReflecting(true);
    setError(null);
    try {
      const methods = await invoke<string[]>('grpc_reflect_list', { endpoint, tls });
      setReflectedMethods(methods);
      if (methods.length > 0 && !node.grpcMethod) {
        onUpdate({ grpcMethod: methods[0] });
      }
      onNotify?.(`Reflected ${methods.length} RPC method(s)`);
    } catch (e) {
      setError(String(e));
    } finally {
      setReflecting(false);
    }
  };

  const handleInvoke = async () => {
    const endpoint = resolveTemplate(node.url || '', activeEnv).trim();
    const fullMethod = resolveTemplate(selectedMethod, activeEnv).trim();
    if (!endpoint || !fullMethod) {
      setError('Endpoint and gRPC Service/Method are required');
      return;
    }

    setLoading(true);
    setError(null);
    setLiveFrames([]);
    const reqKey = `grpc_${node.id}_${Date.now()}`;
    activeReqKeyRef.current = reqKey;
    try {
      let jsonObj: Record<string, unknown> = {};
      const rawBody = resolveTemplate(node.body || '{}', activeEnv).trim();
      if (rawBody) {
        jsonObj = JSON.parse(rawBody) as Record<string, unknown>;
      }

      const inputTypeName = activeRpc?.inputType || '';
      const pbBytes = inputTypeName
        ? encodeProtobufMessage(jsonObj, inputTypeName, schema)
        : new TextEncoder().encode(rawBody);
      const framed = wrapGrpcFrame(pbBytes);
      const frameBase64 = uint8ToBase64(framed);

      const metadata: Record<string, string> = {};
      for (const h of node.headers || []) {
        if (h.enabled && h.key.trim()) {
          metadata[h.key.trim()] = resolveTemplate(h.value, activeEnv);
        }
      }

      const res = await invoke<GrpcResponsePayload>('send_grpc_request', {
        payload: {
          requestId: reqKey,
          endpoint,
          fullMethod,
          tls,
          metadata,
          frameBase64,
          timeoutMs,
          proxyMode,
          proxyUrl: proxyMode === 'custom' ? customProxyUrl : null,
          noProxy,
          verifySsl,
          clientCertPath: mtls.enabled && mtls.certPath.trim() ? mtls.certPath.trim() : null,
          clientKeyPath: mtls.enabled && mtls.keyPath.trim() ? mtls.keyPath.trim() : null,
          caCertPath: mtls.enabled && mtls.caPath?.trim() ? mtls.caPath.trim() : null,
          mtlsHostPattern: mtls.enabled && mtls.hostPattern?.trim() ? mtls.hostPattern.trim() : null,
        },
      });

      const outputTypeName = activeRpc?.outputType || '';
      const rawBytes = base64ToUint8(res.frame_base64);
      const framePayloads =
        res.frames_base64 && res.frames_base64.length > 0
          ? res.frames_base64.map((b64) => unwrapGrpcFrame(base64ToUint8(b64)))
          : unwrapGrpcFrames(rawBytes);

      const decodedObjects = framePayloads.map((pl) =>
        pl.length > 0 ? decodeProtobufMessage(pl, outputTypeName, schema) : {}
      );

      const messages: GrpcStreamMessage[] = decodedObjects.map((obj, idx) => ({
        index: idx,
        json: JSON.stringify(obj, null, 2),
        sizeBytes: framePayloads[idx]?.length || 0,
        elapsedMs: res.duration_ms,
      }));

      const decodedJson =
        decodedObjects.length === 0
          ? '{}'
          : decodedObjects.length === 1
          ? JSON.stringify(decodedObjects[0], null, 2)
          : JSON.stringify(decodedObjects, null, 2);

      setResp({
        decodedJson,
        messages,
        rawHex: formatHexDump('', res.frame_base64),
        grpcStatus: res.grpc_status,
        grpcMessage: res.grpc_message,
        httpStatus: res.http_status,
        durationMs: res.duration_ms,
        sizeBytes: res.size_bytes,
        headers: res.headers,
      });
    } catch (e) {
      setError(String(e));
    } finally {
      activeReqKeyRef.current = null;
      setLoading(false);
    }
  };

  const methodOptions = Array.from(
    new Set([...allRpcs.map((r) => r.fullMethod), ...reflectedMethods])
  );

  return (
    <div className="flex-1 flex flex-col min-h-0">
      {/* Top gRPC Address & Method Bar */}
      <div
        className="px-3 py-2 shrink-0 border-b space-y-2"
        style={{ borderColor: 'var(--border-hairline)' }}
      >
        <div className="flex items-center gap-2">
          <div
            className="flex-1 min-w-0 h-[34px] flex items-center gap-1 px-1 rounded-[6px]"
            style={{
              backgroundColor: 'var(--shell-bg)',
              border: '1px solid var(--border-subtle)',
            }}
          >
            <MethodSelector
              value={(node.method || 'GRPC') as Method}
              onChange={(m) => onUpdate({ method: m })}
            />
            <input
              value={node.url || ''}
              onChange={(e) => onUpdate({ url: e.target.value })}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !loading) void handleInvoke();
              }}
              placeholder="localhost:50051 or grpc.example.com:443"
              spellCheck={false}
              className="flex-1 min-w-0 h-full px-1.5 bg-transparent font-mono-code text-[12.5px] outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
            />
            <button
              type="button"
              onClick={() => onUpdate({ grpcTls: !tls })}
              title={tls ? 'TLS Enabled (https)' : 'Plaintext h2c (http)'}
              className={`h-6 px-2 rounded-[5px] flex items-center gap-1 text-[11px] font-mono-code font-medium transition-colors cursor-pointer shrink-0 ${
                tls
                  ? 'bg-emerald-500/12 text-emerald-700 dark:text-emerald-300'
                  : 'text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
              }`}
            >
              {tls ? <Lock size={11} /> : <LockOpen size={11} />}
              <span>TLS</span>
            </button>
          </div>

          {loading ? (
            <button
              type="button"
              onClick={() => void handleStopStream()}
              className="h-[34px] px-4 rounded-[6px] flex items-center gap-1.5 text-[12px] font-medium bg-rose-500/12 text-rose-600 dark:text-rose-400 hover:bg-rose-500/20 cursor-pointer shrink-0"
            >
              <Square size={11} className="fill-current" />
              <span>{t('grpcStopStream')}</span>
            </button>
          ) : (
            <button
              type="button"
              onClick={() => void handleInvoke()}
              className="h-[34px] px-4 rounded-[6px] flex items-center gap-1.5 text-[12px] font-medium cursor-pointer shrink-0"
              style={{
                backgroundColor: 'var(--accent-solid)',
                color: 'var(--accent-solid-fg)',
              }}
            >
              <Play size={11.5} className="fill-current" />
              <span>{t('grpcInvoke')}</span>
            </button>
          )}
        </div>

        {/* Service/Method Custom Dropdown + .proto Upload + Reflection */}
        <div className="flex items-center gap-2 flex-wrap">
          <div ref={methodMenuRef} className="relative flex-1 min-w-[200px]">
            <div
              className="h-7 px-2 rounded-[5px] border flex items-center gap-1.5 transition-colors"
              style={{
                borderColor: methodMenuOpen ? 'var(--border-focus)' : 'var(--border-subtle)',
                backgroundColor: 'var(--surface-bg)',
              }}
            >
              <FileCode2 size={12} className="text-[var(--text-muted)] shrink-0" />
              <input
                value={selectedMethod}
                onChange={(e) => onUpdate({ grpcMethod: e.target.value })}
                placeholder={t('grpcSelectMethod')}
                spellCheck={false}
                className="flex-1 min-w-0 h-full bg-transparent outline-none font-mono-code text-[11.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
              />
              {methodOptions.length > 0 && (
                <button
                  type="button"
                  onClick={() => setMethodMenuOpen((o) => !o)}
                  className="w-5 h-5 rounded-[4px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer shrink-0"
                >
                  <ChevronDown
                    size={12}
                    className={`transition-transform duration-150 ${
                      methodMenuOpen ? 'rotate-180' : ''
                    }`}
                  />
                </button>
              )}
            </div>

            {methodMenuOpen && methodOptions.length > 0 && (
              <div
                className="animate-wepost-pop absolute left-0 right-0 top-8 max-h-60 overflow-y-auto rounded-[8px] p-1 z-40 border text-xs select-none"
                style={{
                  backgroundColor: 'var(--surface-elevated)',
                  borderColor: 'var(--border-subtle)',
                  boxShadow: 'var(--popover-shadow)',
                }}
              >
                {methodOptions.map((m) => {
                  const rpc = allRpcs.find((r) => r.fullMethod === m);
                  const selected = m === selectedMethod;
                  return (
                    <button
                      key={m}
                      type="button"
                      onClick={() => {
                        const patch: Partial<TreeNode> = { grpcMethod: m };
                        if (rpc && (!node.body || node.body.trim() === '{}' || node.body.trim() === '')) {
                          patch.body = JSON.stringify(
                            buildSampleMessageJson(rpc.inputType, schema),
                            null,
                            2
                          );
                        }
                        onUpdate(patch);
                        setMethodMenuOpen(false);
                      }}
                      className={`w-full px-2.5 py-1.5 rounded-[5px] flex items-center justify-between gap-2 text-left transition-colors cursor-pointer ${
                        selected
                          ? 'text-[var(--text-primary)] font-medium'
                          : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                      }`}
                      style={{
                        backgroundColor: selected ? 'var(--surface-active)' : undefined,
                      }}
                    >
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-1.5">
                          <span className="font-mono-code text-[11.5px] truncate">{m}</span>
                          {rpc?.serverStreaming && (
                            <span className="px-1.5 py-px rounded text-[9.5px] font-medium bg-sky-500/12 text-sky-600 dark:text-sky-400 shrink-0">
                              {t('grpcStreamBadge')}
                            </span>
                          )}
                        </div>
                        {rpc && (
                          <div className="font-mono-code text-[10px] text-[var(--text-muted)] truncate">
                            ({rpc.inputType}) → {rpc.serverStreaming ? 'stream ' : ''}({rpc.outputType})
                          </div>
                        )}
                      </div>
                      {selected && <Check size={12} className="shrink-0" />}
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          <button
            type="button"
            onClick={() => protoInputRef.current?.click()}
            className="h-7 px-2.5 rounded-[5px] border flex items-center gap-1.5 text-[11.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer shrink-0"
            style={{
              borderColor: 'var(--border-subtle)',
              backgroundColor: 'var(--surface-bg)',
            }}
          >
            <Upload size={11.5} />
            <span>{t('grpcLoadProto')}</span>
          </button>
          <input
            ref={protoInputRef}
            type="file"
            accept=".proto,text/plain"
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) {
                handleLoadProtoFile(f);
                e.target.value = '';
              }
            }}
            className="hidden"
          />

          <button
            type="button"
            disabled={reflecting}
            onClick={() => void handleReflect()}
            className="h-7 px-2.5 rounded-[5px] border flex items-center gap-1.5 text-[11.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50 cursor-pointer shrink-0"
            style={{
              borderColor: 'var(--border-subtle)',
              backgroundColor: 'var(--surface-bg)',
            }}
          >
            {reflecting ? <Loader2 size={11.5} className="animate-spin" /> : <RefreshCw size={11.5} />}
            <span>{t('grpcReflect')}</span>
          </button>
        </div>
      </div>

      {/* Split Request / Response Area */}
      <div className={`flex-1 flex min-h-0 ${splitHorizontal ? 'flex-row' : 'flex-col'}`}>
        {/* Left: Request Message / Metadata / Proto */}
        <div
          className={`flex flex-col min-w-0 min-h-0 ${
            splitHorizontal ? 'w-[48%] border-r' : 'h-[48%] border-b'
          }`}
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <div
            className="h-9 px-3 border-b flex items-center justify-between gap-2 shrink-0"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            <div className="flex items-center gap-0.5 h-full">
              {(['Message', 'Metadata', 'Proto'] as const).map((tab) => {
                const active = reqTab === tab;
                return (
                  <button
                    key={tab}
                    type="button"
                    onClick={() => setReqTab(tab)}
                    className={`relative h-full px-2.5 flex items-center gap-1.5 text-[12px] cursor-pointer whitespace-nowrap ${
                      active
                        ? 'text-[var(--text-primary)] font-medium'
                        : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                    }`}
                  >
                    <span>
                      {tab === 'Message'
                        ? t('grpcMessageTab')
                        : tab === 'Metadata'
                        ? t('grpcMetadataTab')
                        : t('grpcProtoTab')}
                    </span>
                    {tab === 'Proto' && allRpcs.length > 0 && (
                      <span
                        className="px-1.5 py-px rounded-full text-[10px] font-mono-code tabular-nums"
                        style={{
                          backgroundColor: 'var(--surface-subtle)',
                          color: 'var(--text-secondary)',
                        }}
                      >
                        {allRpcs.length}
                      </span>
                    )}
                    {active && (
                      <span
                        className="absolute bottom-0 left-2 right-2 h-[1.5px] rounded-full"
                        style={{ backgroundColor: 'var(--text-primary)' }}
                      />
                    )}
                  </button>
                );
              })}
            </div>

            {reqTab === 'Message' && (
              <div className="flex items-center gap-1 shrink-0">
                {activeRpc && (
                  <button
                    type="button"
                    onClick={handleGenerateSample}
                    className="h-6 px-2 rounded-[5px] flex items-center gap-1 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                  >
                    <Sparkles size={11} />
                    <span>{t('grpcSample')}</span>
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => {
                    const { formatted, isJson } = tryPrettyJson(node.body || '');
                    if (isJson) onUpdate({ body: formatted });
                  }}
                  className="h-6 px-2 rounded-[5px] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                >
                  {t('format')}
                </button>
              </div>
            )}
          </div>

          <div className="flex-1 min-h-0 overflow-hidden">
            {reqTab === 'Message' && (
              <CodeEditor
                value={node.body || '{\n  \n}'}
                onChange={(val) => onUpdate({ body: val })}
                language="json"
                dark={dark}
                wordWrap={defaultWordWrap}
                onMetaEnter={() => void handleInvoke()}
              />
            )}
            {reqTab === 'Metadata' && (
              <div className="h-full overflow-y-auto px-3 py-2">
                <KVEditor
                  key={`${node.id}_GrpcMeta`}
                  items={node.headers || []}
                  activeEnv={activeEnv}
                  mode="headers"
                  keyPlaceholder="Metadata key"
                  valuePlaceholder="Value"
                  showFooterBulk={showKvFooterBulk}
                  onNotify={onNotify}
                  onChange={(headers) => onUpdate({ headers })}
                />
              </div>
            )}
            {reqTab === 'Proto' && (
              <CodeEditor
                value={protoText}
                onChange={(val) => onUpdate({ grpcProto: val })}
                language="text"
                dark={dark}
                wordWrap={defaultWordWrap}
                placeholder="Paste .proto schema here..."
              />
            )}
          </div>
        </div>

        {/* Right: Decoded Response / Headers / Hex */}
        <div className="flex-1 flex flex-col min-w-0 min-h-0">
          <div
            className="h-9 px-3 border-b flex items-center justify-between gap-2 shrink-0"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            <div className="flex items-center gap-0.5 h-full">
              {(['Response', 'Headers', 'Hex'] as const).map((tab) => {
                const active = respTab === tab;
                return (
                  <button
                    key={tab}
                    type="button"
                    onClick={() => setRespTab(tab)}
                    className={`relative h-full px-2.5 flex items-center gap-1.5 text-[12px] cursor-pointer whitespace-nowrap ${
                      active
                        ? 'text-[var(--text-primary)] font-medium'
                        : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                    }`}
                  >
                    <span>
                      {tab === 'Response'
                        ? t('grpcResponseTab')
                        : tab === 'Headers'
                        ? t('responseHeadersTab')
                        : 'Hex'}
                    </span>
                    {active && (
                      <span
                        className="absolute bottom-0 left-2 right-2 h-[1.5px] rounded-full"
                        style={{ backgroundColor: 'var(--text-primary)' }}
                      />
                    )}
                  </button>
                );
              })}
            </div>

            {(resp || (loading && liveFrames.length > 0)) && (
              <div className="flex items-center gap-2 font-mono-code text-[11px] tabular-nums shrink-0">
                {loading && liveFrames.length > 0 && (
                  <span className="px-1.5 py-0.5 rounded-[5px] bg-sky-500/12 text-sky-600 dark:text-sky-400 font-medium flex items-center gap-1">
                    <Radio size={10.5} className="animate-pulse" />
                    {t('grpcMessagesCount', { count: liveFrames.length })}
                  </span>
                )}
                {!loading && resp && (
                  <>
                    {resp.messages.length > 1 && (
                      <span
                        className="px-1.5 py-0.5 rounded-[5px] text-[var(--text-secondary)]"
                        style={{ backgroundColor: 'var(--surface-subtle)' }}
                      >
                        {t('grpcMessagesCount', { count: resp.messages.length })}
                      </span>
                    )}
                    <span
                      className={`px-1.5 py-0.5 rounded-[5px] font-semibold ${
                        resp.grpcStatus === 0
                          ? 'bg-emerald-500/12 text-emerald-700 dark:text-emerald-300'
                          : 'bg-rose-500/12 text-rose-700 dark:text-rose-300'
                      }`}
                    >
                      {resp.grpcStatus} {GRPC_STATUS_LABELS[resp.grpcStatus] || 'STATUS'}
                    </span>
                    <span className="text-[var(--text-muted)]">{formatDuration(resp.durationMs)}</span>
                    <span className="text-[var(--text-muted)]">{formatBytes(resp.sizeBytes)}</span>
                    <button
                      type="button"
                      title={resp.messages.length > 1 ? t('grpcCopyAllJson') : t('copy')}
                      onClick={() => {
                        navigator.clipboard.writeText(resp.decodedJson).catch(() => {});
                        setCopied(true);
                        setTimeout(() => setCopied(false), 1200);
                      }}
                      className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                    >
                      {copied ? <Check size={11.5} className="text-emerald-500" /> : <Copy size={11.5} />}
                    </button>
                  </>
                )}
              </div>
            )}
          </div>

          <div className="flex-1 min-h-0 overflow-hidden">
            {error ? (
              <div className="h-full overflow-y-auto p-4">
                <FriendlyErrorBanner error={error} context="grpc" />
              </div>
            ) : loading && liveFrames.length > 0 ? (
              <div className="h-full overflow-y-auto p-3 space-y-2 select-text">
                {liveFrames.map((msg) => (
                  <div
                    key={msg.index}
                    className="rounded-[6px] border px-3 py-2 text-xs"
                    style={{
                      borderColor: 'var(--border-hairline)',
                      backgroundColor: 'var(--surface-bg)',
                    }}
                  >
                    <div className="flex items-center justify-between text-[10.5px] font-mono-code text-[var(--text-muted)] pb-1">
                      <span className="font-semibold text-[var(--text-primary)]">#{msg.index + 1}</span>
                      <span>
                        +{formatDuration(msg.elapsedMs)} · {formatBytes(msg.sizeBytes)}
                      </span>
                    </div>
                    <pre className="font-mono-code text-[11.5px] whitespace-pre-wrap break-words text-[var(--text-primary)] m-0">
                      {msg.json}
                    </pre>
                  </div>
                ))}
              </div>
            ) : loading ? (
              <div className="h-full flex flex-col items-center justify-center gap-2 text-xs text-[var(--text-muted)]">
                <Loader2 size={16} className="animate-spin" />
                <span>{activeRpc?.serverStreaming ? t('grpcStreamingLive') : t('sendingRequest')}</span>
              </div>
            ) : !resp ? (
              <div className="h-full flex flex-col items-center justify-center gap-2 text-xs text-[var(--text-muted)] p-6 text-center">
                <span>{t('grpcEmptyHint')}</span>
                {activeRpc && (
                  <span className="font-mono-code text-[11px] opacity-80">
                    {activeRpc.fullMethod} ({activeRpc.inputType} →{' '}
                    {activeRpc.serverStreaming ? 'stream ' : ''}
                    {activeRpc.outputType})
                  </span>
                )}
              </div>
            ) : respTab === 'Response' ? (
              <div className="h-full flex flex-col min-h-0">
                {resp.grpcMessage && (
                  <div
                    className="px-3 py-1.5 border-b text-[11px] font-mono-code text-amber-600 dark:text-amber-400 shrink-0"
                    style={{ borderColor: 'var(--border-hairline)' }}
                  >
                    grpc-message:{' '}
                    {(() => {
                      try {
                        return decodeURIComponent(resp.grpcMessage);
                      } catch {
                        return resp.grpcMessage;
                      }
                    })()}
                  </div>
                )}
                {resp.messages.length > 1 ? (
                  <div className="flex-1 overflow-y-auto p-3 space-y-2 select-text">
                    {resp.messages.map((msg) => (
                      <div
                        key={msg.index}
                        className="group rounded-[6px] border px-3 py-2 text-xs"
                        style={{
                          borderColor: 'var(--border-hairline)',
                          backgroundColor: 'var(--surface-bg)',
                        }}
                      >
                        <div className="flex items-center justify-between text-[10.5px] font-mono-code text-[var(--text-muted)] pb-1">
                          <span className="flex items-center gap-2">
                            <span className="font-semibold text-[var(--text-primary)]">
                              #{msg.index + 1}
                            </span>
                            <span>{formatBytes(msg.sizeBytes)}</span>
                          </span>
                          <button
                            type="button"
                            onClick={() => {
                              navigator.clipboard.writeText(msg.json).catch(() => {});
                              setCopiedFrameIdx(msg.index);
                              setTimeout(() => setCopiedFrameIdx(null), 1000);
                            }}
                            className="opacity-0 group-hover:opacity-100 w-5 h-5 rounded-[4px] flex items-center justify-center hover:bg-[var(--surface-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                          >
                            {copiedFrameIdx === msg.index ? (
                              <Check size={11} className="text-emerald-500" />
                            ) : (
                              <Copy size={11} />
                            )}
                          </button>
                        </div>
                        <pre className="font-mono-code text-[11.5px] whitespace-pre-wrap break-words text-[var(--text-primary)] m-0">
                          {msg.json}
                        </pre>
                      </div>
                    ))}
                  </div>
                ) : (
                  <div className="flex-1 min-h-0">
                    <CodeEditor
                      value={resp.decodedJson}
                      language="json"
                      readOnly={true}
                      dark={dark}
                      wordWrap={defaultWordWrap}
                    />
                  </div>
                )}
              </div>
            ) : respTab === 'Headers' ? (
              <div className="h-full overflow-y-auto p-3 divide-y font-mono-code text-[11.5px] select-text" style={{ borderColor: 'var(--border-hairline)' }}>
                {resp.headers.map(([k, v], i) => (
                  <div key={`${k}-${i}`} className="py-1.5 grid grid-cols-[minmax(110px,36%)_1fr] gap-3">
                    <span className="text-[var(--text-secondary)] truncate">{k}</span>
                    <span className="text-[var(--text-primary)] break-all">{v}</span>
                  </div>
                ))}
              </div>
            ) : (
              <CodeEditor
                value={resp.rawHex}
                language="text"
                readOnly={true}
                dark={dark}
                wordWrap={false}
              />
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

import { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowDownLeft,
  ArrowUpRight,
  Check,
  Copy,
  Plug,
  Search,
  Send,
  Sparkles,
  Trash2,
  Unplug,
} from 'lucide-react';
import type { EnvConfig, Method, TreeNode, WsMessage } from '../types';
import { resolveTemplate, tryPrettyJson } from '../utils/format';
import { useI18n } from '../utils/i18n';
import { MethodSelector } from './MethodBadge';
import { CodeEditor } from './CodeEditor';

interface WebSocketWorkspaceProps {
  node: TreeNode;
  activeEnv: EnvConfig;
  dark: boolean;
  splitHorizontal: boolean;
  defaultWordWrap: boolean;
  onUpdate: (patch: Partial<TreeNode>) => void;
}

export function WebSocketWorkspace({
  node,
  activeEnv,
  dark,
  splitHorizontal,
  defaultWordWrap,
  onUpdate,
}: WebSocketWorkspaceProps) {
  const { t } = useI18n();
  const [status, setStatus] = useState<'disconnected' | 'connecting' | 'connected'>('disconnected');
  const [messages, setMessages] = useState<WsMessage[]>([]);
  const [draft, setDraft] = useState(node.body || '{\n  "type": "ping"\n}');
  const [filter, setFilter] = useState('');
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const endRef = useRef<HTMLDivElement | null>(null);

  const pushMsg = (direction: WsMessage['direction'], data: string) => {
    setMessages((prev) => [
      ...prev.slice(-299),
      {
        id: `ws_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
        direction,
        data,
        timestamp: Date.now(),
      },
    ]);
  };

  useEffect(() => {
    return () => {
      if (wsRef.current) {
        wsRef.current.close();
        wsRef.current = null;
      }
    };
  }, [node.id]);

  useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [messages.length]);

  const handleConnect = () => {
    const raw = (node.url || '').trim();
    if (!raw) return;
    const resolved = resolveTemplate(raw, activeEnv);
    const wsUrl = resolved.startsWith('http://')
      ? resolved.replace(/^http:\/\//, 'ws://')
      : resolved.startsWith('https://')
      ? resolved.replace(/^https:\/\//, 'wss://')
      : resolved;

    if (wsRef.current) {
      wsRef.current.close();
      wsRef.current = null;
    }

    setStatus('connecting');
    try {
      const ws = new WebSocket(wsUrl);
      wsRef.current = ws;

      ws.onopen = () => {
        setStatus('connected');
        pushMsg('system', `Connected to ${wsUrl}`);
      };
      ws.onmessage = (ev) => {
        const text = typeof ev.data === 'string' ? ev.data : '[Binary frame]';
        pushMsg('received', text);
      };
      ws.onerror = () => {
        pushMsg('system', 'WebSocket connection error');
      };
      ws.onclose = (ev) => {
        setStatus('disconnected');
        pushMsg('system', `Disconnected (code ${ev.code}${ev.reason ? `: ${ev.reason}` : ''})`);
        wsRef.current = null;
      };
    } catch (err) {
      setStatus('disconnected');
      pushMsg('system', `Failed to connect: ${String(err)}`);
    }
  };

  const handleDisconnect = () => {
    if (wsRef.current) {
      wsRef.current.close();
      wsRef.current = null;
    }
    setStatus('disconnected');
  };

  const handleSendMessage = () => {
    if (!wsRef.current || status !== 'connected' || !draft.trim()) return;
    const resolved = resolveTemplate(draft, activeEnv);
    wsRef.current.send(resolved);
    pushMsg('sent', resolved);
  };

  const handleFormatDraft = () => {
    const { formatted, isJson } = tryPrettyJson(draft);
    if (isJson) {
      setDraft(formatted);
      onUpdate({ body: formatted });
    }
  };

  const filteredMessages = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return messages;
    return messages.filter((m) => m.data.toLowerCase().includes(q));
  }, [messages, filter]);

  const formatTime = (ts: number) => {
    const d = new Date(ts);
    return d.toTimeString().slice(0, 8);
  };

  return (
    <div className="flex-1 flex flex-col min-h-0">
      {/* Unified 38px WebSocket URL Bar */}
      <div className="px-3 py-2 shrink-0">
        <div
          className="flex items-center gap-0.5 p-1 rounded-[10px]"
          style={{
            backgroundColor: 'var(--shell-bg)',
            border: '1px solid var(--border-hairline)',
          }}
        >
          <MethodSelector
            value={(node.method || 'WS') as Method}
            onChange={(m) => {
              if (wsRef.current) handleDisconnect();
              onUpdate({ method: m });
            }}
          />

          <input
            value={node.url || ''}
            onChange={(e) => onUpdate({ url: e.target.value })}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                if (status === 'disconnected') handleConnect();
              }
            }}
            placeholder={t('wsUrlPlaceholder')}
            spellCheck={false}
            className="flex-1 min-w-0 h-7 px-1.5 bg-transparent font-mono-code text-[12.5px] outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
          />

          <span className="flex items-center gap-1.5 px-2 text-[11px] text-[var(--text-muted)] shrink-0">
            <span
              className={`w-1.5 h-1.5 rounded-full ${
                status === 'connected'
                  ? 'bg-emerald-500'
                  : status === 'connecting'
                  ? 'bg-amber-400 animate-pulse'
                  : 'bg-[var(--text-muted)] opacity-50'
              }`}
            />
            <span>
              {status === 'connected'
                ? t('wsConnected')
                : status === 'connecting'
                ? t('wsConnecting')
                : t('wsDisconnected')}
            </span>
          </span>

          {status === 'disconnected' ? (
            <button
              type="button"
              onClick={handleConnect}
              className="h-7 px-3 rounded-[7px] flex items-center gap-1.5 text-[11.5px] font-medium cursor-pointer shrink-0"
              style={{
                backgroundColor: 'var(--accent-solid)',
                color: 'var(--accent-solid-fg)',
              }}
            >
              <Plug size={12} />
              <span>{t('wsConnect')}</span>
            </button>
          ) : (
            <button
              type="button"
              onClick={handleDisconnect}
              className="h-7 px-3 rounded-[7px] flex items-center gap-1.5 text-[11.5px] font-medium bg-rose-500/15 text-rose-600 dark:text-rose-400 hover:bg-rose-500/25 cursor-pointer shrink-0"
            >
              <Unplug size={12} />
              <span>{t('wsDisconnect')}</span>
            </button>
          )}
        </div>
      </div>

      {/* Split Composer + Live Message Timeline */}
      <div
        className={`flex-1 flex min-h-0 border-t ${splitHorizontal ? 'flex-row' : 'flex-col'}`}
        style={{ borderColor: 'var(--border-hairline)' }}
      >
        {/* Left: Message Composer */}
        <div
          className={`flex flex-col min-w-0 min-h-0 ${
            splitHorizontal ? 'w-[44%] border-r' : 'h-[40%] border-b'
          }`}
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <div
            className="h-9 px-3.5 border-b flex items-center justify-between text-xs shrink-0"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            <span className="font-medium text-[var(--text-primary)]">{t('wsSendMsg')}</span>
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={handleFormatDraft}
                className="h-6 px-2 rounded-md flex items-center gap-1 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
              >
                <Sparkles size={11.5} />
                <span>{t('format')}</span>
              </button>
              <button
                type="button"
                disabled={status !== 'connected' || !draft.trim()}
                onClick={handleSendMessage}
                className="h-6 px-2.5 rounded-md flex items-center gap-1 text-[11px] font-medium disabled:opacity-40 cursor-pointer"
                style={{
                  backgroundColor: 'var(--accent-solid)',
                  color: 'var(--accent-solid-fg)',
                }}
              >
                <Send size={11} />
                <span>{t('send')}</span>
              </button>
            </div>
          </div>
          <div className="flex-1 min-h-0">
            <CodeEditor
              value={draft}
              onChange={(val) => {
                setDraft(val);
                onUpdate({ body: val });
              }}
              language="json"
              dark={dark}
              wordWrap={defaultWordWrap}
              placeholder={t('wsPlaceholder')}
              onMetaEnter={handleSendMessage}
            />
          </div>
        </div>

        {/* Right: Real-Time Messages */}
        <div className="flex-1 flex flex-col min-w-0 min-h-0">
          <div
            className="h-9 px-3.5 border-b flex items-center justify-between gap-2 text-xs shrink-0"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            <div className="flex items-center gap-2">
              <span className="font-medium text-[var(--text-primary)]">{t('sseStreamTab')}</span>
              <span
                className="px-1.5 py-px rounded-full text-[10px] font-mono-code tabular-nums text-[var(--text-secondary)]"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                {messages.length}
              </span>
            </div>

            <div className="flex items-center gap-1.5">
              <div
                className="flex items-center gap-1 px-2 h-6 rounded-md"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                <Search size={11} className="text-[var(--text-muted)]" />
                <input
                  value={filter}
                  onChange={(e) => setFilter(e.target.value)}
                  placeholder="Filter..."
                  className="bg-transparent outline-none w-28 text-[11px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                />
              </div>
              {messages.length > 0 && (
                <button
                  type="button"
                  onClick={() => setMessages([])}
                  className="w-6 h-6 rounded-md flex items-center justify-center text-[var(--text-muted)] hover:text-rose-500 hover:bg-rose-500/10 cursor-pointer"
                >
                  <Trash2 size={12} />
                </button>
              )}
            </div>
          </div>

          <div className="flex-1 overflow-y-auto p-3 space-y-1.5 select-text">
            {filteredMessages.length === 0 ? (
              <div className="h-full flex items-center justify-center text-xs text-[var(--text-muted)]">
                {t('wsEmptyMessages')}
              </div>
            ) : (
              filteredMessages.map((m) => {
                const { formatted, isJson } = tryPrettyJson(m.data);
                return (
                  <div
                    key={m.id}
                    className="group rounded-xl px-3 py-2 text-xs border"
                    style={{
                      borderColor: 'var(--border-hairline)',
                      backgroundColor:
                        m.direction === 'system'
                          ? 'var(--shell-bg)'
                          : m.direction === 'sent'
                          ? 'var(--surface-subtle)'
                          : 'var(--surface-bg)',
                    }}
                  >
                    <div className="flex items-center justify-between gap-2 pb-1 text-[10.5px] text-[var(--text-muted)]">
                      <span className="flex items-center gap-1 font-medium">
                        {m.direction === 'sent' && (
                          <>
                            <ArrowUpRight size={11.5} className="text-blue-500" />
                            <span className="text-blue-600 dark:text-blue-400">Sent</span>
                          </>
                        )}
                        {m.direction === 'received' && (
                          <>
                            <ArrowDownLeft size={11.5} className="text-emerald-500" />
                            <span className="text-emerald-600 dark:text-emerald-400">Received</span>
                          </>
                        )}
                        {m.direction === 'system' && <span>System</span>}
                      </span>
                      <div className="flex items-center gap-1.5">
                        <span className="font-mono-code tabular-nums">{formatTime(m.timestamp)}</span>
                        <button
                          type="button"
                          onClick={() => {
                            navigator.clipboard.writeText(m.data).catch(() => {});
                            setCopiedId(m.id);
                            setTimeout(() => setCopiedId(null), 1100);
                          }}
                          className="opacity-0 group-hover:opacity-80 hover:!opacity-100 cursor-pointer"
                        >
                          {copiedId === m.id ? (
                            <Check size={11} className="text-emerald-500" />
                          ) : (
                            <Copy size={11} />
                          )}
                        </button>
                      </div>
                    </div>
                    <pre className="font-mono-code text-[11.5px] whitespace-pre-wrap break-words text-[var(--text-primary)] m-0">
                      {isJson ? formatted : m.data}
                    </pre>
                  </div>
                );
              })
            )}
            <div ref={endRef} />
          </div>
        </div>
      </div>
    </div>
  );
}

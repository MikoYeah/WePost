import { useEffect, useRef, useState } from 'react';
import { Check, Plug } from 'lucide-react';
import { HTTP_METHODS, type InstalledPlugin, type Method } from '../types';

const METHOD_STYLES: Record<Method, { text: string; pill: string }> = {
  GET: {
    text: 'text-emerald-600 dark:text-emerald-400',
    pill: 'bg-emerald-500/10 text-emerald-700 dark:text-emerald-300',
  },
  POST: {
    text: 'text-violet-600 dark:text-violet-400',
    pill: 'bg-violet-500/10 text-violet-700 dark:text-violet-300',
  },
  PUT: {
    text: 'text-amber-600 dark:text-amber-400',
    pill: 'bg-amber-500/10 text-amber-700 dark:text-amber-300',
  },
  PATCH: {
    text: 'text-cyan-600 dark:text-cyan-400',
    pill: 'bg-cyan-500/10 text-cyan-700 dark:text-cyan-300',
  },
  DELETE: {
    text: 'text-rose-600 dark:text-rose-400',
    pill: 'bg-rose-500/10 text-rose-700 dark:text-rose-300',
  },
  WS: {
    text: 'text-blue-600 dark:text-blue-400',
    pill: 'bg-blue-500/10 text-blue-700 dark:text-blue-300',
  },
  GRPC: {
    text: 'text-teal-600 dark:text-teal-400',
    pill: 'bg-teal-500/10 text-teal-700 dark:text-teal-300',
  },
  PLUGIN: {
    text: 'text-orange-600 dark:text-orange-400',
    pill: 'bg-orange-500/10 text-orange-700 dark:text-orange-300',
  },
};

export function MethodText({
  method,
  compact = false,
  inline = false,
  pluginLabel,
}: {
  method: Method;
  compact?: boolean;
  inline?: boolean;
  pluginLabel?: string;
}) {
  const label =
    method === 'PLUGIN'
      ? (pluginLabel || 'PLUG').slice(0, compact ? 4 : 8)
      : compact
      ? method === 'DELETE'
        ? 'DEL'
        : method === 'PATCH'
        ? 'PAT'
        : method
      : method;
  if (inline) {
    return (
      <span
        className={`font-semibold tracking-[0.01em] shrink-0 text-[10.5px] ${METHOD_STYLES[method].text}`}
      >
        {label}
      </span>
    );
  }
  return (
    <span
      className={`shrink-0 ${
        compact
          ? 'text-[10.5px] font-semibold tracking-[0.01em] w-[32px] text-left mr-1.5'
          : 'font-mono-code text-[10.5px] font-semibold tracking-tight w-11'
      } ${METHOD_STYLES[method].text}`}
    >
      {label}
    </span>
  );
}

export function MethodSelector({
  value,
  pluginProtocol,
  enabledPlugins = [],
  onChange,
  onSelectPluginProtocol,
}: {
  value: Method;
  pluginProtocol?: string;
  enabledPlugins?: InstalledPlugin[];
  onChange: (m: Method) => void;
  onSelectPluginProtocol?: (protocolId: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    window.addEventListener('mousedown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [open]);

  const activePlugin =
    value === 'PLUGIN' && pluginProtocol
      ? enabledPlugins.find((p) => p.manifest.protocolId === pluginProtocol)
      : undefined;

  const displayLabel =
    value === 'PLUGIN'
      ? activePlugin?.manifest.protocolBadge ||
        activePlugin?.manifest.protocolLabel ||
        pluginProtocol ||
        'PLUGIN'
      : value;

  return (
    <div ref={ref} className="relative shrink-0">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="h-7 px-2.5 rounded-[7px] flex items-center gap-1 text-[12px] font-mono-code font-semibold tracking-tight transition-colors hover:bg-[var(--surface-hover)] cursor-pointer"
      >
        {value === 'PLUGIN' && <Plug size={11} className={METHOD_STYLES.PLUGIN.text} />}
        <span className={METHOD_STYLES[value].text}>{displayLabel}</span>
      </button>

      {open && (
        <div
          className="animate-wepost-pop absolute left-0 top-9 w-44 rounded-xl p-1 z-40"
          style={{
            backgroundColor: 'var(--surface-elevated)',
            boxShadow: 'var(--popover-shadow)',
          }}
        >
          {HTTP_METHODS.map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => {
                onChange(m);
                setOpen(false);
              }}
              className="w-full px-2.5 py-1.5 rounded-lg flex items-center justify-between text-xs font-mono-code font-semibold transition-colors hover:bg-[var(--surface-hover)] cursor-pointer"
            >
              <span className={METHOD_STYLES[m].text}>{m}</span>
              {m === value && <Check size={12} className="text-[var(--text-secondary)]" />}
            </button>
          ))}

          {enabledPlugins.length > 0 && onSelectPluginProtocol && (
            <>
              <div
                className="my-1 h-px mx-1"
                style={{ backgroundColor: 'var(--border-hairline)' }}
              />
              {enabledPlugins.map((p) => {
                const isSelected =
                  value === 'PLUGIN' && pluginProtocol === p.manifest.protocolId;
                return (
                  <button
                    key={p.manifest.id}
                    type="button"
                    onClick={() => {
                      onSelectPluginProtocol(p.manifest.protocolId);
                      setOpen(false);
                    }}
                    className="w-full px-2.5 py-1.5 rounded-lg flex items-center justify-between gap-2 text-xs font-medium transition-colors hover:bg-[var(--surface-hover)] cursor-pointer"
                  >
                    <span className="flex items-center gap-1.5 min-w-0">
                      <Plug size={11} className={`${METHOD_STYLES.PLUGIN.text} shrink-0`} />
                      <span className={`${METHOD_STYLES.PLUGIN.text} truncate`}>
                        {p.manifest.protocolLabel}
                      </span>
                    </span>
                    {isSelected && <Check size={12} className="text-[var(--text-secondary)] shrink-0" />}
                  </button>
                );
              })}
            </>
          )}
        </div>
      )}
    </div>
  );
}

import React, { useMemo, useState } from 'react';
import { ArrowUp, Code2, Save, Square } from 'lucide-react';
import type { EnvConfig, InstalledPlugin, Method } from '../types';
import { type ParsedCurl, parseCurlCommand } from '../utils/curl';
import { useI18n } from '../utils/i18n';
import { MethodSelector } from './MethodBadge';

interface UrlInputProps {
  method: Method;
  pluginProtocol?: string;
  enabledPlugins?: InstalledPlugin[];
  url: string;
  activeEnv: EnvConfig;
  loading: boolean;
  isUnsaved?: boolean;
  onMethodChange: (method: Method) => void;
  onSelectPluginProtocol?: (protocolId: string) => void;
  onUrlChange: (url: string) => void;
  onPasteCurl: (parsed: ParsedCurl) => void;
  onSend: () => void;
  onCancel: () => void;
  onOpenCodeGen?: () => void;
  onSave: () => void;
}

export function UrlInput({
  method,
  pluginProtocol,
  enabledPlugins,
  url,
  activeEnv,
  loading,
  isUnsaved = false,
  onMethodChange,
  onSelectPluginProtocol,
  onUrlChange,
  onPasteCurl,
  onSend,
  onCancel,
  onOpenCodeGen,
  onSave,
}: UrlInputProps) {
  const { t } = useI18n();
  const [focused, setFocused] = useState(false);
  const [hoveredVar, setHoveredVar] = useState<string | null>(null);

  const usedVars = useMemo(() => {
    const matches = Array.from(url.matchAll(/\{\{(\w+)\}\}/g)).map((m) => m[1]);
    return Array.from(new Set(matches));
  }, [url]);

  const segments = useMemo(() => {
    const parts: { text: string; isVar: boolean; key?: string; resolved?: string; missing?: boolean }[] = [];
    const regex = /\{\{(\w+)\}\}/g;
    let lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = regex.exec(url)) !== null) {
      if (match.index > lastIndex) {
        parts.push({ text: url.slice(lastIndex, match.index), isVar: false });
      }
      const key = match[1];
      const hasKey = Object.prototype.hasOwnProperty.call(activeEnv.vars, key);
      parts.push({
        text: match[0],
        isVar: true,
        key,
        resolved: hasKey ? activeEnv.vars[key] : undefined,
        missing: !hasKey,
      });
      lastIndex = regex.lastIndex;
    }
    if (lastIndex < url.length) {
      parts.push({ text: url.slice(lastIndex), isVar: false });
    }
    return parts;
  }, [url, activeEnv]);

  const handleUrlPaste = (e: React.ClipboardEvent<HTMLInputElement>) => {
    const text = e.clipboardData.getData('text').trim();
    if (!/^curl(\s|$)/i.test(text)) return;
    const parsed = parseCurlCommand(text);
    if (!parsed) return;
    e.preventDefault();
    onPasteCurl(parsed);
  };

  return (
    <div
      className="px-3 py-2 shrink-0 border-b"
      style={{ borderColor: 'var(--border-hairline)' }}
    >
      <div className="flex items-center gap-2">
        {/* Clean Bordered URL Input Bar */}
        <div
          className="relative flex-1 min-w-0 h-[34px] flex items-center gap-0.5 px-1 rounded-[6px] transition-colors"
          style={{
            backgroundColor: focused ? 'var(--surface-bg)' : 'var(--shell-bg)',
            border: `1px solid ${focused ? 'var(--border-focus)' : 'var(--border-subtle)'}`,
          }}
        >
          <MethodSelector
            value={method}
            pluginProtocol={pluginProtocol}
            enabledPlugins={enabledPlugins}
            onChange={onMethodChange}
            onSelectPluginProtocol={onSelectPluginProtocol}
          />

          {/* URL field with live {{var}} pill highlight backdrop */}
          <div className="relative flex-1 min-w-0 h-7 flex items-center">
            <div
              aria-hidden="true"
              className="pointer-events-none absolute inset-0 flex items-center px-1.5 font-mono-code text-[12.5px] whitespace-pre overflow-hidden"
            >
              {url ? (
                segments.map((seg, i) =>
                  seg.isVar ? (
                    <span
                      key={i}
                      className="rounded px-0.5 py-px"
                      style={{
                        backgroundColor: seg.missing ? 'var(--var-missing-bg)' : 'var(--var-bg)',
                        color: 'transparent',
                      }}
                    >
                      {seg.text}
                    </span>
                  ) : (
                    <span key={i} className="text-transparent">
                      {seg.text}
                    </span>
                  )
                )
              ) : null}
            </div>

            <input
              data-url-input="true"
              value={url}
              onChange={(e) => onUrlChange(e.target.value)}
              onPaste={handleUrlPaste}
              onFocus={() => setFocused(true)}
              onBlur={() => setFocused(false)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !e.shiftKey) {
                  e.preventDefault();
                  if (!loading) onSend();
                }
              }}
              placeholder={t('urlPlaceholder')}
              spellCheck={false}
              className="relative z-10 w-full h-full px-1.5 bg-transparent font-mono-code text-[12.5px] outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
            />
          </div>

          {/* Quiet icon-only Generate Code + Save buttons */}
          {onOpenCodeGen && (
            <button
              type="button"
              title={t('codeGenTitle')}
              onClick={onOpenCodeGen}
              className="w-7 h-7 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors shrink-0 cursor-pointer"
            >
              <Code2 size={14} />
            </button>
          )}

          <button
            type="button"
            title={`${t('saveBtn')} (⌘S)`}
            onClick={onSave}
            className={`relative w-7 h-7 rounded-[5px] flex items-center justify-center transition-colors shrink-0 cursor-pointer ${
              isUnsaved
                ? 'text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                : 'text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
            }`}
          >
            <Save size={13.5} />
            {isUnsaved && (
              <span
                className="absolute top-1 right-1 w-1.5 h-1.5 rounded-full bg-amber-500 ring-2"
                style={{ '--tw-ring-color': focused ? 'var(--surface-bg)' : 'var(--shell-bg)' } as React.CSSProperties}
              />
            )}
          </button>
        </div>

        {/* Standalone Primary Send / Cancel CTA outside URL bar */}
        {loading ? (
          <button
            type="button"
            onClick={onCancel}
            title={t('cancel')}
            className="h-[34px] px-4 rounded-[6px] flex items-center gap-1.5 text-[12px] font-medium bg-rose-500/15 text-rose-600 dark:text-rose-400 hover:bg-rose-500/25 transition-colors shrink-0 cursor-pointer"
          >
            <Square size={9.5} className="fill-current" />
            <span>{t('cancel')}</span>
          </button>
        ) : (
          <button
            type="button"
            onClick={onSend}
            title={`${t('send')} (⌘↵)`}
            className="h-[34px] pl-4 pr-3.5 rounded-[6px] flex items-center gap-1.5 text-[12px] font-medium transition-all shrink-0 cursor-pointer active:scale-[0.98]"
            style={{
              backgroundColor: 'var(--accent-solid)',
              color: 'var(--accent-solid-fg)',
            }}
          >
            <span>{t('send')}</span>
            <ArrowUp size={12.5} strokeWidth={2.25} />
          </button>
        )}
      </div>

      {/* Live variable resolution chips (only shown when URL contains {{vars}}) */}
      {usedVars.length > 0 && (
        <div className="mt-1.5 px-1.5 flex items-center gap-1.5 flex-wrap">
          {usedVars.map((varKey) => {
            const hasKey = Object.prototype.hasOwnProperty.call(activeEnv.vars, varKey);
            const resolved = activeEnv.vars[varKey];
            return (
              <div
                key={varKey}
                onMouseEnter={() => setHoveredVar(varKey)}
                onMouseLeave={() => setHoveredVar(null)}
                className="relative inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md text-[11px] font-mono-code transition-colors"
                style={{
                  backgroundColor: hasKey ? 'var(--var-bg)' : 'var(--var-missing-bg)',
                  color: hasKey ? 'var(--text-secondary)' : 'var(--var-missing-fg)',
                }}
              >
                <span className="font-medium">{`{{${varKey}}}`}</span>
                <span className="opacity-40">→</span>
                <span className="truncate max-w-[280px] text-[var(--text-primary)]">
                  {hasKey ? resolved || '(empty)' : 'undefined'}
                </span>
                {hoveredVar === varKey && (
                  <div
                    className="animate-wepost-pop absolute left-0 top-6 px-2.5 py-1.5 rounded-lg text-[11px] z-30 whitespace-nowrap"
                    style={{
                      backgroundColor: 'var(--surface-elevated)',
                      boxShadow: 'var(--popover-shadow)',
                    }}
                  >
                    <span className="text-[var(--text-muted)] mr-1.5">{activeEnv.name}:</span>
                    <span className="text-[var(--text-primary)]">
                      {hasKey ? resolved || '(empty string)' : 'Variable not defined in active environment'}
                    </span>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

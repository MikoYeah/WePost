import { useEffect, useMemo, useRef, useState } from 'react';
import { Terminal, X } from 'lucide-react';
import { type ParsedCurl, parseCurlCommand } from '../utils/curl';
import { useI18n } from '../utils/i18n';
import { MethodText } from './MethodBadge';

interface CurlImportModalProps {
  open: boolean;
  onImport: (parsed: ParsedCurl) => void;
  onClose: () => void;
}

export function CurlImportModal({ open, onImport, onClose }: CurlImportModalProps) {
  const { t } = useI18n();
  const [raw, setRaw] = useState('');
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const raf = requestAnimationFrame(() => textareaRef.current?.focus());
    return () => cancelAnimationFrame(raf);
  }, [open]);

  const parsed = useMemo(() => (raw.trim() ? parseCurlCommand(raw) : null), [raw]);

  if (!open) return null;

  const handleSubmit = () => {
    if (!parsed) return;
    onImport(parsed);
    setRaw('');
    onClose();
  };

  const handleInstantClose = (e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    onClose();
  };

  return (
    <div
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          e.preventDefault();
          onClose();
        }
      }}
      className="animate-wepost-backdrop fixed inset-0 bg-black/30 backdrop-blur-[2px] flex items-center justify-center z-50 p-4"
    >
      <div
        className="animate-wepost-modal w-full max-w-[540px] rounded-[10px] overflow-hidden flex flex-col border"
        style={{
          backgroundColor: 'var(--surface-elevated)',
          borderColor: 'var(--border-subtle)',
          boxShadow: 'var(--popover-shadow)',
        }}
      >
        <div
          className="h-11 px-4 border-b flex items-center justify-between"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <div className="flex items-center gap-2 text-[13px] font-semibold text-[var(--text-primary)]">
            <Terminal size={14} className="text-[var(--text-muted)]" />
            <span>{t('importFromCurl')}</span>
          </div>
          <button
            type="button"
            onMouseDown={handleInstantClose}
            onClick={onClose}
            className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <X size={14} />
          </button>
        </div>

        <div className="p-4 space-y-3">
          <textarea
            ref={textareaRef}
            rows={7}
            value={raw}
            onChange={(e) => setRaw(e.target.value)}
            onKeyDown={(e) => {
              if ((e.metaKey || e.ctrlKey) && e.key === 'Enter' && parsed) {
                e.preventDefault();
                handleSubmit();
              }
            }}
            placeholder={`curl -X POST 'https://api.example.com/v1/orders' \\\n  -H 'Content-Type: application/json' \\\n  -d '{"item": "ticket"}'`}
            spellCheck={false}
            className="w-full p-3 rounded-[6px] font-mono-code text-xs leading-relaxed outline-none resize-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
            style={{
              backgroundColor: 'var(--surface-subtle)',
              border: '1px solid var(--border-subtle)',
            }}
          />

          {parsed ? (
            <div
              className="px-3 py-2.5 rounded-[6px] space-y-1 text-xs"
              style={{
                backgroundColor: 'var(--shell-bg)',
                border: '1px solid var(--border-hairline)',
              }}
            >
              <div className="flex items-center gap-2 min-w-0">
                <MethodText method={parsed.method} />
                <span className="font-mono-code text-[var(--text-primary)] truncate">
                  {parsed.url}
                </span>
              </div>
              <div className="flex items-center gap-3 text-[11px] text-[var(--text-muted)]">
                <span>{parsed.headers.length} headers</span>
                <span>{parsed.params.length} params</span>
                <span>{parsed.body ? `${parsed.body.length} chars body` : 'no body'}</span>
              </div>
            </div>
          ) : raw.trim() ? (
            <div className="text-xs text-rose-500 px-0.5">{t('curlInvalid')}</div>
          ) : null}

          <div className="flex items-center justify-end gap-2 pt-1">
            <button
              type="button"
              onMouseDown={handleInstantClose}
              onClick={onClose}
              className="h-7 px-3 rounded-[6px] text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
            >
              {t('cancel')}
            </button>
            <button
              type="button"
              disabled={!parsed}
              onMouseDown={(e) => {
                if (!parsed) return;
                e.preventDefault();
                handleSubmit();
              }}
              onClick={handleSubmit}
              className="h-7 px-3.5 rounded-[6px] text-xs font-medium disabled:opacity-40 transition-opacity cursor-pointer"
              style={{
                backgroundColor: 'var(--accent-solid)',
                color: 'var(--accent-solid-fg)',
              }}
            >
              {t('importRequestBtn')}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

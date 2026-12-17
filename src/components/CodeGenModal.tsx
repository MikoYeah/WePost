import { useEffect, useMemo, useState } from 'react';
import { Check, Code2, Copy, X } from 'lucide-react';
import type { EnvConfig, TreeNode } from '../types';
import {
  CODEGEN_TARGETS,
  type CodeGenTargetId,
  generateCodeSnippet,
} from '../utils/codegen';
import { useI18n } from '../utils/i18n';
import { CodeEditor } from './CodeEditor';

interface CodeGenModalProps {
  open: boolean;
  node: TreeNode | null;
  activeEnv: EnvConfig;
  dark: boolean;
  onClose: () => void;
  onNotify?: (msg: string) => void;
}

const STORAGE_KEY = 'wepost_codegen_target_v1';

function loadSavedTarget(): CodeGenTargetId {
  try {
    const raw = localStorage.getItem(STORAGE_KEY) as CodeGenTargetId | null;
    if (raw && CODEGEN_TARGETS.some((t) => t.id === raw)) return raw;
  } catch {
    // ignore storage errors
  }
  return 'curl';
}

export function CodeGenModal({
  open,
  node,
  activeEnv,
  dark,
  onClose,
  onNotify,
}: CodeGenModalProps) {
  const { t } = useI18n();
  const [targetId, setTargetId] = useState<CodeGenTargetId>(loadSavedTarget);
  const [resolveEnv, setResolveEnv] = useState(true);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  const activeTarget = useMemo(
    () => CODEGEN_TARGETS.find((item) => item.id === targetId) || CODEGEN_TARGETS[0],
    [targetId]
  );

  const snippet = useMemo(() => {
    if (!open || !node) return '';
    return generateCodeSnippet(targetId, node, activeEnv, resolveEnv);
  }, [open, node, targetId, activeEnv, resolveEnv]);

  if (!open || !node) return null;

  const handleSelectTarget = (id: CodeGenTargetId) => {
    setTargetId(id);
    setCopied(false);
    try {
      localStorage.setItem(STORAGE_KEY, id);
    } catch {
      // ignore
    }
  };

  const handleCopy = () => {
    navigator.clipboard.writeText(snippet).catch(() => {});
    setCopied(true);
    onNotify?.(t('codeGenCopied'));
    setTimeout(() => setCopied(false), 1400);
  };

  return (
    <div
      className="animate-wepost-backdrop fixed inset-0 z-50 flex items-center justify-center p-4 select-none"
      style={{ backgroundColor: 'rgba(0, 0, 0, 0.36)', backdropFilter: 'blur(4px)' }}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          e.preventDefault();
          onClose();
        }
      }}
    >
      <div
        className="animate-wepost-modal w-full max-w-[780px] h-[520px] max-h-[84vh] rounded-[10px] border flex flex-col overflow-hidden"
        style={{
          backgroundColor: 'var(--surface-elevated)',
          borderColor: 'var(--border-subtle)',
          boxShadow: 'var(--popover-shadow)',
        }}
        onMouseDown={(e) => e.stopPropagation()}
      >
        {/* Modal Header */}
        <div
          className="h-11 px-4 border-b flex items-center justify-between gap-3 shrink-0"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <div className="flex items-center gap-2 min-w-0">
            <Code2 size={15} className="text-[var(--text-secondary)] shrink-0" />
            <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
              {t('codeGenTitle')}
            </span>
            <span className="text-[11.5px] text-[var(--text-muted)] truncate">
              — {node.name}
            </span>
          </div>

          <button
            type="button"
            onMouseDown={(e) => {
              e.preventDefault();
              onClose();
            }}
            className="w-7 h-7 rounded-[6px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer shrink-0"
          >
            <X size={14} />
          </button>
        </div>

        {/* Body: Left Target Rail + Right Code Preview */}
        <div className="flex-1 flex min-h-0">
          {/* Language / Client Rail */}
          <aside
            className="w-48 shrink-0 border-r overflow-y-auto p-2 space-y-0.5"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--shell-bg)',
            }}
          >
            {CODEGEN_TARGETS.map((item) => {
              const selected = item.id === targetId;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => handleSelectTarget(item.id)}
                  className={`w-full px-2.5 py-1.5 rounded-[6px] flex items-center justify-between gap-2 text-left transition-colors cursor-pointer ${
                    selected
                      ? 'text-[var(--text-primary)] font-medium'
                      : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                  }`}
                  style={{
                    backgroundColor: selected ? 'var(--surface-active)' : undefined,
                  }}
                >
                  <div className="min-w-0">
                    <div className="text-[12px] truncate">{item.label}</div>
                    <div className="text-[10px] text-[var(--text-muted)] truncate">
                      {item.group}
                    </div>
                  </div>
                  <span
                    className="px-1.5 py-0.5 rounded-[4px] font-mono-code text-[9.5px] font-semibold shrink-0"
                    style={{
                      backgroundColor: selected ? 'var(--surface-bg)' : 'var(--surface-subtle)',
                      color: 'var(--text-muted)',
                    }}
                  >
                    {item.badge}
                  </span>
                </button>
              );
            })}
          </aside>

          {/* Code Output Pane */}
          <div className="flex-1 flex flex-col min-w-0 min-h-0">
            <div
              className="h-10 px-3.5 border-b flex items-center justify-between gap-2 shrink-0"
              style={{
                borderColor: 'var(--border-hairline)',
                backgroundColor: 'var(--surface-bg)',
              }}
            >
              <div className="flex items-center gap-2 min-w-0">
                <span className="text-[12px] font-medium text-[var(--text-primary)]">
                  {activeTarget.group} · {activeTarget.label}
                </span>
              </div>

              <div className="flex items-center gap-2 shrink-0">
                <button
                  type="button"
                  onClick={() => setResolveEnv((v) => !v)}
                  className={`h-6 px-2 rounded-[5px] border text-[11px] transition-colors cursor-pointer ${
                    resolveEnv
                      ? 'text-[var(--text-primary)] font-medium'
                      : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                  }`}
                  style={{
                    borderColor: resolveEnv ? 'var(--border-focus)' : 'var(--border-subtle)',
                    backgroundColor: resolveEnv ? 'var(--surface-subtle)' : 'transparent',
                  }}
                >
                  {resolveEnv ? t('codeGenIncludeEnv') : t('codeGenRawTemplate')}
                </button>

                <button
                  type="button"
                  onClick={handleCopy}
                  className="h-6 px-2.5 rounded-[5px] flex items-center gap-1.5 text-[11.5px] font-medium transition-colors cursor-pointer"
                  style={{
                    backgroundColor: 'var(--accent-solid)',
                    color: 'var(--accent-solid-fg)',
                  }}
                >
                  {copied ? <Check size={12} /> : <Copy size={12} />}
                  <span>{copied ? t('copied') : t('codeGenCopy')}</span>
                </button>
              </div>
            </div>

            <div className="flex-1 min-h-0 select-text">
              <CodeEditor
                key={`${targetId}_${resolveEnv ? 'res' : 'raw'}`}
                value={snippet}
                language={activeTarget.editorLang}
                readOnly={true}
                dark={dark}
                wordWrap={true}
              />
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

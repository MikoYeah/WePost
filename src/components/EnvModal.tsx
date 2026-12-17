import { useState } from 'react';
import { List, Plus, Rows3, Trash2, X } from 'lucide-react';
import type { EnvConfig } from '../types';
import { parseBulkEnv, serializeBulkEnv } from '../utils/kvBulk';
import { useI18n } from '../utils/i18n';

interface EnvModalProps {
  open: boolean;
  envs: EnvConfig[];
  activeEnvId: string;
  onChangeEnvs: (envs: EnvConfig[]) => void;
  onSelectActiveEnv: (id: string) => void;
  onClose: () => void;
}

export function EnvModal({
  open,
  envs,
  activeEnvId,
  onChangeEnvs,
  onSelectActiveEnv,
  onClose,
}: EnvModalProps) {
  const { t } = useI18n();
  const [selectedId, setSelectedId] = useState(activeEnvId);
  const [bulkMode, setBulkMode] = useState(false);
  const [bulkText, setBulkText] = useState('');

  if (!open) return null;

  const currentEnv = envs.find((e) => e.id === selectedId) || envs[0];
  const entries = currentEnv ? Object.entries(currentEnv.vars) : [];
  const isProtected = currentEnv?.id === 'env-none';

  const updateCurrentEnv = (updater: (env: EnvConfig) => EnvConfig) => {
    if (!currentEnv) return;
    onChangeEnvs(envs.map((e) => (e.id === currentEnv.id ? updater(e) : e)));
  };

  const handleAddEnv = () => {
    const id = `env_${Date.now()}`;
    const next: EnvConfig = {
      id,
      name: `Environment ${envs.length}`,
      vars: { baseUrl: 'https://api.example.com' },
    };
    onChangeEnvs([...envs, next]);
    setSelectedId(id);
  };

  const handleDeleteEnv = (id: string) => {
    if (id === 'env-none') return;
    const next = envs.filter((e) => e.id !== id);
    onChangeEnvs(next);
    if (selectedId === id && next[0]) setSelectedId(next[0].id);
    if (activeEnvId === id && next[0]) onSelectActiveEnv(next[0].id);
  };

  const handleRenameKey = (oldKey: string, newKey: string) => {
    if (!currentEnv || newKey === oldKey) return;
    updateCurrentEnv((env) => {
      const rebuilt: Record<string, string> = {};
      for (const [k, v] of Object.entries(env.vars)) {
        rebuilt[k === oldKey ? newKey : k] = v;
      }
      return { ...env, vars: rebuilt };
    });
  };

  const handleUpdateValue = (key: string, value: string) => {
    updateCurrentEnv((env) => ({ ...env, vars: { ...env.vars, [key]: value } }));
  };

  const handleDeleteVar = (key: string) => {
    updateCurrentEnv((env) => {
      const nextVars = { ...env.vars };
      delete nextVars[key];
      return { ...env, vars: nextVars };
    });
  };

  const handleAddVar = () => {
    if (!currentEnv) return;
    let idx = Object.keys(currentEnv.vars).length + 1;
    while (Object.prototype.hasOwnProperty.call(currentEnv.vars, `var_${idx}`)) idx++;
    updateCurrentEnv((env) => ({
      ...env,
      vars: { ...env.vars, [`var_${idx}`]: '' },
    }));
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
        className="animate-wepost-modal w-full max-w-[680px] h-[440px] rounded-[10px] overflow-hidden flex flex-col border"
        style={{
          backgroundColor: 'var(--surface-elevated)',
          borderColor: 'var(--border-subtle)',
          boxShadow: 'var(--popover-shadow)',
        }}
      >
        {/* Header */}
        <div
          className="h-11 px-4 border-b flex items-center justify-between shrink-0"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <span className="text-[13px] font-semibold text-[var(--text-primary)]">
            {t('environments')}
          </span>
          <button
            type="button"
            onMouseDown={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onClose();
            }}
            onClick={onClose}
            className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <X size={14} />
          </button>
        </div>

        {/* Body Split */}
        <div className="flex-1 flex min-h-0">
          {/* Env List */}
          <div
            className="w-48 shrink-0 border-r p-2.5 flex flex-col justify-between"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--shell-bg)',
            }}
          >
            <div className="space-y-0.5 overflow-y-auto">
              {envs.map((env) => {
                const isSelected = env.id === currentEnv?.id;
                const isActive = env.id === activeEnvId;
                return (
                  <button
                    key={env.id}
                    type="button"
                    onClick={() => {
                      setSelectedId(env.id);
                      setBulkMode(false);
                    }}
                    className={`w-full h-8 px-2.5 rounded-lg flex items-center justify-between text-xs transition-colors cursor-pointer ${
                      isSelected
                        ? 'text-[var(--text-primary)] font-medium'
                        : 'text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
                    }`}
                    style={{
                      backgroundColor: isSelected ? 'var(--surface-active)' : undefined,
                    }}
                  >
                    <span className="flex items-center gap-2 truncate">
                      <span
                        className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                          isActive
                            ? 'bg-emerald-500'
                            : 'bg-transparent border border-[var(--text-muted)] opacity-40'
                        }`}
                      />
                      <span className="truncate">{env.name}</span>
                    </span>
                  </button>
                );
              })}
            </div>

            <button
              type="button"
              onClick={handleAddEnv}
              className="mt-2 h-8 px-2.5 rounded-lg flex items-center gap-1.5 text-xs font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
            >
              <Plus size={13} />
              <span>{t('newEnvironment')}</span>
            </button>
          </div>

          {/* Variables Editor */}
          {currentEnv && (
            <div className="flex-1 flex flex-col min-w-0 p-4">
              <div className="flex items-center justify-between gap-2 pb-3 mb-3 border-b" style={{ borderColor: 'var(--border-hairline)' }}>
                <input
                  value={currentEnv.name}
                  disabled={isProtected}
                  onChange={(e) =>
                    updateCurrentEnv((env) => ({ ...env, name: e.target.value }))
                  }
                  className="text-sm font-semibold bg-transparent outline-none text-[var(--text-primary)] disabled:opacity-60 flex-1 min-w-0"
                />
                <div className="flex items-center gap-1.5 shrink-0">
                  {!isProtected && (
                    <button
                      type="button"
                      onClick={() => {
                        if (bulkMode) {
                          updateCurrentEnv((env) => ({ ...env, vars: parseBulkEnv(bulkText) }));
                          setBulkMode(false);
                        } else {
                          setBulkText(serializeBulkEnv(currentEnv.vars));
                          setBulkMode(true);
                        }
                      }}
                      className="h-7 px-2.5 rounded-lg text-[11.5px] font-medium flex items-center gap-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                    >
                      {bulkMode ? <List size={12} /> : <Rows3 size={12} />}
                      <span>{bulkMode ? t('apply') : t('bulkEdit')}</span>
                    </button>
                  )}
                  {activeEnvId !== currentEnv.id && (
                    <button
                      type="button"
                      onClick={() => onSelectActiveEnv(currentEnv.id)}
                      className="h-7 px-2.5 rounded-lg text-[11.5px] font-medium transition-colors cursor-pointer"
                      style={{
                        backgroundColor: 'var(--accent-solid)',
                        color: 'var(--accent-solid-fg)',
                      }}
                    >
                      {t('setActive')}
                    </button>
                  )}
                  {!isProtected && (
                    <button
                      type="button"
                      title="Delete Environment"
                      onClick={() => handleDeleteEnv(currentEnv.id)}
                      className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-rose-500 hover:bg-rose-500/10 transition-colors cursor-pointer"
                    >
                      <Trash2 size={13.5} />
                    </button>
                  )}
                </div>
              </div>

              {isProtected ? (
                <div className="flex-1 flex items-center justify-center text-xs text-[var(--text-muted)]">
                  {t('noEnvHint')}
                </div>
              ) : bulkMode ? (
                <div className="flex-1 flex flex-col gap-2 min-h-0">
                  <div className="text-[11px] text-[var(--text-muted)]">{t('envBulkHint')}</div>
                  <textarea
                    autoFocus
                    value={bulkText}
                    onChange={(e) => setBulkText(e.target.value)}
                    spellCheck={false}
                    placeholder={'baseUrl=https://api.example.com\ntoken=wepost_dev_token'}
                    className="flex-1 w-full p-3 rounded-xl font-mono-code text-xs leading-relaxed outline-none resize-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                    style={{
                      backgroundColor: 'var(--surface-subtle)',
                      border: '1px solid var(--border-subtle)',
                    }}
                  />
                </div>
              ) : (
                <div className="flex-1 overflow-y-auto space-y-2 pr-1">
                  {entries.map(([k, v]) => (
                    <div key={`${currentEnv.id}_${k}`} className="flex items-center gap-2 min-w-0">
                      <input
                        defaultValue={k}
                        onBlur={(e) => {
                          const nextKey = e.target.value.trim();
                          if (nextKey && nextKey !== k) handleRenameKey(k, nextKey);
                        }}
                        placeholder="variable_name"
                        spellCheck={false}
                        className="w-[36%] min-w-0 h-8 px-2.5 rounded-lg font-mono-code text-xs outline-none text-[var(--text-primary)]"
                        style={{
                          backgroundColor: 'var(--surface-subtle)',
                          border: '1px solid var(--border-hairline)',
                        }}
                      />
                      <input
                        value={v}
                        onChange={(e) => handleUpdateValue(k, e.target.value)}
                        placeholder="Value"
                        spellCheck={false}
                        className="flex-1 min-w-0 h-8 px-2.5 rounded-lg font-mono-code text-xs outline-none text-[var(--text-primary)]"
                        style={{
                          backgroundColor: 'var(--surface-bg)',
                          border: '1px solid var(--border-subtle)',
                        }}
                      />
                      <button
                        type="button"
                        onClick={() => handleDeleteVar(k)}
                        className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-rose-500 hover:bg-rose-500/10 cursor-pointer shrink-0"
                      >
                        <X size={13} />
                      </button>
                    </div>
                  ))}

                  <button
                    type="button"
                    onClick={handleAddVar}
                    className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                  >
                    <Plus size={12.5} />
                    <span>{t('addVariable')}</span>
                  </button>
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

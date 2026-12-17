import { useMemo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Check, FileUp, Paperclip, Trash2, X } from 'lucide-react';
import type { MultipartField } from '../types';
import { useI18n } from '../utils/i18n';

interface MultipartEditorProps {
  fields: MultipartField[];
  onChange: (fields: MultipartField[]) => void;
}

function isFieldNonEmpty(f: MultipartField): boolean {
  return Boolean(f.key.trim() || f.value.trim() || f.description?.trim() || f.kind === 'file');
}

function makeFieldId(): string {
  return `mp_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
}

export function MultipartEditor({ fields, onChange }: MultipartEditorProps) {
  const { t } = useI18n();
  const [draftId, setDraftId] = useState<string>(makeFieldId);

  const visibleFields = useMemo(() => fields.filter(isFieldNonEmpty), [fields]);
  const enabledCount = visibleFields.filter((f) => f.enabled).length;

  const updateById = (id: string, patch: Partial<MultipartField>) => {
    onChange(fields.map((f) => (f.id === id ? { ...f, ...patch } : f)));
  };

  const pruneIfEmpty = (id: string) => {
    const target = fields.find((f) => f.id === id);
    if (target && !isFieldNonEmpty(target)) {
      onChange(fields.filter((f) => f.id !== id));
    }
  };

  const removeById = (id: string) => {
    onChange(fields.filter((f) => f.id !== id));
  };

  const handleDraftChange = (field: 'key' | 'value' | 'description', val: string) => {
    if (!val) return;
    const promotedId = draftId;
    const nextItem: MultipartField = {
      id: promotedId,
      key: field === 'key' ? val : '',
      value: field === 'value' ? val : '',
      description: field === 'description' ? val : '',
      kind: 'text',
      enabled: true,
    };
    setDraftId(makeFieldId());
    onChange([...visibleFields, nextItem]);
  };

  const handlePickFileForRow = async (id: string | 'draft') => {
    try {
      const picked = await invoke<string | null>('pick_upload_file');
      if (!picked) return;
      if (id === 'draft') {
        const promotedId = draftId;
        setDraftId(makeFieldId());
        onChange([
          ...visibleFields,
          {
            id: promotedId,
            key: 'file',
            value: picked,
            description: '',
            kind: 'file',
            enabled: true,
          },
        ]);
      } else {
        updateById(id, { value: picked, kind: 'file', enabled: true });
      }
    } catch {
      // ignore dialog errors
    }
  };

  return (
    <div className="flex flex-col">
      {/* Pure 4-Column Auto-Expanding Bordered Spreadsheet (Checkbox | Field | Value+Upload | Description) */}
      <div
        className="rounded-[6px] border overflow-hidden"
        style={{
          borderColor: 'var(--border-subtle)',
          backgroundColor: 'var(--surface-bg)',
        }}
      >
        {/* Header */}
        <div
          className="grid grid-cols-[32px_minmax(0,0.9fr)_minmax(0,1.25fr)_minmax(0,0.9fr)] items-center h-[31px] text-[11.5px] font-medium text-[var(--text-secondary)] border-b"
          style={{
            backgroundColor: 'var(--shell-bg)',
            borderColor: 'var(--border-hairline)',
          }}
        >
          <div className="h-full border-r" style={{ borderColor: 'var(--border-hairline)' }} />
          <div
            className="h-full px-2.5 flex items-center border-r truncate"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            {t('fieldPlaceholder')}
          </div>
          <div
            className="h-full px-2.5 flex items-center border-r truncate"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            {t('value')}
          </div>
          <div className="h-full pl-2.5 pr-1.5 flex items-center justify-between gap-1 min-w-0">
            <span className="truncate">{t('descPlaceholder')}</span>
            {visibleFields.length > 0 && (
              <div className="flex items-center gap-1 shrink-0">
                <span className="text-[10px] font-mono-code tabular-nums text-[var(--text-muted)] opacity-75">
                  {enabledCount}/{visibleFields.length}
                </span>
                <button
                  type="button"
                  title={t('clear')}
                  onClick={() => onChange([])}
                  className="w-5 h-5 rounded-[4px] flex items-center justify-center text-[var(--text-muted)] hover:text-rose-500 hover:bg-rose-500/10 transition-colors cursor-pointer"
                >
                  <Trash2 size={11} />
                </button>
              </div>
            )}
          </div>
        </div>

        {/* Data Rows + Auto-Ready Trailing Blank Row */}
        <div className="divide-y" style={{ borderColor: 'var(--border-hairline)' }}>
          {visibleFields.map((field) => {
            const basename = field.value ? field.value.split('/').pop() || field.value : '';
            return (
              <div
                key={field.id}
                className={`group grid grid-cols-[32px_minmax(0,0.9fr)_minmax(0,1.25fr)_minmax(0,0.9fr)] items-center ${
                  !field.enabled ? 'opacity-45' : ''
                }`}
                style={{
                  height: 'var(--kv-row-height, 33px)',
                  borderColor: 'var(--border-hairline)',
                }}
              >
                <div
                  className="h-full flex items-center justify-center border-r"
                  style={{ borderColor: 'var(--border-hairline)' }}
                >
                  <button
                    type="button"
                    onClick={() => updateById(field.id, { enabled: !field.enabled })}
                    className="w-3.5 h-3.5 rounded-[3px] flex items-center justify-center cursor-pointer opacity-85 hover:opacity-100"
                    style={{
                      backgroundColor: field.enabled ? 'var(--accent-solid)' : 'transparent',
                      border: field.enabled ? 'none' : '1.5px solid var(--border-subtle)',
                      color: 'var(--accent-solid-fg)',
                    }}
                  >
                    {field.enabled && <Check size={9} strokeWidth={3} />}
                  </button>
                </div>

                <input
                  value={field.key}
                  onChange={(e) => updateById(field.id, { key: e.target.value })}
                  onBlur={() => pruneIfEmpty(field.id)}
                  spellCheck={false}
                  className="h-full px-2.5 bg-transparent font-mono-code text-[12px] outline-none text-[var(--text-primary)] min-w-0 border-r"
                  style={{ borderColor: 'var(--border-hairline)' }}
                />

                {/* Unified Value cell: inline text OR picked file chip + inline upload trigger */}
                <div
                  className="relative h-full flex items-center min-w-0 border-r"
                  style={{ borderColor: 'var(--border-hairline)' }}
                >
                  {field.kind === 'file' ? (
                    <div className="flex items-center gap-1.5 px-2 w-full min-w-0">
                      <button
                        type="button"
                        onClick={() => void handlePickFileForRow(field.id)}
                        title={field.value || t('chooseFile')}
                        className="h-[23px] px-2 rounded-[4px] flex items-center gap-1.5 text-[11.5px] font-mono-code truncate transition-colors cursor-pointer max-w-[calc(100%-24px)]"
                        style={{
                          backgroundColor: 'var(--surface-subtle)',
                          color: 'var(--text-primary)',
                        }}
                      >
                        <Paperclip size={11} className="shrink-0 text-[var(--text-muted)]" />
                        <span className="truncate">{basename || t('chooseFile')}</span>
                      </button>
                      <button
                        type="button"
                        title={t('clear')}
                        onClick={() => updateById(field.id, { kind: 'text', value: '' })}
                        className="w-4 h-4 rounded-[3px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-active)] cursor-pointer shrink-0"
                      >
                        <X size={10.5} />
                      </button>
                    </div>
                  ) : (
                    <>
                      <input
                        value={field.value}
                        onChange={(e) => updateById(field.id, { value: e.target.value })}
                        onBlur={() => pruneIfEmpty(field.id)}
                        spellCheck={false}
                        className="w-full h-full pl-2.5 pr-8 bg-transparent font-mono-code text-[12px] outline-none text-[var(--text-primary)] min-w-0"
                      />
                      <button
                        type="button"
                        title={t('chooseFile')}
                        onClick={() => void handlePickFileForRow(field.id)}
                        className="absolute right-1.5 w-6 h-6 rounded-[4px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-active)] transition-colors cursor-pointer"
                      >
                        <FileUp size={12.5} />
                      </button>
                    </>
                  )}
                </div>

                <div className="relative h-full flex items-center min-w-0">
                  <input
                    value={field.description || ''}
                    onChange={(e) => updateById(field.id, { description: e.target.value })}
                    onBlur={() => pruneIfEmpty(field.id)}
                    className="w-full h-full pl-2.5 pr-7 bg-transparent text-[12px] outline-none text-[var(--text-secondary)] min-w-0"
                  />
                  <button
                    type="button"
                    onClick={() => removeById(field.id)}
                    title={t('delete')}
                    className="absolute right-1.5 w-5 h-5 rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-70 hover:!opacity-100 hover:bg-[var(--surface-active)] text-[var(--text-secondary)] transition-all cursor-pointer"
                  >
                    <X size={11.5} />
                  </button>
                </div>
              </div>
            );
          })}

          {/* Auto-Ready Trailing Blank Row */}
          <div
            key={draftId}
            className="grid grid-cols-[32px_minmax(0,0.9fr)_minmax(0,1.25fr)_minmax(0,0.9fr)] items-center"
            style={{
              height: 'var(--kv-row-height, 33px)',
              borderColor: 'var(--border-hairline)',
            }}
          >
            <div
              className="h-full flex items-center justify-center border-r"
              style={{ borderColor: 'var(--border-hairline)' }}
            >
              <span
                className="w-3.5 h-3.5 rounded-[3px] opacity-25"
                style={{ border: '1.5px solid var(--border-subtle)' }}
              />
            </div>

            <input
              value=""
              onChange={(e) => handleDraftChange('key', e.target.value)}
              spellCheck={false}
              className="h-full px-2.5 bg-transparent font-mono-code text-[12px] outline-none text-[var(--text-primary)] min-w-0 border-r"
              style={{ borderColor: 'var(--border-hairline)' }}
            />

            <div
              className="relative h-full flex items-center min-w-0 border-r"
              style={{ borderColor: 'var(--border-hairline)' }}
            >
              <input
                value=""
                onChange={(e) => handleDraftChange('value', e.target.value)}
                spellCheck={false}
                className="w-full h-full pl-2.5 pr-8 bg-transparent font-mono-code text-[12px] outline-none text-[var(--text-primary)] min-w-0"
              />
              <button
                type="button"
                title={t('chooseFile')}
                onClick={() => void handlePickFileForRow('draft')}
                className="absolute right-1.5 w-6 h-6 rounded-[4px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-active)] transition-colors cursor-pointer"
              >
                <FileUp size={12.5} />
              </button>
            </div>

            <input
              value=""
              onChange={(e) => handleDraftChange('description', e.target.value)}
              className="w-full h-full px-2.5 bg-transparent text-[12px] outline-none text-[var(--text-secondary)] min-w-0"
            />
          </div>
        </div>
      </div>
    </div>
  );
}

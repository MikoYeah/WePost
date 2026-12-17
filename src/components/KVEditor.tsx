import React, { useMemo, useState } from 'react';
import { Check, List, Rows3, Trash2, X } from 'lucide-react';
import type { EnvConfig, KVItem } from '../types';
import { resolveTemplate } from '../utils/format';
import { parseBulkKV, serializeBulkKV, shouldSmartPaste } from '../utils/kvBulk';
import { useI18n } from '../utils/i18n';

interface KVEditorProps {
  items: KVItem[];
  onChange: (items: KVItem[]) => void;
  activeEnv: EnvConfig;
  mode: 'headers' | 'params';
  keyPlaceholder?: string;
  valuePlaceholder?: string;
  showFooterBulk?: boolean;
  onNotify?: (message: string) => void;
}

function isRowNonEmpty(item: KVItem): boolean {
  return Boolean(item.key.trim() || item.value.trim() || item.description?.trim());
}

function makeDraftId(): string {
  return `kv_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
}

export function KVEditor({
  items,
  onChange,
  activeEnv,
  mode,
  keyPlaceholder = 'Key',
  valuePlaceholder = 'Value',
  showFooterBulk = false,
  onNotify,
}: KVEditorProps) {
  const { t } = useI18n();
  const [bulkMode, setBulkMode] = useState(false);
  const [bulkText, setBulkText] = useState('');
  const [draftId, setDraftId] = useState<string>(makeDraftId);

  const previewCount = useMemo(
    () => (bulkMode ? parseBulkKV(bulkText, mode).length : items.length),
    [bulkMode, bulkText, mode, items.length]
  );

  // Only show meaningful rows + 1 clean trailing editable draft row (prevents zombie empty rows)
  const visibleRows = useMemo(() => items.filter(isRowNonEmpty), [items]);
  const enabledCount = visibleRows.filter((i) => i.enabled).length;

  const enterBulkMode = () => {
    setBulkText(serializeBulkKV(visibleRows, mode));
    setBulkMode(true);
  };

  const exitBulkMode = (apply: boolean) => {
    if (apply) {
      const parsed = parseBulkKV(bulkText, mode);
      onChange(parsed);
      onNotify?.(t('kvUpdatedToast', { count: parsed.length }));
    }
    setBulkMode(false);
  };

  const updateRowById = (id: string, patch: Partial<KVItem>) => {
    const next = items.map((item) => (item.id === id ? { ...item, ...patch } : item));
    onChange(next);
  };

  const pruneIfEmpty = (id: string) => {
    const target = items.find((i) => i.id === id);
    if (target && !isRowNonEmpty(target)) {
      onChange(items.filter((i) => i.id !== id));
    }
  };

  const handleDraftChange = (field: 'key' | 'value' | 'description', val: string) => {
    if (!val) return;
    const promotedId = draftId;
    const newItem: KVItem = {
      id: promotedId,
      key: field === 'key' ? val : '',
      value: field === 'value' ? val : '',
      description: field === 'description' ? val : '',
      enabled: true,
    };
    setDraftId(makeDraftId());
    onChange([...visibleRows, newItem]);
  };

  const removeRowById = (id: string) => {
    onChange(items.filter((i) => i.id !== id));
  };

  const handleClearAll = () => {
    onChange([]);
    onNotify?.(t('kvClearedToast'));
  };

  const handleSmartPaste = (targetId: string | 'draft', e: React.ClipboardEvent<HTMLInputElement>) => {
    const text = e.clipboardData.getData('text');
    if (!shouldSmartPaste(text, mode)) return;

    const parsed = parseBulkKV(text, mode);
    if (parsed.length === 0) return;

    e.preventDefault();
    if (targetId === 'draft') {
      setDraftId(makeDraftId());
      onChange([...visibleRows, ...parsed]);
    } else {
      const idx = visibleRows.findIndex((r) => r.id === targetId);
      if (idx === -1) {
        onChange([...visibleRows, ...parsed]);
      } else {
        onChange([...visibleRows.slice(0, idx + 1), ...parsed, ...visibleRows.slice(idx + 1)]);
      }
    }
    onNotify?.(t('kvPastedToast', { count: parsed.length }));
  };

  if (bulkMode) {
    return (
      <div className="h-full flex flex-col gap-2">
        <div className="flex items-center justify-between gap-2 px-0.5">
          <div className="text-[11px] text-[var(--text-muted)] truncate">
            {mode === 'headers' ? t('bulkHeadersHint') : t('bulkParamsHint')}
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <span
              className="px-1.5 py-0.5 rounded-[4px] text-[10.5px] font-mono-code tabular-nums text-[var(--text-secondary)]"
              style={{ backgroundColor: 'var(--surface-subtle)' }}
            >
              {previewCount} {t('itemsUnit')}
            </span>
            <button
              type="button"
              onClick={() => exitBulkMode(false)}
              className="h-6 px-2 rounded-[5px] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
            >
              {t('cancel')}
            </button>
            <button
              type="button"
              onClick={() => exitBulkMode(true)}
              className="h-6 px-2.5 rounded-[5px] text-[11px] font-medium flex items-center gap-1 cursor-pointer"
              style={{
                backgroundColor: 'var(--accent-solid)',
                color: 'var(--accent-solid-fg)',
              }}
            >
              <List size={11.5} />
              <span>{t('keyValue')}</span>
            </button>
          </div>
        </div>

        <textarea
          autoFocus
          value={bulkText}
          onChange={(e) => setBulkText(e.target.value)}
          spellCheck={false}
          placeholder={
            mode === 'headers'
              ? 'Accept: application/json\nAuthorization: Bearer {{token}}\n// X-Disabled-Header: value'
              : 'page=1\nlimit=20\n// debug=true'
          }
          className="flex-1 min-h-[180px] w-full p-3 rounded-[6px] font-mono-code text-xs leading-relaxed outline-none resize-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
          style={{
            backgroundColor: 'var(--surface-subtle)',
            border: '1px solid var(--border-subtle)',
          }}
        />
      </div>
    );
  }

  return (
    <div className="flex flex-col">
      {/* Pure 4-Column Bordered Spreadsheet (Bulk Edit / Checkbox | Key | Value | Description) — Zero trailing tail */}
      <div
        className="rounded-[6px] border overflow-hidden"
        style={{
          borderColor: 'var(--border-subtle)',
          backgroundColor: 'var(--surface-bg)',
        }}
      >
        {/* Table Header */}
        <div
          className="grid grid-cols-[32px_minmax(0,0.9fr)_minmax(0,1.25fr)_minmax(0,0.9fr)] items-center h-[31px] text-[11.5px] font-medium text-[var(--text-secondary)] border-b"
          style={{
            backgroundColor: 'var(--shell-bg)',
            borderColor: 'var(--border-hairline)',
          }}
        >
          {/* Top-Left Bulk Edit Icon directly to the left of Parameter/Header */}
          <div
            className="h-full flex items-center justify-center border-r"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            <button
              type="button"
              title={t('bulkEdit')}
              onClick={enterBulkMode}
              className="w-6 h-6 rounded-[4px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
            >
              <Rows3 size={12.5} />
            </button>
          </div>

          <div
            className="h-full px-2.5 flex items-center border-r truncate"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            {keyPlaceholder}
          </div>

          <div
            className="h-full px-2.5 flex items-center border-r truncate"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            {valuePlaceholder}
          </div>

          <div className="h-full pl-2.5 pr-1.5 flex items-center justify-between gap-1 min-w-0">
            <span className="truncate">{t('descPlaceholder')}</span>
            {visibleRows.length > 0 && (
              <div className="flex items-center gap-1 shrink-0">
                <span className="text-[10px] font-mono-code tabular-nums text-[var(--text-muted)] opacity-75">
                  {enabledCount}/{visibleRows.length}
                </span>
                <button
                  type="button"
                  title={t('clear')}
                  onClick={handleClearAll}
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
          {visibleRows.map((item) => {
            const hasVar = /\{\{\w+\}\}/.test(item.value);
            const resolved = hasVar ? resolveTemplate(item.value, activeEnv) : '';
            return (
              <div
                key={item.id}
                className={`group grid grid-cols-[32px_minmax(0,0.9fr)_minmax(0,1.25fr)_minmax(0,0.9fr)] items-center ${
                  !item.enabled ? 'opacity-45' : ''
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
                    onClick={() => updateRowById(item.id, { enabled: !item.enabled })}
                    className="w-3.5 h-3.5 rounded-[3px] flex items-center justify-center transition-colors cursor-pointer opacity-85 hover:opacity-100"
                    style={{
                      backgroundColor: item.enabled ? 'var(--accent-solid)' : 'transparent',
                      border: item.enabled ? 'none' : '1.5px solid var(--border-subtle)',
                      color: 'var(--accent-solid-fg)',
                    }}
                  >
                    {item.enabled && <Check size={9} strokeWidth={3} />}
                  </button>
                </div>

                <input
                  value={item.key}
                  spellCheck={false}
                  onPaste={(e) => handleSmartPaste(item.id, e)}
                  onChange={(e) => updateRowById(item.id, { key: e.target.value })}
                  onBlur={() => pruneIfEmpty(item.id)}
                  className="h-full px-2.5 bg-transparent font-mono-code text-[12px] outline-none text-[var(--text-primary)] min-w-0 border-r"
                  style={{ borderColor: 'var(--border-hairline)' }}
                />

                <input
                  value={item.value}
                  spellCheck={false}
                  title={hasVar ? `Resolved: ${resolved}` : item.value || undefined}
                  onChange={(e) => updateRowById(item.id, { value: e.target.value })}
                  onBlur={() => pruneIfEmpty(item.id)}
                  className="w-full h-full px-2.5 bg-transparent font-mono-code text-[12px] outline-none text-[var(--text-primary)] min-w-0 border-r"
                  style={{ borderColor: 'var(--border-hairline)' }}
                />

                <div className="relative h-full flex items-center min-w-0">
                  <input
                    value={item.description || ''}
                    onChange={(e) => updateRowById(item.id, { description: e.target.value })}
                    onBlur={() => pruneIfEmpty(item.id)}
                    className="w-full h-full pl-2.5 pr-7 bg-transparent text-[12px] outline-none text-[var(--text-secondary)] min-w-0"
                  />
                  <button
                    type="button"
                    onClick={() => removeRowById(item.id)}
                    title={t('delete')}
                    className="absolute right-1.5 w-5 h-5 rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-70 hover:!opacity-100 hover:bg-[var(--surface-active)] text-[var(--text-secondary)] transition-all cursor-pointer"
                  >
                    <X size={11.5} />
                  </button>
                </div>
              </div>
            );
          })}

          {/* Auto-Ready Trailing Blank Row — Stable draftId keeps focus & IME seamless on promotion */}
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
              spellCheck={false}
              onPaste={(e) => handleSmartPaste('draft', e)}
              onChange={(e) => handleDraftChange('key', e.target.value)}
              className="h-full px-2.5 bg-transparent font-mono-code text-[12px] outline-none text-[var(--text-primary)] min-w-0 border-r"
              style={{ borderColor: 'var(--border-hairline)' }}
            />

            <input
              value=""
              spellCheck={false}
              onChange={(e) => handleDraftChange('value', e.target.value)}
              className="w-full h-full px-2.5 bg-transparent font-mono-code text-[12px] outline-none text-[var(--text-primary)] min-w-0 border-r"
              style={{ borderColor: 'var(--border-hairline)' }}
            />

            <input
              value=""
              onChange={(e) => handleDraftChange('description', e.target.value)}
              className="w-full h-full px-2.5 bg-transparent text-[12px] outline-none text-[var(--text-secondary)] min-w-0"
            />
          </div>
        </div>
      </div>

      {showFooterBulk && (
        <div className="mt-1.5 flex items-center justify-end">
          <button
            type="button"
            onClick={enterBulkMode}
            className="h-6 px-2 rounded-[5px] flex items-center gap-1.5 text-[11px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
          >
            <Rows3 size={11.5} />
            <span>{t('bulkEdit')}</span>
          </button>
        </div>
      )}
    </div>
  );
}

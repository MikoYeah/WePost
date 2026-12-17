import { useState } from 'react';
import { Check, ChevronDown, Plus, Trash2 } from 'lucide-react';
import type { AssertionOperator, AssertionRule } from '../types';
import { ASSERTION_OPERATORS, operatorNeedsValue } from '../utils/assertions';
import { useI18n } from '../utils/i18n';

interface AssertionEditorProps {
  rules: AssertionRule[];
  onChange: (rules: AssertionRule[]) => void;
}

function makeRule(
  expression = '',
  operator: AssertionOperator = 'eq',
  expected = ''
): AssertionRule {
  return {
    id: `as_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
    expression,
    operator,
    expected,
    enabled: true,
  };
}

export function AssertionEditor({ rules, onChange }: AssertionEditorProps) {
  const { t } = useI18n();
  const [draftId, setDraftId] = useState(
    () => `as_draft_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`
  );

  const updateRule = (id: string, patch: Partial<AssertionRule>) => {
    onChange(rules.map((r) => (r.id === id ? { ...r, ...patch } : r)));
  };

  const removeRule = (id: string) => {
    onChange(rules.filter((r) => r.id !== id));
  };

  const promoteDraft = (patch: Partial<AssertionRule>) => {
    const created: AssertionRule = {
      id: draftId,
      expression: patch.expression ?? '',
      operator: patch.operator ?? 'eq',
      expected: patch.expected ?? '',
      enabled: true,
    };
    onChange([...rules, created]);
    setDraftId(`as_draft_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`);
  };

  const addPreset = (expression: string, operator: AssertionOperator, expected: string) => {
    onChange([...rules, makeRule(expression, operator, expected)]);
  };

  const presets: { label: string; expr: string; op: AssertionOperator; expected: string }[] = [
    { label: t('assertStatus200'), expr: 'res.status', op: 'eq', expected: '200' },
    { label: t('assertFast500'), expr: 'res.time', op: 'lt', expected: '500' },
    { label: t('assertJsonType'), expr: 'res.headers.content-type', op: 'contains', expected: 'json' },
    { label: t('assertFieldDefined'), expr: 'res.body.id', op: 'isDefined', expected: '' },
  ];

  const rows: (AssertionRule & { isDraft?: boolean })[] = [
    ...rules,
    { id: draftId, expression: '', operator: 'eq', expected: '', enabled: false, isDraft: true },
  ];

  return (
    <div className="space-y-2.5">
      {/* Quick Preset Pills */}
      <div className="flex items-center gap-1.5 flex-wrap">
        <span className="text-[11px] text-[var(--text-muted)] mr-0.5">
          {t('assertQuickTemplates')}:
        </span>
        {presets.map((p) => (
          <button
            key={p.label}
            type="button"
            onClick={() => addPreset(p.expr, p.op, p.expected)}
            className="h-6 px-2 rounded-[5px] border flex items-center gap-1 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--surface-bg)',
            }}
          >
            <Plus size={10.5} className="text-[var(--text-muted)]" />
            <span>{p.label}</span>
          </button>
        ))}
      </div>

      {/* Crisp 4-Column Bordered Spreadsheet */}
      <div
        className="rounded-[6px] border overflow-hidden"
        style={{
          borderColor: 'var(--border-hairline)',
          backgroundColor: 'var(--surface-bg)',
        }}
      >
        <div
          className="grid grid-cols-[32px_minmax(0,1.4fr)_110px_minmax(0,1fr)] items-center h-7 border-b text-[11px] font-medium text-[var(--text-muted)] select-none"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--shell-bg)',
          }}
        >
          <div className="h-full border-r" style={{ borderColor: 'var(--border-hairline)' }} />
          <div
            className="h-full px-2.5 flex items-center border-r truncate"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            Expression
          </div>
          <div
            className="h-full px-2 flex items-center border-r truncate"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            Operator
          </div>
          <div className="h-full px-2.5 flex items-center justify-between">
            <span>Expected</span>
            {rules.length > 0 && (
              <span className="font-mono-code text-[10px] tabular-nums">
                {rules.filter((r) => r.enabled).length}/{rules.length}
              </span>
            )}
          </div>
        </div>

        <div className="divide-y" style={{ borderColor: 'var(--border-hairline)' }}>
          {rows.map((row) => {
            const needsVal = operatorNeedsValue(row.operator);
            return (
              <div
                key={row.id}
                className="group grid grid-cols-[32px_minmax(0,1.4fr)_110px_minmax(0,1fr)] items-center h-[33px]"
                style={{ borderColor: 'var(--border-hairline)' }}
              >
                <div
                  className="h-full flex items-center justify-center border-r"
                  style={{ borderColor: 'var(--border-hairline)' }}
                >
                  {!row.isDraft ? (
                    <button
                      type="button"
                      onClick={() => updateRule(row.id, { enabled: !row.enabled })}
                      className="w-3.5 h-3.5 rounded-[3px] flex items-center justify-center border transition-colors cursor-pointer"
                      style={{
                        backgroundColor: row.enabled ? 'var(--accent-solid)' : 'transparent',
                        borderColor: row.enabled ? 'var(--accent-solid)' : 'var(--border-subtle)',
                        color: 'var(--accent-solid-fg)',
                      }}
                    >
                      {row.enabled && <Check size={10} strokeWidth={3} />}
                    </button>
                  ) : (
                    <span
                      className="w-3.5 h-3.5 rounded-[3px] border opacity-35"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    />
                  )}
                </div>

                <div
                  className="h-full border-r flex items-center"
                  style={{ borderColor: 'var(--border-hairline)' }}
                >
                  <input
                    value={row.expression}
                    onChange={(e) => {
                      const val = e.target.value;
                      if (row.isDraft) {
                        if (val.length > 0) promoteDraft({ expression: val });
                      } else {
                        updateRule(row.id, { expression: val });
                      }
                    }}
                    placeholder={row.isDraft ? t('assertExprPlaceholder') : undefined}
                    spellCheck={false}
                    className={`w-full h-full px-2.5 bg-transparent outline-none font-mono-code text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]/60 ${
                      !row.isDraft && !row.enabled ? 'opacity-45' : ''
                    }`}
                  />
                </div>

                <div
                  className="relative h-full border-r flex items-center px-1.5"
                  style={{ borderColor: 'var(--border-hairline)' }}
                >
                  <select
                    value={row.operator}
                    onChange={(e) => {
                      const op = e.target.value as AssertionOperator;
                      if (row.isDraft) {
                        promoteDraft({ operator: op });
                      } else {
                        updateRule(row.id, { operator: op });
                      }
                    }}
                    className={`appearance-none w-full h-6 pl-1.5 pr-5 rounded-[4px] bg-transparent outline-none font-mono-code text-[11.5px] text-[var(--text-primary)] cursor-pointer ${
                      !row.isDraft && !row.enabled ? 'opacity-45' : ''
                    }`}
                  >
                    {ASSERTION_OPERATORS.map((op) => (
                      <option key={op.id} value={op.id}>
                        {op.label}
                      </option>
                    ))}
                  </select>
                  <ChevronDown
                    size={11}
                    className="pointer-events-none absolute right-2 text-[var(--text-muted)]"
                  />
                </div>

                <div className="h-full flex items-center pr-1.5">
                  <input
                    value={needsVal ? row.expected : ''}
                    disabled={!needsVal}
                    onChange={(e) => {
                      const val = e.target.value;
                      if (row.isDraft) {
                        if (val.length > 0) promoteDraft({ expected: val });
                      } else {
                        updateRule(row.id, { expected: val });
                      }
                    }}
                    placeholder={row.isDraft && needsVal ? t('assertValPlaceholder') : undefined}
                    spellCheck={false}
                    className={`flex-1 min-w-0 h-full px-2.5 bg-transparent outline-none font-mono-code text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]/60 disabled:opacity-30 ${
                      !row.isDraft && !row.enabled ? 'opacity-45' : ''
                    }`}
                  />
                  {!row.isDraft && (
                    <button
                      type="button"
                      onClick={() => removeRule(row.id)}
                      className="w-5 h-5 rounded flex items-center justify-center opacity-0 group-hover:opacity-100 text-[var(--text-muted)] hover:text-rose-500 transition-opacity cursor-pointer shrink-0"
                    >
                      <Trash2 size={11.5} />
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </div>

      {rules.length === 0 && (
        <div className="text-[11px] text-[var(--text-muted)]">{t('assertEmptyHint')}</div>
      )}
    </div>
  );
}

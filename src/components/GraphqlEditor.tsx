import { useMemo, useState } from 'react';
import { BookOpen, Loader2, RefreshCw, Search, X } from 'lucide-react';
import {
  buildGraphqlFieldStub,
  type GqlFieldInfo,
  type ParsedGraphqlSchema,
} from '../utils/graphql';
import { useI18n } from '../utils/i18n';
import { CodeEditor } from './CodeEditor';

interface GraphqlEditorProps {
  query: string;
  variables: string;
  dark: boolean;
  wordWrap: boolean;
  schema: ParsedGraphqlSchema | null;
  introspecting: boolean;
  onQueryChange: (q: string) => void;
  onVariablesChange: (v: string) => void;
  onIntrospect: () => void;
  onSend: () => void;
}

export function GraphqlEditor({
  query,
  variables,
  dark,
  wordWrap,
  schema,
  introspecting,
  onQueryChange,
  onVariablesChange,
  onIntrospect,
  onSend,
}: GraphqlEditorProps) {
  const { t } = useI18n();
  const [schemaOpen, setSchemaOpen] = useState(false);
  const [schemaFilter, setSchemaFilter] = useState('');

  const varsValidation = useMemo(() => {
    const raw = variables.trim();
    if (!raw) return null;
    try {
      JSON.parse(raw.replace(/\{\{\w+\}\}/g, '0'));
      return 'valid';
    } catch {
      return 'invalid';
    }
  }, [variables]);

  const filteredSchema = useMemo(() => {
    if (!schema) return null;
    const q = schemaFilter.trim().toLowerCase();
    if (!q) return schema;
    const matchField = (f: GqlFieldInfo) =>
      f.name.toLowerCase().includes(q) || f.returnTypeText.toLowerCase().includes(q);
    return {
      queries: schema.queries.filter(matchField),
      mutations: schema.mutations.filter(matchField),
      types: schema.types.filter(
        (tp) => tp.name.toLowerCase().includes(q) || tp.fields.some(matchField)
      ),
    };
  }, [schema, schemaFilter]);

  const insertStub = (op: 'query' | 'mutation', field: GqlFieldInfo) => {
    if (!schema) return;
    const stub = buildGraphqlFieldStub(op, field, schema);
    onQueryChange(stub);
    if (field.args.length > 0 && !variables.trim()) {
      const sampleVars: Record<string, string> = {};
      for (const a of field.args) sampleVars[a.name] = '';
      onVariablesChange(JSON.stringify(sampleVars, null, 2));
    }
  };

  return (
    <div className="flex-1 flex flex-col min-h-0 overflow-hidden">
      {/* Compact GraphQL Action Bar */}
      <div
        className="h-8 px-3 border-b flex items-center justify-between gap-2 shrink-0"
        style={{
          borderColor: 'var(--border-hairline)',
          backgroundColor: 'var(--shell-bg)',
        }}
      >
        <span className="text-[11px] font-medium text-[var(--text-secondary)]">
          {t('graphqlQuery')}
        </span>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            disabled={introspecting}
            onClick={() => {
              onIntrospect();
              setSchemaOpen(true);
            }}
            className="h-6 px-2 rounded-[5px] border flex items-center gap-1.5 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50 transition-colors cursor-pointer"
            style={{
              borderColor: 'var(--border-subtle)',
              backgroundColor: 'var(--surface-bg)',
            }}
          >
            {introspecting ? (
              <Loader2 size={11} className="animate-spin" />
            ) : (
              <RefreshCw size={11} />
            )}
            <span>{introspecting ? t('graphqlIntrospecting') : t('graphqlIntrospect')}</span>
          </button>

          <button
            type="button"
            onClick={() => setSchemaOpen((o) => !o)}
            className={`h-6 px-2 rounded-[5px] flex items-center gap-1 text-[11px] transition-colors cursor-pointer ${
              schemaOpen
                ? 'text-[var(--text-primary)] bg-[var(--surface-active)] font-medium'
                : 'text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
            }`}
          >
            <BookOpen size={11.5} />
            <span>Schema</span>
            {schema && (
              <span
                className="px-1 rounded text-[9.5px] font-mono-code tabular-nums"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                {schema.queries.length + schema.mutations.length}
              </span>
            )}
          </button>
        </div>
      </div>

      {/* Main Split: Query + Variables | Optional Schema Explorer */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        <div className="flex-1 flex flex-col min-w-0 min-h-0">
          {/* Query Editor (~68%) */}
          <div className="flex-[2] min-h-[100px] overflow-hidden">
            <CodeEditor
              value={query}
              onChange={onQueryChange}
              language="text"
              dark={dark}
              wordWrap={wordWrap}
              placeholder={'query {\n  # Write your GraphQL query here...\n}'}
              onMetaEnter={onSend}
            />
          </div>

          {/* Variables (JSON) Sub-pane (~32%) */}
          <div
            className="flex-1 min-h-[82px] border-t flex flex-col overflow-hidden"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            <div
              className="h-7 px-3 border-b flex items-center justify-between gap-2 shrink-0"
              style={{
                borderColor: 'var(--border-hairline)',
                backgroundColor: 'var(--shell-bg)',
              }}
            >
              <span className="text-[10.5px] font-medium text-[var(--text-muted)]">
                {t('graphqlVariables')}
              </span>
              {varsValidation && (
                <span
                  className={`px-1.5 py-px rounded-[4px] text-[10px] font-medium ${
                    varsValidation === 'valid'
                      ? 'text-emerald-600 dark:text-emerald-400 bg-emerald-500/10'
                      : 'text-rose-600 dark:text-rose-400 bg-rose-500/10'
                  }`}
                >
                  {varsValidation === 'valid' ? 'JSON' : t('invalid')}
                </span>
              )}
            </div>
            <div className="flex-1 min-h-0">
              <CodeEditor
                value={variables}
                onChange={onVariablesChange}
                language="json"
                dark={dark}
                wordWrap={wordWrap}
                placeholder={'{\n  "id": "1"\n}'}
                onMetaEnter={onSend}
              />
            </div>
          </div>
        </div>

        {/* Collapsible Schema Explorer Sidebar */}
        {schemaOpen && (
          <aside
            className="w-60 shrink-0 border-l flex flex-col min-h-0"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--shell-bg)',
            }}
          >
            <div
              className="h-8 px-2.5 border-b flex items-center justify-between gap-1.5 shrink-0"
              style={{ borderColor: 'var(--border-hairline)' }}
            >
              <span className="text-[11px] font-semibold text-[var(--text-primary)] truncate">
                {t('graphqlSchemaTitle')}
              </span>
              <button
                type="button"
                onClick={() => setSchemaOpen(false)}
                className="w-5 h-5 rounded flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
              >
                <X size={12} />
              </button>
            </div>

            {!filteredSchema ? (
              <div className="flex-1 flex flex-col items-center justify-center p-4 text-center gap-2 text-[11px] text-[var(--text-muted)]">
                <span>{t('graphqlSchemaEmpty')}</span>
              </div>
            ) : (
              <>
                <div className="p-2 border-b shrink-0" style={{ borderColor: 'var(--border-hairline)' }}>
                  <div
                    className="h-6 px-2 rounded-[5px] flex items-center gap-1.5"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    <Search size={11} className="text-[var(--text-muted)] shrink-0" />
                    <input
                      value={schemaFilter}
                      onChange={(e) => setSchemaFilter(e.target.value)}
                      placeholder={t('graphqlSchemaFilter')}
                      className="w-full bg-transparent outline-none text-[11px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                    />
                  </div>
                </div>

                <div className="flex-1 overflow-y-auto p-2 space-y-3 text-[11px]">
                  {filteredSchema.queries.length > 0 && (
                    <div className="space-y-0.5">
                      <div className="px-1.5 text-[10px] font-semibold uppercase tracking-wider text-emerald-600 dark:text-emerald-400">
                        Queries ({filteredSchema.queries.length})
                      </div>
                      {filteredSchema.queries.map((f) => (
                        <button
                          key={`q-${f.name}`}
                          type="button"
                          title={f.description || t('graphqlInsertHint')}
                          onClick={() => insertStub('query', f)}
                          className="w-full px-1.5 py-1 rounded-[5px] text-left hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                        >
                          <div className="font-mono-code text-[11px] text-[var(--text-primary)] truncate">
                            {f.name}
                            <span className="text-[var(--text-muted)]">: {f.returnTypeText}</span>
                          </div>
                          {f.args.length > 0 && (
                            <div className="font-mono-code text-[10px] text-[var(--text-muted)] truncate">
                              ({f.args.map((a) => `${a.name}: ${a.typeText}`).join(', ')})
                            </div>
                          )}
                        </button>
                      ))}
                    </div>
                  )}

                  {filteredSchema.mutations.length > 0 && (
                    <div className="space-y-0.5">
                      <div className="px-1.5 text-[10px] font-semibold uppercase tracking-wider text-amber-600 dark:text-amber-400">
                        Mutations ({filteredSchema.mutations.length})
                      </div>
                      {filteredSchema.mutations.map((f) => (
                        <button
                          key={`m-${f.name}`}
                          type="button"
                          title={f.description || t('graphqlInsertHint')}
                          onClick={() => insertStub('mutation', f)}
                          className="w-full px-1.5 py-1 rounded-[5px] text-left hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                        >
                          <div className="font-mono-code text-[11px] text-[var(--text-primary)] truncate">
                            {f.name}
                            <span className="text-[var(--text-muted)]">: {f.returnTypeText}</span>
                          </div>
                        </button>
                      ))}
                    </div>
                  )}

                  {filteredSchema.types.length > 0 && (
                    <div className="space-y-1">
                      <div className="px-1.5 text-[10px] font-semibold uppercase tracking-wider text-[var(--text-muted)]">
                        Types ({filteredSchema.types.length})
                      </div>
                      {filteredSchema.types.slice(0, 40).map((tp) => (
                        <div key={`t-${tp.name}`} className="px-1.5 py-1">
                          <div className="font-mono-code text-[11px] font-medium text-[var(--text-primary)]">
                            {tp.name}
                          </div>
                          <div className="pl-2 font-mono-code text-[10px] text-[var(--text-muted)] space-y-0.5 mt-0.5">
                            {tp.fields.slice(0, 6).map((sf) => (
                              <div key={sf.name} className="truncate">
                                {sf.name}: {sf.returnTypeText}
                              </div>
                            ))}
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </>
            )}
          </aside>
        )}
      </div>
    </div>
  );
}

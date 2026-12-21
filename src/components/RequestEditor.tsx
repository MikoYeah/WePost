import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Braces,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Eye,
  FileText,
  FormInput,
  Hexagon,
  Info,
  PenLine,
  Sparkles,
  WrapText,
  X,
} from 'lucide-react';
import type { AuthConfig, BodyType, EnvConfig, KVItem, TreeNode } from '../types';
import { resolveEffectiveAuth } from '../utils/authEngine';
import { getEffectiveBodyType, tryPrettyJson } from '../utils/format';
import type { ParsedGraphqlSchema } from '../utils/graphql';
import { useI18n } from '../utils/i18n';
import { renderSimpleMarkdown } from '../utils/markdown';
import { AssertionEditor } from './AssertionEditor';
import { AuthPanel } from './AuthPanel';
import { CodeEditor } from './CodeEditor';
import { GraphqlEditor } from './GraphqlEditor';
import { KVEditor } from './KVEditor';
import { MultipartEditor } from './MultipartEditor';

export type ReqSubTab = 'Params' | 'Auth' | 'Headers' | 'Body' | 'Assert' | 'Script' | 'Docs';

interface RequestEditorProps {
  node: TreeNode;
  allNodes: TreeNode[];
  activeEnv: EnvConfig;
  dark: boolean;
  defaultWordWrap: boolean;
  splitHorizontal: boolean;
  collapsed: boolean;
  onToggleCollapse: () => void;
  activeTab: ReqSubTab;
  onTabChange: (tab: ReqSubTab) => void;
  onUpdate: (patch: Partial<TreeNode>) => void;
  onParamsChange: (params: KVItem[]) => void;
  onSend: () => void;
  graphqlSchema?: ParsedGraphqlSchema | null;
  graphqlIntrospecting?: boolean;
  onIntrospectGraphql?: () => void;
  showKvFooterBulk?: boolean;
  onNotify?: (msg: string) => void;
}

export function RequestEditor({
  node,
  allNodes,
  activeEnv,
  dark,
  defaultWordWrap,
  splitHorizontal,
  collapsed,
  onToggleCollapse,
  activeTab,
  onTabChange,
  onUpdate,
  onParamsChange,
  onSend,
  graphqlSchema = null,
  graphqlIntrospecting = false,
  onIntrospectGraphql,
  showKvFooterBulk = false,
  onNotify,
}: RequestEditorProps) {
  const { t } = useI18n();
  const [wordWrapOverride, setWordWrapOverride] = useState<boolean | null>(null);
  const wordWrap = wordWrapOverride ?? defaultWordWrap;
  const [docsPreview, setDocsPreview] = useState(() => Boolean(node.docs?.trim()));
  const [scriptPhase, setScriptPhase] = useState<'pre' | 'post'>('pre');
  const [bodyMenuOpen, setBodyMenuOpen] = useState(false);
  const [paneWidth, setPaneWidth] = useState(800);
  const paneRef = useRef<HTMLDivElement | null>(null);
  const bodyMenuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const el = paneRef.current;
    if (!el) return;
    const syncWidth = () => {
      const w = el.getBoundingClientRect().width;
      if (w > 0) setPaneWidth(w);
    };
    syncWidth();
    const ro = new ResizeObserver((entries) => {
      const w = entries[0]?.contentRect.width;
      if (typeof w === 'number' && w > 0) setPaneWidth(w);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [collapsed, splitHorizontal]);

  useEffect(() => {
    if (!bodyMenuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (bodyMenuRef.current && !bodyMenuRef.current.contains(e.target as Node)) {
        setBodyMenuOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setBodyMenuOpen(false);
    };
    window.addEventListener('mousedown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [bodyMenuOpen]);

  const bodyType: BodyType = getEffectiveBodyType(node);
  const auth: AuthConfig = node.auth || { type: 'none' };
  const { effectiveAuth, inheritedFrom } = useMemo(
    () => resolveEffectiveAuth(node, allNodes),
    [node, allNodes]
  );
  const isGet = (node.method || 'GET') === 'GET';

  const enabledParamsCount = (node.params || []).filter((p) => p.enabled && p.key.trim()).length;
  const enabledHeadersCount = (node.headers || []).filter((h) => h.enabled && h.key.trim()).length;
  const enabledAssertionsCount = (node.assertions || []).filter(
    (a) => a.enabled && a.expression.trim()
  ).length;
  const hasActiveAuth = effectiveAuth.type !== 'none';
  const hasScripts = Boolean(node.preScript?.trim() || node.postScript?.trim());
  const hasBodyContent =
    bodyType === 'graphql'
      ? Boolean(node.graphqlQuery && node.graphqlQuery.trim().length > 0)
      : bodyType === 'form'
      ? (node.formParams || []).some((p) => p.enabled && p.key.trim())
      : bodyType === 'multipart'
      ? (node.multipartFields || []).some((f) => f.enabled && f.key.trim())
      : bodyType !== 'none' && Boolean(node.body && node.body.trim().length > 0);

  const jsonValidation = useMemo(() => {
    if (bodyType !== 'json') return null;
    const raw = (node.body || '').trim();
    if (!raw) return null;
    const sanitized = raw.replace(/\{\{\w+\}\}/g, '0');
    try {
      JSON.parse(sanitized);
      return 'valid';
    } catch {
      return 'invalid';
    }
  }, [bodyType, node.body]);

  const handleFormatBody = () => {
    if (!node.body?.trim()) return;
    const { formatted, isJson } = tryPrettyJson(node.body);
    if (isJson) {
      if (formatted !== node.body) {
        onUpdate({ body: formatted });
      }
      onNotify?.(t('toastJsonFormatted'));
    } else {
      onNotify?.(t('toastInvalidJson'));
    }
  };

  const tabs: {
    id: ReqSubTab;
    label: string;
    count?: number;
    dot?: 'active' | 'muted';
  }[] = [
    { id: 'Params', label: t('params'), count: enabledParamsCount || undefined },
    { id: 'Auth', label: t('auth'), dot: hasActiveAuth ? 'active' : undefined },
    { id: 'Headers', label: t('headers'), count: enabledHeadersCount || undefined },
    {
      id: 'Body',
      label: t('body'),
      dot: hasBodyContent ? (isGet ? 'muted' : 'active') : undefined,
    },
    { id: 'Assert', label: t('assertTab'), count: enabledAssertionsCount || undefined },
    { id: 'Script', label: t('script'), dot: hasScripts ? 'active' : undefined },
    { id: 'Docs', label: t('docs'), dot: node.docs?.trim() ? 'active' : undefined },
  ];

  const bodyTypeLabels: Record<BodyType, string> = {
    none: t('bodyNone'),
    json: 'JSON',
    graphql: t('bodyGraphql'),
    form: t('bodyForm'),
    multipart: t('bodyMultipart'),
    text: t('bodyText'),
  };

  const bodyGroups: {
    group: string;
    items: { id: BodyType; label: string; icon: React.ReactNode }[];
  }[] = [
    {
      group: 'FORM',
      items: [
        { id: 'multipart', label: t('bodyMultipart'), icon: <FormInput size={12.5} /> },
        { id: 'form', label: t('bodyForm'), icon: <FormInput size={12.5} /> },
      ],
    },
    {
      group: 'RAW',
      items: [
        { id: 'json', label: 'JSON', icon: <Braces size={12.5} /> },
        { id: 'graphql', label: t('bodyGraphql'), icon: <Hexagon size={12.5} /> },
        { id: 'text', label: t('bodyText'), icon: <FileText size={12.5} /> },
      ],
    },
    {
      group: 'OTHER',
      items: [{ id: 'none', label: t('bodyNone'), icon: <X size={12.5} /> }],
    },
  ];

  const isCompact = paneWidth > 0 && paneWidth < 540;
  const hasSecondaryToolbar =
    isCompact && !collapsed && (activeTab === 'Body' || activeTab === 'Docs');

  const bodyTypeMenuNode = (
    <div ref={bodyMenuRef} className="relative">
      <button
        type="button"
        onClick={() => setBodyMenuOpen((o) => !o)}
        className="h-6 px-2 rounded-[5px] border flex items-center gap-1.5 text-[11.5px] font-medium text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer whitespace-nowrap"
        style={{
          borderColor: bodyMenuOpen ? 'var(--border-focus)' : 'var(--border-subtle)',
          backgroundColor: 'var(--surface-bg)',
        }}
      >
        <span>{bodyTypeLabels[bodyType]}</span>
        <ChevronDown
          size={11}
          className={`text-[var(--text-muted)] transition-transform duration-150 ${
            bodyMenuOpen ? 'rotate-180' : ''
          }`}
        />
      </button>

      {bodyMenuOpen && (
        <div
          className={`animate-wepost-pop absolute ${
            isCompact ? 'left-0' : 'right-0'
          } top-7 w-48 rounded-[8px] p-1.5 z-40 border text-xs select-none`}
          style={{
            backgroundColor: 'var(--surface-elevated)',
            borderColor: 'var(--border-subtle)',
            boxShadow: 'var(--popover-shadow)',
          }}
        >
          {bodyGroups.map((g, gi) => (
            <div
              key={g.group}
              className={gi > 0 ? 'mt-1.5 pt-1.5 border-t' : undefined}
              style={gi > 0 ? { borderColor: 'var(--border-hairline)' } : undefined}
            >
              <div className="px-2 pb-1 text-[10px] font-semibold tracking-wider text-[var(--text-muted)]">
                {g.group}
              </div>
              {g.items.map((opt) => {
                const selected = bodyType === opt.id;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    onClick={() => {
                      onUpdate({ bodyType: opt.id });
                      setBodyMenuOpen(false);
                    }}
                    className={`w-full px-2 py-1.5 rounded-[5px] flex items-center justify-between gap-2 transition-colors cursor-pointer ${
                      selected
                        ? 'text-[var(--text-primary)] font-medium'
                        : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                    }`}
                    style={{
                      backgroundColor: selected ? 'var(--surface-active)' : undefined,
                    }}
                  >
                    <span className="flex items-center gap-2">
                      <span className="text-[var(--text-muted)]">{opt.icon}</span>
                      <span>{opt.label}</span>
                    </span>
                    {selected && <Check size={12} />}
                  </button>
                );
              })}
            </div>
          ))}
        </div>
      )}
    </div>
  );

  const bodyFormatToolsNode =
    bodyType === 'json' || bodyType === 'text' ? (
      <div className="flex items-center gap-1 shrink-0">
        {jsonValidation && (
          <span
            className={`px-1.5 py-0.5 rounded-[4px] text-[10.5px] font-medium whitespace-nowrap ${
              jsonValidation === 'valid'
                ? 'text-emerald-600 dark:text-emerald-400 bg-emerald-500/10'
                : 'text-rose-600 dark:text-rose-400 bg-rose-500/10'
            }`}
          >
            {jsonValidation === 'valid' ? 'JSON' : t('invalid')}
          </span>
        )}
        {bodyType === 'json' && (
          <button
            type="button"
            title={t('format')}
            onClick={handleFormatBody}
            className="h-6 px-2 rounded-[5px] flex items-center gap-1 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer whitespace-nowrap"
          >
            <Sparkles size={11.5} />
            <span>{t('format')}</span>
          </button>
        )}
        <button
          type="button"
          title={t('wordWrapLabel')}
          onClick={() => setWordWrapOverride(!wordWrap)}
          className={`w-6 h-6 rounded-[5px] flex items-center justify-center transition-colors cursor-pointer ${
            wordWrap
              ? 'text-[var(--text-primary)] bg-[var(--surface-subtle)]'
              : 'text-[var(--text-muted)] hover:bg-[var(--surface-hover)]'
          }`}
        >
          <WrapText size={12} />
        </button>
      </div>
    ) : null;

  const docsToggleNode = (
    <button
      type="button"
      onClick={() => setDocsPreview((p) => !p)}
      className="h-6 px-2 rounded-[5px] flex items-center gap-1 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer whitespace-nowrap"
    >
      {docsPreview ? <PenLine size={11.5} /> : <Eye size={11.5} />}
      <span>{docsPreview ? t('edit') : t('preview')}</span>
    </button>
  );

  // Horizontal collapsed mode: compact 34px vertical rail on the left
  if (collapsed && splitHorizontal) {
    return (
      <div
        onClick={onToggleCollapse}
        title={t('expandRequest')}
        className="w-[34px] h-full shrink-0 flex flex-col items-center pt-2.5 gap-3 cursor-pointer hover:bg-[var(--surface-hover)] transition-colors select-none"
        style={{ backgroundColor: 'var(--shell-bg)' }}
      >
        <span className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)]">
          <ChevronRight size={14} />
        </span>
        <span
          className="text-[11px] font-medium text-[var(--text-muted)] tracking-wider"
          style={{ writingMode: 'vertical-rl' }}
        >
          {t('requestPaneLabel')}
        </span>
      </div>
    );
  }

  return (
    <div ref={paneRef} className="flex-1 flex flex-col min-w-0 min-h-0">
      {/* Minimal sub-tab header */}
      <div
        className={`h-9 px-3 flex items-center justify-between gap-2 shrink-0 ${
          collapsed ? '' : 'border-b'
        }`}
        style={{ borderColor: 'var(--border-hairline)' }}
      >
        <div className="flex items-center gap-0.5 h-full min-w-0 flex-1 overflow-x-auto no-scrollbar">
          {tabs.map((tab) => {
            const isActive = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => {
                  if (collapsed) onToggleCollapse();
                  onTabChange(tab.id);
                }}
                className={`relative h-full px-2.5 flex items-center gap-1.5 text-[12px] transition-colors cursor-pointer whitespace-nowrap shrink-0 ${
                  isActive
                    ? 'text-[var(--text-primary)] font-medium'
                    : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                }`}
              >
                <span>{tab.label}</span>
                {tab.count !== undefined && (
                  <span
                    className="px-1.5 py-px rounded-full text-[10px] font-mono-code tabular-nums"
                    style={{
                      backgroundColor: 'var(--surface-subtle)',
                      color: 'var(--text-secondary)',
                    }}
                  >
                    {tab.count}
                  </span>
                )}
                {tab.dot && (
                  <span
                    className={`w-1.5 h-1.5 rounded-full ${
                      tab.dot === 'active' ? 'bg-emerald-500/80' : 'bg-[var(--text-muted)]/50'
                    }`}
                  />
                )}
                {isActive && (
                  <span
                    className="absolute bottom-0 left-2 right-2 h-[1.5px] rounded-full"
                    style={{ backgroundColor: 'var(--text-primary)' }}
                  />
                )}
              </button>
            );
          })}
        </div>

        {/* Contextual tools per sub-tab (single-row in wide mode; moved to Row 2 in narrow mode) */}
        <div className="flex items-center gap-1 shrink-0">
          {!isCompact && !collapsed && activeTab === 'Body' && (
            <>
              {bodyFormatToolsNode}
              <div className="ml-0.5">{bodyTypeMenuNode}</div>
            </>
          )}

          {!isCompact && !collapsed && activeTab === 'Docs' && docsToggleNode}

          {/* Adaptive Collapse / Expand Request Pane Button */}
          <button
            type="button"
            title={collapsed ? t('expandRequest') : t('collapseRequest')}
            onClick={onToggleCollapse}
            className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer shrink-0"
          >
            {splitHorizontal ? (
              <ChevronLeft size={13.5} />
            ) : collapsed ? (
              <ChevronDown size={13.5} />
            ) : (
              <ChevronUp size={13.5} />
            )}
          </button>
        </div>
      </div>

      {/* Compact Row 2 for Body / Docs contextual tools in Horizontal Split / Narrow Panes */}
      {hasSecondaryToolbar && (
        <div
          className="min-h-[32px] px-3 py-1 border-b flex items-center justify-between gap-2 flex-wrap shrink-0"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--surface-bg)',
          }}
        >
          {activeTab === 'Body' ? (
            <>
              {bodyTypeMenuNode}
              {bodyFormatToolsNode}
            </>
          ) : (
            <div className="ml-auto">{docsToggleNode}</div>
          )}
        </div>
      )}

      {/* Tab Content (hidden cleanly when vertically collapsed) */}
      {!collapsed && (
      <div className="flex-1 min-h-0 overflow-hidden flex flex-col">
        {activeTab === 'Params' && (
          <div className="h-full overflow-y-auto px-3 py-2">
            <KVEditor
              key={`${node.id}_Params`}
              items={node.params || []}
              activeEnv={activeEnv}
              mode="params"
              keyPlaceholder={t('paramPlaceholder')}
              valuePlaceholder={t('valVarPlaceholder')}
              showFooterBulk={showKvFooterBulk}
              onNotify={onNotify}
              onChange={onParamsChange}
            />
          </div>
        )}

        {activeTab === 'Headers' && (
          <div className="h-full overflow-y-auto px-3 py-2">
            <KVEditor
              key={`${node.id}_Headers`}
              items={node.headers || []}
              activeEnv={activeEnv}
              mode="headers"
              keyPlaceholder={t('headerPlaceholder')}
              valuePlaceholder={t('valVarPlaceholder')}
              showFooterBulk={showKvFooterBulk}
              onNotify={onNotify}
              onChange={(items) => onUpdate({ headers: items })}
            />
          </div>
        )}

        {activeTab === 'Auth' && (
          <div className="h-full overflow-y-auto p-4">
            <AuthPanel
              auth={auth}
              activeEnv={activeEnv}
              allowInherit={true}
              inheritedFrom={inheritedFrom}
              inheritedAuth={effectiveAuth}
              onChange={(nextAuth) => onUpdate({ auth: nextAuth })}
              onNotify={onNotify}
            />
          </div>
        )}

        {activeTab === 'Body' && (
          <div className="flex-1 flex flex-col min-h-0">
            {isGet && hasBodyContent && (
              <div
                className="px-3.5 py-1.5 border-b flex items-center gap-1.5 text-[11px] text-amber-600 dark:text-amber-400 shrink-0"
                style={{ borderColor: 'var(--border-hairline)' }}
              >
                <Info size={12} />
                <span>{t('getIgnoresBody')}</span>
              </div>
            )}

            {bodyType === 'none' && (
              <div className="flex-1 flex items-center justify-center text-xs text-[var(--text-muted)]">
                {t('noBody')}
              </div>
            )}

            {bodyType === 'graphql' && (
              <GraphqlEditor
                query={node.graphqlQuery || ''}
                variables={node.graphqlVariables || ''}
                dark={dark}
                wordWrap={wordWrap}
                schema={graphqlSchema}
                introspecting={graphqlIntrospecting}
                onQueryChange={(graphqlQuery) => onUpdate({ graphqlQuery })}
                onVariablesChange={(graphqlVariables) => onUpdate({ graphqlVariables })}
                onIntrospect={() => onIntrospectGraphql?.()}
                onSend={onSend}
              />
            )}

            {bodyType === 'form' && (
              <div className="flex-1 overflow-y-auto px-3 py-2.5">
                <KVEditor
                  key={`${node.id}_Form`}
                  items={node.formParams || []}
                  activeEnv={activeEnv}
                  mode="params"
                  keyPlaceholder={t('fieldPlaceholder')}
                  valuePlaceholder={t('valVarPlaceholder')}
                  showFooterBulk={showKvFooterBulk}
                  onNotify={onNotify}
                  onChange={(formParams) => onUpdate({ formParams })}
                />
              </div>
            )}

            {bodyType === 'multipart' && (
              <div className="flex-1 overflow-y-auto px-3 py-2.5">
                <MultipartEditor
                  key={`${node.id}_Multipart`}
                  fields={node.multipartFields || []}
                  onChange={(multipartFields) => onUpdate({ multipartFields })}
                />
              </div>
            )}

            {(bodyType === 'json' || bodyType === 'text') && (
              <div className="flex-1 min-h-0">
                <CodeEditor
                  value={node.body || ''}
                  onChange={(val) => onUpdate({ body: val })}
                  language={
                    bodyType === 'json'
                      ? 'json'
                      : (node.body || '').trimStart().startsWith('<') ||
                        (node.headers || []).some(
                          (h) =>
                            h.enabled &&
                            h.key.toLowerCase() === 'content-type' &&
                            /xml/i.test(h.value)
                        )
                      ? 'xml'
                      : 'text'
                  }
                  dark={dark}
                  wordWrap={wordWrap}
                  placeholder={bodyType === 'json' ? '{\n  "key": "value"\n}' : 'Plain text or XML / SOAP payload...'}
                  onMetaEnter={onSend}
                />
              </div>
            )}
          </div>
        )}

        {activeTab === 'Assert' && (
          <div className="h-full overflow-y-auto px-3 py-2.5">
            <AssertionEditor
              key={`${node.id}_Assert`}
              rules={node.assertions || []}
              onChange={(assertions) => onUpdate({ assertions })}
            />
          </div>
        )}

        {activeTab === 'Script' && (
          <div className="flex-1 flex flex-col min-h-0">
            {/* Pre-Request / Post-Response switcher + quick snippet buttons */}
            <div
              className="px-3.5 py-2 border-b flex items-center justify-between gap-2 flex-wrap shrink-0"
              style={{ borderColor: 'var(--border-hairline)' }}
            >
              <div
                className="inline-flex p-0.5 rounded-lg"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                {(
                  [
                    {
                      id: 'pre',
                      label: t('preRequest'),
                      hasCode: Boolean(node.preScript?.trim()),
                    },
                    {
                      id: 'post',
                      label: t('postResponse'),
                      hasCode: Boolean(node.postScript?.trim()),
                    },
                  ] as const
                ).map((p) => {
                  const selected = scriptPhase === p.id;
                  return (
                    <button
                      key={p.id}
                      type="button"
                      onClick={() => setScriptPhase(p.id)}
                      className={`h-6 px-2.5 rounded-md text-[11.5px] flex items-center gap-1.5 transition-all cursor-pointer ${
                        selected
                          ? 'text-[var(--text-primary)] font-medium shadow-xs'
                          : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                      }`}
                      style={{ backgroundColor: selected ? 'var(--surface-bg)' : undefined }}
                    >
                      <span>{p.label}</span>
                      {p.hasCode && <span className="w-1.5 h-1.5 rounded-full bg-emerald-500/80" />}
                    </button>
                  );
                })}
              </div>

              <div className="flex items-center gap-1 flex-wrap">
                {scriptPhase === 'pre' ? (
                  <button
                    type="button"
                    onClick={() => {
                      const snippet = `// Inject timestamp header before sending\nreq.setHeader('X-Timestamp', String(Date.now()));\nconsole.log('Sending to:', req.getUrl());`;
                      const cur = node.preScript?.trim();
                      onUpdate({ preScript: cur ? `${cur}\n\n${snippet}` : snippet });
                    }}
                    className="h-6 px-2 rounded-md text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                  >
                    + {t('snippetTimestamp')}
                  </button>
                ) : (
                  <>
                    <button
                      type="button"
                      onClick={() => {
                        const snippet = `// Save token from JSON response into active environment\nconst data = res.json();\nif (data?.token) {\n  wepost.setEnvVar('token', data.token);\n}`;
                        const cur = node.postScript?.trim();
                        onUpdate({ postScript: cur ? `${cur}\n\n${snippet}` : snippet });
                      }}
                      className="h-6 px-2 rounded-md text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                    >
                      + {t('snippetExtractToken')}
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        const snippet = `test('Status is 200', () => {\n  expect(res.status).toBe(200);\n});`;
                        const cur = node.postScript?.trim();
                        onUpdate({ postScript: cur ? `${cur}\n\n${snippet}` : snippet });
                      }}
                      className="h-6 px-2 rounded-md text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                    >
                      + {t('snippetAssert200')}
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        const snippet = `console.log('Status:', res.status, res.json());`;
                        const cur = node.postScript?.trim();
                        onUpdate({ postScript: cur ? `${cur}\n\n${snippet}` : snippet });
                      }}
                      className="h-6 px-2 rounded-md text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                    >
                      + {t('snippetLogBody')}
                    </button>
                  </>
                )}
              </div>
            </div>

            <div
              className="px-3.5 py-1.5 text-[10.5px] font-mono-code text-[var(--text-muted)] border-b shrink-0 truncate"
              style={{ borderColor: 'var(--border-hairline)' }}
            >
              {scriptPhase === 'pre' ? t('preScriptHint') : t('postScriptHint')}
            </div>

            <div className="flex-1 min-h-0">
              <CodeEditor
                key={`${node.id}_script_${scriptPhase}`}
                value={(scriptPhase === 'pre' ? node.preScript : node.postScript) || ''}
                onChange={(val) =>
                  onUpdate(scriptPhase === 'pre' ? { preScript: val } : { postScript: val })
                }
                language="javascript"
                dark={dark}
                wordWrap={wordWrap}
                placeholder={
                  scriptPhase === 'pre'
                    ? "// Runs before request is sent\n// wepost.setEnvVar('ts', Date.now());\n// req.setHeader('X-Trace-Id', '123');"
                    : "// Runs after response arrives\n// const data = res.json();\n// wepost.setEnvVar('token', data.token);\n// test('Status is 200', () => expect(res.status).toBe(200));"
                }
                onMetaEnter={onSend}
              />
            </div>
          </div>
        )}

        {activeTab === 'Docs' && (
          <div className="h-full overflow-y-auto p-4">
            {docsPreview ? (
              node.docs?.trim() ? (
                renderSimpleMarkdown(node.docs)
              ) : (
                <div className="text-xs text-[var(--text-muted)]">{t('noDocs')}</div>
              )
            ) : (
              <textarea
                value={node.docs || ''}
                onChange={(e) => onUpdate({ docs: e.target.value })}
                placeholder={t('docsPlaceholder')}
                className="w-full h-full bg-transparent text-[13px] leading-relaxed outline-none resize-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
              />
            )}
          </div>
        )}
      </div>
      )}
    </div>
  );
}

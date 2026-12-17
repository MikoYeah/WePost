import { useMemo, useState } from 'react';
import { Check, ClipboardPaste, Cookie, Copy, Plus, Search, Trash2, X } from 'lucide-react';
import type { StoredCookie } from '../types';
import { mergeCookies, parseRawCookieInput } from '../utils/cookies';
import { useI18n } from '../utils/i18n';

interface CookiesModalProps {
  open: boolean;
  cookies: StoredCookie[];
  enabled: boolean;
  onToggleEnabled: (enabled: boolean) => void;
  onChangeCookies: (cookies: StoredCookie[]) => void;
  onClose: () => void;
}

export function CookiesModal({
  open,
  cookies,
  enabled,
  onToggleEnabled,
  onChangeCookies,
  onClose,
}: CookiesModalProps) {
  const { t } = useI18n();
  const [domainQuery, setDomainQuery] = useState('');
  const [selectedDomain, setSelectedDomain] = useState<string>('');
  const [newDomain, setNewDomain] = useState('');
  const [newName, setNewName] = useState('');
  const [newValue, setNewValue] = useState('');
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editingValue, setEditingValue] = useState('');
  const [importOpen, setImportOpen] = useState(false);
  const [importRaw, setImportRaw] = useState('');
  const [copiedHeader, setCopiedHeader] = useState(false);

  const domains = useMemo(() => {
    const counts = new Map<string, number>();
    for (const c of cookies) {
      counts.set(c.domain, (counts.get(c.domain) || 0) + 1);
    }
    const q = domainQuery.trim().toLowerCase();
    return Array.from(counts.entries())
      .filter(([d]) => !q || d.toLowerCase().includes(q))
      .sort((a, b) => a[0].localeCompare(b[0]));
  }, [cookies, domainQuery]);

  if (!open) return null;

  const activeDomain =
    selectedDomain && domains.some(([d]) => d === selectedDomain)
      ? selectedDomain
      : domains[0]?.[0] || '';

  const domainCookies = activeDomain ? cookies.filter((c) => c.domain === activeDomain) : [];

  const handleAddCookie = () => {
    const dom = (newDomain.trim() || activeDomain).replace(/^\./, '').toLowerCase();
    const nm = newName.trim();
    if (!dom || !nm) return;
    const item: StoredCookie = {
      id: `ck_${dom}_/_${nm}`,
      domain: dom,
      path: '/',
      name: nm,
      value: newValue,
    };
    const filtered = cookies.filter(
      (c) => !(c.domain === dom && c.path === '/' && c.name === nm)
    );
    onChangeCookies([...filtered, item]);
    setSelectedDomain(dom);
    setNewName('');
    setNewValue('');
  };

  const handleSaveInlineEdit = (id: string) => {
    onChangeCookies(cookies.map((c) => (c.id === id ? { ...c, value: editingValue } : c)));
    setEditingId(null);
  };

  const handleDeleteCookie = (id: string) => {
    onChangeCookies(cookies.filter((c) => c.id !== id));
  };

  const handleClearDomain = (domain: string) => {
    onChangeCookies(cookies.filter((c) => c.domain !== domain));
  };

  const handlePurgeExpired = () => {
    const now = new Date().getTime();
    onChangeCookies(cookies.filter((c) => c.expiresAt === undefined || c.expiresAt > now));
  };

  const handleCopyDomainHeader = () => {
    if (domainCookies.length === 0) return;
    const hdr = `Cookie: ${domainCookies.map((c) => `${c.name}=${c.value}`).join('; ')}`;
    navigator.clipboard.writeText(hdr).catch(() => {});
    setCopiedHeader(true);
    setTimeout(() => setCopiedHeader(false), 1200);
  };

  const handleApplyRawImport = () => {
    const dom = (newDomain.trim() || activeDomain).replace(/^\./, '').toLowerCase();
    if (!dom || !importRaw.trim()) return;
    const parsed = parseRawCookieInput(importRaw, dom);
    if (parsed.length === 0) return;
    onChangeCookies(mergeCookies(cookies, parsed));
    setSelectedDomain(parsed[0].domain);
    setImportRaw('');
    setImportOpen(false);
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
        className="animate-wepost-modal w-full max-w-[760px] h-[520px] rounded-[10px] overflow-hidden flex flex-col border"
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
          <div className="flex items-center gap-2 text-[13px] font-semibold text-[var(--text-primary)]">
            <Cookie size={15} className="text-[var(--text-muted)]" />
            <span>{t('cookieJarTitle')}</span>
            <span
              className="px-1.5 py-px rounded-full text-[10.5px] font-mono-code font-normal tabular-nums text-[var(--text-secondary)]"
              style={{ backgroundColor: 'var(--surface-subtle)' }}
            >
              {cookies.length}
            </span>
          </div>

          <div className="flex items-center gap-2.5 shrink-0">
            <label className="flex items-center gap-2 text-xs text-[var(--text-secondary)] cursor-pointer whitespace-nowrap">
              <span>{t('cookieJarAuto')}</span>
              <button
                type="button"
                role="switch"
                aria-checked={enabled}
                onClick={() => onToggleEnabled(!enabled)}
                className="w-8 h-4.5 rounded-full p-0.5 transition-colors cursor-pointer flex items-center shrink-0"
                style={{
                  backgroundColor: enabled ? 'var(--accent-solid)' : 'var(--surface-active)',
                }}
              >
                <span
                  className={`w-3.5 h-3.5 rounded-full transition-transform ${
                    enabled ? 'translate-x-3.5' : 'translate-x-0'
                  }`}
                  style={{
                    backgroundColor: enabled ? 'var(--accent-solid-fg)' : 'var(--surface-bg)',
                  }}
                />
              </button>
            </label>

            {cookies.some((c) => c.expiresAt !== undefined) && (
              <button
                type="button"
                onClick={handlePurgeExpired}
                className="h-7 px-2 rounded-lg text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer whitespace-nowrap"
              >
                {t('cookiePurgeExpired')}
              </button>
            )}

            {cookies.length > 0 && (
              <button
                type="button"
                onClick={() => onChangeCookies([])}
                className="h-7 px-2.5 rounded-lg text-[11.5px] text-rose-500 hover:bg-rose-500/10 cursor-pointer whitespace-nowrap"
              >
                {t('clearAll')}
              </button>
            )}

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
        </div>

        {/* Two-pane body */}
        <div className="flex-1 flex min-h-0">
          {/* Domains list */}
          <div
            className="w-52 shrink-0 border-r flex flex-col min-h-0"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--shell-bg)',
            }}
          >
            <div className="p-2 border-b shrink-0" style={{ borderColor: 'var(--border-hairline)' }}>
              <div
                className="h-7 px-2 rounded-[6px] flex items-center gap-1.5"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                <Search size={11.5} className="text-[var(--text-muted)] shrink-0" />
                <input
                  value={domainQuery}
                  onChange={(e) => setDomainQuery(e.target.value)}
                  placeholder={t('cookieSearchDomain')}
                  className="bg-transparent outline-none w-full text-[11.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                />
              </div>
            </div>
            <div className="flex-1 p-2 overflow-y-auto space-y-0.5">
              {domains.length === 0 ? (
                <div className="py-8 px-2 text-center text-[11.5px] text-[var(--text-muted)]">
                  {t('noCookies')}
                </div>
              ) : (
                domains.map(([dom, count]) => {
                  const isSel = dom === activeDomain;
                  return (
                    <button
                      key={dom}
                      type="button"
                      onClick={() => setSelectedDomain(dom)}
                      className={`w-full h-8 px-2.5 rounded-lg flex items-center justify-between gap-2 text-xs transition-colors cursor-pointer ${
                        isSel
                          ? 'text-[var(--text-primary)] font-medium'
                          : 'text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
                      }`}
                      style={{
                        backgroundColor: isSel ? 'var(--surface-active)' : undefined,
                      }}
                    >
                      <span className="truncate font-mono-code text-[11.5px]">{dom}</span>
                      <span className="text-[10.5px] font-mono-code tabular-nums text-[var(--text-muted)]">
                        {count}
                      </span>
                    </button>
                  );
                })
              )}
            </div>
          </div>

          {/* Cookies table + Add / Paste Import form */}
          <div className="flex-1 flex flex-col min-w-0 p-4 gap-3">
            {/* Quick Add Cookie row */}
            <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,0.85fr)_minmax(0,1.15fr)_auto_auto] gap-1.5 items-center min-w-0">
              <input
                value={newDomain}
                onChange={(e) => setNewDomain(e.target.value)}
                placeholder={activeDomain || 'example.com'}
                spellCheck={false}
                className="min-w-0 w-full h-7 px-2 rounded-lg font-mono-code text-[11.5px] outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-hairline)',
                }}
              />
              <input
                value={newName}
                onChange={(e) => setNewName(e.target.value)}
                placeholder="name"
                spellCheck={false}
                className="min-w-0 w-full h-7 px-2 rounded-lg font-mono-code text-[11.5px] outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-hairline)',
                }}
              />
              <input
                value={newValue}
                onChange={(e) => setNewValue(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && handleAddCookie()}
                placeholder="value"
                spellCheck={false}
                className="min-w-0 w-full h-7 px-2 rounded-lg font-mono-code text-[11.5px] outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-hairline)',
                }}
              />
              <button
                type="button"
                onClick={handleAddCookie}
                className="h-7 px-2.5 rounded-lg text-[11.5px] font-medium flex items-center gap-1 cursor-pointer shrink-0 whitespace-nowrap"
                style={{
                  backgroundColor: 'var(--accent-solid)',
                  color: 'var(--accent-solid-fg)',
                }}
              >
                <Plus size={12} className="shrink-0" />
                <span>{t('addCookie')}</span>
              </button>
              <button
                type="button"
                title={t('cookieImportHeader')}
                onClick={() => setImportOpen((v) => !v)}
                className={`w-7 h-7 rounded-lg border text-[11px] flex items-center justify-center cursor-pointer shrink-0 ${
                  importOpen
                    ? 'text-[var(--text-primary)] bg-[var(--surface-active)]'
                    : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                }`}
                style={{ borderColor: 'var(--border-subtle)' }}
              >
                <ClipboardPaste size={12} />
              </button>
            </div>

            {/* Collapsible Raw Cookie / Set-Cookie Paste Importer */}
            {importOpen && (
              <div
                className="p-2.5 rounded-lg border space-y-2"
                style={{
                  borderColor: 'var(--border-subtle)',
                  backgroundColor: 'var(--surface-subtle)',
                }}
              >
                <textarea
                  value={importRaw}
                  onChange={(e) => setImportRaw(e.target.value)}
                  placeholder={t('cookieImportPlaceholder')}
                  rows={2}
                  spellCheck={false}
                  className="w-full bg-transparent outline-none font-mono-code text-[11.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] resize-none"
                />
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[10.5px] text-[var(--text-muted)] font-mono-code">
                    Domain: {newDomain.trim() || activeDomain || 'example.com'}
                  </span>
                  <button
                    type="button"
                    onClick={handleApplyRawImport}
                    className="h-6 px-2.5 rounded-[5px] text-[11px] font-medium cursor-pointer"
                    style={{
                      backgroundColor: 'var(--accent-solid)',
                      color: 'var(--accent-solid-fg)',
                    }}
                  >
                    {t('cookieImportApply')}
                  </button>
                </div>
              </div>
            )}

            {activeDomain && (
              <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)]">
                <span className="font-mono-code">{activeDomain}</span>
                <div className="flex items-center gap-3">
                  <button
                    type="button"
                    onClick={handleCopyDomainHeader}
                    className="flex items-center gap-1 hover:text-[var(--text-primary)] transition-colors cursor-pointer"
                  >
                    {copiedHeader ? <Check size={11} className="text-emerald-500" /> : <Copy size={11} />}
                    <span>{copiedHeader ? t('copied') : t('cookieCopyHeader')}</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => handleClearDomain(activeDomain)}
                    className="hover:text-rose-500 transition-colors cursor-pointer"
                  >
                    {t('clearDomain')}
                  </button>
                </div>
              </div>
            )}

            <div className="flex-1 overflow-y-auto divide-y" style={{ borderColor: 'var(--border-hairline)' }}>
              {domainCookies.length === 0 ? (
                <div className="h-full flex items-center justify-center text-xs text-[var(--text-muted)] text-center px-4">
                  {t('cookieEmptyDesc')}
                </div>
              ) : (
                domainCookies.map((ck) => {
                  const isEditing = editingId === ck.id;
                  return (
                    <div
                      key={ck.id}
                      className="group py-2 px-1.5 flex items-center justify-between gap-2 text-xs hover:bg-[var(--surface-hover)] rounded-lg"
                      style={{ borderColor: 'var(--border-hairline)' }}
                    >
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <div className="flex items-center gap-1.5 font-mono-code flex-wrap">
                          <span className="font-medium text-[var(--text-primary)]">{ck.name}</span>
                          <span className="text-[10px] text-[var(--text-muted)]">{ck.path}</span>
                          {ck.httpOnly && (
                            <span
                              className="px-1 py-px rounded text-[9.5px] text-[var(--text-muted)]"
                              style={{ backgroundColor: 'var(--surface-subtle)' }}
                            >
                              HttpOnly
                            </span>
                          )}
                          {ck.secure && (
                            <span
                              className="px-1 py-px rounded text-[9.5px] text-[var(--text-muted)]"
                              style={{ backgroundColor: 'var(--surface-subtle)' }}
                            >
                              Secure
                            </span>
                          )}
                          {ck.sameSite && (
                            <span
                              className="px-1 py-px rounded text-[9.5px] text-[var(--text-muted)]"
                              style={{ backgroundColor: 'var(--surface-subtle)' }}
                            >
                              {ck.sameSite}
                            </span>
                          )}
                          <span className="text-[10px] text-[var(--text-muted)] ml-auto">
                            {ck.expiresAt
                              ? new Date(ck.expiresAt).toLocaleDateString()
                              : t('cookieSessionBadge')}
                          </span>
                        </div>
                        {isEditing ? (
                          <input
                            autoFocus
                            value={editingValue}
                            onChange={(e) => setEditingValue(e.target.value)}
                            onBlur={() => handleSaveInlineEdit(ck.id)}
                            onKeyDown={(e) => {
                              if (e.key === 'Enter') handleSaveInlineEdit(ck.id);
                              else if (e.key === 'Escape') setEditingId(null);
                            }}
                            spellCheck={false}
                            className="w-full h-6 px-1.5 rounded font-mono-code text-[11px] outline-none text-[var(--text-primary)]"
                            style={{
                              backgroundColor: 'var(--surface-bg)',
                              border: '1px solid var(--border-focus)',
                            }}
                          />
                        ) : (
                          <div
                            onClick={() => {
                              setEditingId(ck.id);
                              setEditingValue(ck.value);
                            }}
                            title="Click to edit value"
                            className="font-mono-code text-[11px] text-[var(--text-secondary)] truncate cursor-text hover:text-[var(--text-primary)]"
                          >
                            {ck.value || <span className="opacity-40">(empty)</span>}
                          </div>
                        )}
                      </div>

                      <button
                        type="button"
                        onClick={() => handleDeleteCookie(ck.id)}
                        className="w-6 h-6 rounded-md flex items-center justify-center opacity-0 group-hover:opacity-80 hover:!opacity-100 hover:text-rose-500 cursor-pointer shrink-0"
                      >
                        <Trash2 size={12} />
                      </button>
                    </div>
                  );
                })
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

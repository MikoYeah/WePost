import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  CheckSquare,
  FileCode2,
  Globe,
  Loader2,
  Search,
  Square,
  Upload,
  X,
} from 'lucide-react';
import type { ApiResponse, ProxyMode } from '../types';
import type { ImportedCollectionResult } from '../utils/importers';
import { useI18n } from '../utils/i18n';
import { buildWsdlCollection, parseWsdlXml, type ParsedWsdlResult } from '../utils/wsdl';

interface WsdlImportModalProps {
  open: boolean;
  proxyMode: ProxyMode;
  customProxyUrl: string;
  noProxy: string;
  verifySsl: boolean;
  onImport: (result: ImportedCollectionResult) => void;
  onClose: () => void;
}

export function WsdlImportModal({
  open,
  proxyMode,
  customProxyUrl,
  noProxy,
  verifySsl,
  onImport,
  onClose,
}: WsdlImportModalProps) {
  const { lang } = useI18n();
  const isZh = lang === 'zh';

  const [mode, setMode] = useState<'url' | 'xml'>('url');
  const [wsdlUrl, setWsdlUrl] = useState('');
  const [rawXml, setRawXml] = useState('');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [parsed, setParsed] = useState<ParsedWsdlResult | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [collectionName, setCollectionName] = useState('');
  const [filterText, setFilterText] = useState('');
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !loading) onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, loading, onClose]);

  const filteredOps = useMemo(() => {
    if (!parsed) return [];
    const q = filterText.trim().toLowerCase();
    if (!q) return parsed.operations;
    return parsed.operations.filter(
      (op) =>
        op.name.toLowerCase().includes(q) ||
        op.portName.toLowerCase().includes(q) ||
        op.soapAction.toLowerCase().includes(q)
    );
  }, [parsed, filterText]);

  if (!open) return null;

  const applyParsed = (xmlText: string, sourceUrl?: string, fallbackName?: string) => {
    const res = parseWsdlXml(xmlText, sourceUrl);
    if (!res || res.operations.length === 0) {
      setParsed(null);
      setError(
        isZh
          ? '未能解析到有效的 WSDL 服务或 Operation，请确认内容是标准 WSDL 1.1/2.0 XML'
          : 'Could not parse any WSDL operations. Please verify the XML is valid WSDL 1.1/2.0.'
      );
      return;
    }
    setError(null);
    setParsed(res);
    setCollectionName(res.serviceName || fallbackName || 'WSDL Service');
    setSelectedIds(new Set(res.operations.map((o) => o.id)));
  };

  const handleFetchUrl = async () => {
    const target = wsdlUrl.trim();
    if (!target) {
      setError(isZh ? '请输入 WSDL 地址（如 http://host/service?wsdl）' : 'Please enter a WSDL URL');
      return;
    }
    setLoading(true);
    setError(null);
    try {
      const normalizedUrl = target.includes('://') ? target : `http://${target}`;
      const resp = await invoke<ApiResponse>('send_http_request', {
        payload: {
          requestId: `wsdl_fetch_${Date.now()}`,
          method: 'GET',
          url: normalizedUrl,
          headers: { Accept: 'application/xml, text/xml, */*' },
          body: null,
          multipart: null,
          timeoutMs: 20000,
          connectTimeoutMs: 8000,
          proxyMode,
          proxyUrl: proxyMode === 'custom' ? customProxyUrl : null,
          noProxy,
          verifySsl,
          followRedirects: true,
          clientCertPath: null,
          clientKeyPath: null,
          caCertPath: null,
          mtlsHostPattern: null,
        },
      });
      if (resp.status >= 400) {
        setError(
          isZh ? `拉取 WSDL 失败：HTTP ${resp.status}` : `Failed to fetch WSDL: HTTP ${resp.status}`
        );
        return;
      }
      setRawXml(resp.body);
      applyParsed(resp.body, normalizedUrl);
    } catch (e) {
      setError(isZh ? `拉取 WSDL 失败：${String(e)}` : `Failed to fetch WSDL: ${String(e)}`);
    } finally {
      setLoading(false);
    }
  };

  const handlePickFile = (file: File) => {
    const reader = new FileReader();
    reader.onload = () => {
      const text = String(reader.result || '');
      setRawXml(text);
      setMode('xml');
      applyParsed(text, undefined, file.name.replace(/\.(wsdl|xml)$/i, ''));
    };
    reader.readAsText(file);
  };

  const toggleAll = () => {
    if (!parsed) return;
    if (selectedIds.size === parsed.operations.length) {
      setSelectedIds(new Set());
    } else {
      setSelectedIds(new Set(parsed.operations.map((o) => o.id)));
    }
  };

  const handleConfirmImport = () => {
    if (!parsed || selectedIds.size === 0) return;
    const result = buildWsdlCollection(parsed, selectedIds, collectionName);
    onImport(result);
    onClose();
  };

  return (
    <div
      className="animate-wepost-backdrop fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/30 backdrop-blur-[2px] select-none"
      onClick={() => !loading && onClose()}
    >
      <div
        className="animate-wepost-modal w-full max-w-[740px] max-h-[86vh] rounded-[12px] border flex flex-col overflow-hidden"
        style={{
          backgroundColor: 'var(--surface-bg)',
          borderColor: 'var(--border-subtle)',
          boxShadow: 'var(--popover-shadow)',
        }}
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div
          className="h-12 px-4 border-b flex items-center justify-between gap-2 shrink-0"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <div className="flex items-center gap-2">
            <FileCode2 size={15} className="text-[var(--text-primary)]" />
            <span className="text-[13px] font-semibold text-[var(--text-primary)]">
              {isZh ? '导入 WSDL / SOAP 服务' : 'Import WSDL / SOAP Service'}
            </span>
          </div>
          <button
            type="button"
            disabled={loading}
            onClick={onClose}
            className="w-7 h-7 rounded-md flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <X size={14} />
          </button>
        </div>

        {/* Input Mode Tabs + File Button */}
        <div
          className="px-4 py-2.5 border-b flex items-center justify-between gap-2 shrink-0"
          style={{ borderColor: 'var(--border-hairline)', backgroundColor: 'var(--surface-subtle)' }}
        >
          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={() => setMode('url')}
              className={`h-6 px-2.5 rounded-[5px] text-[11.5px] font-medium flex items-center gap-1.5 cursor-pointer ${
                mode === 'url'
                  ? 'bg-[var(--surface-bg)] text-[var(--text-primary)] shadow-xs'
                  : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
              }`}
            >
              <Globe size={11.5} />
              <span>{isZh ? '从 ?wsdl URL 拉取' : 'Fetch from URL'}</span>
            </button>
            <button
              type="button"
              onClick={() => setMode('xml')}
              className={`h-6 px-2.5 rounded-[5px] text-[11.5px] font-medium flex items-center gap-1.5 cursor-pointer ${
                mode === 'xml'
                  ? 'bg-[var(--surface-bg)] text-[var(--text-primary)] shadow-xs'
                  : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
              }`}
            >
              <FileCode2 size={11.5} />
              <span>{isZh ? '粘贴 WSDL XML' : 'Paste WSDL XML'}</span>
            </button>
          </div>

          <div>
            <input
              ref={fileInputRef}
              type="file"
              accept=".wsdl,.xml,text/xml,application/xml"
              className="hidden"
              onChange={(e) => {
                const f = e.target.files?.[0];
                if (f) handlePickFile(f);
                e.target.value = '';
              }}
            />
            <button
              type="button"
              onClick={() => fileInputRef.current?.click()}
              className="h-6 px-2.5 rounded-[5px] border text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-bg)] flex items-center gap-1 cursor-pointer"
              style={{ borderColor: 'var(--border-subtle)' }}
            >
              <Upload size={11} />
              <span>{isZh ? '选择 .wsdl 文件' : 'Choose .wsdl File'}</span>
            </button>
          </div>
        </div>

        {/* Source Input */}
        <div className="p-4 space-y-3 overflow-y-auto flex-1 min-h-0 select-text">
          {mode === 'url' ? (
            <div className="flex items-center gap-2">
              <input
                value={wsdlUrl}
                onChange={(e) => setWsdlUrl(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !loading) void handleFetchUrl();
                }}
                placeholder="https://example.com/ws/OrderService?wsdl"
                className="flex-1 h-8 px-2.5 rounded-[7px] border text-[12px] font-mono-code bg-transparent text-[var(--text-primary)] focus:outline-none"
                style={{ borderColor: 'var(--border-subtle)' }}
              />
              <button
                type="button"
                disabled={loading}
                onClick={() => void handleFetchUrl()}
                className="h-8 px-3.5 rounded-[7px] text-[12px] font-medium bg-[var(--accent-solid)] text-[var(--accent-solid-fg)] disabled:opacity-50 flex items-center gap-1.5 cursor-pointer shrink-0"
              >
                {loading && <Loader2 size={12} className="animate-spin" />}
                <span>{isZh ? '解析 WSDL' : 'Fetch & Parse'}</span>
              </button>
            </div>
          ) : (
            <div className="space-y-2">
              <textarea
                value={rawXml}
                onChange={(e) => setRawXml(e.target.value)}
                placeholder={
                  isZh
                    ? '粘贴完整的 WSDL 1.1 / 2.0 XML 内容...'
                    : 'Paste full WSDL 1.1 / 2.0 XML content...'
                }
                spellCheck={false}
                className="w-full h-36 p-2.5 rounded-[8px] border text-[11.5px] font-mono-code bg-transparent text-[var(--text-primary)] focus:outline-none resize-none"
                style={{ borderColor: 'var(--border-subtle)' }}
              />
              <div className="flex justify-end">
                <button
                  type="button"
                  onClick={() => applyParsed(rawXml)}
                  className="h-7 px-3 rounded-[6px] text-[11.5px] font-medium bg-[var(--accent-solid)] text-[var(--accent-solid-fg)] cursor-pointer"
                >
                  {isZh ? '解析 XML' : 'Parse XML'}
                </button>
              </div>
            </div>
          )}

          {error && (
            <div className="px-3 py-2 rounded-[7px] text-[11.5px] bg-rose-500/10 text-rose-500 border border-rose-500/20">
              {error}
            </div>
          )}

          {/* Parsed Operations Preview */}
          {parsed && (
            <div
              className="rounded-[9px] border overflow-hidden"
              style={{ borderColor: 'var(--border-hairline)' }}
            >
              <div
                className="px-3 py-2 border-b flex items-center justify-between gap-2 flex-wrap"
                style={{
                  borderColor: 'var(--border-hairline)',
                  backgroundColor: 'var(--surface-subtle)',
                }}
              >
                <div className="flex items-center gap-2 min-w-0">
                  <span className="text-[11px] text-[var(--text-muted)]">
                    {isZh ? '集合名称' : 'Collection'}:
                  </span>
                  <input
                    value={collectionName}
                    onChange={(e) => setCollectionName(e.target.value)}
                    className="h-6 px-2 rounded border text-[11.5px] font-medium bg-[var(--surface-bg)] text-[var(--text-primary)] w-48"
                    style={{ borderColor: 'var(--border-subtle)' }}
                  />
                </div>
                <div className="flex items-center gap-2">
                  <div
                    className="flex items-center gap-1 h-6 px-2 rounded border bg-[var(--surface-bg)]"
                    style={{ borderColor: 'var(--border-subtle)' }}
                  >
                    <Search size={11} className="text-[var(--text-muted)]" />
                    <input
                      value={filterText}
                      onChange={(e) => setFilterText(e.target.value)}
                      placeholder={isZh ? '筛选方法...' : 'Filter operations...'}
                      className="text-[11px] bg-transparent text-[var(--text-primary)] focus:outline-none w-28"
                    />
                  </div>
                  <button
                    type="button"
                    onClick={toggleAll}
                    className="text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
                  >
                    {selectedIds.size === parsed.operations.length
                      ? isZh
                        ? '取消全选'
                        : 'Deselect All'
                      : isZh
                      ? '全选'
                      : 'Select All'}
                  </button>
                </div>
              </div>

              <div className="max-h-[260px] overflow-y-auto divide-y divide-[var(--border-hairline)]">
                {filteredOps.map((op) => {
                  const checked = selectedIds.has(op.id);
                  return (
                    <div
                      key={op.id}
                      onClick={() => {
                        setSelectedIds((prev) => {
                          const next = new Set(prev);
                          if (next.has(op.id)) next.delete(op.id);
                          else next.add(op.id);
                          return next;
                        });
                      }}
                      className="px-3 py-2 flex items-start gap-2.5 hover:bg-[var(--surface-hover)] cursor-pointer"
                    >
                      <span className="mt-0.5 text-[var(--text-secondary)] shrink-0">
                        {checked ? <CheckSquare size={14} /> : <Square size={14} />}
                      </span>
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-1.5 flex-wrap">
                          <span className="text-[10px] font-mono-code font-semibold px-1.5 py-0.5 rounded bg-blue-500/15 text-blue-600 dark:text-blue-400">
                            SOAP {op.soapVersion}
                          </span>
                          <span className="text-[12px] font-medium text-[var(--text-primary)]">
                            {op.name}
                          </span>
                          <span className="text-[10.5px] text-[var(--text-muted)]">
                            ({op.portName})
                          </span>
                        </div>
                        <div className="text-[10.5px] font-mono-code text-[var(--text-muted)] truncate mt-0.5">
                          {op.endpointUrl || '(no endpoint)'}
                          {op.soapAction ? ` · Action: ${op.soapAction}` : ''}
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}
        </div>

        {/* Footer */}
        <div
          className="h-12 px-4 border-t flex items-center justify-between shrink-0"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <span className="text-[11.5px] text-[var(--text-muted)]">
            {parsed
              ? isZh
                ? `已解析 ${parsed.operations.length} 个方法，已选 ${selectedIds.size} 个（自动生成 SOAP XML 信封与 SOAPAction）`
                : `Parsed ${parsed.operations.length} operation(s), ${selectedIds.size} selected`
              : isZh
              ? '支持 WSDL 1.1 / 2.0，自动识别 SOAP 1.1 / 1.2 并生成可调用 XML 模板'
              : 'Supports WSDL 1.1 / 2.0 with automatic SOAP 1.1 / 1.2 envelope generation'}
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="h-7 px-3 rounded-[6px] text-[12px] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] cursor-pointer"
            >
              {isZh ? '取消' : 'Cancel'}
            </button>
            <button
              type="button"
              disabled={!parsed || selectedIds.size === 0}
              onClick={handleConfirmImport}
              className="h-7 px-3.5 rounded-[6px] text-[12px] font-medium bg-[var(--accent-solid)] text-[var(--accent-solid-fg)] disabled:opacity-40 cursor-pointer"
            >
              {isZh ? `导入 ${selectedIds.size} 个接口` : `Import ${selectedIds.size} Endpoint(s)`}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

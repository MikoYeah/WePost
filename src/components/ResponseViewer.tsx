import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  Binary,
  Braces,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Code2,
  Cookie,
  Copy,
  Download,
  FileCode2,
  FileText,
  Hexagon,
  Loader2,
  Radio,
  Search,
  Sparkles,
  Square,
  Terminal,
  WrapText,
  XCircle,
} from 'lucide-react';
import type { CustomBackgroundConfig, LogoPreset, ResponseState, StoredCookie } from '../types';
import {
  detectResponseFormat,
  encodeToBase64,
  formatBytes,
  formatDuration,
  formatHexDump,
  prettyFormatMarkup,
  type ResponseFormat,
  tryPrettyJson,
} from '../utils/format';
import { extractAiStreamText, parseSetCookieHeader, parseSseEvents } from '../utils/cookies';
import { useI18n } from '../utils/i18n';
import { BackgroundLayer } from './BackgroundLayer';
import { CodeEditor, type CodeEditorHandle, type CodeLanguage } from './CodeEditor';
import { RequestErrorCard } from './RequestErrorCard';
import { TimelineView } from './TimelineView';
import { WePostLogo } from './WePostLogo';

interface ResponseViewerProps {
  response?: ResponseState;
  loading: boolean;
  dark: boolean;
  logoPreset?: LogoPreset;
  defaultWordWrap: boolean;
  splitHorizontal: boolean;
  collapsed: boolean;
  onToggleCollapse: () => void;
  editorFontSize: number;
  onZoomFontSize: (delta: number) => void;
  onResetFontSize: () => void;
  onCancelRequest?: () => void;
  onRetryRequest?: () => void;
  onRetryDirect?: () => void;
  onRetryWithTimeout?: (nextTimeoutMs: number) => void;
  onDisableSslAndRetry?: () => void;
  onOpenNetworkSettings?: () => void;
  onOpenCookies?: () => void;
  onNotify?: (msg: string) => void;
  customBackground?: CustomBackgroundConfig;
}

const FORMAT_META: Record<ResponseFormat, { label: string; icon: React.ReactNode }> = {
  json: { label: 'JSON', icon: <Braces size={12} /> },
  html: { label: 'HTML', icon: <Code2 size={12} /> },
  xml: { label: 'XML', icon: <FileCode2 size={12} /> },
  javascript: { label: 'JavaScript', icon: <FileCode2 size={12} /> },
  raw: { label: 'Raw', icon: <FileText size={12} /> },
  hex: { label: 'Hex', icon: <Hexagon size={12} /> },
  base64: { label: 'Base64', icon: <Binary size={12} /> },
};

export function ResponseViewer({
  response,
  loading,
  dark,
  logoPreset = 'sail',
  defaultWordWrap,
  splitHorizontal,
  collapsed,
  onToggleCollapse,
  editorFontSize,
  onZoomFontSize,
  onResetFontSize,
  onCancelRequest,
  onRetryRequest,
  onRetryDirect,
  onRetryWithTimeout,
  onDisableSslAndRetry,
  onOpenNetworkSettings,
  onOpenCookies,
  onNotify,
  customBackground,
}: ResponseViewerProps) {
  const { t } = useI18n();
  type RespSubTab = 'Body' | 'Stream' | 'Headers' | 'Cookies' | 'Timeline' | 'Console';
  const [subTab, setSubTab] = useState<RespSubTab>('Body');
  const [userPickedTabForSse, setUserPickedTabForSse] = useState<ResponseState | undefined>(undefined);
  const [sseViewMode, setSseViewMode] = useState<'auto' | 'ai' | 'events'>('auto');
  const [sseFilter, setSseFilter] = useState('');
  const [sseAutoScroll, setSseAutoScroll] = useState(true);
  const [loadingElapsedMs, setLoadingElapsedMs] = useState(0);

  useEffect(() => {
    if (!loading) {
      return;
    }
    const started = performance.now();
    const timer = window.setInterval(() => {
      setLoadingElapsedMs(Math.round(performance.now() - started));
    }, 100);
    return () => {
      window.clearInterval(timer);
      setLoadingElapsedMs(0);
    };
  }, [loading]);
  const [reasoningExpanded, setReasoningExpanded] = useState(false);
  const [copiedSseIdx, setCopiedSseIdx] = useState<number | null>(null);
  const [copiedAiText, setCopiedAiText] = useState(false);
  const sseScrollRef = useRef<HTMLDivElement | null>(null);
  const [formatOverride, setFormatOverride] = useState<{
    respRef: ResponseState | undefined;
    format: ResponseFormat;
  } | null>(null);
  const [previewOverride, setPreviewOverride] = useState<{
    respRef: ResponseState | undefined;
    enabled: boolean;
  } | null>(null);
  const [formatMenuOpen, setFormatMenuOpen] = useState(false);
  const [wordWrapOverride, setWordWrapOverride] = useState<boolean | null>(null);
  const wordWrap = wordWrapOverride ?? defaultWordWrap;
  const [copied, setCopied] = useState(false);
  const [headerFilter, setHeaderFilter] = useState('');
  const [copiedHeaderIdx, setCopiedHeaderIdx] = useState<number | null>(null);
  const [showZoomHud, setShowZoomHud] = useState(false);
  const [paneWidth, setPaneWidth] = useState(800);
  const paneRef = useRef<HTMLDivElement | null>(null);
  const editorRef = useRef<CodeEditorHandle | null>(null);
  const formatMenuRef = useRef<HTMLDivElement | null>(null);
  const bodyContainerRef = useRef<HTMLDivElement | null>(null);
  const zoomAccumRef = useRef(0);
  const prevFontSizeRef = useRef(editorFontSize);

  // Track actual pane width so horizontal-split & dragged panes adapt smoothly without clipping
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

  // Trackpad pinch-to-zoom (ctrlKey+wheel on macOS) & Cmd+Mouse Wheel zoom
  useEffect(() => {
    const el = bodyContainerRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      e.preventDefault();
      zoomAccumRef.current += -e.deltaY;
      const threshold = 16;
      if (Math.abs(zoomAccumRef.current) >= threshold) {
        const steps = Math.trunc(zoomAccumRef.current / threshold);
        zoomAccumRef.current -= steps * threshold;
        onZoomFontSize(steps * 0.5);
      }
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [onZoomFontSize]);

  // Brief tactile zoom HUD pill whenever editorFontSize changes
  useEffect(() => {
    if (prevFontSizeRef.current === editorFontSize) return;
    prevFontSizeRef.current = editorFontSize;
    const showTimer = setTimeout(() => setShowZoomHud(true), 0);
    const hideTimer = setTimeout(() => setShowZoomHud(false), 1200);
    return () => {
      clearTimeout(showTimer);
      clearTimeout(hideTimer);
    };
  }, [editorFontSize]);

  useEffect(() => {
    if (!formatMenuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (formatMenuRef.current && !formatMenuRef.current.contains(e.target as Node)) {
        setFormatMenuOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setFormatMenuOpen(false);
    };
    window.addEventListener('mousedown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [formatMenuOpen]);

  const isSuccessPayload = Boolean(response && !('error' in response));
  const okResp = isSuccessPayload && response && !('error' in response) ? response : null;

  const contentType = useMemo(() => {
    if (!okResp) return '';
    if (okResp.content_type) return okResp.content_type.toLowerCase();
    const hdr = okResp.headers.find(([k]) => k.toLowerCase() === 'content-type');
    return hdr ? hdr[1].toLowerCase() : '';
  }, [okResp]);

  const isImage = Boolean(okResp?.body_base64 && contentType.startsWith('image/'));
  const isSvg = Boolean(
    okResp && (contentType.includes('image/svg') || /^<svg[\s>]/i.test(okResp.body.trim()))
  );
  const isHtml = Boolean(
    okResp &&
      (contentType.includes('text/html') ||
        /^<!doctype\s+html/i.test(okResp.body.trim()) ||
        /^<html[\s>]/i.test(okResp.body.trim()))
  );
  const canVisualPreview = isImage || isHtml || isSvg;
  const isSse = Boolean(okResp?.is_sse || contentType.includes('text/event-stream'));

  const autoFormat = useMemo<ResponseFormat>(() => {
    if (!okResp) return 'json';
    if (isImage) return 'base64';
    return detectResponseFormat(okResp.body, contentType);
  }, [okResp, contentType, isImage]);

  const activeFormat: ResponseFormat =
    formatOverride && formatOverride.respRef === response ? formatOverride.format : autoFormat;

  const allowPreview = canVisualPreview || activeFormat === 'html';
  const previewEnabled: boolean =
    allowPreview &&
    (previewOverride && previewOverride.respRef === response ? previewOverride.enabled : isImage);

  const sseEvents = useMemo(
    () => (isSse && okResp ? parseSseEvents(okResp.body) : []),
    [isSse, okResp]
  );

  const aiStream = useMemo(() => extractAiStreamText(sseEvents), [sseEvents]);

  const filteredSseEvents = useMemo(() => {
    const q = sseFilter.trim().toLowerCase();
    if (!q) return sseEvents;
    return sseEvents.filter(
      (ev) => ev.event.toLowerCase().includes(q) || ev.data.toLowerCase().includes(q)
    );
  }, [sseEvents, sseFilter]);

  const parsedResponseCookies = useMemo(() => {
    if (!okResp) return [] as { cookie: StoredCookie; fromRedirect: boolean }[];
    const list: { cookie: StoredCookie; fromRedirect: boolean }[] = [];
    if (okResp.redirect_cookies) {
      for (const [hopUrl, rawSetCookie] of okResp.redirect_cookies) {
        const parsed = parseSetCookieHeader(rawSetCookie, hopUrl);
        if (parsed) list.push({ cookie: parsed, fromRedirect: true });
      }
    }
    const baseUrl = okResp.timeline?.final_url || okResp.timeline?.request_url || 'https://localhost/';
    for (const [hk, hv] of okResp.headers) {
      if (hk.toLowerCase() === 'set-cookie') {
        const parsed = parseSetCookieHeader(hv, baseUrl);
        if (parsed) list.push({ cookie: parsed, fromRedirect: false });
      }
    }
    return list;
  }, [okResp]);

  // Auto-open Stream tab when an SSE response starts, unless user explicitly clicked another tab for this response
  const effectiveTab: RespSubTab =
    isSse && userPickedTabForSse !== response
      ? 'Stream'
      : subTab === 'Stream' && !isSse
      ? 'Body'
      : subTab === 'Cookies' && parsedResponseCookies.length === 0
      ? 'Body'
      : subTab;

  const activeSseView: 'ai' | 'events' =
    sseViewMode === 'auto' ? (aiStream.isAiStream ? 'ai' : 'events') : sseViewMode;

  useEffect(() => {
    if (!sseAutoScroll || effectiveTab !== 'Stream') return;
    const el = sseScrollRef.current;
    if (el) {
      el.scrollTop = el.scrollHeight;
    }
  }, [sseEvents.length, aiStream.content.length, sseAutoScroll, effectiveTab]);

  const { displayBody, editorLang } = useMemo<{
    displayBody: string;
    editorLang: CodeLanguage;
  }>(() => {
    if (!okResp) return { displayBody: '', editorLang: 'text' };
    switch (activeFormat) {
      case 'json': {
        const parsed = tryPrettyJson(okResp.body);
        return { displayBody: parsed.formatted, editorLang: 'json' };
      }
      case 'html':
        return { displayBody: prettyFormatMarkup(okResp.body), editorLang: 'html' };
      case 'xml':
        return { displayBody: prettyFormatMarkup(okResp.body), editorLang: 'xml' };
      case 'javascript':
        return { displayBody: okResp.body, editorLang: 'javascript' };
      case 'hex':
        return {
          displayBody: formatHexDump(okResp.body, okResp.body_base64),
          editorLang: 'text',
        };
      case 'base64':
        return {
          displayBody: encodeToBase64(okResp.body, okResp.body_base64),
          editorLang: 'text',
        };
      case 'raw':
      default:
        return { displayBody: okResp.body, editorLang: 'text' };
    }
  }, [okResp, activeFormat]);

  const filteredHeaders = useMemo(() => {
    if (!okResp) return [];
    const q = headerFilter.trim().toLowerCase();
    if (!q) return okResp.headers;
    return okResp.headers.filter(
      ([k, v]) => k.toLowerCase().includes(q) || v.toLowerCase().includes(q)
    );
  }, [okResp, headerFilter]);

  const handleCopy = () => {
    if (!okResp) return;
    navigator.clipboard.writeText(displayBody).catch(() => {});
    setCopied(true);
    setTimeout(() => setCopied(false), 1400);
  };

  const handleDownload = () => {
    if (!okResp) return;
    let blob: Blob;
    let ext = 'txt';
    if (isImage && okResp.body_base64) {
      const bin = atob(okResp.body_base64);
      const arr = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
      const mime = contentType.split(';')[0] || 'image/png';
      ext = mime.split('/')[1] || 'png';
      blob = new Blob([arr], { type: mime });
    } else {
      if (activeFormat === 'json') ext = 'json';
      else if (activeFormat === 'html') ext = 'html';
      else if (activeFormat === 'xml') ext = 'xml';
      else if (activeFormat === 'javascript') ext = 'js';
      blob = new Blob([displayBody], { type: contentType || 'text/plain;charset=utf-8' });
    }
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `wepost-response-${Date.now()}.${ext}`;
    a.click();
    URL.revokeObjectURL(url);
    onNotify?.(`Downloaded (.${ext})`);
  };

  const handleCopyHeader = (idx: number, k: string, v: string) => {
    navigator.clipboard.writeText(`${k}: ${v}`).catch(() => {});
    setCopiedHeaderIdx(idx);
    setTimeout(() => setCopiedHeaderIdx(null), 1100);
  };

  const statusTone = okResp
    ? okResp.status >= 200 && okResp.status < 300
      ? 'bg-emerald-500/12 text-emerald-700 dark:text-emerald-300'
      : okResp.status >= 300 && okResp.status < 400
      ? 'bg-amber-500/12 text-amber-700 dark:text-amber-300'
      : 'bg-rose-500/12 text-rose-700 dark:text-rose-300'
    : '';

  const scriptReport = okResp?.scriptReport;
  const totalTests = scriptReport?.tests.length ?? 0;
  const failedTests = scriptReport?.tests.filter((tr) => !tr.passed).length ?? 0;
  const hasScriptActivity = Boolean(
    scriptReport &&
      (scriptReport.logs.length > 0 ||
        scriptReport.tests.length > 0 ||
        scriptReport.envUpdates.length > 0 ||
        scriptReport.preError ||
        scriptReport.postError)
  );

  const tabs: RespSubTab[] = [
    ...(isSse ? (['Stream'] as const) : []),
    'Body',
    'Headers',
    ...(parsedResponseCookies.length > 0 ? (['Cookies'] as const) : []),
    'Timeline',
    'Console',
  ];

  const primaryFormats: ResponseFormat[] = ['json', 'html', 'xml', 'javascript'];
  const rawFormats: ResponseFormat[] = ['raw', 'hex', 'base64'];

  const isCompact = paneWidth > 0 && paneWidth < 640;
  const isUltraNarrow = paneWidth > 0 && paneWidth < 370;
  const showCopyLabel = paneWidth >= 780;

  const statusMetricsNode = okResp ? (
    <div className="flex items-center gap-1.5 font-mono-code text-[11px] tabular-nums animate-wepost-content whitespace-nowrap shrink-0">
      {okResp.streaming && (
        <span className="px-1.5 py-0.5 rounded-[5px] bg-emerald-500/12 text-emerald-600 dark:text-emerald-400 font-medium flex items-center gap-1">
          <span className="w-1.5 h-1.5 rounded-full bg-emerald-500 animate-pulse" />
          {t('sseStreaming')}
        </span>
      )}
      <span
        className={`px-1.5 py-0.5 rounded-[5px] font-semibold ${statusTone}`}
        title={okResp.status_text ? `${okResp.status} ${okResp.status_text}` : String(okResp.status)}
      >
        {okResp.status}
        {!isUltraNarrow && okResp.status_text ? ` ${okResp.status_text}` : ''}
      </span>
      <button
        type="button"
        onClick={() => {
          if (collapsed) onToggleCollapse();
          setSubTab('Timeline');
        }}
        title={t('timelineWaterfall')}
        className="text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:underline underline-offset-2 transition-colors cursor-pointer"
      >
        {formatDuration(okResp.duration_ms)}
      </button>
      <span className="text-[var(--text-muted)]">{formatBytes(okResp.size_bytes)}</span>
    </div>
  ) : null;

  const bodyToolsNode =
    okResp && !collapsed && effectiveTab === 'Body' ? (
      <div className="flex items-center gap-0.5 shrink-0">
        {/* Format & Preview Switcher Dropdown */}
        <div ref={formatMenuRef} className="relative mr-0.5">
          <button
            type="button"
            onClick={() => setFormatMenuOpen((o) => !o)}
            className="h-6 px-2 rounded-[5px] border flex items-center gap-1 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer whitespace-nowrap"
            style={{
              borderColor: formatMenuOpen ? 'var(--border-focus)' : 'var(--border-subtle)',
              backgroundColor: 'var(--surface-bg)',
            }}
          >
            <span className="text-[var(--text-muted)]">{FORMAT_META[activeFormat].icon}</span>
            <span>{previewEnabled ? t('preview') : FORMAT_META[activeFormat].label}</span>
            <ChevronDown
              size={11}
              className={`text-[var(--text-muted)] transition-transform duration-150 ${
                formatMenuOpen ? 'rotate-180' : ''
              }`}
            />
          </button>

          {formatMenuOpen && (
            <div
              className={`animate-wepost-pop absolute ${
                isUltraNarrow ? 'left-0' : 'right-0'
              } top-7 w-44 rounded-[8px] p-1 z-40 border text-xs select-none`}
              style={{
                backgroundColor: 'var(--surface-elevated)',
                borderColor: 'var(--border-subtle)',
                boxShadow: 'var(--popover-shadow)',
              }}
            >
              {/* Preview Switch — Shown only for visually renderable formats (HTML / SVG / Image) */}
              {allowPreview && (
                <>
                  <div className="px-2.5 py-1.5 flex items-center justify-between gap-2">
                    <span className="text-[12px] text-[var(--text-secondary)]">
                      {t('preview')}
                    </span>
                    <button
                      type="button"
                      role="switch"
                      aria-checked={previewEnabled}
                      onClick={() => {
                        setPreviewOverride({
                          respRef: response,
                          enabled: !previewEnabled,
                        });
                        setFormatMenuOpen(false);
                      }}
                      className="w-8 h-[18px] rounded-full p-0.5 transition-colors cursor-pointer flex items-center shrink-0 border"
                      style={{
                        backgroundColor: previewEnabled
                          ? 'var(--accent-solid)'
                          : 'var(--surface-subtle)',
                        borderColor: previewEnabled ? 'transparent' : 'var(--border-subtle)',
                      }}
                    >
                      <span
                        className={`w-3.5 h-3.5 rounded-full transition-transform duration-150 shadow-xs ${
                          previewEnabled ? 'translate-x-3.5' : 'translate-x-0'
                        }`}
                        style={{
                          backgroundColor: previewEnabled
                            ? 'var(--accent-solid-fg)'
                            : 'var(--surface-bg)',
                        }}
                      />
                    </button>
                  </div>

                  <div
                    className="my-1 h-px"
                    style={{ backgroundColor: 'var(--border-hairline)' }}
                  />
                </>
              )}

              {/* Structured Formats */}
              {primaryFormats.map((fmt) => {
                const selected = !previewEnabled && activeFormat === fmt;
                return (
                  <button
                    key={fmt}
                    type="button"
                    onClick={() => {
                      setPreviewOverride({ respRef: response, enabled: false });
                      setFormatOverride({ respRef: response, format: fmt });
                      setFormatMenuOpen(false);
                    }}
                    className={`w-full px-2.5 py-1.5 rounded-[5px] flex items-center justify-between gap-2 transition-colors cursor-pointer ${
                      selected
                        ? 'text-[var(--text-primary)] font-medium'
                        : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                    }`}
                    style={{
                      backgroundColor: selected ? 'var(--surface-active)' : undefined,
                    }}
                  >
                    <span className="flex items-center gap-2">
                      <span className="text-[var(--text-muted)]">{FORMAT_META[fmt].icon}</span>
                      <span>{FORMAT_META[fmt].label}</span>
                    </span>
                    {selected && <Check size={12} />}
                  </button>
                );
              })}

              <div className="my-1 h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

              {/* Low-level Inspection Formats */}
              {rawFormats.map((fmt) => {
                const selected = !previewEnabled && activeFormat === fmt;
                return (
                  <button
                    key={fmt}
                    type="button"
                    onClick={() => {
                      setPreviewOverride({ respRef: response, enabled: false });
                      setFormatOverride({ respRef: response, format: fmt });
                      setFormatMenuOpen(false);
                    }}
                    className={`w-full px-2.5 py-1.5 rounded-[5px] flex items-center justify-between gap-2 transition-colors cursor-pointer ${
                      selected
                        ? 'text-[var(--text-primary)] font-medium'
                        : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                    }`}
                    style={{
                      backgroundColor: selected ? 'var(--surface-active)' : undefined,
                    }}
                  >
                    <span className="flex items-center gap-2">
                      <span className="text-[var(--text-muted)]">{FORMAT_META[fmt].icon}</span>
                      <span>{FORMAT_META[fmt].label}</span>
                    </span>
                    {selected && <Check size={12} />}
                  </button>
                );
              })}
            </div>
          )}
        </div>

        {!previewEnabled && (
          <button
            type="button"
            title={t('searchResponse')}
            onClick={() => editorRef.current?.openSearch()}
            className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
          >
            <Search size={12} />
          </button>
        )}
        {!previewEnabled && activeFormat !== 'hex' && (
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
        )}
        <button
          type="button"
          title={t('downloadResponse')}
          onClick={handleDownload}
          className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
        >
          <Download size={12} />
        </button>
        <button
          type="button"
          title={copied ? t('copied') : t('copy')}
          onClick={handleCopy}
          className={`h-6 rounded-[5px] flex items-center justify-center gap-1 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer whitespace-nowrap ${
            showCopyLabel ? 'px-2' : 'w-6'
          }`}
        >
          {copied ? <Check size={11.5} className="text-emerald-500" /> : <Copy size={11.5} />}
          {showCopyLabel && <span>{copied ? t('copied') : t('copy')}</span>}
        </button>
      </div>
    ) : null;

  // Horizontal collapsed mode: compact 34px vertical rail on the right
  if (collapsed && splitHorizontal) {
    return (
      <div
        onClick={onToggleCollapse}
        title={t('expandResponse')}
        className="w-[34px] h-full shrink-0 flex flex-col items-center pt-2.5 gap-3 cursor-pointer hover:bg-[var(--surface-hover)] transition-colors select-none"
        style={{ backgroundColor: 'var(--shell-bg)' }}
      >
        <span className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)]">
          <ChevronLeft size={14} />
        </span>
        {okResp && (
          <span className={`px-1 py-0.5 rounded-[4px] font-mono-code text-[10px] font-semibold ${statusTone}`}>
            {okResp.status}
          </span>
        )}
        <span
          className="text-[11px] font-medium text-[var(--text-muted)] tracking-wider"
          style={{ writingMode: 'vertical-rl' }}
        >
          {t('responsePaneLabel')}
        </span>
      </div>
    );
  }

  return (
    <div ref={paneRef} className="relative flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden">
      <BackgroundLayer
        config={customBackground}
        active={customBackground?.scope === 'response'}
        dark={dark}
      />
      {/* Response Sub-bar (Row 1: always h-9 to align with RequestEditor across split divider) */}
      <div
        className={`h-9 px-3 flex items-center justify-between gap-2 shrink-0 ${
          collapsed ? '' : 'border-b'
        }`}
        style={{ borderColor: 'var(--border-hairline)' }}
      >
        <div className="flex items-center gap-0.5 h-full min-w-0 flex-1 overflow-x-auto no-scrollbar">
          {tabs.map((tab) => {
            const isActive = effectiveTab === tab;
            const headerCount = tab === 'Headers' && okResp ? okResp.headers.length : undefined;
            return (
              <button
                key={tab}
                type="button"
                onClick={() => {
                  if (collapsed) onToggleCollapse();
                  if (isSse) setUserPickedTabForSse(response);
                  setSubTab(tab);
                }}
                className={`relative h-full px-2.5 flex items-center gap-1.5 text-[12px] transition-colors cursor-pointer whitespace-nowrap shrink-0 ${
                  isActive
                    ? 'text-[var(--text-primary)] font-medium'
                    : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                }`}
              >
                {tab === 'Stream' && (
                  <Radio
                    size={11.5}
                    className={okResp?.streaming ? 'text-emerald-500 animate-pulse' : ''}
                  />
                )}
                {tab === 'Cookies' && <Cookie size={11.5} />}
                {tab === 'Timeline' && <Activity size={11.5} />}
                {tab === 'Console' && <Terminal size={11.5} />}
                <span>
                  {tab === 'Stream'
                    ? t('sseStreamTab')
                    : tab === 'Body'
                    ? t('responseBodyTab')
                    : tab === 'Headers'
                    ? t('responseHeadersTab')
                    : tab === 'Cookies'
                    ? t('responseCookiesTab')
                    : tab === 'Timeline'
                    ? t('timelineTab')
                    : t('consoleTab')}
                </span>
                {tab === 'Cookies' && (
                  <span
                    className="px-1.5 py-px rounded-full text-[10px] font-mono-code tabular-nums"
                    style={{
                      backgroundColor: 'var(--surface-subtle)',
                      color: 'var(--text-secondary)',
                    }}
                  >
                    {parsedResponseCookies.length}
                  </span>
                )}
                {tab === 'Stream' && (
                  <span
                    className="px-1.5 py-px rounded-full text-[10px] font-mono-code tabular-nums"
                    style={{
                      backgroundColor: 'var(--surface-subtle)',
                      color: 'var(--text-secondary)',
                    }}
                  >
                    {sseEvents.length}
                  </span>
                )}
                {tab === 'Console' && hasScriptActivity && (
                  <span
                    className={`px-1.5 py-px rounded-full text-[10px] font-mono-code tabular-nums ${
                      failedTests > 0 || scriptReport?.preError || scriptReport?.postError
                        ? 'bg-rose-500/12 text-rose-600 dark:text-rose-400'
                        : 'bg-emerald-500/12 text-emerald-600 dark:text-emerald-400'
                    }`}
                  >
                    {totalTests > 0
                      ? `${totalTests - failedTests}/${totalTests}`
                      : scriptReport?.logs.length || scriptReport?.envUpdates.length}
                  </span>
                )}
                {headerCount !== undefined && headerCount > 0 && (
                  <span
                    className="px-1.5 py-px rounded-full text-[10px] font-mono-code tabular-nums"
                    style={{
                      backgroundColor: 'var(--surface-subtle)',
                      color: 'var(--text-secondary)',
                    }}
                  >
                    {headerCount}
                  </span>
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

        {/* Right Controls: Single-row in wide pane; Collapse (+ compact status if vertically collapsed) in narrow pane */}
        <div className="flex items-center gap-1.5 shrink-0">
          {!isCompact && okResp && (
            <>
              {statusMetricsNode}
              {bodyToolsNode && (
                <div
                  className="pl-1.5 border-l"
                  style={{ borderColor: 'var(--border-hairline)' }}
                >
                  {bodyToolsNode}
                </div>
              )}
            </>
          )}

          {isCompact && collapsed && okResp && (
            <span className={`px-1.5 py-0.5 rounded-[5px] font-mono-code text-[10.5px] font-semibold ${statusTone}`}>
              {okResp.status}
            </span>
          )}

          {/* Adaptive Collapse / Expand Response Pane Button */}
          <button
            type="button"
            title={collapsed ? t('expandResponse') : t('collapseResponse')}
            onClick={onToggleCollapse}
            className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer shrink-0"
          >
            {splitHorizontal ? (
              <ChevronRight size={13.5} />
            ) : collapsed ? (
              <ChevronUp size={13.5} />
            ) : (
              <ChevronDown size={13.5} />
            )}
          </button>
        </div>
      </div>

      {/* Compact Row 2: Dedicated Meta & Tools Strip for Horizontal Split / Narrow Panes */}
      {isCompact && !collapsed && okResp && (
        <div
          className="min-h-[32px] px-3 py-1 border-b flex items-center justify-between gap-2 flex-wrap shrink-0"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--surface-bg)',
          }}
        >
          {statusMetricsNode}
          {bodyToolsNode}
        </div>
      )}

      {/* Response Body / Preview / Headers / Empty / Loading (hidden cleanly when vertically collapsed) */}
      {!collapsed && (
      <div ref={bodyContainerRef} className="flex-1 min-h-0 overflow-hidden relative">
        {/* Tactile Font Size Zoom HUD (Trackpad Pinch / ⌘+Wheel / ⌘+ / ⌘- / ⌘0) */}
        {showZoomHud && (
          <button
            type="button"
            onClick={onResetFontSize}
            title="⌘0"
            className="animate-wepost-pop absolute bottom-3 right-3 z-30 h-6 px-2.5 rounded-[5px] border font-mono-code text-[11px] tabular-nums text-[var(--text-primary)] cursor-pointer"
            style={{
              backgroundColor: 'var(--surface-elevated)',
              borderColor: 'var(--border-subtle)',
              boxShadow: 'var(--popover-shadow)',
            }}
          >
            {editorFontSize}px
          </button>
        )}
        {/* Razor-thin indeterminate progress shimmer bar while request is in flight */}
        {loading && (
          <div className="absolute top-0 left-0 right-0 h-[1.5px] overflow-hidden z-20 pointer-events-none">
            <div
              className="h-full w-1/2 animate-wepost-progress rounded-full"
              style={{ backgroundColor: 'var(--accent-solid)', opacity: 0.75 }}
            />
          </div>
        )}

        {loading && !okResp?.streaming && (
          <div className="h-full flex flex-col items-center justify-center gap-2.5 text-xs text-[var(--text-muted)] animate-wepost-content">
            <Loader2 size={17} className="animate-spin text-[var(--text-secondary)]" />
            <div className="flex items-center gap-1.5">
              <span>{t('sendingRequest')}</span>
              {loadingElapsedMs >= 200 && (
                <span className="font-mono-code tabular-nums text-[11px] text-[var(--text-secondary)]">
                  {(loadingElapsedMs / 1000).toFixed(1)}s
                </span>
              )}
            </div>
          </div>
        )}

        {!loading && !response && (
          <div className="h-full flex flex-col items-center justify-center gap-3 px-6 text-center">
            <div
              className="w-9 h-9 rounded-[8px] flex items-center justify-center"
              style={{ backgroundColor: 'var(--surface-subtle)' }}
            >
              <WePostLogo preset={logoPreset} size={16} className="text-[var(--text-secondary)]" />
            </div>
            <div className="text-[13px] font-medium text-[var(--text-primary)]">
              {t('readyToSend')}
            </div>
            <div className="flex items-center flex-wrap justify-center gap-3 text-[11px] text-[var(--text-muted)]">
              <span className="flex items-center gap-1">
                <kbd
                  className="px-1.5 py-0.5 rounded-[4px] font-mono-code text-[10.5px]"
                  style={{ backgroundColor: 'var(--surface-subtle)' }}
                >
                  ⌘↵
                </kbd>
                {t('shortcutSend')}
              </span>
              <span className="flex items-center gap-1">
                <kbd
                  className="px-1.5 py-0.5 rounded-[4px] font-mono-code text-[10.5px]"
                  style={{ backgroundColor: 'var(--surface-subtle)' }}
                >
                  ⌘K
                </kbd>
                {t('shortcutQuickSwitch')}
              </span>
              <span className="flex items-center gap-1">
                <kbd
                  className="px-1.5 py-0.5 rounded-[4px] font-mono-code text-[10.5px]"
                  style={{ backgroundColor: 'var(--surface-subtle)' }}
                >
                  ⌘S
                </kbd>
                {t('shortcutSave')}
              </span>
            </div>
          </div>
        )}

        {!loading && response && 'error' in response && (
          <RequestErrorCard
            error={response.error}
            meta={response.meta}
            onRetry={onRetryRequest}
            onRetryDirect={onRetryDirect}
            onRetryWithTimeout={onRetryWithTimeout}
            onDisableSslAndRetry={onDisableSslAndRetry}
            onOpenNetworkSettings={onOpenNetworkSettings}
            onNotify={onNotify}
          />
        )}

        {(!loading || okResp?.streaming) && okResp && effectiveTab === 'Stream' && (
          <div className="h-full flex flex-col min-h-0 animate-wepost-content">
            {/* SSE Live Toolbar */}
            <div
              className="px-3 py-2 border-b flex items-center justify-between gap-2 flex-wrap shrink-0"
              style={{
                borderColor: 'var(--border-hairline)',
                backgroundColor: 'var(--surface-bg)',
              }}
            >
              <div className="flex items-center gap-2 min-w-0 flex-wrap">
                {aiStream.isAiStream && (
                  <div
                    className="inline-flex p-0.5 rounded-[6px]"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    <button
                      type="button"
                      onClick={() => setSseViewMode('ai')}
                      className={`h-6 px-2 rounded-[4px] text-[11px] flex items-center gap-1 transition-colors cursor-pointer ${
                        activeSseView === 'ai'
                          ? 'text-[var(--text-primary)] font-medium shadow-xs'
                          : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                      }`}
                      style={{ backgroundColor: activeSseView === 'ai' ? 'var(--surface-bg)' : undefined }}
                    >
                      <Sparkles size={11} />
                      <span>{t('sseAiView')}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setSseViewMode('events')}
                      className={`h-6 px-2 rounded-[4px] text-[11px] flex items-center gap-1 transition-colors cursor-pointer ${
                        activeSseView === 'events'
                          ? 'text-[var(--text-primary)] font-medium shadow-xs'
                          : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                      }`}
                      style={{ backgroundColor: activeSseView === 'events' ? 'var(--surface-bg)' : undefined }}
                    >
                      <span>{t('sseEventsView')}</span>
                      <span className="font-mono-code text-[10px] opacity-75">{sseEvents.length}</span>
                    </button>
                  </div>
                )}

                {activeSseView === 'events' && (
                  <div
                    className="flex items-center gap-1.5 px-2 h-6 rounded-[5px] text-xs min-w-[140px]"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    <Search size={11} className="text-[var(--text-muted)] shrink-0" />
                    <input
                      value={sseFilter}
                      onChange={(e) => setSseFilter(e.target.value)}
                      placeholder={t('sseFilterPlaceholder')}
                      className="bg-transparent outline-none w-36 text-[11px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                    />
                  </div>
                )}

                {aiStream.model && (
                  <span
                    className="px-1.5 py-0.5 rounded-[4px] font-mono-code text-[10.5px] text-[var(--text-secondary)]"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    {aiStream.model}
                  </span>
                )}

                {aiStream.done && !okResp.streaming && (
                  <span className="px-1.5 py-0.5 rounded-[4px] font-mono-code text-[10px] font-semibold bg-emerald-500/12 text-emerald-700 dark:text-emerald-300">
                    {aiStream.finishReason ? aiStream.finishReason.toUpperCase() : t('sseDoneBadge')}
                  </span>
                )}
              </div>

              <div className="flex items-center gap-1.5 shrink-0">
                <button
                  type="button"
                  onClick={() => setSseAutoScroll((v) => !v)}
                  className={`h-6 px-2 rounded-[5px] text-[11px] transition-colors cursor-pointer ${
                    sseAutoScroll
                      ? 'text-[var(--text-primary)] bg-[var(--surface-subtle)]'
                      : 'text-[var(--text-muted)] hover:bg-[var(--surface-hover)]'
                  }`}
                >
                  {t('sseAutoScroll')}
                </button>

                {activeSseView === 'ai' && (aiStream.content || aiStream.reasoning) && (
                  <button
                    type="button"
                    onClick={() => {
                      navigator.clipboard.writeText(aiStream.content || aiStream.reasoning).catch(() => {});
                      setCopiedAiText(true);
                      setTimeout(() => setCopiedAiText(false), 1200);
                    }}
                    className="h-6 px-2 rounded-[5px] text-[11px] flex items-center gap-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                  >
                    {copiedAiText ? <Check size={11} className="text-emerald-500" /> : <Copy size={11} />}
                    <span>{copiedAiText ? t('copied') : t('sseCopyText')}</span>
                  </button>
                )}

                {okResp.streaming && onCancelRequest && (
                  <button
                    type="button"
                    onClick={onCancelRequest}
                    className="h-6 px-2 rounded-[5px] text-[11px] font-medium flex items-center gap-1 bg-rose-500/12 text-rose-600 dark:text-rose-400 hover:bg-rose-500/20 cursor-pointer"
                  >
                    <Square size={10} className="fill-current" />
                    <span>{t('sseStopStream')}</span>
                  </button>
                )}
              </div>
            </div>

            {/* Stream Body */}
            <div ref={sseScrollRef} className="flex-1 overflow-y-auto p-3 select-text">
              {activeSseView === 'ai' && aiStream.isAiStream ? (
                <div className="space-y-3">
                  {aiStream.reasoning && (
                    <div
                      className="rounded-[6px] border overflow-hidden"
                      style={{
                        borderColor: 'var(--border-hairline)',
                        backgroundColor: 'var(--surface-subtle)',
                      }}
                    >
                      <button
                        type="button"
                        onClick={() => setReasoningExpanded((v) => !v)}
                        className="w-full px-3 py-1.5 flex items-center justify-between text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
                      >
                        <span className="flex items-center gap-1.5">
                          <Sparkles size={11} />
                          {t('sseReasoningLabel')}
                        </span>
                        <ChevronDown
                          size={12}
                          className={`transition-transform ${reasoningExpanded ? 'rotate-180' : ''}`}
                        />
                      </button>
                      {reasoningExpanded && (
                        <div
                          className="px-3 py-2 border-t text-[12px] leading-relaxed text-[var(--text-secondary)] whitespace-pre-wrap break-words font-mono-code"
                          style={{ borderColor: 'var(--border-hairline)' }}
                        >
                          {aiStream.reasoning}
                        </div>
                      )}
                    </div>
                  )}

                  <div
                    className="rounded-[8px] border p-4 text-[13px] leading-relaxed text-[var(--text-primary)] whitespace-pre-wrap break-words"
                    style={{
                      borderColor: 'var(--border-hairline)',
                      backgroundColor: 'var(--surface-bg)',
                    }}
                  >
                    {aiStream.content}
                    {okResp.streaming && (
                      <span className="inline-block w-1.5 h-3.5 ml-0.5 align-middle bg-[var(--text-primary)] animate-pulse rounded-[1px]" />
                    )}
                  </div>
                </div>
              ) : filteredSseEvents.length === 0 ? (
                <div className="h-full flex items-center justify-center text-xs text-[var(--text-muted)]">
                  {okResp.streaming ? t('sseStreaming') : 'No SSE frames received'}
                </div>
              ) : (
                <div className="space-y-1.5">
                  {filteredSseEvents.map((ev, idx) => {
                    const { formatted, isJson } = tryPrettyJson(ev.data);
                    return (
                      <div
                        key={`${ev.id ?? idx}_${idx}`}
                        className="group rounded-[6px] px-3 py-2 border text-xs"
                        style={{
                          borderColor: 'var(--border-hairline)',
                          backgroundColor: 'var(--surface-bg)',
                        }}
                      >
                        <div className="flex items-center justify-between gap-2 pb-1 text-[10.5px] text-[var(--text-muted)] font-mono-code">
                          <span className="flex items-center gap-2">
                            <span className="font-semibold text-[var(--text-primary)]">#{idx + 1}</span>
                            <span
                              className="px-1.5 py-px rounded-[4px]"
                              style={{ backgroundColor: 'var(--surface-subtle)' }}
                            >
                              {ev.event}
                            </span>
                            {ev.id && <span>id: {ev.id}</span>}
                            {ev.retry !== undefined && <span>retry: {ev.retry}ms</span>}
                          </span>
                          <button
                            type="button"
                            onClick={() => {
                              navigator.clipboard.writeText(isJson ? formatted : ev.data).catch(() => {});
                              setCopiedSseIdx(idx);
                              setTimeout(() => setCopiedSseIdx(null), 1000);
                            }}
                            className="opacity-0 group-hover:opacity-100 w-5 h-5 rounded-[4px] flex items-center justify-center hover:bg-[var(--surface-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                          >
                            {copiedSseIdx === idx ? <Check size={11} className="text-emerald-500" /> : <Copy size={11} />}
                          </button>
                        </div>
                        <pre className="font-mono-code text-[11.5px] whitespace-pre-wrap break-words text-[var(--text-primary)] m-0">
                          {isJson ? formatted : ev.data}
                        </pre>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </div>
        )}

        {(!loading || okResp?.streaming) && okResp && effectiveTab === 'Body' && (
          previewEnabled ? (
            <div className="h-full w-full overflow-auto animate-wepost-content">
              {isImage && okResp.body_base64 ? (
                <div className="h-full flex flex-col items-center justify-center p-6 gap-3">
                  <img
                    src={`data:${contentType.split(';')[0]};base64,${okResp.body_base64}`}
                    alt="Response preview"
                    className="max-w-full max-h-[82%] rounded-[6px] border object-contain"
                    style={{ borderColor: 'var(--border-hairline)' }}
                  />
                  <span className="text-[11px] font-mono-code text-[var(--text-muted)]">
                    {contentType} · {formatBytes(okResp.size_bytes)}
                  </span>
                </div>
              ) : isHtml || isSvg ? (
                <iframe
                  title="Response Preview"
                  sandbox=""
                  srcDoc={
                    isSvg
                      ? `<!doctype html><html><body style="margin:0;display:flex;align-items:center;justify-content:center;min-height:100vh;background:#fff">${okResp.body}</body></html>`
                      : okResp.body
                  }
                  className="w-full h-full border-0 bg-white"
                />
              ) : (
                <div className="p-4 text-[13px] leading-relaxed text-[var(--text-primary)] whitespace-pre-wrap break-words select-text">
                  {displayBody}
                </div>
              )}
            </div>
          ) : (
            <div className="h-full w-full animate-wepost-content">
              <CodeEditor
                ref={editorRef}
                value={displayBody}
                language={editorLang}
                readOnly={true}
                dark={dark}
                wordWrap={activeFormat === 'hex' ? false : wordWrap}
              />
            </div>
          )
        )}

        {!loading && okResp && effectiveTab === 'Console' && (
          <div className="h-full overflow-y-auto p-3.5 space-y-3 text-xs select-text animate-wepost-content">
            {!hasScriptActivity ? (
              <div className="h-full flex items-center justify-center text-[var(--text-muted)]">
                {t('noScriptOutput')}
              </div>
            ) : (
              <>
                {/* Test Assertion Results */}
                {scriptReport && scriptReport.tests.length > 0 && (
                  <div className="space-y-1.5">
                    <div className="text-[11px] font-medium text-[var(--text-muted)] flex items-center gap-2">
                      <span>
                        {totalTests - failedTests} {t('testsPassed')}
                        {failedTests > 0 ? ` · ${failedTests} ${t('testsFailed')}` : ''}
                      </span>
                    </div>
                    <div
                      className="rounded-[6px] border divide-y overflow-hidden"
                      style={{ borderColor: 'var(--border-hairline)' }}
                    >
                      {scriptReport.tests.map((tr, i) => (
                        <div
                          key={i}
                          className="px-3 py-2 flex items-start gap-2"
                          style={{ borderColor: 'var(--border-hairline)' }}
                        >
                          {tr.passed ? (
                            <CheckCircle2 size={14} className="text-emerald-500 shrink-0 mt-0.5" />
                          ) : (
                            <XCircle size={14} className="text-rose-500 shrink-0 mt-0.5" />
                          )}
                          <div className="min-w-0">
                            <div className="font-medium text-[var(--text-primary)]">{tr.name}</div>
                            {tr.error && (
                              <div className="mt-0.5 font-mono-code text-[11px] text-rose-500">
                                {tr.error}
                              </div>
                            )}
                          </div>
                        </div>
                      ))}
                    </div>
                  </div>
                )}

                {/* Environment Updates */}
                {scriptReport && scriptReport.envUpdates.length > 0 && (
                  <div className="space-y-1.5">
                    <div className="text-[11px] font-medium text-[var(--text-muted)]">
                      {t('envVarsUpdated')}
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {scriptReport.envUpdates.map((u, i) => (
                        <span
                          key={i}
                          className="px-2 py-0.5 rounded-[4px] font-mono-code text-[11px] text-[var(--text-primary)]"
                          style={{ backgroundColor: 'var(--surface-subtle)' }}
                        >
                          {u.key} = {u.value === null ? '(deleted)' : u.value}
                        </span>
                      ))}
                    </div>
                  </div>
                )}

                {/* Console Logs */}
                {scriptReport && scriptReport.logs.length > 0 && (
                  <div
                    className="rounded-[6px] border divide-y font-mono-code text-[11.5px] overflow-hidden"
                    style={{ borderColor: 'var(--border-hairline)' }}
                  >
                    {scriptReport.logs.map((entry, i) => (
                      <div
                        key={i}
                        className={`px-3 py-1.5 flex items-start gap-2 ${
                          entry.level === 'error'
                            ? 'bg-rose-500/8 text-rose-600 dark:text-rose-400'
                            : entry.level === 'warn'
                            ? 'bg-amber-500/8 text-amber-700 dark:text-amber-300'
                            : 'text-[var(--text-primary)]'
                        }`}
                        style={{ borderColor: 'var(--border-hairline)' }}
                      >
                        <span
                          className="px-1.5 py-px rounded-[3px] text-[9.5px] uppercase font-semibold shrink-0 mt-0.5"
                          style={{
                            backgroundColor: 'var(--surface-subtle)',
                            color: 'var(--text-muted)',
                          }}
                        >
                          {entry.phase}
                        </span>
                        <span className="break-words whitespace-pre-wrap">{entry.message}</span>
                      </div>
                    ))}
                  </div>
                )}
              </>
            )}
          </div>
        )}

        {!loading && okResp && effectiveTab === 'Timeline' && (
          <TimelineView timeline={okResp.timeline} responseBodyBytes={okResp.size_bytes} />
        )}

        {!loading && okResp && effectiveTab === 'Cookies' && (
          <div className="h-full flex flex-col min-h-0 animate-wepost-content">
            {onOpenCookies && (
              <div
                className="px-3.5 py-2 border-b flex items-center justify-between text-[11.5px] text-[var(--text-muted)] shrink-0"
                style={{ borderColor: 'var(--border-hairline)' }}
              >
                <span>{parsedResponseCookies.length} Set-Cookie</span>
                <button
                  type="button"
                  onClick={onOpenCookies}
                  className="h-6 px-2.5 rounded-[5px] border text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] flex items-center gap-1.5 cursor-pointer"
                  style={{ borderColor: 'var(--border-subtle)' }}
                >
                  <Cookie size={11.5} />
                  <span>{t('cookieManageJar')}</span>
                </button>
              </div>
            )}
            <div className="flex-1 overflow-y-auto p-3.5 space-y-2 select-text">
              {parsedResponseCookies.map(({ cookie: ck, fromRedirect }, idx) => (
                <div
                  key={`${ck.id}_${idx}`}
                  className="rounded-[6px] border px-3 py-2 space-y-1 text-xs"
                  style={{
                    borderColor: 'var(--border-hairline)',
                    backgroundColor: 'var(--surface-bg)',
                  }}
                >
                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    <div className="flex items-center gap-1.5 font-mono-code flex-wrap">
                      <span className="font-semibold text-[var(--text-primary)]">{ck.name}</span>
                      <span className="text-[10.5px] text-[var(--text-muted)]">
                        {ck.domain}
                        {ck.path}
                      </span>
                      {fromRedirect && (
                        <span className="px-1.5 py-px rounded text-[9.5px] bg-amber-500/12 text-amber-700 dark:text-amber-300">
                          {t('cookieRedirectBadge')}
                        </span>
                      )}
                      {ck.httpOnly && (
                        <span
                          className="px-1.5 py-px rounded text-[9.5px] text-[var(--text-muted)]"
                          style={{ backgroundColor: 'var(--surface-subtle)' }}
                        >
                          HttpOnly
                        </span>
                      )}
                      {ck.secure && (
                        <span
                          className="px-1.5 py-px rounded text-[9.5px] text-[var(--text-muted)]"
                          style={{ backgroundColor: 'var(--surface-subtle)' }}
                        >
                          Secure
                        </span>
                      )}
                      {ck.sameSite && (
                        <span
                          className="px-1.5 py-px rounded text-[9.5px] text-[var(--text-muted)]"
                          style={{ backgroundColor: 'var(--surface-subtle)' }}
                        >
                          SameSite={ck.sameSite}
                        </span>
                      )}
                    </div>
                    <span className="font-mono-code text-[10.5px] text-[var(--text-muted)]">
                      {ck.expiresAt
                        ? new Date(ck.expiresAt).toLocaleString()
                        : t('cookieSessionBadge')}
                    </span>
                  </div>
                  <div className="font-mono-code text-[11.5px] text-[var(--text-secondary)] break-all">
                    {ck.value}
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}

        {!loading && okResp && effectiveTab === 'Headers' && (
          <div className="h-full flex flex-col min-h-0 animate-wepost-content">
            <div className="px-3.5 pt-3 pb-2 shrink-0">
              <div
                className="flex items-center gap-1.5 px-2.5 h-7 rounded-[5px] text-xs"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                <Search size={12} className="text-[var(--text-muted)] shrink-0" />
                <input
                  value={headerFilter}
                  onChange={(e) => setHeaderFilter(e.target.value)}
                  placeholder={t('filterRespHeaders')}
                  className="bg-transparent outline-none w-full text-[11.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                />
              </div>
            </div>
            <div className="flex-1 overflow-y-auto px-3.5 pb-3.5">
              <div
                className="divide-y font-mono-code text-xs select-text"
                style={{ borderColor: 'var(--border-hairline)' }}
              >
                {filteredHeaders.map(([k, v], i) => (
                  <button
                    key={`${k}-${i}`}
                    type="button"
                    onClick={() => handleCopyHeader(i, k, v)}
                    className="group w-full text-left grid grid-cols-[minmax(110px,36%)_1fr_20px] items-center gap-3 py-1.5 px-2 rounded-[4px] text-[11.5px] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                    style={{ borderColor: 'var(--border-hairline)' }}
                  >
                    <span className="font-medium text-[var(--text-secondary)] truncate" title={k}>
                      {k}
                    </span>
                    <span className="min-w-0 text-[var(--text-primary)] break-all">{v}</span>
                    <span className="opacity-0 group-hover:opacity-70 text-[var(--text-muted)] flex justify-end">
                      {copiedHeaderIdx === i ? (
                        <Check size={12} className="text-emerald-500 opacity-100" />
                      ) : (
                        <Copy size={11.5} />
                      )}
                    </span>
                  </button>
                ))}
              </div>
            </div>
          </div>
        )}
      </div>
      )}
    </div>
  );
}

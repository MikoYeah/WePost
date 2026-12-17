import { useState } from 'react';
import { ArrowRight, Check, Copy, Globe, Lock, LockOpen, Network, Server, Shield } from 'lucide-react';
import type { RequestTimeline } from '../types';
import { formatBytes, formatDuration, tryPrettyJson } from '../utils/format';
import { useI18n } from '../utils/i18n';

interface TimelineViewProps {
  timeline?: RequestTimeline;
  responseBodyBytes: number;
}

interface PhaseRow {
  id: string;
  label: string;
  ms: number;
  offsetMs: number;
  color: string;
}

export function TimelineView({ timeline, responseBodyBytes }: TimelineViewProps) {
  const { t } = useI18n();
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const copyText = (key: string, value: string) => {
    navigator.clipboard.writeText(value).catch(() => {});
    setCopiedKey(key);
    setTimeout(() => setCopiedKey((prev) => (prev === key ? null : prev)), 1200);
  };

  if (!timeline) {
    return (
      <div className="h-full flex items-center justify-center p-6 text-xs text-[var(--text-muted)] text-center">
        {t('timelineUnavailable')}
      </div>
    );
  }

  // Build ordered waterfall phases with accurate staggered offsets
  const phases: PhaseRow[] = [];
  let cursor = 0;

  phases.push({
    id: 'prepare',
    label: t('timelinePrepare'),
    ms: timeline.prepare_ms,
    offsetMs: cursor,
    color: '#94a3b8',
  });
  cursor += timeline.prepare_ms;

  if (typeof timeline.dns_ms === 'number') {
    phases.push({
      id: 'dns',
      label: t('timelineDns'),
      ms: timeline.dns_ms,
      offsetMs: cursor,
      color: '#0ea5e9',
    });
    cursor += timeline.dns_ms;
  }

  phases.push({
    id: 'ttfb',
    label: t('timelineTtfb'),
    ms: timeline.ttfb_ms,
    offsetMs: cursor,
    color: '#10b981',
  });
  cursor += timeline.ttfb_ms;

  phases.push({
    id: 'download',
    label: t('timelineDownload'),
    ms: timeline.download_ms,
    offsetMs: cursor,
    color: '#6366f1',
  });
  cursor += timeline.download_ms;

  const scaleTotal = Math.max(timeline.total_ms, cursor, 1);

  const formattedBodyPreview = timeline.request_body_preview
    ? tryPrettyJson(timeline.request_body_preview).formatted
    : null;

  return (
    <div className="h-full overflow-y-auto p-3.5 space-y-3 text-xs select-text animate-wepost-content">
      {/* 1. Request Wire Summary */}
      <div
        className="rounded-[6px] border px-3 py-2 space-y-1.5"
        style={{
          borderColor: 'var(--border-hairline)',
          backgroundColor: 'var(--surface-bg)',
        }}
      >
        <div className="flex items-start justify-between gap-2">
          <div className="flex items-baseline gap-2 min-w-0 font-mono-code text-[11.5px]">
            <span className="font-semibold text-[var(--text-primary)] shrink-0">
              {timeline.request_method}
            </span>
            <span className="text-[var(--text-secondary)] break-all">
              {timeline.request_url}
            </span>
          </div>
          <div className="flex items-center gap-1.5 shrink-0 font-mono-code text-[10.5px]">
            <span
              className="px-1.5 py-0.5 rounded-[4px] text-[var(--text-secondary)]"
              style={{ backgroundColor: 'var(--surface-subtle)' }}
            >
              {timeline.http_version}
            </span>
            <span
              className={`px-1.5 py-0.5 rounded-[4px] flex items-center gap-1 font-medium ${
                timeline.tls
                  ? 'bg-emerald-500/12 text-emerald-700 dark:text-emerald-300'
                  : 'bg-amber-500/12 text-amber-700 dark:text-amber-300'
              }`}
            >
              {timeline.tls ? <Lock size={10} /> : <LockOpen size={10} />}
              {timeline.tls ? 'TLS' : 'HTTP'}
            </span>
          </div>
        </div>

        {timeline.redirected && (
          <div className="flex items-center gap-1.5 text-[11px] font-mono-code text-amber-600 dark:text-amber-400">
            <ArrowRight size={11} className="shrink-0" />
            <span className="text-[var(--text-muted)] shrink-0">{t('timelineRedirectedTo')}:</span>
            <span className="break-all">{timeline.final_url}</span>
          </div>
        )}
      </div>

      {/* 2. Gantt Timing Waterfall */}
      <div
        className="rounded-[6px] border overflow-hidden"
        style={{
          borderColor: 'var(--border-hairline)',
          backgroundColor: 'var(--surface-bg)',
        }}
      >
        <div
          className="px-3 py-2 border-b flex items-center justify-between gap-2"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--shell-bg)',
          }}
        >
          <span className="text-[11.5px] font-medium text-[var(--text-primary)]">
            {t('timelineWaterfall')}
          </span>
          <span className="font-mono-code text-[11px] font-semibold tabular-nums text-[var(--text-primary)]">
            {t('timelineTotal')}: {formatDuration(timeline.total_ms)}
          </span>
        </div>

        {/* Stacked Summary Proportion Strip */}
        <div className="px-3 pt-2.5 pb-1">
          <div
            className="h-1.5 w-full rounded-full overflow-hidden flex gap-px"
            style={{ backgroundColor: 'var(--surface-subtle)' }}
          >
            {phases.map((p) => {
              const pct = (p.ms / scaleTotal) * 100;
              if (pct <= 0) return null;
              return (
                <div
                  key={p.id}
                  title={`${p.label}: ${formatDuration(p.ms)}`}
                  style={{
                    width: `${Math.max(pct, 1.5)}%`,
                    backgroundColor: p.color,
                  }}
                />
              );
            })}
          </div>
        </div>

        {/* Individual Staggered Gantt Rows */}
        <div className="px-3 py-2 space-y-2">
          {phases.map((p) => {
            const leftPct = Math.min(98, (p.offsetMs / scaleTotal) * 100);
            const widthPct = Math.max(0.8, (p.ms / scaleTotal) * 100);
            const share = Math.round((p.ms / scaleTotal) * 100);
            return (
              <div key={p.id} className="grid grid-cols-[128px_1fr_84px] items-center gap-2.5">
                <div className="flex items-center gap-1.5 min-w-0">
                  <span
                    className="w-2 h-2 rounded-full shrink-0"
                    style={{ backgroundColor: p.color }}
                  />
                  <span className="text-[11.5px] text-[var(--text-secondary)] truncate">
                    {p.label}
                  </span>
                </div>

                {/* Gantt Track with subtle quarter guide ticks */}
                <div
                  className="relative h-4 rounded-[3px] overflow-hidden"
                  style={{ backgroundColor: 'var(--surface-subtle)' }}
                >
                  <div
                    className="absolute inset-y-0 left-1/4 w-px opacity-40"
                    style={{ backgroundColor: 'var(--border-hairline)' }}
                  />
                  <div
                    className="absolute inset-y-0 left-1/2 w-px opacity-40"
                    style={{ backgroundColor: 'var(--border-hairline)' }}
                  />
                  <div
                    className="absolute inset-y-0 left-3/4 w-px opacity-40"
                    style={{ backgroundColor: 'var(--border-hairline)' }}
                  />
                  <div
                    className="absolute top-[3px] bottom-[3px] rounded-[2px] transition-all duration-300"
                    style={{
                      left: `${leftPct}%`,
                      width: `max(3px, ${Math.min(widthPct, 100 - leftPct)}%)`,
                      backgroundColor: p.color,
                    }}
                  />
                </div>

                <div className="flex items-center justify-end gap-1.5 font-mono-code text-[11px] tabular-nums shrink-0">
                  <span className="text-[var(--text-primary)] font-medium">
                    {formatDuration(p.ms)}
                  </span>
                  <span className="text-[10px] text-[var(--text-muted)] w-7 text-right">
                    {share}%
                  </span>
                </div>
              </div>
            );
          })}
        </div>
      </div>

      {/* 3. Connection & Transfer Telemetry Grid */}
      <div className="grid grid-cols-[repeat(auto-fit,minmax(160px,1fr))] gap-2">
        <div
          className="rounded-[6px] border px-2.5 py-2 space-y-0.5"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--surface-bg)',
          }}
        >
          <div className="flex items-center gap-1.5 text-[10.5px] text-[var(--text-muted)]">
            <Server size={11} />
            <span>{t('timelineRemoteAddr')}</span>
          </div>
          <div className="font-mono-code text-[11.5px] text-[var(--text-primary)] truncate">
            {timeline.remote_addr || '—'}
          </div>
        </div>

        <div
          className="rounded-[6px] border px-2.5 py-2 space-y-0.5"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--surface-bg)',
          }}
        >
          <div className="flex items-center gap-1.5 text-[10.5px] text-[var(--text-muted)]">
            <Globe size={11} />
            <span>{t('timelineProxy')}</span>
          </div>
          <div
            className="font-mono-code text-[11.5px] text-[var(--text-primary)] truncate"
            title={timeline.proxy_used}
          >
            {timeline.proxy_used}
          </div>
        </div>

        <div
          className="rounded-[6px] border px-2.5 py-2 space-y-0.5"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--surface-bg)',
          }}
        >
          <div className="flex items-center gap-1.5 text-[10.5px] text-[var(--text-muted)]">
            <Shield size={11} />
            <span>{t('timelineSecurity')}</span>
          </div>
          <div className="font-mono-code text-[11.5px] text-[var(--text-primary)] truncate">
            {timeline.http_version} · {timeline.tls ? 'HTTPS / TLS' : 'Plain HTTP'}
          </div>
        </div>

        <div
          className="rounded-[6px] border px-2.5 py-2 space-y-0.5"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--surface-bg)',
          }}
        >
          <div className="flex items-center gap-1.5 text-[10.5px] text-[var(--text-muted)]">
            <Network size={11} />
            <span>{t('timelineTransfer')}</span>
          </div>
          <div className="font-mono-code text-[11px] tabular-nums text-[var(--text-primary)] truncate">
            ↑ {formatBytes(timeline.request_body_bytes)} · ↓{' '}
            {formatBytes(responseBodyBytes + timeline.response_headers_bytes)}
          </div>
        </div>
      </div>

      {/* 4. Sent Request Headers Echo */}
      <div
        className="rounded-[6px] border overflow-hidden"
        style={{
          borderColor: 'var(--border-hairline)',
          backgroundColor: 'var(--surface-bg)',
        }}
      >
        <div
          className="px-3 py-1.5 border-b flex items-center justify-between gap-2"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--shell-bg)',
          }}
        >
          <span className="text-[11.5px] font-medium text-[var(--text-primary)] flex items-center gap-1.5">
            <span>{t('timelineReqHeaders')}</span>
            <span
              className="px-1.5 py-px rounded-full text-[10px] font-mono-code tabular-nums text-[var(--text-secondary)]"
              style={{ backgroundColor: 'var(--surface-subtle)' }}
            >
              {timeline.request_headers.length}
            </span>
          </span>
          {timeline.request_headers.length > 0 && (
            <button
              type="button"
              onClick={() =>
                copyText(
                  'all-req-headers',
                  timeline.request_headers.map(([k, v]) => `${k}: ${v}`).join('\n')
                )
              }
              className="h-5 px-1.5 rounded-[4px] flex items-center gap-1 text-[10.5px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
            >
              {copiedKey === 'all-req-headers' ? (
                <Check size={11} className="text-emerald-500" />
              ) : (
                <Copy size={11} />
              )}
              <span>{copiedKey === 'all-req-headers' ? t('copied') : t('copy')}</span>
            </button>
          )}
        </div>

        {timeline.request_headers.length === 0 ? (
          <div className="px-3 py-2.5 text-[11.5px] text-[var(--text-muted)]">
            {t('timelineNoHeaders')}
          </div>
        ) : (
          <div className="divide-y font-mono-code" style={{ borderColor: 'var(--border-hairline)' }}>
            {timeline.request_headers.map(([k, v], i) => {
              const rowKey = `rh-${i}`;
              return (
                <button
                  key={`${k}-${i}`}
                  type="button"
                  onClick={() => copyText(rowKey, `${k}: ${v}`)}
                  className="group w-full text-left grid grid-cols-[minmax(100px,34%)_1fr_18px] items-center gap-2.5 px-3 py-1.5 text-[11px] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                  style={{ borderColor: 'var(--border-hairline)' }}
                >
                  <span className="font-medium text-[var(--text-secondary)] truncate" title={k}>
                    {k}
                  </span>
                  <span className="min-w-0 text-[var(--text-primary)] break-all">{v}</span>
                  <span className="opacity-0 group-hover:opacity-75 text-[var(--text-muted)] flex justify-end">
                    {copiedKey === rowKey ? (
                      <Check size={11} className="text-emerald-500 opacity-100" />
                    ) : (
                      <Copy size={10.5} />
                    )}
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </div>

      {/* 5. Sent Request Body Echo */}
      {formattedBodyPreview && (
        <div
          className="rounded-[6px] border overflow-hidden"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--surface-bg)',
          }}
        >
          <div
            className="px-3 py-1.5 border-b flex items-center justify-between gap-2"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--shell-bg)',
            }}
          >
            <span className="text-[11.5px] font-medium text-[var(--text-primary)] flex items-center gap-1.5">
              <span>{t('timelineReqBody')}</span>
              <span
                className="px-1.5 py-px rounded-full text-[10px] font-mono-code tabular-nums text-[var(--text-secondary)]"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                {formatBytes(timeline.request_body_bytes)}
              </span>
            </span>
            <button
              type="button"
              onClick={() => copyText('req-body', formattedBodyPreview)}
              className="h-5 px-1.5 rounded-[4px] flex items-center gap-1 text-[10.5px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
            >
              {copiedKey === 'req-body' ? (
                <Check size={11} className="text-emerald-500" />
              ) : (
                <Copy size={11} />
              )}
              <span>{copiedKey === 'req-body' ? t('copied') : t('copy')}</span>
            </button>
          </div>
          <pre className="p-3 m-0 font-mono-code text-[11px] leading-relaxed text-[var(--text-primary)] whitespace-pre-wrap break-all max-h-60 overflow-y-auto">
            {formattedBodyPreview}
          </pre>
        </div>
      )}
    </div>
  );
}

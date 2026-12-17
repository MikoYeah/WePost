import { useMemo, useState } from 'react';
import {
  AlertCircle,
  Ban,
  ChevronDown,
  ChevronRight,
  Clock,
  Copy,
  Globe,
  RotateCw,
  Settings,
  ShieldAlert,
  WifiOff,
} from 'lucide-react';
import type { RequestErrorMeta } from '../types';
import { diagnoseRequestError, formatTimeoutLabel } from '../utils/errorDiagnostics';
import { formatDuration } from '../utils/format';
import { useI18n } from '../utils/i18n';

interface RequestErrorCardProps {
  error: string;
  meta?: RequestErrorMeta;
  onRetry?: () => void;
  onRetryDirect?: () => void;
  onRetryWithTimeout?: (nextTimeoutMs: number) => void;
  onDisableSslAndRetry?: () => void;
  onOpenNetworkSettings?: () => void;
  onNotify?: (msg: string) => void;
}

export function RequestErrorCard({
  error,
  meta,
  onRetry,
  onRetryDirect,
  onRetryWithTimeout,
  onDisableSslAndRetry,
  onOpenNetworkSettings,
  onNotify,
}: RequestErrorCardProps) {
  const { t } = useI18n();
  const [detailsOpen, setDetailsOpen] = useState(false);

  const diagnosed = useMemo(() => diagnoseRequestError(error, meta), [error, meta]);

  const icon = useMemo(() => {
    switch (diagnosed.kind) {
      case 'connect_timeout':
      case 'request_timeout':
        return <Clock size={16} className="shrink-0" />;
      case 'ssl_error':
        return <ShieldAlert size={16} className="shrink-0" />;
      case 'proxy_error':
        return <Globe size={16} className="shrink-0" />;
      case 'connection_refused':
      case 'dns_error':
      case 'connection_reset':
        return <WifiOff size={16} className="shrink-0" />;
      case 'cancelled':
        return <Ban size={16} className="shrink-0" />;
      default:
        return <AlertCircle size={16} className="shrink-0" />;
    }
  }, [diagnosed.kind]);

  const isCancelled = diagnosed.kind === 'cancelled';
  const isTimeout =
    diagnosed.kind === 'connect_timeout' || diagnosed.kind === 'request_timeout';

  // Suggest next higher timeout preset if current timeout is finite and < 120s
  const suggestedNextTimeoutMs = useMemo(() => {
    if (!isTimeout) return null;
    const cur = meta?.timeoutMs ?? 30000;
    if (cur === 0) return null;
    if (cur < 30000) return 30000;
    if (cur < 60000) return 60000;
    if (cur < 120000) return 120000;
    return 0; // No limit
  }, [isTimeout, meta?.timeoutMs]);

  const proxyLabel = useMemo(() => {
    if (!meta?.proxyMode) return null;
    if (meta.proxyMode === 'direct') return t('errProxyDirect');
    if (meta.proxyMode === 'custom') {
      return meta.proxyUrl ? `${t('errProxyCustom')} (${meta.proxyUrl})` : t('errProxyCustom');
    }
    return t('errProxyAuto');
  }, [meta, t]);

  const handleCopy = () => {
    const lines = [
      `[${diagnosed.code}] ${t(diagnosed.titleKey)}`,
      meta?.url ? `URL: ${meta.method ? `${meta.method} ` : ''}${meta.url}` : null,
      meta?.elapsedMs !== undefined ? `Elapsed: ${formatDuration(meta.elapsedMs)}` : null,
      meta?.timeoutMs !== undefined
        ? `Timeout: ${formatTimeoutLabel(meta.timeoutMs, t('timeoutUnlimited'))}`
        : null,
      proxyLabel ? `Proxy: ${proxyLabel}` : null,
      `Details: ${diagnosed.raw}`,
    ].filter(Boolean);
    navigator.clipboard.writeText(lines.join('\n'));
    onNotify?.(t('errDetailsCopied'));
  };

  return (
    <div className="h-full overflow-y-auto p-4 animate-wepost-content">
      <div
        className="max-w-[680px] rounded-[8px] border overflow-hidden select-text"
        style={{
          borderColor: isCancelled ? 'var(--border-subtle)' : 'rgba(244, 63, 94, 0.24)',
          backgroundColor: isCancelled ? 'var(--surface-bg)' : 'rgba(244, 63, 94, 0.03)',
        }}
      >
        {/* Header */}
        <div
          className="px-4 py-3.5 flex items-start gap-3 border-b"
          style={{
            borderColor: isCancelled ? 'var(--border-hairline)' : 'rgba(244, 63, 94, 0.14)',
            backgroundColor: isCancelled ? 'var(--surface-subtle)' : 'rgba(244, 63, 94, 0.06)',
          }}
        >
          <div
            className={`mt-0.5 w-7 h-7 rounded-[6px] flex items-center justify-center shrink-0 ${
              isCancelled
                ? 'bg-black/5 dark:bg-white/8 text-[var(--text-secondary)]'
                : 'bg-rose-500/12 text-rose-600 dark:text-rose-400'
            }`}
          >
            {icon}
          </div>
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2 flex-wrap">
              <span
                className={`text-[13.5px] font-semibold ${
                  isCancelled
                    ? 'text-[var(--text-primary)]'
                    : 'text-rose-700 dark:text-rose-300'
                }`}
              >
                {t(diagnosed.titleKey)}
              </span>
              <span
                className={`px-1.5 py-0.5 rounded-[4px] font-mono-code text-[10.5px] font-medium ${
                  isCancelled
                    ? 'bg-black/6 dark:bg-white/10 text-[var(--text-muted)]'
                    : 'bg-rose-500/12 text-rose-600 dark:text-rose-400'
                }`}
              >
                {diagnosed.code}
              </span>
            </div>
            <p className="text-[12px] text-[var(--text-secondary)] leading-relaxed mt-1">
              {t(diagnosed.summaryKey)}
            </p>
          </div>
        </div>

        {/* Context Metadata Pills */}
        {(diagnosed.hostPort ||
          meta?.elapsedMs !== undefined ||
          meta?.timeoutMs !== undefined ||
          proxyLabel ||
          meta?.verifySsl !== undefined) && (
          <div
            className="px-4 py-2.5 flex items-center flex-wrap gap-1.5 border-b text-[11px]"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--surface-bg)',
            }}
          >
            {diagnosed.hostPort && (
              <span
                className="px-2 py-0.5 rounded-[4px] font-mono-code text-[var(--text-primary)] max-w-full truncate"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
                title={meta?.url}
              >
                {diagnosed.hostPort}
              </span>
            )}
            {meta?.elapsedMs !== undefined && (
              <span
                className="px-2 py-0.5 rounded-[4px] font-mono-code text-[var(--text-secondary)]"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                {t('errMetaElapsed')}: {formatDuration(meta.elapsedMs)}
              </span>
            )}
            {meta?.timeoutMs !== undefined && (
              <span
                className="px-2 py-0.5 rounded-[4px] font-mono-code text-[var(--text-secondary)]"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                {t('errMetaTimeout')}: {formatTimeoutLabel(meta.timeoutMs, t('timeoutUnlimited'))}
              </span>
            )}
            {proxyLabel && (
              <span
                className="px-2 py-0.5 rounded-[4px] text-[var(--text-secondary)] max-w-[260px] truncate"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
                title={proxyLabel}
              >
                {t('errMetaProxy')}: {proxyLabel}
              </span>
            )}
            {meta?.verifySsl !== undefined && (
              <span
                className="px-2 py-0.5 rounded-[4px] text-[var(--text-secondary)]"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                {meta.verifySsl ? t('errMetaSslOn') : t('errMetaSslOff')}
              </span>
            )}
          </div>
        )}

        {/* Troubleshooting Hints + Quick Actions */}
        <div
          className="px-4 py-3.5 space-y-3.5"
          style={{ backgroundColor: 'var(--surface-bg)' }}
        >
          {diagnosed.hintKeys.length > 0 && (
            <div>
              <div className="text-[11px] font-medium uppercase tracking-wider text-[var(--text-muted)] mb-1.5">
                {t('errTroubleshooting')}
              </div>
              <ul className="space-y-1 text-[12px] text-[var(--text-secondary)] leading-relaxed">
                {diagnosed.hintKeys.map((hk) => (
                  <li key={hk} className="flex items-start gap-2">
                    <span className="mt-[7px] w-1 h-1 rounded-full bg-[var(--text-muted)] shrink-0" />
                    <span className="min-w-0 flex-1">{t(hk)}</span>
                  </li>
                ))}
              </ul>
            </div>
          )}

          {/* Action Buttons */}
          <div className="flex items-center flex-wrap gap-2 pt-0.5">
            {onRetry && (
              <button
                type="button"
                onClick={onRetry}
                className="h-7 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 cursor-pointer transition-opacity hover:opacity-90"
                style={{
                  backgroundColor: 'var(--accent-solid)',
                  color: 'var(--accent-solid-fg)',
                }}
              >
                <RotateCw size={12} />
                {t('errRetry')}
              </button>
            )}

            {isTimeout && suggestedNextTimeoutMs !== null && onRetryWithTimeout && (
              <button
                type="button"
                onClick={() => onRetryWithTimeout(suggestedNextTimeoutMs)}
                className="h-7 px-2.5 rounded-[6px] border text-[11.5px] font-medium flex items-center gap-1.5 text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer transition-colors"
                style={{ borderColor: 'var(--border-subtle)' }}
              >
                <Clock size={12} />
                {t('errRetryHigherTimeout', {
                  timeout: formatTimeoutLabel(suggestedNextTimeoutMs, t('timeoutUnlimited')),
                })}
              </button>
            )}

            {(diagnosed.kind === 'proxy_error' ||
              diagnosed.kind === 'connect_timeout' ||
              diagnosed.kind === 'dns_error') &&
              meta?.proxyMode &&
              meta.proxyMode !== 'direct' &&
              onRetryDirect && (
                <button
                  type="button"
                  onClick={onRetryDirect}
                  className="h-7 px-2.5 rounded-[6px] border text-[11.5px] font-medium flex items-center gap-1.5 text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer transition-colors"
                  style={{ borderColor: 'var(--border-subtle)' }}
                >
                  <Globe size={12} />
                  {t('errRetryDirect')}
                </button>
              )}

            {diagnosed.kind === 'ssl_error' && meta?.verifySsl && onDisableSslAndRetry && (
              <button
                type="button"
                onClick={onDisableSslAndRetry}
                className="h-7 px-2.5 rounded-[6px] border text-[11.5px] font-medium flex items-center gap-1.5 text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer transition-colors"
                style={{ borderColor: 'var(--border-subtle)' }}
              >
                <ShieldAlert size={12} />
                {t('errDisableSslAndRetry')}
              </button>
            )}

            {onOpenNetworkSettings && (
              <button
                type="button"
                onClick={onOpenNetworkSettings}
                className="h-7 px-2.5 rounded-[6px] border text-[11.5px] flex items-center gap-1.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer transition-colors"
                style={{ borderColor: 'var(--border-subtle)' }}
              >
                <Settings size={12} />
                {t('errOpenNetworkSettings')}
              </button>
            )}

            <button
              type="button"
              onClick={handleCopy}
              className="h-7 px-2.5 rounded-[6px] text-[11.5px] flex items-center gap-1.5 text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer transition-colors ml-auto"
            >
              <Copy size={12} />
              {t('errCopyDetails')}
            </button>
          </div>

          {/* Collapsible Raw Technical Details */}
          <div
            className="pt-2.5 border-t"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            <button
              type="button"
              onClick={() => setDetailsOpen((v) => !v)}
              className="flex items-center gap-1 text-[11px] text-[var(--text-muted)] hover:text-[var(--text-secondary)] cursor-pointer transition-colors"
            >
              {detailsOpen ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
              <span>{t('errTechnicalDetails')}</span>
            </button>
            {detailsOpen && (
              <div
                className="mt-2 p-2.5 rounded-[6px] font-mono-code text-[11px] leading-relaxed text-[var(--text-secondary)] whitespace-pre-wrap break-words [overflow-wrap:anywhere]"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                {diagnosed.raw}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

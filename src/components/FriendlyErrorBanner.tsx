import { useMemo, useState } from 'react';
import {
  AlertCircle,
  Ban,
  ChevronDown,
  ChevronRight,
  Clock,
  Globe,
  ShieldAlert,
  WifiOff,
} from 'lucide-react';
import { diagnoseRequestError } from '../utils/errorDiagnostics';
import { useI18n } from '../utils/i18n';

export type FriendlyErrorContext =
  | 'update-check'
  | 'update-download'
  | 'grpc'
  | 'oauth'
  | 'generic';

interface FriendlyErrorBannerProps {
  error: string;
  context?: FriendlyErrorContext;
}

export function FriendlyErrorBanner({ error, context = 'generic' }: FriendlyErrorBannerProps) {
  const { t } = useI18n();
  const [detailsOpen, setDetailsOpen] = useState(false);

  const diagnosed = useMemo(() => diagnoseRequestError(error), [error]);

  const icon = useMemo(() => {
    switch (diagnosed.kind) {
      case 'connect_timeout':
      case 'request_timeout':
        return <Clock size={14} className="shrink-0 mt-0.5" />;
      case 'ssl_error':
        return <ShieldAlert size={14} className="shrink-0 mt-0.5" />;
      case 'proxy_error':
        return <Globe size={14} className="shrink-0 mt-0.5" />;
      case 'connection_refused':
      case 'dns_error':
      case 'connection_reset':
        return <WifiOff size={14} className="shrink-0 mt-0.5" />;
      case 'cancelled':
        return <Ban size={14} className="shrink-0 mt-0.5" />;
      default:
        return <AlertCircle size={14} className="shrink-0 mt-0.5" />;
    }
  }, [diagnosed.kind]);

  const contextHint = useMemo(() => {
    if (diagnosed.kind === 'cancelled') return t(diagnosed.summaryKey);
    switch (context) {
      case 'update-check':
        return t('errUpdateCheckHint');
      case 'update-download':
        return t('errUpdateDownloadHint');
      case 'oauth':
        return t('errOauthHint');
      case 'grpc':
        return t('errGrpcHint');
      default:
        return t(diagnosed.summaryKey);
    }
  }, [context, diagnosed.kind, diagnosed.summaryKey, t]);

  return (
    <div className="p-3 rounded-[6px] bg-rose-500/8 border border-rose-500/20 text-rose-700 dark:text-rose-300 select-text overflow-hidden space-y-2">
      <div className="flex items-start gap-2">
        <span className="text-rose-600 dark:text-rose-400">{icon}</span>
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5 flex-wrap">
            <span className="text-[12px] font-semibold">{t(diagnosed.titleKey)}</span>
            <span className="px-1.5 py-0.5 rounded-[4px] bg-rose-500/12 text-rose-600 dark:text-rose-400 font-mono-code text-[10px]">
              {diagnosed.code}
            </span>
          </div>
          <p className="text-[11.5px] text-[var(--text-secondary)] leading-relaxed mt-1">
            {contextHint}
          </p>
        </div>
      </div>

      <div className="pt-1.5 border-t border-rose-500/15">
        <button
          type="button"
          onClick={() => setDetailsOpen((v) => !v)}
          className="flex items-center gap-1 text-[11px] text-[var(--text-muted)] hover:text-[var(--text-secondary)] cursor-pointer transition-colors"
        >
          {detailsOpen ? <ChevronDown size={11} /> : <ChevronRight size={11} />}
          <span>{t('errTechnicalDetails')}</span>
        </button>
        {detailsOpen && (
          <div className="mt-1.5 p-2 rounded-[5px] bg-black/4 dark:bg-white/5 font-mono-code text-[10.5px] leading-relaxed text-[var(--text-secondary)] whitespace-pre-wrap break-words [overflow-wrap:anywhere]">
            {diagnosed.raw}
          </div>
        )}
      </div>
    </div>
  );
}

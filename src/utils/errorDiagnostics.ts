import type { RequestErrorMeta } from '../types';
import type { MessageKey } from './i18n';

export type NetworkErrorKind =
  | 'connect_timeout'
  | 'request_timeout'
  | 'connection_refused'
  | 'dns_error'
  | 'ssl_error'
  | 'proxy_error'
  | 'connection_reset'
  | 'invalid_url'
  | 'cancelled'
  | 'network_error';

export interface DiagnosedError {
  kind: NetworkErrorKind;
  code: string;
  titleKey: MessageKey;
  summaryKey: MessageKey;
  hintKeys: MessageKey[];
  raw: string;
  hostPort?: string;
  meta?: RequestErrorMeta;
}

export function extractHostPort(url?: string): string | undefined {
  if (!url) return undefined;
  try {
    const parsed = new URL(url);
    return parsed.host || undefined;
  } catch {
    return undefined;
  }
}

export function formatTimeoutLabel(timeoutMs: number | undefined, unlimitedLabel: string): string {
  if (timeoutMs === undefined) return '30s';
  if (timeoutMs === 0) return unlimitedLabel;
  if (timeoutMs < 1000) return `${timeoutMs}ms`;
  const secs = timeoutMs / 1000;
  return Number.isInteger(secs) ? `${secs}s` : `${secs.toFixed(1)}s`;
}

export function diagnoseRequestError(rawError: string, meta?: RequestErrorMeta): DiagnosedError {
  const raw = rawError || '';
  const lower = raw.toLowerCase();
  const hostPort = extractHostPort(meta?.url);

  if (lower.includes('request cancelled') || lower.includes('request canceled')) {
    return {
      kind: 'cancelled',
      code: 'CANCELLED',
      titleKey: 'errCancelledTitle',
      summaryKey: 'errCancelledSummary',
      hintKeys: ['errHintRetry'],
      raw,
      hostPort,
      meta,
    };
  }

  if (
    lower.includes('invalid url') ||
    lower.includes('relative url without a base') ||
    lower.includes('empty host') ||
    lower.includes('invalid uri') ||
    lower.includes('builder error')
  ) {
    return {
      kind: 'invalid_url',
      code: 'INVALID_URL',
      titleKey: 'errInvalidUrlTitle',
      summaryKey: 'errInvalidUrlSummary',
      hintKeys: ['errHintCheckUrlScheme', 'errHintCheckEnvVars'],
      raw,
      hostPort,
      meta,
    };
  }

  if (
    lower.includes('proxy') ||
    lower.includes('407') ||
    lower.includes('tunnel error') ||
    lower.includes('unsuccessful tunnel')
  ) {
    return {
      kind: 'proxy_error',
      code: 'PROXY_ERROR',
      titleKey: 'errProxyTitle',
      summaryKey: 'errProxySummary',
      hintKeys: ['errHintCheckProxyRunning', 'errHintTryDirect', 'errHintCheckNoProxy'],
      raw,
      hostPort,
      meta,
    };
  }

  if (
    lower.includes('certificate') ||
    lower.includes('tls') ||
    lower.includes('ssl') ||
    lower.includes('handshake') ||
    lower.includes('unknown issuer') ||
    lower.includes('self-signed')
  ) {
    return {
      kind: 'ssl_error',
      code: 'CERT_ERROR',
      titleKey: 'errSslTitle',
      summaryKey: 'errSslSummary',
      hintKeys: ['errHintDisableSsl', 'errHintConfigureCa', 'errHintCheckSystemTime'],
      raw,
      hostPort,
      meta,
    };
  }

  if (
    lower.includes('connection refused') ||
    lower.includes('actively refused') ||
    lower.includes('os error 61') ||
    lower.includes('os error 111') ||
    lower.includes('os error 10061')
  ) {
    return {
      kind: 'connection_refused',
      code: 'ECONNREFUSED',
      titleKey: 'errRefusedTitle',
      summaryKey: 'errRefusedSummary',
      hintKeys: ['errHintServiceRunning', 'errHintCheckHostPort', 'errHintTryDirect'],
      raw,
      hostPort,
      meta,
    };
  }

  if (
    lower.includes('dns error') ||
    lower.includes('failed to lookup address') ||
    lower.includes('nodename nor servname') ||
    lower.includes('no such host') ||
    lower.includes('name or service not known') ||
    lower.includes('temporary failure in name resolution')
  ) {
    return {
      kind: 'dns_error',
      code: 'ENOTFOUND',
      titleKey: 'errDnsTitle',
      summaryKey: 'errDnsSummary',
      hintKeys: ['errHintCheckDomainSpelling', 'errHintCheckNetworkVpn', 'errHintTryDirect'],
      raw,
      hostPort,
      meta,
    };
  }

  if (
    (lower.includes('tcp connect') || lower.includes('client error (connect)')) &&
    (lower.includes('deadline has elapsed') ||
      lower.includes('timed out') ||
      lower.includes('timeout'))
  ) {
    return {
      kind: 'connect_timeout',
      code: 'CONNECT_TIMEOUT',
      titleKey: 'errConnectTimeoutTitle',
      summaryKey: 'errConnectTimeoutSummary',
      hintKeys: ['errHintCheckReachableFirewall', 'errHintCheckProxyOrDirect', 'errHintIncreaseTimeout'],
      raw,
      hostPort,
      meta,
    };
  }

  if (
    lower.includes('operation timed out') ||
    lower.includes('timed out') ||
    lower.includes('deadline has elapsed') ||
    lower.includes('timeout')
  ) {
    return {
      kind: 'request_timeout',
      code: 'ETIMEDOUT',
      titleKey: 'errRequestTimeoutTitle',
      summaryKey: 'errRequestTimeoutSummary',
      hintKeys: ['errHintIncreaseTimeout', 'errHintServerSlow', 'errHintCheckProxyOrDirect'],
      raw,
      hostPort,
      meta,
    };
  }

  if (
    lower.includes('connection reset') ||
    lower.includes('broken pipe') ||
    lower.includes('unexpected eof') ||
    lower.includes('connection closed before message completed') ||
    lower.includes('os error 54') ||
    lower.includes('os error 104')
  ) {
    return {
      kind: 'connection_reset',
      code: 'ECONNRESET',
      titleKey: 'errResetTitle',
      summaryKey: 'errResetSummary',
      hintKeys: ['errHintServerClosedConn', 'errHintCheckProtocolHttps', 'errHintRetry'],
      raw,
      hostPort,
      meta,
    };
  }

  return {
    kind: 'network_error',
    code: 'NETWORK_ERROR',
    titleKey: 'errGenericTitle',
    summaryKey: 'errGenericSummary',
    hintKeys: ['errHintCheckReachableFirewall', 'errHintCheckProxyOrDirect', 'errHintRetry'],
    raw,
    hostPort,
    meta,
  };
}

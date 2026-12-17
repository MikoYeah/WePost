import { useEffect, useState, type ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  CheckCircle2,
  Download,
  ExternalLink,
  FolderOpen,
  Loader2,
  RefreshCw,
  Sparkles,
  X,
} from 'lucide-react';
import type { ProxyMode, UpdateCheckResult } from '../types';
import { formatBytes } from '../utils/format';
import { useI18n } from '../utils/i18n';
import { FriendlyErrorBanner } from './FriendlyErrorBanner';

interface UpdateProgressEvent {
  stage: 'downloading' | 'installing' | 'restarting';
  downloadedBytes: number;
  totalBytes?: number;
  percent: number;
}

interface UpdateInstallResult {
  restarted: boolean;
  savedPath?: string;
}

interface UpdateModalProps {
  open: boolean;
  currentVersion: string;
  updateInfo: UpdateCheckResult | null;
  checking: boolean;
  error: string | null;
  proxyMode: ProxyMode;
  customProxyUrl: string;
  onCheckNow: () => void;
  onSkipVersion: (version: string) => void;
  onClose: () => void;
  onNotify?: (msg: string) => void;
}

function formatPlatformLabel(platform: string): string {
  switch (platform) {
    case 'macos-aarch64':
      return 'macOS (Apple Silicon)';
    case 'macos-x86_64':
      return 'macOS (Intel)';
    case 'windows-x86_64':
      return 'Windows (x64)';
    case 'linux-x86_64':
      return 'Linux (x64)';
    default:
      return platform;
  }
}

function renderInlineMarkdown(text: string) {
  const parts = text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g);
  return parts.map((part, i) => {
    if (part.startsWith('**') && part.endsWith('**') && part.length > 4) {
      return (
        <strong key={i} className="font-semibold text-[var(--text-primary)]">
          {part.slice(2, -2)}
        </strong>
      );
    }
    if (part.startsWith('`') && part.endsWith('`') && part.length > 2) {
      return (
        <code
          key={i}
          className="px-1 py-px rounded font-mono-code text-[11px] text-[var(--text-primary)]"
          style={{ backgroundColor: 'var(--surface-subtle)' }}
        >
          {part.slice(1, -1)}
        </code>
      );
    }
    return <span key={i}>{part}</span>;
  });
}

function renderReleaseNotes(raw: string) {
  const lines = raw.replace(/\r\n/g, '\n').split('\n');
  const nodes: ReactNode[] = [];
  let inCode = false;
  let codeBuf: string[] = [];

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const trimmed = line.trim();

    if (trimmed.startsWith('```')) {
      if (inCode) {
        nodes.push(
          <pre
            key={`code_${i}`}
            className="px-2.5 py-1.5 rounded-[5px] font-mono-code text-[11px] text-[var(--text-primary)] overflow-x-auto m-0"
            style={{ backgroundColor: 'var(--surface-subtle)' }}
          >
            {codeBuf.join('\n')}
          </pre>
        );
        codeBuf = [];
        inCode = false;
      } else {
        inCode = true;
      }
      continue;
    }

    if (inCode) {
      codeBuf.push(line);
      continue;
    }

    if (!trimmed) continue;

    if (trimmed === '---' || trimmed === '***') {
      nodes.push(
        <div
          key={`hr_${i}`}
          className="my-2 h-px"
          style={{ backgroundColor: 'var(--border-hairline)' }}
        />
      );
    } else if (trimmed.startsWith('### ')) {
      nodes.push(
        <div key={`h3_${i}`} className="text-[12px] font-semibold text-[var(--text-primary)] pt-1">
          {renderInlineMarkdown(trimmed.slice(4))}
        </div>
      );
    } else if (trimmed.startsWith('## ')) {
      nodes.push(
        <div
          key={`h2_${i}`}
          className="text-[12.5px] font-semibold text-[var(--text-primary)] pt-1.5"
        >
          {renderInlineMarkdown(trimmed.slice(3))}
        </div>
      );
    } else if (trimmed.startsWith('- ') || trimmed.startsWith('* ')) {
      nodes.push(
        <div key={`li_${i}`} className="flex items-start gap-1.5 pl-1">
          <span className="text-[var(--text-muted)] shrink-0">•</span>
          <span className="min-w-0">{renderInlineMarkdown(trimmed.slice(2))}</span>
        </div>
      );
    } else {
      nodes.push(
        <p key={`p_${i}`} className="m-0">
          {renderInlineMarkdown(trimmed)}
        </p>
      );
    }
  }

  return <div className="space-y-1.5">{nodes}</div>;
}

export function UpdateModal({
  open,
  currentVersion,
  updateInfo,
  checking,
  error,
  proxyMode,
  customProxyUrl,
  onCheckNow,
  onSkipVersion,
  onClose,
  onNotify,
}: UpdateModalProps) {
  const { t } = useI18n();
  const [downloading, setDownloading] = useState(false);
  const [downloadErr, setDownloadErr] = useState<string | null>(null);
  const [downloadedPath, setDownloadedPath] = useState<string | null>(null);
  const [progress, setProgress] = useState<UpdateProgressEvent | null>(null);

  useEffect(() => {
    if (!open) return;
    let active = true;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const u = await listen<UpdateProgressEvent>('wepost:update-progress', (ev) => {
          if (active) setProgress(ev.payload);
        });
        if (!active) u();
        else unlisten = u;
      } catch {
        // Ignore outside Tauri
      }
    })();
    return () => {
      active = false;
      unlisten?.();
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  if (!open) return null;

  const handleDownloadAndInstall = async () => {
    if (!updateInfo?.recommendedAssetUrl || !updateInfo.recommendedAssetName) {
      if (updateInfo?.htmlUrl) {
        await invoke('open_external_url', { url: updateInfo.htmlUrl }).catch(() => {});
      }
      return;
    }
    setDownloading(true);
    setDownloadErr(null);
    setProgress({ stage: 'downloading', downloadedBytes: 0, percent: 0 });
    try {
      const res = await invoke<UpdateInstallResult>('install_and_restart_update', {
        url: updateInfo.recommendedAssetUrl,
        filename: updateInfo.recommendedAssetName,
        checksumsUrl: updateInfo.checksumsUrl ?? null,
        proxyMode,
        proxyUrl: proxyMode === 'custom' ? customProxyUrl : null,
      });
      if (res.restarted) {
        setProgress({ stage: 'restarting', downloadedBytes: 0, percent: 100 });
      } else if (res.savedPath) {
        setDownloadedPath(res.savedPath);
        setProgress(null);
        setDownloading(false);
        onNotify?.(t('updateDownloaded'));
      }
    } catch (e) {
      setDownloadErr(String(e));
      setProgress(null);
      setDownloading(false);
    }
  };

  const handleOpenRelease = () => {
    const targetUrl = updateInfo?.htmlUrl || 'https://github.com/MikoYeah/WePost/releases';
    invoke('open_external_url', { url: targetUrl }).catch(() => {});
  };

  const handleReveal = () => {
    if (!downloadedPath) return;
    invoke('reveal_in_finder', { path: downloadedPath }).catch(() => {});
  };

  const handleOpenInstaller = () => {
    if (!downloadedPath) return;
    invoke('open_local_installer', { path: downloadedPath }).catch((e) => {
      setDownloadErr(String(e));
    });
  };

  return (
    <div
      className="animate-wepost-backdrop fixed inset-0 z-50 flex items-center justify-center p-4 select-none"
      style={{ backgroundColor: 'rgba(0, 0, 0, 0.36)', backdropFilter: 'blur(4px)' }}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          e.preventDefault();
          onClose();
        }
      }}
    >
      <div
        className="animate-wepost-modal w-full max-w-[480px] rounded-[10px] border flex flex-col overflow-hidden"
        style={{
          backgroundColor: 'var(--surface-elevated)',
          borderColor: 'var(--border-subtle)',
          boxShadow: 'var(--popover-shadow)',
        }}
        onMouseDown={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div
          className="h-11 px-4 border-b flex items-center justify-between gap-2 shrink-0"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <div className="flex items-center gap-2">
            <Sparkles size={14} className="text-emerald-500" />
            <span className="text-[13px] font-semibold text-[var(--text-primary)]">
              {t('updateModalTitle')}
            </span>
          </div>
          <button
            type="button"
            onMouseDown={(e) => {
              e.preventDefault();
              onClose();
            }}
            className="w-7 h-7 rounded-[6px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <X size={14} />
          </button>
        </div>

        {/* Body */}
        <div className="p-4 space-y-3.5 text-xs">
          {checking ? (
            <div className="py-8 flex flex-col items-center justify-center gap-2.5 text-[var(--text-muted)]">
              <Loader2 size={18} className="animate-spin text-[var(--text-secondary)]" />
              <span>{t('updateChecking')}</span>
            </div>
          ) : error ? (
            <div className="space-y-3">
              <FriendlyErrorBanner error={error} context="update-check" />
              <div className="flex items-center justify-end gap-2">
                <button
                  type="button"
                  onClick={handleOpenRelease}
                  className="h-7 px-3 rounded-[6px] border flex items-center gap-1.5 text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                  style={{ borderColor: 'var(--border-subtle)' }}
                >
                  <ExternalLink size={12} />
                  <span>{t('updateOpenReleasePage')}</span>
                </button>
                <button
                  type="button"
                  onClick={onCheckNow}
                  className="h-7 px-3 rounded-[6px] flex items-center gap-1.5 text-xs font-medium cursor-pointer"
                  style={{
                    backgroundColor: 'var(--accent-solid)',
                    color: 'var(--accent-solid-fg)',
                  }}
                >
                  <RefreshCw size={12} />
                  <span>{t('updateCheckNow')}</span>
                </button>
              </div>
            </div>
          ) : updateInfo?.hasUpdate ? (
            <>
              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="text-[14px] font-semibold text-[var(--text-primary)]">
                    {updateInfo.releaseName}
                  </div>
                  <div className="text-[11px] font-mono-code text-[var(--text-muted)] mt-0.5">
                    v{updateInfo.currentVersion} →{' '}
                    <span className="text-emerald-600 dark:text-emerald-400 font-semibold">
                      v{updateInfo.latestVersion}
                    </span>
                    {updateInfo.publishedAt && (
                      <span> · {updateInfo.publishedAt.slice(0, 10)}</span>
                    )}
                  </div>
                </div>
                <span className="px-2 py-0.5 rounded-full text-[10.5px] font-medium bg-emerald-500/12 text-emerald-700 dark:text-emerald-300 shrink-0">
                  {t('updateNewVersion')}
                </span>
              </div>

              {/* Release Notes */}
              <div
                className="rounded-[6px] border p-3 max-h-56 overflow-y-auto text-[12px] leading-relaxed text-[var(--text-secondary)] break-words select-text"
                style={{
                  borderColor: 'var(--border-hairline)',
                  backgroundColor: 'var(--shell-bg)',
                }}
              >
                {updateInfo.releaseNotes.trim()
                  ? renderReleaseNotes(updateInfo.releaseNotes.trim())
                  : t('updateNoNotes')}
              </div>

              {/* Matched Platform Asset Pill */}
              {updateInfo.recommendedAssetName && (
                <div
                  className="px-3 py-2 rounded-[6px] border flex items-center justify-between gap-2 font-mono-code text-[11px]"
                  style={{
                    borderColor: 'var(--border-hairline)',
                    backgroundColor: 'var(--surface-bg)',
                  }}
                >
                  <span className="text-[var(--text-muted)] shrink-0">
                    {formatPlatformLabel(updateInfo.platform)}
                  </span>
                  <span className="text-[var(--text-primary)] truncate">
                    {updateInfo.recommendedAssetName}
                  </span>
                  {updateInfo.recommendedAssetSize && (
                    <span className="text-[var(--text-muted)] shrink-0">
                      {formatBytes(updateInfo.recommendedAssetSize)}
                    </span>
                  )}
                </div>
              )}

              {downloading && progress && (
                <div
                  className="p-2.5 rounded-[6px] border space-y-1.5"
                  style={{
                    borderColor: 'var(--border-hairline)',
                    backgroundColor: 'var(--surface-bg)',
                  }}
                >
                  <div className="flex items-center justify-between gap-2 text-[11px]">
                    <span className="font-medium text-[var(--text-primary)]">
                      {progress.stage === 'restarting'
                        ? t('updateStageRestarting')
                        : progress.stage === 'installing'
                        ? t('updateStageInstalling')
                        : t('updateStageDownloading')}
                    </span>
                    <span className="font-mono-code tabular-nums text-[var(--text-muted)]">
                      {progress.stage === 'downloading' && progress.downloadedBytes > 0
                        ? progress.totalBytes
                          ? `${progress.percent}% · ${formatBytes(progress.downloadedBytes)} / ${formatBytes(progress.totalBytes)}`
                          : formatBytes(progress.downloadedBytes)
                        : `${progress.percent}%`}
                    </span>
                  </div>
                  <div
                    className="h-1.5 rounded-full overflow-hidden"
                    style={{ backgroundColor: 'var(--surface-subtle)' }}
                  >
                    <div
                      className="h-full rounded-full transition-all duration-150"
                      style={{
                        width: `${Math.max(4, progress.percent)}%`,
                        backgroundColor: 'var(--accent-solid)',
                      }}
                    />
                  </div>
                </div>
              )}

              {downloadErr && (
                <FriendlyErrorBanner error={downloadErr} context="update-download" />
              )}

              {downloadedPath && (
                <div className="p-2.5 rounded-[6px] bg-emerald-500/10 border border-emerald-500/20 text-[11px] text-emerald-700 dark:text-emerald-300 space-y-1">
                  <div className="font-medium">{t('updateDownloaded')}</div>
                  <div className="font-mono-code text-[10.5px] opacity-85 break-all">
                    {downloadedPath}
                  </div>
                </div>
              )}

              {/* Actions */}
              <div className="flex items-center justify-between gap-2 pt-1 flex-wrap">
                <button
                  type="button"
                  onClick={() => {
                    onSkipVersion(updateInfo.latestVersion);
                    onClose();
                  }}
                  className="h-7 px-2.5 rounded-[6px] text-[11.5px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                >
                  {t('updateSkipVersion')}
                </button>

                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={handleOpenRelease}
                    className="h-7 px-2.5 rounded-[6px] border flex items-center gap-1.5 text-[11.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                    style={{ borderColor: 'var(--border-subtle)' }}
                  >
                    <ExternalLink size={11.5} />
                    <span>{t('updateOpenReleasePage')}</span>
                  </button>

                  {downloadedPath ? (
                    <>
                      <button
                        type="button"
                        onClick={handleReveal}
                        className="h-7 px-2.5 rounded-[6px] border flex items-center gap-1.5 text-[11.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                        style={{ borderColor: 'var(--border-subtle)' }}
                      >
                        <FolderOpen size={12} />
                        <span>{t('updateRevealInstaller')}</span>
                      </button>
                      <button
                        type="button"
                        onClick={handleOpenInstaller}
                        className="h-7 px-3 rounded-[6px] flex items-center gap-1.5 text-[11.5px] font-medium cursor-pointer"
                        style={{
                          backgroundColor: 'var(--accent-solid)',
                          color: 'var(--accent-solid-fg)',
                        }}
                      >
                        <Download size={12} />
                        <span>{t('updateOpenInstaller')}</span>
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      disabled={downloading}
                      onClick={() => void handleDownloadAndInstall()}
                      className="h-7 px-3 rounded-[6px] flex items-center gap-1.5 text-[11.5px] font-medium disabled:opacity-60 cursor-pointer"
                      style={{
                        backgroundColor: 'var(--accent-solid)',
                        color: 'var(--accent-solid-fg)',
                      }}
                    >
                      {downloading ? (
                        <Loader2 size={12} className="animate-spin" />
                      ) : (
                        <Download size={12} />
                      )}
                      <span>
                        {downloading
                          ? progress?.stage === 'restarting'
                            ? t('updateStageRestarting')
                            : progress?.stage === 'installing'
                            ? t('updateStageInstalling')
                            : t('updateDownloading')
                          : t('updateInstallRestart')}
                      </span>
                    </button>
                  )}
                </div>
              </div>
            </>
          ) : (
            <div className="py-5 flex flex-col items-center justify-center gap-2.5 text-center">
              <CheckCircle2 size={24} className="text-emerald-500" />
              <div className="text-[13.5px] font-medium text-[var(--text-primary)]">
                {t('updateUpToDate')}
              </div>
              <div className="font-mono-code text-[11.5px] text-[var(--text-muted)]">
                WePost v{currentVersion}
              </div>
              <div className="flex items-center gap-2 pt-2">
                <button
                  type="button"
                  onClick={handleOpenRelease}
                  className="h-7 px-3 rounded-[6px] border flex items-center gap-1.5 text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                  style={{ borderColor: 'var(--border-subtle)' }}
                >
                  <ExternalLink size={12} />
                  <span>{t('updateOpenReleasePage')}</span>
                </button>
                <button
                  type="button"
                  onClick={onCheckNow}
                  className="h-7 px-3 rounded-[6px] flex items-center gap-1.5 text-xs font-medium cursor-pointer"
                  style={{
                    backgroundColor: 'var(--accent-solid)',
                    color: 'var(--accent-solid-fg)',
                  }}
                >
                  <RefreshCw size={12} />
                  <span>{t('updateCheckNow')}</span>
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

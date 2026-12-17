import { useEffect, useRef, useState } from 'react';
import {
  Check,
  Clock,
  Cookie,
  GitBranch,
  Globe,
  PanelLeft,
  Search,
  Server,
  SlidersHorizontal,
  Terminal,
} from 'lucide-react';
import type { EnvConfig, ProxyMode } from '../types';
import { useI18n } from '../utils/i18n';
import { MOD_KEY } from '../utils/platform';
import type { SettingsTab } from './SettingsModal';

interface StatusBarProps {
  sidebarOpen: boolean;
  sidebarSection: 'collections' | 'history';
  historyCount: number;
  envs: EnvConfig[];
  activeEnv: EnvConfig;
  proxyMode: ProxyMode;
  cookieCount: number;
  appVersion: string;
  hasUpdate: boolean;
  latestVersion?: string;
  mockRunning?: boolean;
  onToggleSidebar: () => void;
  onToggleHistory: () => void;
  onSelectEnv: (envId: string) => void;
  onOpenEnvModal: () => void;
  onOpenCookies: () => void;
  onOpenCurlImport: () => void;
  onOpenMockServer?: () => void;
  onOpenFlowRunner?: () => void;
  onOpenSettings: (tab?: SettingsTab) => void;
  onOpenPalette: () => void;
  onOpenUpdate: () => void;
}

export function StatusBar({
  sidebarOpen,
  sidebarSection,
  historyCount,
  envs,
  activeEnv,
  proxyMode,
  cookieCount,
  appVersion,
  hasUpdate,
  latestVersion,
  mockRunning = false,
  onToggleSidebar,
  onToggleHistory,
  onSelectEnv,
  onOpenEnvModal,
  onOpenCookies,
  onOpenCurlImport,
  onOpenMockServer,
  onOpenFlowRunner,
  onOpenSettings,
  onOpenPalette,
  onOpenUpdate,
}: StatusBarProps) {
  const { t } = useI18n();
  const [envMenuOpen, setEnvMenuOpen] = useState(false);
  const barRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!envMenuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (barRef.current && !barRef.current.contains(e.target as Node)) {
        setEnvMenuOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setEnvMenuOpen(false);
    };
    window.addEventListener('mousedown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [envMenuOpen]);

  const proxyLabel =
    proxyMode === 'direct'
      ? t('directShort')
      : proxyMode === 'auto'
      ? t('autoShort')
      : t('customShort');

  return (
    <footer
      ref={barRef}
      className="h-[28px] px-2.5 shrink-0 flex items-center justify-between gap-3 text-[11.5px] select-none border-t"
      style={{
        backgroundColor: 'var(--shell-bg)',
        borderColor: 'var(--border-hairline)',
        color: 'var(--text-secondary)',
      }}
    >
      {/* Left: Crisp Utility Strip (Sidebar · History · Settings · Network · Import cURL) */}
      <div className="flex items-center gap-0.5 min-w-0">
        <button
          type="button"
          title={t('toggleSidebar')}
          onClick={onToggleSidebar}
          className={`w-6 h-6 rounded-[5px] flex items-center justify-center transition-colors cursor-pointer shrink-0 ${
            !sidebarOpen
              ? 'text-[var(--text-primary)] bg-[var(--surface-active)]'
              : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
          }`}
        >
          <PanelLeft size={14} />
        </button>

        <button
          type="button"
          title={historyCount > 0 ? `${t('history')} (${historyCount})` : t('history')}
          onClick={() => {
            setEnvMenuOpen(false);
            onToggleHistory();
          }}
          className={`w-6 h-6 rounded-[5px] flex items-center justify-center transition-colors cursor-pointer shrink-0 ${
            sidebarOpen && sidebarSection === 'history'
              ? 'text-[var(--text-primary)] bg-[var(--surface-active)]'
              : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
          }`}
        >
          <Clock size={13.5} />
        </button>

        <button
          type="button"
          title={`${t('proxyModeLabel')}: ${proxyLabel}`}
          onClick={() => {
            setEnvMenuOpen(false);
            onOpenSettings('network');
          }}
          className="relative w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer shrink-0"
        >
          <Globe size={14} />
          {proxyMode !== 'direct' && (
            <span
              className={`absolute top-1 right-1 w-1.5 h-1.5 rounded-full ${
                proxyMode === 'custom' ? 'bg-blue-500' : 'bg-amber-500'
              }`}
            />
          )}
        </button>

        <button
          type="button"
          title={`${t('importCurl')} (${MOD_KEY}I)`}
          onClick={() => {
            setEnvMenuOpen(false);
            onOpenCurlImport();
          }}
          className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer shrink-0"
        >
          <Terminal size={13.5} />
        </button>

        {onOpenMockServer && (
          <button
            type="button"
            title={mockRunning ? 'Mock Server (Running)' : 'Local Mock Server'}
            onClick={() => {
              setEnvMenuOpen(false);
              onOpenMockServer();
            }}
            className="relative w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer shrink-0"
          >
            <Server size={13.5} />
            {mockRunning && (
              <span className="absolute top-1 right-1 w-1.5 h-1.5 rounded-full bg-emerald-500 animate-pulse" />
            )}
          </button>
        )}

        {onOpenFlowRunner && (
          <button
            type="button"
            title="Test Flow Orchestration"
            onClick={() => {
              setEnvMenuOpen(false);
              onOpenFlowRunner();
            }}
            className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer shrink-0"
          >
            <GitBranch size={13.5} />
          </button>
        )}
      </div>

      {/* Right: Environment · Cookies · Search · Version */}
      <div className="flex items-center gap-1 shrink-0">
        <div className="relative flex items-center">
          <button
            type="button"
            onClick={() => setEnvMenuOpen((o) => !o)}
            className="h-6 px-2 rounded-md flex items-center gap-1.5 hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
          >
            <span
              className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                activeEnv.id === 'env-none' ? 'bg-[var(--text-muted)]' : 'bg-emerald-500'
              }`}
            />
            <span className="font-medium max-w-[140px] truncate">{activeEnv.name}</span>
          </button>

          <button
            type="button"
            title={t('manageEnvironments')}
            onClick={() => {
              setEnvMenuOpen(false);
              onOpenEnvModal();
            }}
            className="w-5 h-5 rounded-md flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
          >
            <SlidersHorizontal size={12} />
          </button>

          {envMenuOpen && (
            <div
              className="animate-wepost-pop absolute bottom-8 right-0 w-52 rounded-xl p-1 z-50"
              style={{
                backgroundColor: 'var(--surface-elevated)',
                boxShadow: 'var(--popover-shadow)',
              }}
            >
              {envs.map((env) => (
                <button
                  key={env.id}
                  type="button"
                  onClick={() => {
                    onSelectEnv(env.id);
                    setEnvMenuOpen(false);
                  }}
                  className="w-full px-2.5 py-1.5 rounded-lg text-left text-xs flex items-center justify-between hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                >
                  <span className="flex items-center gap-2 truncate">
                    <span
                      className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                        env.id === 'env-none' ? 'bg-[var(--text-muted)]' : 'bg-emerald-500'
                      }`}
                    />
                    <span className="truncate">{env.name}</span>
                  </span>
                  {env.id === activeEnv.id && (
                    <Check size={12} className="text-[var(--text-secondary)]" />
                  )}
                </button>
              ))}
              <div className="my-1 h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />
              <button
                type="button"
                onClick={() => {
                  setEnvMenuOpen(false);
                  onOpenEnvModal();
                }}
                className="w-full px-2.5 py-1.5 rounded-lg text-left text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
              >
                {t('manageEnvironments')}
              </button>
            </div>
          )}
        </div>

        <span className="h-3 w-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

        <button
          type="button"
          onClick={() => {
            setEnvMenuOpen(false);
            onOpenCookies();
          }}
          className="h-6 px-2 rounded-md flex items-center gap-1.5 hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
        >
          <Cookie size={13.5} className="text-[var(--text-muted)]" />
          <span>{t('cookies')}</span>
          {cookieCount > 0 && (
            <span
              className="px-1.5 py-px rounded-full font-mono-code text-[10px] tabular-nums text-[var(--text-secondary)]"
              style={{ backgroundColor: 'var(--surface-subtle)' }}
            >
              {cookieCount}
            </span>
          )}
        </button>

        <span className="h-3 w-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

        <button
          type="button"
          title={t('quickSwitcher')}
          onClick={() => {
            setEnvMenuOpen(false);
            onOpenPalette();
          }}
          className="h-6 px-2 rounded-md flex items-center gap-1.5 hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
        >
          <Search size={13.5} className="text-[var(--text-muted)]" />
          <span>{t('searchLabel')}</span>
        </button>

        <button
          type="button"
          onClick={() => {
            setEnvMenuOpen(false);
            onOpenUpdate();
          }}
          title={
            hasUpdate && latestVersion
              ? `v${appVersion} → v${latestVersion}`
              : `${t('updateCheckNow')} (v${appVersion})`
          }
          className={`h-5 px-1.5 rounded-[5px] flex items-center gap-1 font-mono-code text-[11px] transition-colors cursor-pointer ${
            hasUpdate
              ? 'bg-emerald-500/12 text-emerald-700 dark:text-emerald-300 font-medium hover:bg-emerald-500/20'
              : 'text-[var(--text-muted)] opacity-80 hover:opacity-100 hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
          }`}
        >
          {hasUpdate && (
            <span className="w-1.5 h-1.5 rounded-full bg-emerald-500 animate-pulse shrink-0" />
          )}
          <span>v{appVersion}</span>
          {hasUpdate && (
            <span className="font-sans text-[10.5px]">· {t('updateAvailableBadge')}</span>
          )}
        </button>
      </div>
    </footer>
  );
}

import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Columns2,
  Cookie,
  FolderSync,
  Moon,
  PanelLeft,
  Plus,
  Search,
  Settings,
  SlidersHorizontal,
  Sun,
  Terminal,
  Upload,
} from 'lucide-react';
import type { EnvConfig, TreeNode } from '../types';
import { useI18n } from '../utils/i18n';
import { MethodText } from './MethodBadge';

interface PaletteItem {
  id: string;
  group: 'Requests' | 'Actions' | 'Environments';
  title: string;
  subtitle?: string;
  badge?: string;
  method?: TreeNode['method'];
  icon?: React.ReactNode;
  onRun: () => void;
}

interface CommandPaletteProps {
  open: boolean;
  dark: boolean;
  nodes: TreeNode[];
  envs: EnvConfig[];
  activeEnvId: string;
  onClose: () => void;
  onSelectRequest: (id: string) => void;
  onNewRequest: () => void;
  onImportCurl: () => void;
  onImportCollection: () => void;
  onImportBrunoFolder: () => void;
  onOpenFolder: () => void;
  onOpenEnvs: () => void;
  onOpenCookies: () => void;
  onOpenSettings: () => void;
  onSelectEnv: (id: string) => void;
  onToggleTheme: () => void;
  onToggleSidebar: () => void;
  onToggleSplit: () => void;
}

export function CommandPalette({
  open,
  dark,
  nodes,
  envs,
  activeEnvId,
  onClose,
  onSelectRequest,
  onNewRequest,
  onImportCurl,
  onImportCollection,
  onImportBrunoFolder,
  onOpenFolder,
  onOpenEnvs,
  onOpenCookies,
  onOpenSettings,
  onSelectEnv,
  onToggleTheme,
  onToggleSidebar,
  onToggleSplit,
}: CommandPaletteProps) {
  const { t } = useI18n();
  const [query, setQuery] = useState('');
  const [cursor, setCursor] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!open) return;
    // Ensure input reliably gets focus even when triggered from footer button
    const raf = requestAnimationFrame(() => inputRef.current?.focus());
    const onGlobalKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener('keydown', onGlobalKey);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener('keydown', onGlobalKey);
    };
  }, [open, onClose]);

  const items = useMemo<PaletteItem[]>(() => {
    const reqItems: PaletteItem[] = nodes
      .filter((n) => n.type === 'request')
      .map((n) => ({
        id: `req_${n.id}`,
        group: 'Requests',
        title: n.name,
        subtitle: n.url || '',
        badge: n.isDraft ? t('draftLabel') : undefined,
        method: n.method || 'GET',
        onRun: () => onSelectRequest(n.id),
      }));

    const actionItems: PaletteItem[] = [
      {
        id: 'act_new_req',
        group: 'Actions',
        title: t('newRequest'),
        subtitle: '⌘N',
        icon: <Plus size={13.5} />,
        onRun: onNewRequest,
      },
      {
        id: 'act_settings',
        group: 'Actions',
        title: t('openSettings'),
        subtitle: '⌘,',
        icon: <Settings size={13.5} />,
        onRun: onOpenSettings,
      },
      {
        id: 'act_curl',
        group: 'Actions',
        title: t('importFromCurl'),
        subtitle: '⌘I',
        icon: <Terminal size={13.5} />,
        onRun: onImportCurl,
      },
      {
        id: 'act_import_col',
        group: 'Actions',
        title: t('importCollection'),
        icon: <Upload size={13.5} />,
        onRun: onImportCollection,
      },
      {
        id: 'act_import_bruno',
        group: 'Actions',
        title: t('importBrunoFolder'),
        icon: <FolderSync size={13.5} />,
        onRun: onImportBrunoFolder,
      },
      {
        id: 'act_folder',
        group: 'Actions',
        title: t('openLocalWePost'),
        icon: <FolderSync size={13.5} />,
        onRun: onOpenFolder,
      },
      {
        id: 'act_envs',
        group: 'Actions',
        title: t('environments'),
        icon: <SlidersHorizontal size={13.5} />,
        onRun: onOpenEnvs,
      },
      {
        id: 'act_cookies',
        group: 'Actions',
        title: t('openCookiesAction'),
        icon: <Cookie size={13.5} />,
        onRun: onOpenCookies,
      },
      {
        id: 'act_theme',
        group: 'Actions',
        title: dark ? t('switchToLight') : t('switchToDark'),
        icon: dark ? <Sun size={13.5} /> : <Moon size={13.5} />,
        onRun: onToggleTheme,
      },
      {
        id: 'act_split',
        group: 'Actions',
        title: t('toggleSplit'),
        subtitle: '⌘\\',
        icon: <Columns2 size={13.5} />,
        onRun: onToggleSplit,
      },
      {
        id: 'act_sidebar',
        group: 'Actions',
        title: t('toggleSidebar'),
        subtitle: '⌘B',
        icon: <PanelLeft size={13.5} />,
        onRun: onToggleSidebar,
      },
    ];

    const envItems: PaletteItem[] = envs.map((e) => ({
      id: `env_${e.id}`,
      group: 'Environments',
      title: `${t('switchEnvPrefix')}${e.name}`,
      subtitle: e.id === activeEnvId ? t('activeBadge') : undefined,
      icon: (
        <span
          className={`w-2 h-2 rounded-full ${
            e.id === 'env-none' ? 'bg-[var(--text-muted)]' : 'bg-emerald-500'
          }`}
        />
      ),
      onRun: () => onSelectEnv(e.id),
    }));

    const all = [...reqItems, ...actionItems, ...envItems];
    const q = query.trim().toLowerCase();
    if (!q) return all;
    return all.filter(
      (item) =>
        item.title.toLowerCase().includes(q) ||
        (item.subtitle && item.subtitle.toLowerCase().includes(q)) ||
        item.group.toLowerCase().includes(q)
    );
  }, [
    nodes,
    envs,
    activeEnvId,
    dark,
    query,
    onSelectRequest,
    onNewRequest,
    onImportCurl,
    onImportCollection,
    onImportBrunoFolder,
    onOpenFolder,
    onOpenEnvs,
    onOpenCookies,
    onOpenSettings,
    onSelectEnv,
    onToggleTheme,
    onToggleSidebar,
    onToggleSplit,
    t,
  ]);

  if (!open) return null;

  const runSelected = (item?: PaletteItem) => {
    if (!item) return;
    onClose();
    item.onRun();
  };

  return (
    <div
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          e.preventDefault();
          onClose();
        }
      }}
      className="animate-wepost-backdrop fixed inset-0 bg-black/25 backdrop-blur-[2px] flex items-start justify-center pt-[14vh] z-50 px-4"
    >
      <div
        className="animate-wepost-modal w-full max-w-[520px] rounded-[10px] overflow-hidden flex flex-col border"
        style={{
          backgroundColor: 'var(--surface-elevated)',
          borderColor: 'var(--border-subtle)',
          boxShadow: 'var(--popover-shadow)',
        }}
      >
        <div
          className="h-12 px-4 border-b flex items-center gap-2.5"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <Search size={15} className="text-[var(--text-muted)] shrink-0" />
          <input
            ref={inputRef}
            autoFocus
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setCursor(0);
            }}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') {
                e.preventDefault();
                setCursor((c) => Math.min(c + 1, Math.max(0, items.length - 1)));
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                setCursor((c) => Math.max(c - 1, 0));
              } else if (e.key === 'Enter') {
                e.preventDefault();
                runSelected(items[cursor]);
              } else if (e.key === 'Escape') {
                onClose();
              }
            }}
            placeholder={t('palettePlaceholder')}
            className="flex-1 bg-transparent outline-none text-[13.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
          />
          <kbd
            className="px-1.5 py-0.5 rounded text-[10px] font-mono-code text-[var(--text-muted)]"
            style={{ backgroundColor: 'var(--surface-subtle)' }}
          >
            ESC
          </kbd>
        </div>

        <div className="max-h-[340px] overflow-y-auto p-1.5">
          {items.length === 0 ? (
            <div className="py-10 text-center text-xs text-[var(--text-muted)]">
              {t('paletteEmpty')}
            </div>
          ) : (
            items.map((item, idx) => {
              const isSelected = idx === cursor;
              return (
                <button
                  key={item.id}
                  type="button"
                  onMouseEnter={() => setCursor(idx)}
                  onClick={() => runSelected(item)}
                  className="w-full px-3 py-2 rounded-xl flex items-center justify-between gap-3 text-left transition-colors cursor-pointer"
                  style={{
                    backgroundColor: isSelected ? 'var(--surface-active)' : undefined,
                  }}
                >
                  <div className="flex items-center gap-2.5 min-w-0">
                    {item.method ? (
                      <MethodText method={item.method} compact />
                    ) : (
                      <span className="w-5 flex items-center justify-center text-[var(--text-muted)] shrink-0">
                        {item.icon}
                      </span>
                    )}
                    <span className="text-[13px] text-[var(--text-primary)] truncate">
                      {item.title}
                    </span>
                    {item.badge && (
                      <span
                        className="px-1.5 py-px rounded text-[10px] text-[var(--text-muted)] shrink-0"
                        style={{ backgroundColor: 'var(--surface-subtle)' }}
                      >
                        {item.badge}
                      </span>
                    )}
                  </div>
                  {item.subtitle && (
                    <span className="text-[11px] font-mono-code text-[var(--text-muted)] truncate max-w-[200px] shrink-0">
                      {item.subtitle}
                    </span>
                  )}
                </button>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}

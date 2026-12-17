import { useEffect, useRef, useState } from 'react';
import {
  Check,
  ChevronDown,
  Edit3,
  ExternalLink,
  FolderOpen,
  FolderSync,
  Plus,
  RefreshCw,
  Trash2,
} from 'lucide-react';
import type { LogoPreset, SyncStatus, WorkspaceRecord } from '../types';
import { useI18n } from '../utils/i18n';
import { WePostLogo } from './WePostLogo';

interface WorkspaceSwitcherProps {
  workspaces: WorkspaceRecord[];
  activeWorkspace: WorkspaceRecord;
  syncStatus: SyncStatus;
  logoPreset?: LogoPreset;
  onSelectWorkspace: (id: string) => void;
  onCreateWorkspace: (name: string) => void;
  onRenameWorkspace: (id: string, name: string) => void;
  onDeleteWorkspace: (id: string) => void;
  onOpenFolderWorkspace: () => void;
  onReloadWorkspace: () => void;
  onRevealWorkspace: () => void;
  onDisconnectWorkspace: () => void;
}

export function WorkspaceSwitcher({
  workspaces,
  activeWorkspace,
  syncStatus,
  logoPreset = 'sail',
  onSelectWorkspace,
  onCreateWorkspace,
  onRenameWorkspace,
  onDeleteWorkspace,
  onOpenFolderWorkspace,
  onReloadWorkspace,
  onRevealWorkspace,
  onDisconnectWorkspace,
}: WorkspaceSwitcherProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [creating, setCreating] = useState(false);
  const [newName, setNewName] = useState('');
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState('');
  const ref = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) {
        setOpen(false);
        setCreating(false);
        setRenamingId(null);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setOpen(false);
        setCreating(false);
        setRenamingId(null);
      }
    };
    window.addEventListener('mousedown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [open]);

  const getDisplayName = (ws: WorkspaceRecord) => {
    if (!ws.diskPath && (ws.name === 'My Workspace' || ws.name === '__default__')) {
      return t('defaultSpaceName');
    }
    return ws.name;
  };

  const handleCreate = () => {
    const trimmed = newName.trim();
    if (!trimmed) return;
    onCreateWorkspace(trimmed);
    setNewName('');
    setCreating(false);
    setOpen(false);
  };

  const commitRename = (id: string) => {
    const trimmed = renameDraft.trim();
    if (trimmed) {
      onRenameWorkspace(id, trimmed);
    }
    setRenamingId(null);
  };

  return (
    <div ref={ref} className="relative flex items-center min-w-0">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="h-6 px-2 rounded-md flex items-center gap-1.5 text-[12px] font-medium tracking-[-0.01em] text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer max-w-[172px]"
      >
        {activeWorkspace.diskPath ? (
          <FolderSync size={13} className="text-[var(--text-secondary)] shrink-0" />
        ) : (
          <WePostLogo preset={logoPreset} size={13} className="shrink-0 text-[var(--text-primary)] opacity-85" />
        )}
        <span className="truncate">{getDisplayName(activeWorkspace)}</span>
        {activeWorkspace.diskPath && (
          <span
            className={`w-1.5 h-1.5 rounded-full shrink-0 ${
              syncStatus === 'synced'
                ? 'bg-emerald-500'
                : syncStatus === 'saving'
                ? 'bg-amber-400 animate-pulse'
                : 'bg-rose-500'
            }`}
          />
        )}
        <ChevronDown size={11} className="text-[var(--text-muted)] shrink-0 opacity-75" />
      </button>

      {open && (
        <div
          className="animate-wepost-pop absolute left-0 top-8 w-64 rounded-xl p-1.5 z-50 text-xs"
          style={{
            backgroundColor: 'var(--surface-elevated)',
            boxShadow: 'var(--popover-shadow)',
          }}
        >
          <div className="px-2 py-1 text-[10.5px] font-medium text-[var(--text-muted)]">
            {t('workspaces')}
          </div>

          <div className="space-y-0.5 max-h-48 overflow-y-auto">
            {workspaces.map((ws) => {
              const isActive = ws.id === activeWorkspace.id;
              const isRenaming = renamingId === ws.id;
              const displayName = getDisplayName(ws);
              return (
                <div
                  key={ws.id}
                  onClick={() => {
                    if (isRenaming) return;
                    onSelectWorkspace(ws.id);
                    setOpen(false);
                  }}
                  className="group px-2 py-1.5 rounded-lg flex items-center justify-between gap-2 hover:bg-[var(--surface-hover)] cursor-pointer"
                  style={{
                    backgroundColor: isActive ? 'var(--surface-subtle)' : undefined,
                  }}
                >
                  <div className="flex items-center gap-2 min-w-0 flex-1">
                    {ws.diskPath ? (
                      <FolderSync size={13} className="text-[var(--text-muted)] shrink-0" />
                    ) : (
                      <WePostLogo
                        preset={logoPreset}
                        size={13}
                        className="shrink-0 text-[var(--text-primary)] opacity-85"
                      />
                    )}
                    <div className="min-w-0 flex-1">
                      {isRenaming ? (
                        <input
                          autoFocus
                          value={renameDraft}
                          onClick={(e) => e.stopPropagation()}
                          onChange={(e) => setRenameDraft(e.target.value)}
                          onBlur={() => commitRename(ws.id)}
                          onKeyDown={(e) => {
                            if (e.key === 'Enter') commitRename(ws.id);
                            if (e.key === 'Escape') setRenamingId(null);
                          }}
                          className="w-full h-5 px-1 rounded text-[12px] outline-none text-[var(--text-primary)]"
                          style={{
                            backgroundColor: 'var(--surface-bg)',
                            border: '1px solid var(--border-focus)',
                          }}
                        />
                      ) : (
                        <div className="text-[12px] font-medium text-[var(--text-primary)] truncate">
                          {displayName}
                        </div>
                      )}
                      <div className="text-[10px] text-[var(--text-muted)] truncate font-mono-code">
                        {ws.diskPath ? ws.diskPath : t('localBadge')}
                      </div>
                    </div>
                  </div>

                  {!isRenaming && (
                    <div className="flex items-center gap-0.5 shrink-0">
                      {isActive && <Check size={12} className="text-[var(--text-secondary)] mr-0.5" />}
                      {!ws.diskPath && (
                        <button
                          type="button"
                          title={t('rename')}
                          onClick={(e) => {
                            e.stopPropagation();
                            setRenamingId(ws.id);
                            setRenameDraft(displayName);
                          }}
                          className="w-5 h-5 rounded flex items-center justify-center opacity-0 group-hover:opacity-80 hover:!opacity-100 hover:bg-[var(--surface-active)] text-[var(--text-secondary)] cursor-pointer"
                        >
                          <Edit3 size={10.5} />
                        </button>
                      )}
                      {workspaces.length > 1 && (
                        <button
                          type="button"
                          title={t('delete')}
                          onClick={(e) => {
                            e.stopPropagation();
                            onDeleteWorkspace(ws.id);
                          }}
                          className="w-5 h-5 rounded flex items-center justify-center opacity-0 group-hover:opacity-80 hover:!opacity-100 hover:text-rose-500 cursor-pointer"
                        >
                          <Trash2 size={10.5} />
                        </button>
                      )}
                    </div>
                  )}
                </div>
              );
            })}
          </div>

          <div className="my-1.5 h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />

          {creating ? (
            <div className="px-1 py-1 flex items-center gap-1.5">
              <input
                autoFocus
                value={newName}
                onChange={(e) => setNewName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') handleCreate();
                  if (e.key === 'Escape') setCreating(false);
                }}
                placeholder={t('workspaceNamePlaceholder')}
                className="flex-1 min-w-0 h-7 px-2 rounded-lg text-xs outline-none text-[var(--text-primary)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-focus)',
                }}
              />
              <button
                type="button"
                onClick={handleCreate}
                className="h-7 px-2.5 rounded-lg text-[11px] font-medium cursor-pointer shrink-0"
                style={{
                  backgroundColor: 'var(--accent-solid)',
                  color: 'var(--accent-solid-fg)',
                }}
              >
                {t('createBtn')}
              </button>
            </div>
          ) : (
            <button
              type="button"
              onClick={() => setCreating(true)}
              className="w-full px-2 py-1.5 rounded-lg flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
            >
              <Plus size={12.5} className="text-[var(--text-muted)]" />
              <span>{t('newWorkspace')}</span>
            </button>
          )}

          <button
            type="button"
            onClick={() => {
              setOpen(false);
              onOpenFolderWorkspace();
            }}
            className="w-full px-2 py-1.5 rounded-lg flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
          >
            <FolderOpen size={12.5} className="text-[var(--text-muted)]" />
            <span>{activeWorkspace.diskPath ? t('switchFolder') : t('openWePostFolder')}</span>
          </button>

          {activeWorkspace.diskPath && (
            <>
              <button
                type="button"
                onClick={() => {
                  setOpen(false);
                  onReloadWorkspace();
                }}
                className="w-full px-2 py-1.5 rounded-lg flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
              >
                <RefreshCw size={12} className="text-[var(--text-muted)]" />
                <span>{t('reloadFromDisk')}</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  setOpen(false);
                  onRevealWorkspace();
                }}
                className="w-full px-2 py-1.5 rounded-lg flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
              >
                <ExternalLink size={12} className="text-[var(--text-muted)]" />
                <span>{t('revealInFinder')}</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  setOpen(false);
                  onDisconnectWorkspace();
                }}
                className="w-full px-2 py-1.5 rounded-lg flex items-center gap-2 hover:bg-rose-500/10 text-rose-500 cursor-pointer"
              >
                <span>{t('disconnectFolder')}</span>
              </button>
            </>
          )}
        </div>
      )}
    </div>
  );
}

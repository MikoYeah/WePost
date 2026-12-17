import React, { useEffect, useMemo, useRef, useState } from 'react';
import { ChevronRight, Folder, FolderPlus, Search, X } from 'lucide-react';
import type { TreeNode } from '../types';
import { getBreadcrumbPath } from '../utils/format';
import { useI18n } from '../utils/i18n';

interface SaveRequestModalProps {
  open: boolean;
  initialName: string;
  nodes: TreeNode[];
  onSave: (name: string, parentId: string | null) => void;
  onCreateFolder: (parentId: string | null, name: string) => string;
  onClose: () => void;
}

export function SaveRequestModal({
  open,
  initialName,
  nodes,
  onSave,
  onCreateFolder,
  onClose,
}: SaveRequestModalProps) {
  const { t } = useI18n();
  const [name, setName] = useState(initialName);
  const [currentParentId, setCurrentParentId] = useState<string | null>(() => {
    const firstCollection = nodes.find((n) => n.type === 'collection');
    return firstCollection?.id || null;
  });
  const [selectedFolderId, setSelectedFolderId] = useState<string | null>(() => {
    const firstCollection = nodes.find((n) => n.type === 'collection');
    return firstCollection?.id || null;
  });
  const [search, setSearch] = useState('');
  const [creatingFolder, setCreatingFolder] = useState(false);
  const [newFolderName, setNewFolderName] = useState('');
  const nameInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const raf = requestAnimationFrame(() => {
      nameInputRef.current?.focus();
      nameInputRef.current?.select();
    });
    return () => cancelAnimationFrame(raf);
  }, [open]);

  const containers = useMemo(
    () => nodes.filter((n) => n.type !== 'request' && !n.isDraft),
    [nodes]
  );

  const visibleFolders = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (q) {
      return containers.filter((c) => c.name.toLowerCase().includes(q));
    }
    return containers.filter((c) => c.parentId === currentParentId);
  }, [containers, currentParentId, search]);

  const crumbs = useMemo(
    () => (currentParentId ? getBreadcrumbPath(containers, currentParentId) : []),
    [containers, currentParentId]
  );

  if (!open) return null;

  const targetParentId = selectedFolderId ?? currentParentId;

  const handleConfirmSave = () => {
    const trimmed = name.trim();
    if (!trimmed) return;
    onSave(trimmed, targetParentId);
    onClose();
  };

  const handleCreateNewFolder = () => {
    const trimmed = newFolderName.trim();
    if (!trimmed) return;
    const createdId = onCreateFolder(currentParentId, trimmed);
    setSelectedFolderId(createdId);
    setNewFolderName('');
    setCreatingFolder(false);
  };

  return (
    <div
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          e.preventDefault();
          onClose();
        }
      }}
      className="animate-wepost-backdrop fixed inset-0 bg-black/30 backdrop-blur-[2px] flex items-center justify-center z-50 p-4"
    >
      <div
        className="animate-wepost-modal w-full max-w-[460px] rounded-[10px] overflow-hidden flex flex-col border"
        style={{
          backgroundColor: 'var(--surface-elevated)',
          borderColor: 'var(--border-subtle)',
          boxShadow: 'var(--popover-shadow)',
        }}
      >
        {/* Header */}
        <div
          className="h-11 px-4 border-b flex items-center justify-between shrink-0"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          <span className="text-[13px] font-semibold text-[var(--text-primary)]">
            {t('saveRequestTitle')}
          </span>
          <button
            type="button"
            onMouseDown={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onClose();
            }}
            onClick={onClose}
            className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <X size={14} />
          </button>
        </div>

        <div className="p-4 space-y-3.5">
          {/* Request Name */}
          <label className="block space-y-1.5">
            <span className="text-[12px] font-medium text-[var(--text-secondary)]">
              {t('requestNameLabel')}
            </span>
            <input
              ref={nameInputRef}
              value={name}
              onChange={(e) => setName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') handleConfirmSave();
              }}
              className="w-full h-8 px-2.5 rounded-[6px] text-[13px] outline-none text-[var(--text-primary)]"
              style={{
                backgroundColor: 'var(--surface-bg)',
                border: '1px solid var(--border-focus)',
              }}
            />
          </label>

          {/* Save to Collections browser */}
          <div className="space-y-2">
            <div className="text-[12px] font-medium text-[var(--text-secondary)]">
              {t('saveToCollections')}
            </div>

            {/* Drill-down breadcrumbs */}
            <div className="flex items-center gap-1 text-[11.5px] text-[var(--text-muted)] flex-wrap">
              <button
                type="button"
                onClick={() => {
                  setCurrentParentId(null);
                  setSelectedFolderId(null);
                }}
                className={`hover:text-[var(--text-primary)] cursor-pointer ${
                  currentParentId === null ? 'text-[var(--text-primary)] font-medium' : ''
                }`}
              >
                {t('allCollections')}
              </button>
              {crumbs.map((c) => (
                <React.Fragment key={c.id}>
                  <ChevronRight size={11} className="opacity-50" />
                  <button
                    type="button"
                    onClick={() => {
                      setCurrentParentId(c.id);
                      setSelectedFolderId(c.id);
                    }}
                    className={`hover:text-[var(--text-primary)] cursor-pointer ${
                      c.id === currentParentId ? 'text-[var(--text-primary)] font-medium' : ''
                    }`}
                  >
                    {c.name}
                  </button>
                </React.Fragment>
              ))}
            </div>

            {/* Folder Search */}
            <div
              className="flex items-center gap-1.5 px-2.5 h-8 rounded-[6px] text-xs"
              style={{
                backgroundColor: 'var(--surface-subtle)',
                border: '1px solid var(--border-hairline)',
              }}
            >
              <Search size={12.5} className="text-[var(--text-muted)] shrink-0" />
              <input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t('searchFolderPlaceholder')}
                className="bg-transparent outline-none w-full text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
              />
            </div>

            {/* Folder List */}
            <div
              className="h-44 overflow-y-auto rounded-[6px] border p-1 space-y-0.5"
              style={{
                borderColor: 'var(--border-hairline)',
                backgroundColor: 'var(--surface-bg)',
              }}
            >
              {visibleFolders.length === 0 ? (
                <div className="h-full px-4 flex items-center justify-center text-center text-xs text-[var(--text-muted)]">
                  {currentParentId ? t('noSubfolders') : t('noCollections')}
                </div>
              ) : (
                visibleFolders.map((folder) => {
                  const isSelected = selectedFolderId === folder.id;
                  const hasChildren = containers.some((c) => c.parentId === folder.id);
                  return (
                    <div
                      key={folder.id}
                      onClick={() => setSelectedFolderId(folder.id)}
                      onDoubleClick={() => {
                        setCurrentParentId(folder.id);
                        setSelectedFolderId(folder.id);
                        setSearch('');
                      }}
                      className="h-8 px-2.5 rounded-lg flex items-center justify-between gap-2 text-[12.5px] cursor-pointer transition-colors hover:bg-[var(--surface-hover)]"
                      style={{
                        backgroundColor: isSelected ? 'var(--surface-active)' : undefined,
                      }}
                    >
                      <span className="flex items-center gap-2 min-w-0 text-[var(--text-primary)]">
                        <Folder size={13.5} className="text-[var(--text-muted)] shrink-0" />
                        <span className="truncate">{folder.name}</span>
                      </span>
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          setCurrentParentId(folder.id);
                          setSelectedFolderId(folder.id);
                          setSearch('');
                        }}
                        className={`w-5 h-5 rounded flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer ${
                          hasChildren ? 'opacity-80' : 'opacity-30 hover:opacity-80'
                        }`}
                      >
                        <ChevronRight size={13} />
                      </button>
                    </div>
                  );
                })
              )}
            </div>
          </div>

          {/* Footer: New Folder + Cancel / Save */}
          <div className="flex items-center justify-between gap-2 pt-1">
            {creatingFolder ? (
              <div className="flex items-center gap-1.5 flex-1">
                <input
                  autoFocus
                  value={newFolderName}
                  onChange={(e) => setNewFolderName(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') handleCreateNewFolder();
                    if (e.key === 'Escape') setCreatingFolder(false);
                  }}
                  placeholder={t('newFolder')}
                  className="flex-1 min-w-0 h-8 px-2.5 rounded-lg text-xs outline-none text-[var(--text-primary)]"
                  style={{
                    backgroundColor: 'var(--surface-subtle)',
                    border: '1px solid var(--border-focus)',
                  }}
                />
                <button
                  type="button"
                  onClick={handleCreateNewFolder}
                  className="h-8 px-2.5 rounded-lg text-xs font-medium cursor-pointer"
                  style={{
                    backgroundColor: 'var(--surface-active)',
                    color: 'var(--text-primary)',
                  }}
                >
                  {t('createBtn')}
                </button>
              </div>
            ) : (
              <button
                type="button"
                onClick={() => setCreatingFolder(true)}
                className="h-8 px-2.5 rounded-lg flex items-center gap-1.5 text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
              >
                <FolderPlus size={13.5} />
                <span>{t('newFolder')}</span>
              </button>
            )}

            <div className="flex items-center gap-1.5 shrink-0">
              <button
                type="button"
                onMouseDown={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  onClose();
                }}
                onClick={onClose}
                className="h-7 px-3 rounded-[6px] text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
              >
                {t('cancel')}
              </button>
              <button
                type="button"
                disabled={!name.trim()}
                onMouseDown={(e) => {
                  if (!name.trim()) return;
                  e.preventDefault();
                  handleConfirmSave();
                }}
                onClick={handleConfirmSave}
                className="h-7 px-3.5 rounded-[6px] text-xs font-medium disabled:opacity-40 cursor-pointer"
                style={{
                  backgroundColor: 'var(--accent-solid)',
                  color: 'var(--accent-solid-fg)',
                }}
              >
                {t('saveBtn')}
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

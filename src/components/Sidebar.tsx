import React, { useEffect, useRef, useState } from 'react';
import {
  ChevronRight,
  ChevronsDownUp,
  ChevronsUpDown,
  Clock,
  Crosshair,
  FilePlus,
  Folder,
  FolderOpen,
  FolderPlus,
  Layers,
  MoreHorizontal,
  Plus,
  Search,
  Terminal,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import type { CustomBackgroundConfig, HistoryEntry, Method, TreeNode } from '../types';
import { formatRelativeTime } from '../utils/format';
import { useI18n } from '../utils/i18n';
import { BackgroundLayer } from './BackgroundLayer';

const METHOD_DOT_COLOR: Record<Method, string> = {
  GET: 'bg-emerald-500',
  POST: 'bg-violet-500',
  PUT: 'bg-amber-500',
  PATCH: 'bg-cyan-500',
  DELETE: 'bg-rose-500',
  WS: 'bg-blue-500',
  GRPC: 'bg-teal-500',
  PLUGIN: 'bg-orange-500',
};

export type DropPosition = 'before' | 'inside' | 'after';

interface SidebarProps {
  width: number;
  section: 'collections' | 'history';
  onChangeSection: (section: 'collections' | 'history') => void;
  nodes: TreeNode[];
  expanded: Record<string, boolean>;
  activeId: string;
  history: HistoryEntry[];
  renamingId: string | null;
  renameText: string;
  onRenameTextChange: (text: string) => void;
  onCommitRename: (id: string) => void;
  onCancelRename: () => void;
  onToggleExpand: (id: string) => void;
  onToggleAllExpanded: (expand: boolean) => void;
  onLocateActive: () => void;
  onSelectNode: (id: string) => void;
  onCreateNode: (parentId: string | null, type: 'collection' | 'folder' | 'request') => void;
  onNewDraftRequest: () => void;
  onOpenCurlImport: () => void;
  onOpenCollectionImport: () => void;
  onOpenBrunoImport: () => void;
  onOpenWsdlImport?: () => void;
  onOpenContextMenu: (e: React.MouseEvent, nodeId: string | null) => void;
  onDropOnNode: (draggedId: string, targetId: string, position: DropPosition) => void;
  onSelectHistory: (entry: HistoryEntry) => void;
  onClearHistory: () => void;
  customBackground?: CustomBackgroundConfig;
  dark?: boolean;
}

export function Sidebar({
  width,
  section,
  onChangeSection,
  nodes,
  expanded,
  activeId,
  history,
  renamingId,
  renameText,
  onRenameTextChange,
  onCommitRename,
  onCancelRename,
  onToggleExpand,
  onToggleAllExpanded,
  onLocateActive,
  onSelectNode,
  onCreateNode,
  onNewDraftRequest,
  onOpenCurlImport,
  onOpenCollectionImport,
  onOpenBrunoImport,
  onOpenWsdlImport,
  onOpenContextMenu,
  onDropOnNode,
  onSelectHistory,
  onClearHistory,
  customBackground,
  dark = false,
}: SidebarProps) {
  const { lang, t } = useI18n();
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState('');
  const [addMenuOpen, setAddMenuOpen] = useState(false);
  const [dragVisual, setDragVisual] = useState<{
    nodeId: string;
    x: number;
    y: number;
  } | null>(null);
  const [dropHint, setDropHint] = useState<{
    targetId: string;
    position: DropPosition;
  } | null>(null);

  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const addMenuRef = useRef<HTMLDivElement | null>(null);
  const nodesRef = useRef(nodes);
  const onDropRef = useRef(onDropOnNode);
  const justDraggedAtRef = useRef(0);

  useEffect(() => {
    nodesRef.current = nodes;
    onDropRef.current = onDropOnNode;
  }, [nodes, onDropOnNode]);

  useEffect(() => {
    if (!searchOpen) return;
    const raf = requestAnimationFrame(() => searchInputRef.current?.focus());
    return () => cancelAnimationFrame(raf);
  }, [searchOpen]);

  useEffect(() => {
    if (!addMenuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (addMenuRef.current && !addMenuRef.current.contains(e.target as Node)) {
        setAddMenuOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setAddMenuOpen(false);
    };
    window.addEventListener('mousedown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [addMenuOpen]);

  // Native Pointer-Event Drag & Drop (100% reliable in Tauri v2 macOS WKWebView)
  const beginPointerDrag = (node: TreeNode, e: React.MouseEvent<HTMLDivElement>) => {
    if (e.button !== 0 || renamingId === node.id) return;
    const targetEl = e.target as HTMLElement | null;
    if (targetEl?.closest('button, input')) return;

    const startX = e.clientX;
    const startY = e.clientY;
    let started = false;
    let latestHint: { targetId: string; position: DropPosition } | null = null;

    const onMove = (ev: MouseEvent) => {
      const dx = ev.clientX - startX;
      const dy = ev.clientY - startY;
      if (!started && Math.hypot(dx, dy) < 5) return;

      if (!started) {
        started = true;
        window.getSelection()?.removeAllRanges();
        document.body.style.cursor = 'grabbing';
      }

      setDragVisual({ nodeId: node.id, x: ev.clientX, y: ev.clientY });

      const hit = document.elementFromPoint(ev.clientX, ev.clientY) as HTMLElement | null;
      const rowEl = hit?.closest('[data-tree-node-id]') as HTMLElement | null;
      const targetId = rowEl?.dataset.treeNodeId;

      if (!rowEl || !targetId || targetId === node.id) {
        latestHint = null;
        setDropHint(null);
        return;
      }

      const targetNode = nodesRef.current.find((n) => n.id === targetId);
      if (!targetNode) {
        latestHint = null;
        setDropHint(null);
        return;
      }

      // Root collections only reorder relative to other root collections
      if (node.type === 'collection' && targetNode.type !== 'collection') {
        latestHint = null;
        setDropHint(null);
        return;
      }

      const rect = rowEl.getBoundingClientRect();
      const relY = (ev.clientY - rect.top) / Math.max(1, rect.height);
      const isTargetContainer = targetNode.type !== 'request';

      let position: DropPosition;
      if (isTargetContainer && node.type !== 'collection') {
        position = relY < 0.28 ? 'before' : relY > 0.72 ? 'after' : 'inside';
      } else {
        position = relY < 0.5 ? 'before' : 'after';
      }

      if (latestHint?.targetId !== targetId || latestHint.position !== position) {
        latestHint = { targetId, position };
        setDropHint(latestHint);
      }
    };

    const onUp = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
      document.body.style.cursor = '';

      if (started) {
        justDraggedAtRef.current = Date.now();
        if (latestHint) {
          onDropRef.current(node.id, latestHint.targetId, latestHint.position);
        }
      }
      setDragVisual(null);
      setDropHint(null);
    };

    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  const normalizedQuery = searchQuery.trim().toLowerCase();

  const matchesOrHasMatchingDescendant = (nodeId: string): boolean => {
    if (!normalizedQuery) return true;
    const node = nodes.find((n) => n.id === nodeId);
    if (!node) return false;
    if (
      node.name.toLowerCase().includes(normalizedQuery) ||
      (node.url && node.url.toLowerCase().includes(normalizedQuery))
    ) {
      return true;
    }
    return nodes
      .filter((n) => n.parentId === nodeId)
      .some((child) => matchesOrHasMatchingDescendant(child.id));
  };

  const renderTree = (parentId: string | null, depth = 0) => {
    const children = nodes.filter(
      (n) => !n.isDraft && n.parentId === parentId && matchesOrHasMatchingDescendant(n.id)
    );
    return children.map((node, idx) => {
      const isExpanded = normalizedQuery ? true : !!expanded[node.id];
      const isSelected = activeId === node.id;
      const isCollection = node.type === 'collection';
      const isFolder = node.type === 'folder';
      const isContainer = isCollection || isFolder;
      const method: Method = node.method || 'GET';
      const isDraggingSelf = dragVisual?.nodeId === node.id;
      const activeDropPos = dropHint?.targetId === node.id ? dropHint.position : null;

      const prevNode = idx > 0 ? children[idx - 1] : null;
      const prevCollectionExpanded = Boolean(
        isCollection &&
          prevNode &&
          (normalizedQuery || expanded[prevNode.id]) &&
          nodes.some((n) => n.parentId === prevNode.id && !n.isDraft)
      );

      return (
        <div
          key={node.id}
          className={
            isCollection && idx > 0
              ? prevCollectionExpanded
                ? 'mt-2'
                : 'mt-0.5'
              : undefined
          }
        >
          <div
            data-tree-node-id={node.id}
            onMouseDown={(e) => {
              if (e.button === 2) {
                window.getSelection()?.removeAllRanges();
                return;
              }
              beginPointerDrag(node, e);
            }}
            onClick={() => {
              if (Date.now() - justDraggedAtRef.current < 180) return;
              onSelectNode(node.id);
            }}
            onContextMenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              window.getSelection()?.removeAllRanges();
              onOpenContextMenu(e, node.id);
            }}
            style={{
              paddingLeft: isCollection
                ? '6px'
                : isFolder
                ? `calc(${depth} * var(--tree-indent, 14px) + 4px)`
                : `calc(${depth} * var(--tree-indent, 14px) + 6px)`,
              height: isCollection ? '26px' : 'var(--tree-row-height, 27px)',
              fontSize: isCollection
                ? 'calc(var(--ui-font-size, 13px) - 0.5px)'
                : 'var(--ui-font-size, 13px)',
              color: isSelected
                ? 'var(--text-primary)'
                : isCollection
                ? 'var(--text-secondary)'
                : 'var(--text-tree)',
              backgroundColor:
                activeDropPos === 'inside'
                  ? 'var(--surface-active)'
                  : isSelected
                  ? 'var(--sidebar-active-bg)'
                  : undefined,
            }}
            className={`relative group flex items-center pr-1.5 mx-2 rounded-[5px] cursor-pointer transition-colors select-none ${
              isCollection
                ? 'font-semibold'
                : isSelected
                ? 'font-medium'
                : 'font-normal'
            } ${!isSelected && !dragVisual ? 'hover:bg-[var(--surface-hover)]' : ''} ${
              isDraggingSelf ? 'opacity-35' : ''
            } ${activeDropPos === 'inside' ? 'ring-1 ring-[var(--border-focus)]' : ''}`}
          >
            {/* Crisp 2px insertion indicator bar for drag reordering */}
            {activeDropPos === 'before' && (
              <span
                aria-hidden="true"
                className="pointer-events-none absolute -top-px left-1 right-1 h-[2px] rounded-full z-20 flex items-center"
                style={{ backgroundColor: 'var(--accent-solid)' }}
              >
                <span
                  className="w-1.5 h-1.5 rounded-full -ml-0.5"
                  style={{ backgroundColor: 'var(--accent-solid)' }}
                />
              </span>
            )}
            {activeDropPos === 'after' && (
              <span
                aria-hidden="true"
                className="pointer-events-none absolute -bottom-px left-1 right-1 h-[2px] rounded-full z-20 flex items-center"
                style={{ backgroundColor: 'var(--accent-solid)' }}
              >
                <span
                  className="w-1.5 h-1.5 rounded-full -ml-0.5"
                  style={{ backgroundColor: 'var(--accent-solid)' }}
                />
              </span>
            )}

            {/* Leading Disclosure / Icon / Semantic Jewel Dot — Zero Vertical Sticks */}
            {isContainer ? (
              <>
                <button
                  type="button"
                  aria-label={isExpanded ? 'Collapse' : 'Expand'}
                  onClick={(e) => {
                    e.stopPropagation();
                    onToggleExpand(node.id);
                  }}
                  className="w-4 h-4 mr-1 rounded-[4px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-active)] transition-colors shrink-0 cursor-pointer"
                >
                  <ChevronRight
                    size={12}
                    strokeWidth={1.9}
                    className={`transition-transform duration-150 ease-out ${
                      isExpanded ? 'rotate-90' : ''
                    }`}
                  />
                </button>
                {isFolder && (
                  <span className="mr-1.5 flex items-center justify-center text-[var(--text-muted)] shrink-0">
                    {isExpanded ? (
                      <FolderOpen size={13.5} strokeWidth={1.7} />
                    ) : (
                      <Folder size={13.5} strokeWidth={1.7} />
                    )}
                  </span>
                )}
              </>
            ) : (
              <span
                title={method}
                className="w-3.5 mr-2 flex items-center justify-center shrink-0"
              >
                <span className={`w-[6px] h-[6px] rounded-full ${METHOD_DOT_COLOR[method]}`} />
              </span>
            )}

            {/* Title or Inline Rename Input */}
            {renamingId === node.id ? (
              <input
                autoFocus
                value={renameText}
                onClick={(e) => e.stopPropagation()}
                onChange={(e) => onRenameTextChange(e.target.value)}
                onBlur={() => onCommitRename(node.id)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') onCommitRename(node.id);
                  if (e.key === 'Escape') onCancelRename();
                }}
                style={{
                  fontSize: 'var(--ui-font-size, 13px)',
                  borderColor: 'var(--border-focus)',
                }}
                className="flex-1 min-w-0 bg-[var(--surface-bg)] border rounded-[4px] px-1.5 py-0.5 outline-none text-[var(--text-primary)]"
              />
            ) : (
              <span className="flex-1 truncate leading-snug">{node.name}</span>
            )}

            {/* Clean Hover Actions Only */}
            {renamingId !== node.id && !dragVisual && (
              <div className="hidden group-hover:flex items-center gap-0.5 shrink-0 pl-1">
                {isContainer && (
                  <button
                    type="button"
                    title={t('newRequest')}
                    onClick={(e) => {
                      e.stopPropagation();
                      onCreateNode(node.id, 'request');
                    }}
                    className="w-5 h-5 rounded-[4px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-active)] cursor-pointer"
                  >
                    <Plus size={12} />
                  </button>
                )}
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    onOpenContextMenu(e, node.id);
                  }}
                  className="w-5 h-5 rounded-[4px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-active)] cursor-pointer"
                >
                  <MoreHorizontal size={12.5} />
                </button>
              </div>
            )}
          </div>

          {isContainer && isExpanded && (
            <div className={isCollection ? 'mt-0.5 space-y-px' : 'space-y-px'}>
              {renderTree(node.id, depth + 1)}
            </div>
          )}
        </div>
      );
    });
  };

  const filteredHistory = history.filter(
    (h) =>
      !normalizedQuery ||
      h.requestName.toLowerCase().includes(normalizedQuery) ||
      h.resolvedUrl.toLowerCase().includes(normalizedQuery)
  );

  const requestCount = nodes.filter((n) => n.type === 'request' && !n.isDraft).length;
  const draggedNode = dragVisual ? nodes.find((n) => n.id === dragVisual.nodeId) : null;

  return (
    <aside
      style={{ width: `${width}px`, backgroundColor: 'var(--shell-bg)' }}
      className="relative shrink-0 flex flex-col h-full select-none min-h-0 overflow-hidden"
    >
      <BackgroundLayer
        config={customBackground}
        active={customBackground?.scope === 'sidebar'}
        dark={dark}
      />
      {/* Clean Single-Title Header */}
      <div className="shrink-0">
        <div
          className="px-3 flex items-center justify-between gap-2 border-b"
          style={{
            height: 'var(--tab-strip-height, 35px)',
            borderColor: 'var(--border-hairline)',
          }}
        >
          <div className="flex items-center gap-2 min-w-0">
            {section === 'collections' ? (
              <Layers size={13.5} className="text-[var(--text-muted)] shrink-0" />
            ) : (
              <Clock size={13.5} className="text-[var(--text-muted)] shrink-0" />
            )}
            <span className="text-[12.5px] font-semibold text-[var(--text-primary)] truncate">
              {section === 'collections' ? t('collections') : t('history')}
            </span>
            <span className="text-[10.5px] font-mono-code tabular-nums text-[var(--text-muted)] opacity-75">
              {section === 'collections' ? requestCount : history.length}
            </span>
          </div>

          <div className="flex items-center gap-0.5 shrink-0">
            <button
              type="button"
              title={section === 'collections' ? t('filterRequests') : t('filterHistory')}
              onClick={() => {
                if (searchOpen && !searchQuery) {
                  setSearchOpen(false);
                } else if (searchOpen && searchQuery) {
                  setSearchQuery('');
                  setSearchOpen(false);
                } else {
                  setSearchOpen(true);
                }
              }}
              className={`w-6 h-6 rounded-[5px] flex items-center justify-center transition-colors cursor-pointer ${
                searchOpen || searchQuery
                  ? 'text-[var(--text-primary)] bg-[var(--surface-active)]'
                  : 'text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
              }`}
            >
              <Search size={13} />
            </button>

            {section === 'collections' ? (
              <>
                {nodes.some((n) => n.id === activeId && !n.isDraft) && (
                  <button
                    type="button"
                    title={t('locateActiveRequest')}
                    onClick={onLocateActive}
                    className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                  >
                    <Crosshair size={12.5} />
                  </button>
                )}
                {nodes.some((n) => n.type !== 'request') && (() => {
                  const anyExpanded = nodes.some(
                    (n) => n.type !== 'request' && Boolean(expanded[n.id])
                  );
                  return (
                    <button
                      type="button"
                      title={anyExpanded ? t('collapseAllFolders') : t('expandAllFolders')}
                      onClick={() => onToggleAllExpanded(!anyExpanded)}
                      className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                    >
                      {anyExpanded ? <ChevronsDownUp size={13} /> : <ChevronsUpDown size={13} />}
                    </button>
                  );
                })()}
                <div ref={addMenuRef} className="relative">
                  <button
                    type="button"
                    title={t('newCollection')}
                    onClick={() => setAddMenuOpen((o) => !o)}
                    className={`w-6 h-6 rounded-[5px] flex items-center justify-center transition-colors cursor-pointer ${
                      addMenuOpen
                        ? 'text-[var(--text-primary)] bg-[var(--surface-active)]'
                        : 'text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                    }`}
                  >
                    <Plus size={14} />
                  </button>

                  {addMenuOpen && (
                    <div
                      className="animate-wepost-pop absolute right-0 top-7 w-56 rounded-[8px] p-1 z-50 text-xs border"
                      style={{
                        backgroundColor: 'var(--surface-elevated)',
                        borderColor: 'var(--border-subtle)',
                        boxShadow: 'var(--popover-shadow)',
                      }}
                    >
                    <button
                      type="button"
                      onClick={() => {
                        setAddMenuOpen(false);
                        onCreateNode(null, 'collection');
                      }}
                      className="w-full px-2.5 py-1.5 rounded-[5px] text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                    >
                      <FolderPlus size={12.5} className="text-[var(--text-muted)]" />
                      <span>{t('newCollection')}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setAddMenuOpen(false);
                        onNewDraftRequest();
                      }}
                      className="w-full px-2.5 py-1.5 rounded-[5px] text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                    >
                      <FilePlus size={12.5} className="text-[var(--text-muted)]" />
                      <span>{t('newRequest')}</span>
                    </button>
                    <div className="my-1 h-px" style={{ backgroundColor: 'var(--border-hairline)' }} />
                    <button
                      type="button"
                      onClick={() => {
                        setAddMenuOpen(false);
                        onOpenCurlImport();
                      }}
                      className="w-full px-2.5 py-1.5 rounded-[5px] text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                    >
                      <Terminal size={12.5} className="text-[var(--text-muted)]" />
                      <span>{t('importCurl')}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setAddMenuOpen(false);
                        onOpenCollectionImport();
                      }}
                      className="w-full px-2.5 py-1.5 rounded-[5px] text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                    >
                      <Upload size={12.5} className="text-[var(--text-muted)]" />
                      <span className="truncate">{t('importCollection')}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setAddMenuOpen(false);
                        onOpenBrunoImport();
                      }}
                      className="w-full px-2.5 py-1.5 rounded-[5px] text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                    >
                      <FolderOpen size={12.5} className="text-[var(--text-muted)] shrink-0" />
                      <span className="truncate">{t('importBrunoFolder')}</span>
                    </button>
                    {onOpenWsdlImport && (
                      <button
                        type="button"
                        onClick={() => {
                          setAddMenuOpen(false);
                          onOpenWsdlImport();
                        }}
                        className="w-full px-2.5 py-1.5 rounded-[5px] text-left flex items-center gap-2 hover:bg-[var(--surface-hover)] text-[var(--text-primary)] cursor-pointer"
                      >
                        <Upload size={12.5} className="text-[var(--text-muted)] shrink-0" />
                        <span className="truncate">
                          {lang === 'zh' ? '导入 WSDL / SOAP' : 'Import WSDL / SOAP'}
                        </span>
                      </button>
                    )}
                  </div>
                )}
                </div>
              </>
            ) : (
              <>
                {history.length > 0 && (
                  <button
                    type="button"
                    title={t('clearHistory')}
                    onClick={onClearHistory}
                    className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-rose-500 hover:bg-rose-500/10 transition-colors cursor-pointer"
                  >
                    <Trash2 size={12.5} />
                  </button>
                )}
                <button
                  type="button"
                  title={t('collections')}
                  onClick={() => onChangeSection('collections')}
                  className="w-6 h-6 rounded-[5px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                >
                  <X size={13} />
                </button>
              </>
            )}
          </div>
        </div>

        {/* On-Demand Filter Bar */}
        {searchOpen && (
          <div
            className="animate-wepost-slide-down px-2.5 py-2 border-b"
            style={{ borderColor: 'var(--border-hairline)' }}
          >
            <div
              className="flex items-center gap-1.5 px-2 h-[26px] rounded-[5px] border transition-colors focus-within:border-[var(--border-focus)]"
              style={{
                backgroundColor: 'var(--sidebar-input-bg)',
                borderColor: 'var(--border-subtle)',
              }}
            >
              <Search size={11.5} className="text-[var(--text-muted)] shrink-0" />
              <input
                ref={searchInputRef}
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Escape') {
                    e.stopPropagation();
                    setSearchQuery('');
                    setSearchOpen(false);
                  }
                }}
                placeholder={section === 'collections' ? t('filterRequests') : t('filterHistory')}
                className="bg-transparent outline-none w-full text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
              />
              <button
                type="button"
                onClick={() => {
                  setSearchQuery('');
                  setSearchOpen(false);
                }}
                className="w-4 h-4 rounded-[3px] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer shrink-0"
              >
                <X size={11} />
              </button>
            </div>
          </div>
        )}
      </div>

      {/* Clean Whitespace Tree / History List */}
      {section === 'collections' ? (
        <div
          className="flex-1 overflow-y-auto py-2"
          onContextMenu={(e) => {
            e.preventDefault();
            window.getSelection()?.removeAllRanges();
            onOpenContextMenu(e, null);
          }}
        >
          {renderTree(null)}
          {nodes.filter((n) => !n.isDraft).length === 0 && (
            <div className="px-4 py-10 flex flex-col items-center gap-2.5 text-center text-xs text-[var(--text-muted)]">
              <span>{t('noCollections')}</span>
              <button
                type="button"
                onClick={() => onCreateNode(null, 'collection')}
                className="h-7 px-3 rounded-[5px] flex items-center gap-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--surface-active)] transition-colors cursor-pointer"
                style={{ backgroundColor: 'var(--surface-hover)' }}
              >
                <FolderPlus size={12.5} />
                <span>{t('newCollection')}</span>
              </button>
            </div>
          )}
        </div>
      ) : (
        <div className="flex-1 overflow-y-auto py-1.5 px-2 space-y-0.5">
          {filteredHistory.length === 0 ? (
            <div className="px-2 py-8 text-center text-xs text-[var(--text-muted)]">
              {t('noHistory')}
            </div>
          ) : (
            filteredHistory.map((item) => (
              <button
                key={item.id}
                type="button"
                onClick={() => onSelectHistory(item)}
                className="w-full px-2 py-1.5 rounded-[5px] text-left hover:bg-[var(--surface-hover)] transition-colors cursor-pointer group"
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2 min-w-0">
                    <span
                      className={`w-[6px] h-[6px] rounded-full shrink-0 ${METHOD_DOT_COLOR[item.method]}`}
                    />
                    <span
                      className="text-[var(--text-primary)] truncate"
                      style={{ fontSize: 'var(--ui-font-size, 13px)' }}
                    >
                      {item.requestName}
                    </span>
                  </div>
                  <span className="text-[10.5px] text-[var(--text-muted)] shrink-0 tabular-nums">
                    {formatRelativeTime(item.timestamp)}
                  </span>
                </div>
                <div className="mt-0.5 pl-3.5 flex items-center justify-between gap-2 text-[11px] text-[var(--text-muted)] font-mono-code">
                  <span className="truncate">{item.resolvedUrl}</span>
                  {item.status ? (
                    <span
                      className={`shrink-0 tabular-nums ${
                        item.status < 400
                          ? 'text-emerald-600 dark:text-emerald-400'
                          : 'text-rose-500 dark:text-rose-400'
                      }`}
                    >
                      {item.status}
                    </span>
                  ) : item.error ? (
                    <span className="text-rose-500 dark:text-rose-400 shrink-0">ERR</span>
                  ) : null}
                </div>
              </button>
            ))
          )}
        </div>
      )}

      {/* Sleek Floating Drag Ghost Pill following pointer at 60fps */}
      {dragVisual && draggedNode && (
        <div
          className="fixed pointer-events-none z-50 h-7 px-2.5 rounded-[6px] border flex items-center gap-2 text-[12px] font-medium text-[var(--text-primary)] max-w-[210px]"
          style={{
            left: dragVisual.x + 12,
            top: dragVisual.y + 10,
            backgroundColor: 'var(--surface-elevated)',
            borderColor: 'var(--border-subtle)',
            boxShadow: 'var(--popover-shadow)',
          }}
        >
          {draggedNode.type === 'request' ? (
            <span
              className={`w-[6px] h-[6px] rounded-full shrink-0 ${
                METHOD_DOT_COLOR[draggedNode.method || 'GET']
              }`}
            />
          ) : (
            <Folder size={12.5} className="text-[var(--text-muted)] shrink-0" />
          )}
          <span className="truncate">{draggedNode.name}</span>
        </div>
      )}
    </aside>
  );
}

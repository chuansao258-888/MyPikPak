import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { CollectionEntry } from "../../../../components";
import { refreshCommand, selectAllCommand, usePagePanel, viewCommand } from "../../../../components/page";
import { DURATION, EASE, runInterruptibleAnimation } from "../../../../components/motion";
import {
  canOpenMediaEntry,
  getSelectedEntries,
  isSelectionBarOpen,
  parseDrivePortError,
  toCollectionEntry,
  useThumbnails,
  type DriveEntry,
  type DetailResult,
} from "../../../files";
import { useSearchContextMenu } from "../../hooks/useSearchContextMenu";
import { useSearchSelectionActions } from "../../hooks/useSearchSelectionActions";
import {
  beginLoadMore,
  beginRetryInitial,
  beginSearch,
  createSearchState,
  highlightSegments,
  isMatchingSearchRequest,
  settleSearch,
} from "../../state/reducer";
import type { SearchHit, SearchRequest } from "../../state/types";
import { SearchResultsHeader } from "./header";
import { SearchResultsCanvas } from "./results";
import { SearchResultsOverlays } from "./overlays";
import { useSearchScrollRestore } from "./scrollRestore";
import type { SearchResultsPageProps } from "./types";
import { zhCN } from "../../../../locales/zh-CN";
import "../../search.css";

const systemNow = () => new Date();

/** 80 · 搜索结果 / 104 · 搜索结果 · 列表 (M7-D03/M7-AC-06). */
export function SearchResultsPage({
  sessionId,
  port,
  drivePort,
  query,
  indexStatus,
  onRebuild,
  onCancelRebuild,
  onFilterChange,
  onOpenFolder,
  onOpenLocation,
  onOpenMedia,
  onDownload,
  onShare,
  onAddToCollections,
  recentCollections,
  onQuickAddToCollection,
  collectionMemberships,
  onVisibleCollectionEntriesChange,
  moveToTrash,
  onTrashSucceeded,
  onUndoTrash,
  canUndoTrash = false,
  reconcileTrashMutation,
  onPublishFeedback,
  onContentRevision,
  onOpenFolderById,
  onBack,
  active,
  sort,
  onChangeSort,
  viewMode = "grid",
  onChannelViewMode,
  now = systemNow,
  onSessionChanged,
  onBatchRename,
  localPins,
}: SearchResultsPageProps) {
  const [state, setState] = useState(() => createSearchState(sessionId));
  const stateRef = useRef(state);
  stateRef.current = state;
  const portRef = useRef(port);
  portRef.current = port;
  const executedRef = useRef<string | null>(null);
  const lastQueryToken = useRef(0);
  const mounted = useRef(true);
  const page = useRef<HTMLDivElement>(null);
  const pageMotion = useRef<Animation | null>(null);
  const previousQueryToken = useRef(query.token);
  const tail = useRef<HTMLDivElement>(null);
  // R59-F O4: the dialog paints from the locally-known hit immediately and
  // fills the remaining fields from DRV-04 in the background.
  const [details, setDetails] = useState<{
    entryId: string; anchor: HTMLElement; epoch: number; result: DetailResult | null;
    initialEntry: DriveEntry | null;
  } | null>(null);
  const detailRequest = useRef(0);
  const [activationEpoch, setActivationEpoch] = useState(0);
  const wasActiveRef = useRef(active);
  useEffect(() => {
    if (active && !wasActiveRef.current) setActivationEpoch((n) => n + 1);
    wasActiveRef.current = active;
  }, [active]);
  // THC-S16 (PR-2): search results wire img onLoad to onThumbnailLoad, so
  // unloaded handles get one late upgrade ask per tile per result view.
  const { thumbnailUrls, folderPreviews, onVisibleEntriesChange, onThumbnailError, onThumbnailLoad } = useThumbnails({
    sessionId,
    drivePort,
    scope: `${query.token}:${activationEpoch}`,
    upgrade: true,
  });
  const onVisibleSearchEntriesChange = useCallback((entries: readonly CollectionEntry[]) => { onVisibleEntriesChange(entries); onVisibleCollectionEntriesChange?.(entries); }, [onVisibleEntriesChange, onVisibleCollectionEntriesChange]);

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  // New submitted query: epoch fence clears old pages, selection and cursors.
  useEffect(() => {
    if (lastQueryToken.current === query.token) return;
    lastQueryToken.current = query.token;
    executedRef.current = null;
    setState((prev) => beginSearch(prev, { keyword: query.keyword, filter: query.filter }));
  }, [query]);

  useEffect(() => {
    if (previousQueryToken.current === query.token) return;
    previousQueryToken.current = query.token;
    runInterruptibleAnimation(
      page.current,
      pageMotion,
      [{ opacity: 0 }, { opacity: 1 }],
      [{ opacity: 0 }, { opacity: 1 }],
      { duration: DURATION.fast, easing: EASE.standard },
    );
  }, [query.token]);

  useEffect(() => () => pageMotion.current?.cancel(), []);

  const execute = useCallback((request: SearchRequest) => {
    const key = `${request.epoch}|${request.kind}|${request.cursor ?? ""}`;
    if (executedRef.current === key) return;
    executedRef.current = key;
    const applyOutcome = (outcome: { ok: true; data: unknown } | { ok: false; error: unknown }) => {
      if (!mounted.current) return;
      const settled = settleSearch(stateRef.current, request, outcome);
      if (!isMatchingSearchRequest(stateRef.current, request)) return;
      setState((prev) => settleSearch(prev, request, outcome).state);
      if (settled.notifySessionChanged && settled.state.error) {
        onSessionChanged(settled.state.error, sessionId);
      }
    };
    portRef.current
      .query({
        keyword: request.keyword,
        filter: request.filter,
        cursor: request.cursor,
        expectedSessionId: sessionId,
      })
      .then(
        (data) => applyOutcome({ ok: true, data }),
        (error) => applyOutcome({ ok: false, error }),
      );
  }, [onSessionChanged, sessionId]);

  useEffect(() => {
    const request = state.request;
    if (!request || request.epoch < 1) return;
    execute(request);
  }, [state.request, execute]);

  const handleLoadMore = useCallback(() => {
    setState((prev) => beginLoadMore(prev));
  }, []);

  useEffect(() => {
    if (state.paginationStatus !== "has_more" || !active) return;
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    const sentinel = tail.current;
    if (!scroll || !sentinel) return;
    const check = () => {
      if (scroll.clientHeight > 0
        && sentinel.getBoundingClientRect().top - scroll.getBoundingClientRect().bottom <= scroll.clientHeight) {
        handleLoadMore();
      }
    };
    check();
    scroll.addEventListener("scroll", check, { passive: true });
    return () => scroll.removeEventListener("scroll", check);
  }, [active, state.paginationStatus, state.items.length, handleLoadMore]);

  const entryCache = useRef<{ epoch: number; now: typeof now; time: Date; entries: WeakMap<SearchHit, CollectionEntry> } | null>(null);
  const items = useMemo(() => {
    if (!entryCache.current || entryCache.current.epoch !== state.epoch || entryCache.current.now !== now) {
      entryCache.current = { epoch: state.epoch, now, time: now(), entries: new WeakMap() };
    }
    const cache = entryCache.current;
    return state.items.map((hit) => {
      const cached = cache.entries.get(hit);
      const previewChildren = hit.kind === "folder" ? folderPreviews.get(hit.id) : undefined;
      const pinned = localPins?.pinnedIds.has(hit.id);
      if (cached && cached.previewChildren === previewChildren && cached.pinned === pinned) return cached;
      const asDriveEntry: DriveEntry = {
        id: hit.id, name: hit.name, kind: hit.kind, category: hit.category,
        sizeBytes: hit.sizeBytes, modifiedAt: hit.modifiedAt, starred: hit.starred,
      };
      const entry: CollectionEntry = {
        ...toCollectionEntry(asDriveEntry, cache.time),
        previewChildren,
        secondaryLabel: hit.locationLabel,
        highlight: highlightSegments(hit.name, hit.matchedRanges),
        // CONS-R11 (SEL-A04): same pinned badge as FilesPage (FilesPage.tsx:261-268).
        pinned,
      };
      cache.entries.set(hit, entry);
      return entry;
    });
  }, [state.items, state.epoch, now, folderPreviews, localPins?.pinnedIds]);
  const selectedEntries = useMemo(
    () => getSelectedEntries(state.items, state.selectedIds),
    [state.items, state.selectedIds],
  );
  const allSelectedStarred = selectedEntries.length > 0 && selectedEntries.every((entry) => entry.starred);
  // BRN-08: mirror each success into the loaded hits; search results keep their scroll.
  const openBatchRename = useMemo(() => {
    if (!onBatchRename || !drivePort.renameEntry) return undefined;
    return () => onBatchRename({
      entries: selectedEntries.map((entry) => {
        const hit = state.items.find((item) => item.id === entry.id);
        return { id: entry.id, name: entry.name, kind: entry.kind, parentId: hit?.parentId };
      }),
      onRenamed: (entryId, newName) => setState((prev) => ({
        ...prev,
        items: prev.items.map((hit) => (hit.id === entryId ? { ...hit, name: newName, matchedRanges: [] } : hit)),
      })),
    });
  }, [onBatchRename, drivePort.renameEntry, selectedEntries, state.items]);
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const mountedRef = useRef(true);
  useEffect(() => () => { mountedRef.current = false; }, []);
  const selection = useSearchSelectionActions({
    sessionId, drivePort, state, setState, mountedRef, onSessionChangedRef,
    selectedEntries, allSelectedStarred,
    moveToTrash, reconcileTrashMutation, onTrashSucceeded, onUndoTrash,
    onPublishFeedback, onOpenFolderById, onContentRevision,
    namesTaken: port.namesTaken,
  });
  const selectionBarOpen = isSelectionBarOpen({
    selectedCount: state.selectedIds.length, drivePort, onShare, onDownload, moveToTrash,
  });
  // CONS-R11 (SEL-A04): pin/unpin through the same useLocalPins instance FilesPage gets from
  // App (content.tsx:101). Search hits span folders, so each pin records the hit's own
  // parentId — otherwise the 已固定 page would open the wrong path.
  const togglePins = useCallback((ids: string[]) => {
    if (!localPins || ids.length === 0) return;
    const idSet = new Set(ids);
    if (ids.every((id) => localPins.pinnedIds.has(id))) {
      void localPins.unpinEntries(ids);
      return;
    }
    const byParent = new Map<string | null, DriveEntry[]>();
    for (const hit of stateRef.current.items) {
      if (!idSet.has(hit.id) || localPins.pinnedIds.has(hit.id)) continue;
      const group = byParent.get(hit.parentId) ?? [];
      group.push({
        id: hit.id, name: hit.name, kind: hit.kind, category: hit.category,
        sizeBytes: hit.sizeBytes, modifiedAt: hit.modifiedAt, starred: hit.starred,
      });
      byParent.set(hit.parentId, group);
    }
    for (const [parentId, entries] of byParent) void localPins.pinEntries(entries, parentId);
  }, [localPins]);
  const selectIds = (ids: string[]) => setState((prev) => ({ ...prev, selectedIds: ids, selectionAnchorId: null }));
  const loadedIds = useMemo(() => state.items.map((hit) => hit.id), [state.items]);
  // CONS-R5 (CON-A-4): the shared list keyboard contract, wired once via FileList props.
  const listKeyboard = {
    // CONS-R1: Ctrl+A selects exactly the header 全选 button's id set (all loaded hits).
    onSelectAllKey: () => selectIds(loadedIds),
    // CONS-R6: Delete runs the bottom-bar 移到回收站 function itself (immediate + undo, OQ-03).
    onDeleteKey: moveToTrash ? () => selection.batchOps.openTrashConfirm() : undefined,
    // CONS-R5: F2 renames the single selection through the existing rename dialog.
    onRenameKey: drivePort.renameEntry && state.selectedIds.length === 1 ? () => {
      const entry = selectedEntries[0];
      if (!entry) return;
      const origin = page.current?.querySelector<HTMLElement>(`[data-entry-id="${CSS.escape(entry.id)}"]`) ?? null;
      selection.nameDlg.openNameDialog("rename", entry, origin);
    } : undefined,
  };
  const pageMenu = usePagePanel({
    page, active, menuLabel: zhCN.search.blankMenuLabel, onBack,
    commands: [
      onChannelViewMode && viewCommand({ viewMode, toGridLabel: zhCN.files.viewToGrid, toListLabel: zhCN.files.viewToList, onChange: onChannelViewMode }),
      refreshCommand({ label: zhCN.files.refreshLabel, disabled: state.loadStatus === "loading", onSelect: () => setState(beginRetryInitial) }),
      selectAllCommand({ ids: loadedIds, selectedIds: state.selectedIds, onChange: selectIds, label: zhCN.shell.components.selectAllLabel }),
    ],
    selection: { count: state.selectedIds.length, onDelete: listKeyboard.onDeleteKey, onRename: listKeyboard.onRenameKey },
  });
  // COL-R09 / SRC-B03: the shared context menu on loaded hits.
  const contextMenu = useSearchContextMenu({
    sessionId, epoch: state.epoch, active, drivePort, stateRef, setState,
    onAddToCollections, onShare, onDownload, moveToTrash, onOpenMedia, localPins,
  });
  const contextHit = contextMenu.openContext
    ? state.items.find((item) => item.id === contextMenu.openContext?.entryId) ?? null
    : null;
  // R59-E N2 (SRC-B05): keep the scroll offset across the hidden folder visit.
  useEffect(() => {
    // R59-E (SRC-B05): the kept page comes back selection-free.
    if (active) return;
    setState((prev) => prev.selectedIds.length > 0 ? { ...prev, selectedIds: [] } : prev);
  }, [active]);
  const targetScrollTop = useSearchScrollRestore({ active, query, page });

  const openDetails = (hitId: string, anchor: HTMLElement) => {
    if (!drivePort.getEntry) return;
    const request = ++detailRequest.current;
    const epoch = state.epoch;
    const hit = stateRef.current.items.find((item) => item.id === hitId);
    const initialEntry: DriveEntry | null = hit ? {
      id: hit.id, name: hit.name, kind: hit.kind, category: hit.category,
      sizeBytes: hit.sizeBytes, modifiedAt: hit.modifiedAt, starred: hit.starred,
    } : null;
    setDetails({ entryId: hitId, anchor, epoch, result: null, initialEntry });
    const current = () => mounted.current && detailRequest.current === request
      && stateRef.current.epoch === epoch;
    void drivePort.getEntry({ entryId: hitId, expectedSessionId: sessionId }).then((detail) => {
      if (!current()) return;
      if (!detail || detail.id !== hitId) {
        setDetails({ entryId: hitId, anchor, epoch, initialEntry, result: { error: {
          code: "drive_invalid_response", messageKey: "drive.invalid_response", retry: "none",
        } } });
        return;
      }
      setDetails({ entryId: hitId, anchor, epoch, initialEntry, result: { data: detail } });
    }, (raw: unknown) => {
      if (!current()) return;
      const error = parseDrivePortError(raw);
      setDetails({ entryId: hitId, anchor, epoch, initialEntry, result: { error } });
      if (error.code === "session_changed") onSessionChanged(error, sessionId);
    });
  };

  const handleOpen = (entry: CollectionEntry) => {
    const hit = state.items.find((item) => item.id === entry.id);
    if (!hit) return;
    if (hit.kind === "folder") {
      onOpenFolder(hit);
      return;
    }
    if (canOpenMediaEntry(hit, onOpenMedia) && onOpenMedia) {
      onOpenMedia({ id: hit.id, name: hit.name, category: hit.category });
      return;
    }
    const anchor = page.current?.querySelector<HTMLElement>(`[data-entry-id="${CSS.escape(hit.id)}"]`);
    if (anchor && drivePort.getEntry) openDetails(hit.id, anchor);
  };

  return (
    <div className="mp-search-results mp-page">
      <SearchResultsHeader
        state={state} indexStatus={indexStatus}
        onRebuild={onRebuild} onCancelRebuild={onCancelRebuild}
        onFilterChange={onFilterChange}
        sort={sort ?? { sortField: "modifiedAt", sortDirection: "desc", foldersFirst: true }}
        onChangeSort={onChangeSort} viewMode={viewMode} onChannelViewMode={onChannelViewMode}
        onClearSelection={() => selectIds([])} onSelectAll={selectIds}
      />
      <SearchResultsCanvas
        state={state} setState={setState} indexStatus={indexStatus} onRebuild={onRebuild}
        page={page} tail={tail} items={items} scopeKey={String(query.token)} targetScrollTop={targetScrollTop}
        active={active} viewMode={viewMode} handleOpen={handleOpen} handleLoadMore={handleLoadMore}
        onContext={contextMenu.handleContext} thumbnailUrls={thumbnailUrls} onThumbnailError={onThumbnailError} onThumbnailLoad={onThumbnailLoad}
        collectionMemberships={collectionMemberships}
        onSelectAllKey={listKeyboard.onSelectAllKey} onDeleteKey={listKeyboard.onDeleteKey} onRenameKey={listKeyboard.onRenameKey}
        onVisibleEntriesChange={onVisibleSearchEntriesChange}
        onItemDragStart={onAddToCollections ? (event, entryId) => {
          event.dataTransfer.setData("application/x-mypikpak-collection", JSON.stringify({
            kind: "entries", entryIds: state.selectedIds.includes(entryId) ? state.selectedIds : [entryId],
          }));
          event.dataTransfer.effectAllowed = "copy";
        } : undefined}
      />
      <SearchResultsOverlays
        sessionId={sessionId} drivePort={drivePort} canUndoTrash={canUndoTrash} onUndoTrash={onUndoTrash}
        onSessionChanged={onSessionChanged} onAddToCollections={onAddToCollections}
        recentCollections={recentCollections} onQuickAddToCollection={onQuickAddToCollection}
        onShare={onShare} onDownload={onDownload} moveToTrash={moveToTrash}
        onOpenFolder={onOpenFolder} onOpenLocation={onOpenLocation} onOpenMedia={onOpenMedia}
        state={state} selectedEntries={selectedEntries} allSelectedStarred={allSelectedStarred}
        selectionBarOpen={selectionBarOpen} selection={selection} openBatchRename={openBatchRename}
        localPins={localPins} onTogglePins={togglePins}
        openDetails={openDetails}
        onAddToCollectionsSelected={onAddToCollections ? () => onAddToCollections(state.selectedIds) : undefined}
        onOpenTarDialog={() => undefined} contextMenu={contextMenu} contextHit={contextHit}
        details={details} thumbnailUrls={thumbnailUrls}
        closeDetails={() => { detailRequest.current += 1; setDetails(null); }}
        retryDetails={() => openDetails(details!.entryId, details!.anchor)}
        navigateDetails={(path) => {
          setDetails(null);
          onOpenFolderById?.(path.at(-1)?.id ?? null);
        }}
      />
      {pageMenu}
    </div>
  );
}

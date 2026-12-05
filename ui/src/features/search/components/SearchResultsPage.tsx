import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  Button,
  ContentHeaderTools,
  EmptyState,
  FileList,
  FilterChips,
  Icon,
  IconButton,
  InlineNotice,
  PageHeader,
  SelectionCount,
  type CollectionEntry,
  type CollectionViewMode,
} from "../../../components";
import { runInterruptibleAnimation } from "../../../components/motion";
import { LOADING_COPY } from "../../../domain/format";
import {
  canOpenMediaEntry,
  BatchDialogs,
  DriveDetails,
  DriveSort,
  NameDialog,
  SelectionBar,
  areAllSelected,
  getSelectedEntries,
  isSelectionBarOpen,
  parseDrivePortError,
  toCollectionEntry,
  useThumbnails,
  type DetailResult,
  type DriveEntry,
  type DrivePort,
  type DrivePortError,
  type DriveSortDirection,
  type DriveSortField,
  type TrashUndoResult,
} from "../../files";
import { zhCN } from "../../../locales/zh-CN";
import { SearchContextMenu } from "./SearchContextMenu";
import { useSearchContextMenu } from "../hooks/useSearchContextMenu";
import { useSearchSelectionActions } from "../hooks/useSearchSelectionActions";
import {
  beginLoadMore,
  beginRetryInitial,
  beginSearch,
  createSearchState,
  highlightSegments,
  isMatchingSearchRequest,
  selectSearchHit,
  settleSearch,
} from "../state/reducer";
import type { SearchFilter, SearchHit, SearchIndexStatus, SearchPort, SearchRequest } from "../state/types";
import type { BatchRenameOpenRequest } from "../../../domain/batchRename";
import "../search.css";

const CHIP_ORDER: SearchFilter[] = ["starred", "audio", "image", "video", "folder", "shared", "uploaded"];
const systemNow = () => new Date();

export interface SearchResultsPageProps {
  sessionId: string;
  port: SearchPort;
  drivePort: DrivePort;
  query: { keyword: string; filter: SearchFilter | null; token: number };
  indexStatus: SearchIndexStatus | null;
  onRebuild(): void;
  onCancelRebuild(): void;
  onFilterChange(filter: SearchFilter | null): void;
  onOpenFolder(hit: SearchHit): void;
  onOpenLocation?: (hit: SearchHit) => void;
  onOpenMedia?: (entry: { id: string; name: string; category: string }) => void;
  /** M8-R98b-2: entries whose player open has not been revealed yet. */
  openingIds?: ReadonlySet<string>;
  onDownload?: (entries: DriveEntry[]) => void;
  /** R59-E: shared Files selection actions on the search hits. */
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  /** COL-R09: App-owned collections picker, opened with the menu-scoped entry ids. */
  onAddToCollections?: (entryIds: string[]) => void;
  recentCollections?: import("../../../components").RecentCollection[];
  onQuickAddToCollection?: (entryIds: string[], collectionId: string) => void;
  collectionMemberships?: ReadonlyMap<string, { count: number; tooltip: string }>;
  onVisibleCollectionEntriesChange?: (entries: readonly CollectionEntry[]) => void;
  moveToTrash?: (input: { entryIds: string[]; expectedSessionId: string; requestId: string }) => Promise<import("../../files").BatchItemResult[]>;
  onTrashSucceeded?: (entryIds: string[], options: { toast: boolean }) => void;
  onUndoTrash?: () => Promise<TrashUndoResult>;
  canUndoTrash?: boolean;
  reconcileTrashMutation?: DrivePort["reconcileMutation"];
  onPublishFeedback?: (
    message: string,
    icon?: "check" | "alert",
    action?: { label: string; onClick: () => void },
  ) => void;
  onContentRevision?: () => void;
  onOpenFolderById?: (folderId: string | null) => void;
  /** False while a folder opened from the results is on screen (R59-E N2 keep-alive). */
  active: boolean;
  sort?: { sortField: DriveSortField; sortDirection: DriveSortDirection; foldersFirst: boolean };
  onChangeSort?: (patch: Partial<{ sortField: DriveSortField; sortDirection: DriveSortDirection; foldersFirst: boolean }>) => void;
  viewMode?: CollectionViewMode;
  onChannelViewMode?(mode: CollectionViewMode): void;
  now?: () => Date;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  /** BRN-01/BRN-08: App-owned batch rename entry over the selected hits. */
  onBatchRename?: (request: BatchRenameOpenRequest) => void;
}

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
  openingIds,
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
  active,
  sort,
  onChangeSort,
  viewMode = "grid",
  onChannelViewMode,
  now = systemNow,
  onSessionChanged,
  onBatchRename,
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
  const { thumbnailUrls, onVisibleEntriesChange, onThumbnailError } = useThumbnails({ sessionId, drivePort });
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
      { duration: 140, easing: "cubic-bezier(0.2, 0, 0, 1)" },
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
      if (cached) return cached;
      const asDriveEntry: DriveEntry = {
        id: hit.id, name: hit.name, kind: hit.kind, category: hit.category,
        sizeBytes: hit.sizeBytes, modifiedAt: hit.modifiedAt, starred: hit.starred,
      };
      const entry = {
        ...toCollectionEntry(asDriveEntry, cache.time),
        secondaryLabel: hit.locationLabel,
        highlight: highlightSegments(hit.name, hit.matchedRanges),
      };
      cache.entries.set(hit, entry);
      return entry;
    });
  }, [state.items, state.epoch, now]);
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
  });
  const selectionBarOpen = isSelectionBarOpen({
    selectedCount: state.selectedIds.length, drivePort, onShare, onDownload, moveToTrash,
  });
  // COL-R09 / SRC-B03: the shared context menu on loaded hits.
  const contextMenu = useSearchContextMenu({
    sessionId, epoch: state.epoch, active, drivePort, stateRef, setState,
    onAddToCollections, onShare, onDownload, moveToTrash, onOpenMedia,
  });
  const contextHit = contextMenu.openContext
    ? state.items.find((item) => item.id === contextMenu.openContext?.entryId) ?? null
    : null;
  // R59-E N2 (SRC-B05): keep the scroll offset across the hidden folder visit.
  const activeRef = useRef(active);
  activeRef.current = active;
  useEffect(() => {
    // R59-E (SRC-B05): the kept page comes back selection-free.
    if (active) return;
    setState((prev) => prev.selectedIds.length > 0 ? { ...prev, selectedIds: [] } : prev);
  }, [active]);
  const scrollMemory = useRef(new Map<string, number>());
  const scrollKey = JSON.stringify([query.keyword, query.filter]);
  const scrollKeyRef = useRef(scrollKey);
  scrollKeyRef.current = scrollKey;
  const queryTokenRef = useRef(query.token);
  if (active && queryTokenRef.current !== query.token) {
    scrollMemory.current.delete(scrollKey);
    queryTokenRef.current = query.token;
  }
  const targetScrollTop = scrollMemory.current.get(scrollKey) ?? 0;
  useEffect(() => {
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroll) return;
    const record = () => {
      if (activeRef.current) {
        const memory = scrollMemory.current;
        const key = scrollKeyRef.current;
        memory.delete(key);
        memory.set(key, Math.max(0, scroll.scrollTop));
        if (memory.size > 50) memory.delete(memory.keys().next().value!);
      }
    };
    scroll.addEventListener("scroll", record, { passive: true });
    return () => scroll.removeEventListener("scroll", record);
  }, []);
  useLayoutEffect(() => {
    if (!active) return;
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroll) return;
    if (scroll.scrollTop !== targetScrollTop) scroll.scrollTop = targetScrollTop;
  }, [active, query.token, scrollKey, targetScrollTop]);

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

  const coverage = state.coverage;
  const coverageLabel = coverage.source === "server"
      ? zhCN.search.coverageServer
      : null;
  const building = indexStatus?.phase === "building";
  const failed = indexStatus?.phase === "failed";
  const failedReason = indexStatus?.lastError
    ? (zhCN.search.indexErrorReasons[indexStatus.lastError] ?? indexStatus.lastError)
    : zhCN.search.indexErrorUnknown;
  const nothingQueryableAndIdle = indexStatus !== null
    && !building
    && indexStatus.phase === "not_built"
    && coverage.source === "none"
    && state.items.length === 0
    && state.loadStatus !== "loading"
    && state.loadStatus !== "error";

  const resolvedSort = sort ?? { sortField: "modifiedAt" as const, sortDirection: "desc" as const, foldersFirst: true };
  const isDefaultModifiedDescSort = resolvedSort.sortField === "modifiedAt" && resolvedSort.sortDirection === "desc";
  const showSortFallbackNotice = !state.sortApplied && !isDefaultModifiedDescSort;

  const chips = CHIP_ORDER.filter((chip) => (indexStatus?.supportedFilters ?? CHIP_ORDER).includes(chip));

  return (
    <div className="mp-search-results mp-page">
      <PageHeader
        pinned
        title={zhCN.search.resultsTitle(state.keyword)}
        meta={state.loadStatus === "ready" || state.loadStatus === "empty" ? `本地索引 · ${items.length} 个结果` : undefined}
        metaState={state.loadStatus === "loading" ? "loading" : state.loadStatus === "error" ? "failed" : "ready"}
        tools={<ContentHeaderTools sortControl={onChangeSort ? (
          <DriveSort
            compact={false}
            query={{ ...resolvedSort, filterCategory: "all" }}
            onChange={onChangeSort}
          />
        ) : undefined} viewMode={viewMode}
          labels={{
            title: zhCN.search.resultsTitle(state.keyword), breadcrumbNavLabel: zhCN.files.breadcrumbNavLabel,
            collapsedAncestorsLabel: zhCN.files.collapsedAncestorsLabel, collapsedMenuLabel: zhCN.files.collapsedMenuLabel,
            gridViewLabel: zhCN.files.gridViewLabel, listViewLabel: zhCN.files.listViewLabel,
            selectionCountText: zhCN.files.selectionCountText, toggleAllSelectionLabel: zhCN.files.toggleAllSelectionLabel,
          }}
          onChangeViewMode={(mode) => onChannelViewMode?.(mode)} />}
        filters={<FilterChips ariaLabel={zhCN.search.filterAriaLabel}>
          <button type="button" className="mp-filter-chip mp-press" aria-pressed={state.filter === null}
            onClick={() => onFilterChange(null)}>
            {zhCN.search.filterAll}
          </button>
          {chips.map((chip) => (
            <button type="button" key={chip} className="mp-filter-chip mp-press" aria-pressed={state.filter === chip}
              onClick={() => onFilterChange(state.filter === chip ? null : chip)}>
              {zhCN.search.filters[chip]}
            </button>
          ))}
        </FilterChips>}
        rightSlot={state.selectedIds.length > 0 && items.length > 0 ? <div className="mp-selection-header">
          <SelectionCount count={state.selectedIds.length} text={zhCN.files.selectionCountText(state.selectedIds.length)} />
          <IconButton size="sm" label={zhCN.files.toggleAllSelectionLabel(areAllSelected(state.items, state.selectedIds))}
            className="mp-selection-toggle mp-press"
            onClick={() => setState((prev) => {
          const all = prev.items.length > 0 && prev.selectedIds.length === prev.items.length;
          return { ...prev, selectedIds: all ? [] : prev.items.map((hit) => hit.id) };
        })}><Icon name="minus-circle" size={20} /></IconButton>
        </div> : undefined}
      />
      {coverageLabel || building || failed || showSortFallbackNotice ? (
        <div className="mp-search-results-meta">
          {coverageLabel ? <span className="mp-search-coverage-tag" data-coverage={coverage.completeness}>{coverageLabel}</span> : null}
          {showSortFallbackNotice ? <p className="mp-search-history-empty">结果较多，已按修改时间排列</p> : null}
          {building ? (
            <InlineNotice
              tone="info"
              message={zhCN.search.indexBuildingBanner(indexStatus?.indexedEntries ?? 0, indexStatus?.scannedDirectories ?? 0)}
              action={<Button variant="secondary" size="sm" onClick={onCancelRebuild}>{zhCN.search.cancelBuild}</Button>}
            />
          ) : failed ? (
            <InlineNotice
              tone="error"
              message={zhCN.search.indexFailedBanner(failedReason)}
              action={<Button variant="secondary" size="sm" onClick={onRebuild}>{zhCN.search.retryBuild}</Button>}
            />
          ) : null}
        </div>
      ) : null}
      <div ref={page} className="mp-page-canvas">
      {nothingQueryableAndIdle ? (
        <EmptyState
          icon="clock"
          title={zhCN.search.indexNotBuiltTitle}
          description={zhCN.search.indexNotBuiltDesc}
          action={<Button variant="primary" onClick={onRebuild}><Icon name="refresh" size={16} /><span>{zhCN.search.buildIndex}</span></Button>}
        />
      ) : state.loadStatus === "loading" ? (
        <EmptyState icon="clock" title={LOADING_COPY} description={zhCN.search.loadingDesc} />
      ) : state.loadStatus === "error" ? (
        <EmptyState
          icon="alert"
          title={zhCN.search.resultsErrorTitle}
          description={zhCN.search.resultsErrorDesc}
          action={state.error?.retry === "manual" ? (
            <Button variant="primary" onClick={() => setState((prev) => beginRetryInitial(prev))}>
              <Icon name="retry" size={16} />
              <span>{zhCN.files.retryLoad}</span>
            </Button>
          ) : undefined}
        />
      ) : state.loadStatus === "empty" ? (
        <EmptyState icon="folder" title={zhCN.search.resultsEmptyTitle} description={zhCN.search.resultsEmptyDesc} />
      ) : (
        <>
          <FileList
            active={active}
            restoreScrollTop={targetScrollTop}
            items={items}
            selectedIds={state.selectedIds}
            onClearSelection={() => setState((prev) => ({ ...prev, selectedIds: [], selectionAnchorId: null }))}
            viewMode={viewMode}
            labels={{
              collectionAriaLabel: zhCN.files.collectionAriaLabel,
              colName: zhCN.files.colName,
              colSize: zhCN.files.colSize,
              colModified: zhCN.files.colModified,
              folderKindLabel: zhCN.folderKindLabel,
              starredLabel: zhCN.files.starredLabel,
              openingLabel: zhCN.files.openingLabel,
            }}
            onSelect={(entryId, modifiers) => setState((prev) => prev.request && !isMatchingSearchRequest(prev, prev.request)
              ? prev
              : selectSearchHit(prev, entryId, modifiers))}
            onOpen={handleOpen}
            onContext={contextMenu.handleContext}
            onTailFocus={handleLoadMore}
            thumbnailUrls={thumbnailUrls}
            onThumbnailError={onThumbnailError}
            openingIds={openingIds}
            collectionMemberships={collectionMemberships}
            onVisibleEntriesChange={onVisibleSearchEntriesChange}
            onItemDragStart={onAddToCollections ? (event, entryId) => { event.dataTransfer.setData("application/x-mypikpak-collection", JSON.stringify({ kind: "entries", entryIds: state.selectedIds.includes(entryId) ? state.selectedIds : [entryId] })); event.dataTransfer.effectAllowed = "copy"; } : undefined}
          />
          <div ref={tail} data-pagination-status={state.paginationStatus}>
            {state.paginationStatus === "loading_more" ? <p className="mp-loading-tail">{zhCN.files.loadingMore}</p> : null}
            {state.error && ["append_error", "reload_required", "stopped_duplicate_cursor"].includes(state.paginationStatus) ? (
              <InlineNotice
                tone={state.paginationStatus === "stopped_duplicate_cursor" ? "warning" : "error"}
                message={zhCN.search.appendFailed}
                action={state.paginationStatus === "reload_required" ? (
                  <Button variant="secondary" size="sm" onClick={() => setState((prev) => beginRetryInitial(prev))}>
                    {zhCN.files.reloadInitial}
                  </Button>
                ) : state.paginationStatus === "append_error" && state.error.retry === "manual" ? (
                  <Button variant="secondary" size="sm" onClick={() => setState((prev) => beginLoadMore(prev, true))}>
                    {zhCN.files.retryAppend}
                  </Button>
                ) : undefined}
              />
            ) : null}
          </div>
        </>
      )}
      </div>

      {/* R59-E SRC-B03: the SAME bottom-centre capsule as the Files page. */}
      <SelectionBar
        open={selectionBarOpen} drivePort={drivePort} selectedIds={state.selectedIds}
        selectedEntries={selectedEntries} items={state.items} allSelectedStarred={allSelectedStarred}
        hasMoveToTrash={Boolean(moveToTrash)} hasCreateTarPack={false}
        onShare={onShare} onRunStar={selection.batchOps.runStar}
        onRequestDetails={(entryId, anchor) => openDetails(entryId, anchor)}
        onDownload={onDownload} onOpenTarDialog={() => undefined}
        onOpenPicker={selection.batchOps.openPicker}
        onOpenRename={(entry, origin) => selection.nameDlg.openNameDialog("rename", entry, origin)}
        onBatchRename={openBatchRename}
        onOpenTrashConfirm={selection.batchOps.openTrashConfirm}
      />
      <div className="mp-sr-only" aria-live="polite">
        {selection.announcement ? <span key={selection.announcement.key}>{selection.announcement.text}</span> : null}
      </div>
      <NameDialog
        open={selection.nameDlg.nameDialog !== null} mode={selection.nameDlg.nameDialog?.mode ?? "create"}
        initialValue={selection.nameDlg.nameDialog?.initialValue ?? ""} errorText={selection.nameDlg.nameError}
        suggestion={selection.nameDlg.nameSuggestion} busy={selection.nameDlg.nameBusy}
        originElement={selection.nameDlg.nameDialog?.origin ?? null}
        onClose={() => selection.nameDlg.setNameDialog(null)} onSubmit={selection.nameDlg.submitName}
      />
      <BatchDialogs
        sessionId={sessionId} drivePort={drivePort} picker={selection.batchOps.picker}
        confirm={selection.batchOps.confirm} batch={selection.batchOps.batch}
        canUndoTrash={canUndoTrash} hasUndoTrash={Boolean(onUndoTrash)} canReconcile={selection.batchOps.canReconcile}
        onSessionChanged={onSessionChanged} onClosePicker={() => selection.batchOps.setPicker(null)}
        onConfirmPicker={selection.batchOps.confirmPicker} onCloseConfirm={() => selection.batchOps.setConfirm(null)}
        onSubmitConfirm={selection.batchOps.submitConfirm} onUndoTrash={selection.batchOps.handleUndoBatchTrash}
        onRetryFailedBatch={selection.batchOps.retryFailedBatch} onReconcileBatch={selection.batchOps.reconcileBatch}
        onCloseBatch={() => selection.batchOps.setBatch(null)}
      />

      {contextMenu.openContext && contextHit ? (
        <SearchContextMenu
          target={contextMenu.openContext} hit={contextHit}
          drivePort={drivePort} selectedIds={state.selectedIds} selectedEntries={selectedEntries}
          allSelectedStarred={allSelectedStarred}
          onAddToCollections={onAddToCollections} recentCollections={recentCollections} onQuickAddToCollection={onQuickAddToCollection} onShare={onShare} onDownload={onDownload} moveToTrash={moveToTrash}
          onOpenFolder={onOpenFolder} onOpenLocation={onOpenLocation} onOpenMedia={onOpenMedia}
          onDetails={openDetails} onStar={selection.batchOps.runStar}
          onRename={(entry, origin) => selection.nameDlg.openNameDialog("rename", entry, origin)}
          onBatchRename={openBatchRename}
          onPicker={(mode, origin) => selection.batchOps.openPicker(mode, origin)}
          onTrash={selection.batchOps.openTrashConfirm}
          onDismiss={contextMenu.dismissContext} onClose={contextMenu.closeContext}
        />
      ) : null}
      {details ? (
        <DriveDetails
          result={details.result}
          initialEntry={details.initialEntry}
          thumbnailUrl={details.initialEntry?.kind === "file"
            ? thumbnailUrls.get(details.entryId) ?? null : null}
          now={now}
          close={() => { detailRequest.current += 1; setDetails(null); }}
          retry={() => openDetails(details.entryId, details.anchor)}
          navigate={() => {
            const hit = state.items.find((item) => item.id === details.entryId);
            setDetails(null);
            if (hit) onOpenFolder(hit);
          }}
        />
      ) : null}
    </div>
  );
}

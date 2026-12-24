import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { DriveMenu } from "../../components/DriveMenu";
import { MenuItem } from "../../components/MenuItem";
import { useBlankClickClear, useBlankContextMenu } from "../../components/useBlankClickClear";
import {
  Button,
  EmptyState,
  ErrorState,
  FeedbackRegion,
  FilterChip,
  FilterChips,
  HeaderActionButton,
  Icon,
  IconButton,
  InlineNotice,
  LoadingState,
  PageHeader,
  SelectAllButton,
  SelectionActionBar,
  SelectionActionMenuItems,
  SelectionCircle,
  SelectionSummary,
  type CollectionEntry,
  type SelectionAction,
} from "../../components";
import { handleListShortcut } from "../../components/listShortcuts";
import type { ThumbnailPort } from "../../components/useThumbnails";
import { useThumbnails } from "../../components/useThumbnails";
import { zhCN } from "../../locales/zh-CN";
import { Truncate } from "../../components/Truncate";
import { Thumb } from "../../components/Thumb";
import { entryVisual } from "../../domain/entryVisual";
import { formatListTime, LOADING_COPY } from "../../domain/format";
import { HistoryClearDialog } from "./dialogs/HistoryClearDialog";
import { HistoryDeleteDialog } from "./dialogs/HistoryDeleteDialog";
import { useHistory, HISTORY_DELETE_MAX_ENTRIES } from "./hooks/useHistory";
import { useOptionalFeedback } from "../../components";
import { formatDurationMs, groupHistoryEntries } from "./state/grouping";
import type {
  HistoryEntry,
  HistoryFilter,
  HistoryPort,
  HistoryPortError,
} from "./state/types";

const systemNow = () => new Date();
const EMPTY_THUMBNAIL_PORT: ThumbnailPort = {};
// AUD-R10: one automatic run adds at most this many pages before handing control back.
const HISTORY_AUTO_FILL_MAX = 3;

export interface HistoryPageProps {
  sessionId: string;
  historyPort: HistoryPort;
  thumbnailPort?: ThumbnailPort;
  active?: boolean;
  reloadToken?: number;
  now?: () => Date;
  onPlayEntry?: (entry: HistoryEntry) => void;
  onOpenContainingFolder?: (entry: HistoryEntry) => void;
  onSessionChanged?: (error: HistoryPortError, expectedSessionId: string) => void;
  onPublishFeedback?: (message: string, icon?: "check" | "alert") => void;
  prefetchedSnapshot?: import("./state/types").HistoryListResult | null;
}

const FILTER_OPTIONS: { value: HistoryFilter; label: string }[] = [
  { value: "all", label: zhCN.history.filterAll },
  { value: "resumable", label: zhCN.history.filterResumable },
  { value: "unavailable", label: zhCN.history.filterUnavailable },
];

function entryAsCollectionEntry(entry: HistoryEntry): CollectionEntry {
  return {
    id: entry.entryId,
    name: entry.name,
    kind: "file",
    category: entry.category,
    sizeLabel: "",
    modifiedLabel: "",
    modifiedAt: null,
  };
}

export function HistoryPage({
  sessionId,
  historyPort,
  thumbnailPort = EMPTY_THUMBNAIL_PORT,
  active = true,
  reloadToken = 0,
  now = systemNow,
  onPlayEntry,
  onOpenContainingFolder,
  onSessionChanged,
  onPublishFeedback,
  prefetchedSnapshot,
}: HistoryPageProps) {
  const feedback = useOptionalFeedback();
  const publishFeedback = useCallback((message: string, icon?: "check" | "alert") => {
    if (!feedback) {
      onPublishFeedback?.(message, icon);
      return;
    }
    if (icon === "alert") {
      feedback.publish({ kind: "state", tone: "error", message, region: "history", replaceKey: "history-view" });
      return;
    }
    feedback.publish({ kind: "success", message });
  }, [feedback, onPublishFeedback]);
  const {
    entries,
    filter,
    loadStatus,
    error,
    confirm,
    changeFilter,
    retryLoad,
    loadMore,
    hasMore,
    loadingMore,
    loadMoreError,
    openClearConfirm,
    cancelClearConfirm,
    submitClearConfirm,
    selectedIds,
    selectHistoryEntry,
    clearHistorySelection,
    replaceHistorySelection,
    deleteConfirm,
    openDeleteConfirm,
    cancelDeleteConfirm,
    submitDeleteConfirm,
    deleteError,
  } = useHistory({
    port: historyPort,
    sessionId,
    active,
    reloadToken,
    onSessionChanged,
    onPublishFeedback: publishFeedback,
    initialSnapshot: prefetchedSnapshot,
  });
  const { thumbnailUrls, onVisibleEntriesChange, onThumbnailError } = useThumbnails({
    sessionId,
    drivePort: thumbnailPort,
  });

  const pageRef = useRef<HTMLDivElement>(null);
  const activeRef = useRef(active);
  activeRef.current = active;
  const loadMoreRef = useRef(loadMore);
  loadMoreRef.current = loadMore;
  const savedScrollTop = useRef(0);
  // AUD-R10: automatic short-page fill budget and its halted outcome for the current run.
  const fillAttemptsRef = useRef(0);
  const [fillHalted, setFillHalted] = useState<"capped" | "error" | null>(null);

  useEffect(() => {
    const targets = entries.filter((entry) => entry.status !== "unavailable").map(entryAsCollectionEntry);
    onVisibleEntriesChange(active ? targets : []);
    return () => onVisibleEntriesChange([]);
  }, [active, entries, onVisibleEntriesChange]);

  useEffect(() => {
    const scroll = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroll) return;
    const record = () => {
      if (activeRef.current) savedScrollTop.current = scroll.scrollTop;
      if (activeRef.current && scroll.scrollTop + scroll.clientHeight >= scroll.scrollHeight - 100) {
        // A user-driven continuation starts a fresh automatic run.
        fillAttemptsRef.current = 0;
        setFillHalted(null);
        void loadMoreRef.current();
      }
    };
    scroll.addEventListener("scroll", record, { passive: true });
    return () => scroll.removeEventListener("scroll", record);
  }, []);

  useLayoutEffect(() => {
    if (!active) return;
    const scroll = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroll) return;
    scroll.scrollTop = savedScrollTop.current;
    // AUD-R10: a synthetic bottom hit while the user sits at the top of a short page is not
    // a user-driven continuation; the auto-fill effect owns that case.
    if (savedScrollTop.current <= 0) return;
    const raf = requestAnimationFrame(() => {
      scroll.scrollTop = savedScrollTop.current;
      scroll.dispatchEvent(new Event("scroll"));
    });
    return () => cancelAnimationFrame(raf);
  }, [active]);

  // AUD-R10: switching page/session/activation starts a fresh automatic run.
  useEffect(() => {
    fillAttemptsRef.current = 0;
    setFillHalted(null);
  }, [active, filter, sessionId]);

  // AUD-R10: after every page result or activation, measure the real scroll container and
  // fill short pages in order while a cursor remains, capped per automatic run.
  useEffect(() => {
    if (!active || loadStatus !== "ready") return;
    if (loadingMore) return;
    if (!hasMore) {
      setFillHalted((prev) => (prev ? null : prev));
      return;
    }
    if (loadMoreError) {
      setFillHalted((prev) => (prev === "error" ? prev : "error"));
      return;
    }
    if (fillHalted) return;
    const scroll = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroll) return;
    if (scroll.scrollHeight > scroll.clientHeight + 1) return;
    if (fillAttemptsRef.current >= HISTORY_AUTO_FILL_MAX) {
      setFillHalted("capped");
      return;
    }
    fillAttemptsRef.current += 1;
    void loadMoreRef.current();
  }, [active, loadStatus, entries, hasMore, loadingMore, loadMoreError, fillHalted, filter]);

  const continueFill = () => {
    fillAttemptsRef.current = 0;
    setFillHalted(null);
    void loadMoreRef.current();
  };

  const groups = useMemo(
    () => groupHistoryEntries(entries, now()),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [entries],
  );

  const renderProgressMeta = (entry: HistoryEntry) => {
    const viewedAt = formatListTime(Date.parse(entry.updatedAt), now().getTime());
    if (entry.status === "unavailable") return zhCN.history.unavailableLine(viewedAt);
    if (entry.durationMs <= 0) {
      return zhCN.history.viewedLine(viewedAt);
    }
    const percent = Math.min(100, Math.round((entry.positionMs / entry.durationMs) * 100));
    if (entry.positionMs / entry.durationMs >= 0.99) {
      return zhCN.history.completedLine(viewedAt, formatDurationMs(entry.durationMs));
    }
    return zhCN.history.progressLine(
      viewedAt,
      formatDurationMs(entry.positionMs),
      formatDurationMs(entry.durationMs),
      percent,
    );
  };

  const openClearItem = (entry: HistoryEntry, origin: HTMLButtonElement) =>
    openClearConfirm({ kind: "item", entryId: entry.entryId }, origin, entry.name);

  const [blankContext, setBlankContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  useBlankContextMenu(pageRef, active, (anchor, x, y) => {
    // CONS-R3: right-click on the blank only opens the page menu; it never changes the selection.
    setBlankContext({ anchor, x, y });
  });

  const selectedCount = selectedIds.length;
  const canDeleteRecords = Boolean(historyPort.deleteEntries);
  const hasSelection = selectedCount > 0;
  const showDeleteActions = hasSelection && canDeleteRecords;
  const overDeleteCap = selectedCount > HISTORY_DELETE_MAX_ENTRIES;
  const entryById = useMemo(
    () => new Map(entries.map((entry) => [entry.entryId, entry])),
    [entries],
  );
  // SEL-R3: the group toggle spans every loaded entry in display order, offscreen rows alike.
  const selectableIds = useMemo(
    () => groups.flatMap((group) => group.entries.map((entry) => entry.entryId)),
    [groups],
  );
  const selectedIdSet = useMemo(() => new Set(selectedIds), [selectedIds]);
  // CONS-R4/CONS-R6: the row menu and the bar render the same descriptors, same names and order.
  const deleteGroupsFor = (origin: HTMLElement | null): SelectionAction[][] => [[{
    id: "delete-records", icon: <Icon name="trash" size={18} />, label: zhCN.history.deleteSelected,
    tone: "danger", disabled: overDeleteCap,
    onSelect: () => openDeleteConfirm(origin),
  }]];
  const deleteGroups = deleteGroupsFor(document.activeElement as HTMLElement);
  const listRef = useRef<HTMLDivElement>(null);
  // CON-S-1 (CONS-R3): left-click on the list blank clears the selection.
  const handleBlankClearKey = useBlankClickClear(listRef, clearHistorySelection);
  // CON-S-2 / CON-R-4 (CONS-R4): row right-click menu.
  const [rowContext, setRowContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);

  const resumeEntry = (entry: HistoryEntry) => {
    if (entry.status !== "unavailable") onPlayEntry?.(entry);
  };

  const handleListKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    // CONS-R5: the shared keyboard contract — Ctrl/Cmd+A selects exactly the 全选 button's
    // id set (CONS-R1); Delete opens the same confirm as the bar's 删除记录 (CONS-R6).
    if (handleListShortcut(event, {
      onSelectAll: () => replaceHistorySelection(selectableIds),
      onDelete: canDeleteRecords
        ? () => openDeleteConfirm(document.activeElement as HTMLElement)
        : undefined,
    })) return;
    const row = (event.target as HTMLElement).closest<HTMLElement>(".mp-history-row");
    if (!row || (event.target as HTMLElement).closest("button")) return;
    const entryId = row.dataset.entryId ?? "";
    if (event.key === "Enter") {
      const entry = entryById.get(entryId);
      if (entry) {
        event.preventDefault();
        resumeEntry(entry);
      }
      return;
    }
    if (event.key === " ") {
      if (entryId) {
        event.preventDefault();
        selectHistoryEntry(entryId, { additive: true, range: false });
      }
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const rows = Array.from(listRef.current?.querySelectorAll<HTMLElement>(".mp-history-row") ?? []);
      const next = rows[rows.indexOf(row) + (event.key === "ArrowDown" ? 1 : -1)];
      next?.focus();
      return;
    }
    // CONS-R3: Esc clears the selection (the shared hook skips while a menu/dialog is open).
    handleBlankClearKey(event);
  };

  return (
    <div className="mp-page mp-history-page" ref={pageRef}>
      <PageHeader className="mp-history-header" title={zhCN.history.title}
        filters={<FilterChips ariaLabel={zhCN.history.filterAriaLabel} className="mp-history-chips">
              {FILTER_OPTIONS.map((option) => (
                <FilterChip
                  key={option.value}
                  selected={filter === option.value}
                  onClick={() => {
                    if (option.value === filter) return;
                    savedScrollTop.current = 0;
                    const scroll = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
                    if (scroll) scroll.scrollTop = 0;
                    changeFilter(option.value);
                  }}
                >
                  {option.label}
                </FilterChip>
              ))}
            </FilterChips>}
        // TOP-R1: tools (refresh) → actions → summary; the summary is always last.
        tools={
          <IconButton
            size="sm"
            className="mp-glass mp-lit mp-press"
            label={zhCN.files.refreshLabel}
            disabled={loadStatus === "loading"}
            onClick={retryLoad}
          >
            <Icon name="refresh" size={15} />
          </IconButton>
        }
        rightSlot={
          <div className="mp-header-end">
            {/* SEL-R2: the group toggle precedes the destructive actions. */}
            <SelectAllButton ids={selectableIds} selectedIds={selectedIds} label={zhCN.shell.components.selectAllLabel}
              onChange={replaceHistorySelection}
              disabled={loadStatus !== "ready" || entries.length === 0} />
            {/* TOP-R2b: 清除播放历史 never hides on selection; the selection delete
                action is appended after the page-level button. */}
            <div className="mp-header-actions">
              {/* TOP-R6: same rectangular secondary button as 清空回收站, no ellipsis. */}
              <HeaderActionButton
                disabled={loadStatus !== "ready" || entries.length === 0}
                onClick={(event: React.MouseEvent<HTMLButtonElement>) => openClearConfirm({ kind: "all" }, event.currentTarget)}
              >
                {zhCN.history.clearAll}
              </HeaderActionButton>
            </div>
            {showDeleteActions ? (
              <div className="mp-header-actions">
                <HeaderActionButton
                  tone="danger"
                  disabled={overDeleteCap}
                  title={overDeleteCap ? zhCN.history.deleteCapNotice : undefined}
                  onClick={(event: React.MouseEvent<HTMLButtonElement>) => openDeleteConfirm(event.currentTarget)}
                >
                  <Icon name="trash" size={14} />
                  <span>{zhCN.history.deleteSelected}</span>
                </HeaderActionButton>
              </div>
            ) : null}
            <SelectionSummary count={selectedCount} text={zhCN.files.selectionCountText(selectedCount)}
              clearLabel={zhCN.bubble.clearSelection} onClear={clearHistorySelection} />
          </div>
        }
      />

      <FeedbackRegion id="history" />

      {/* CONS-R10: a refresh failure with data already shown keeps the rows and
          shows the inline notice; the first-load failure (no data) uses the shared
          failure state below. */}
      {error && entries.length > 0 ? (
        <div className="mp-history-error">
          <ErrorState
            variant="inline"
            title={zhCN.history.loadErrorTitle}
            description={zhCN.history.loadErrorDesc}
            retryLabel={zhCN.history.retryLoad}
            onRetry={retryLoad}
          />
        </div>
      ) : null}

      {deleteError ? (
        <div className="mp-history-error">
          <InlineNotice tone="error" message={deleteError} />
        </div>
      ) : null}

      {!error && fillHalted === "error" && hasMore ? (
        <div className="mp-history-error">
          <ErrorState
            variant="inline"
            title={zhCN.history.appendFailedNotice}
            description={zhCN.history.appendFailedNotice}
            retryLabel={zhCN.history.appendRetryAction}
            onRetry={continueFill}
          />
        </div>
      ) : null}

      {!error && fillHalted === "capped" && hasMore ? (
        <div className="mp-history-error">
          <InlineNotice
            tone="info"
            message={zhCN.history.appendCappedNotice}
            action={<Button variant="secondary" size="sm" onClick={continueFill}>{zhCN.history.appendContinueAction}</Button>}
          />
        </div>
      ) : null}

      {loadStatus === "ready" && !error && entries.length === 0 && !hasMore ? (
        <EmptyState
          icon="clock"
          title={filter === "all" ? zhCN.history.emptyTitle : zhCN.history.filteredEmptyTitle}
          description={filter === "all" ? zhCN.history.emptyDesc : zhCN.history.filteredEmptyDesc}
        />
      ) : null}

      {error && entries.length === 0 ? (
        <ErrorState
          title={zhCN.history.loadErrorTitle}
          description={zhCN.history.loadErrorDesc}
          retryLabel={zhCN.history.retryLoad}
          onRetry={retryLoad}
          retrying={loadStatus === "loading"}
        />
      ) : null}

      {entries.length === 0 && (loadStatus === "loading"
        || (loadStatus === "ready" && !error && hasMore && fillHalted === null)) ? (
        <div className="mp-empty-region">
          <div className="mp-history-loading">
            <LoadingState label={LOADING_COPY} />
            <p className="mp-history-loading-label">{LOADING_COPY}</p>
          </div>
        </div>
      ) : null}

      {loadStatus === "ready" && entries.length > 0 ? (
        <div ref={listRef} className="mp-list-panel mp-history-list-panel" role="list" onKeyDown={handleListKeyDown}>
          {groups.map((group) => (
            <section key={group.key} className="mp-history-group" aria-label={group.label}>
              <h2 className="mp-history-group-title">{group.label}</h2>
              {group.entries.map((entry) => {
                const unavailable = entry.status === "unavailable";
                const selected = selectedIdSet.has(entry.entryId);
                const completed = !unavailable && entry.durationMs > 0 && entry.positionMs / entry.durationMs >= 0.99;
                const percent = entry.durationMs > 0
                  ? Math.min(100, Math.round((entry.positionMs / entry.durationMs) * 100))
                  : 0;
                const localThumb = thumbnailUrls.get(entry.entryId);
                const safeDirect = entry.thumbnailUrl && !/^https?:\/\//i.test(entry.thumbnailUrl)
                  ? entry.thumbnailUrl
                  : undefined;
                const imageUrl = localThumb || safeDirect;
                return (
                  <div
                    key={entry.entryId}
                    role="listitem"
                    tabIndex={0}
                    aria-selected={selected}
                    data-entry-id={entry.entryId}
                    data-status={entry.status}
                    className={`mp-file-row mp-history-row${unavailable ? " mp-history-row--unavailable" : ""}`}
                    // TOP-R5: standard selection like the trash list; unavailable rows select too.
                    onClick={(event) => selectHistoryEntry(entry.entryId, {
                      additive: event.ctrlKey || event.metaKey,
                      range: event.shiftKey,
                    })}
                    onDoubleClick={() => resumeEntry(entry)}
                    onContextMenu={(event: React.MouseEvent<HTMLDivElement>) => {
                      if (!canDeleteRecords) return;
                      // CONS-R4: right-clicking an unselected row narrows the set to it;
                      // a selected row keeps the set. The menu mirrors the bar (CONS-R6).
                      event.preventDefault();
                      if (!selectedIdSet.has(entry.entryId)) {
                        selectHistoryEntry(entry.entryId, { additive: false, range: false });
                      }
                      setRowContext({ anchor: event.currentTarget, x: event.clientX, y: event.clientY });
                    }}
                  >
                    <div className={`mp-history-thumb${unavailable ? " mp-history-thumb--unavailable" : ""}`}>
                      {imageUrl && !unavailable ? (
                        <Thumb
                          className="mp-history-thumb-img"
                          src={imageUrl}
                          onError={() => onThumbnailError(entry.entryId, imageUrl)}
                        />
                      ) : <Icon name={entryVisual("file", entry.category).icon} size={20} />}
                      {/* SEL-R1: the badge variant rides the thumb itself; the ring keeps
                          clear of the progress track (history.css override). */}
                      <SelectionCircle badge entryId={entry.entryId} name={entry.name} label={zhCN.shell.components.selectItem(entry.name)}
                        selected={selected} onSelect={selectHistoryEntry} />
                      {entry.durationMs > 0 && !unavailable ? (
                        <>
                          <span className="mp-history-thumb-duration">{formatDurationMs(entry.durationMs)}</span>
                          <span className="mp-history-thumb-progress-track" aria-hidden="true">
                            <span className="mp-history-thumb-progress" style={{ width: `${percent}%` }} />
                          </span>
                        </>
                      ) : null}
                    </div>
                    <div className="mp-history-row-copy">
                      <Truncate as="div" className="mp-history-row-name" title={entry.name}>
                        {entry.name}
                        {unavailable ? <span className="mp-history-unavailable-tag">{zhCN.history.unavailableLabel}</span> : null}
                      </Truncate>
                      <Truncate as="div" className="mp-history-row-meta" text={renderProgressMeta(entry)} />
                    </div>
                    <div className="mp-history-row-actions">
                      {!unavailable ? (
                        <Button
                          variant="primary"
                          size="sm"
                          className="mp-history-resume-btn"
                          onClick={(event: React.MouseEvent<HTMLButtonElement>) => {
                            // TOP-PR-13: inline actions never toggle the row selection.
                            event.stopPropagation();
                            onPlayEntry?.(entry);
                          }}
                        >
                          {completed ? zhCN.history.replay : zhCN.history.resumePlay}
                        </Button>
                      ) : null}
                      {!unavailable && onOpenContainingFolder ? (
                        <IconButton
                          size="md"
                          label={`${zhCN.history.openContainingFolder} ${entry.name}`}
                          type="button"
                          className="mp-history-row-action-btn mp-history-open-folder-btn"
                          onClick={(event) => { event.stopPropagation(); onOpenContainingFolder(entry); }}
                        >
                          <Icon name="folder" size={16} />
                        </IconButton>
                      ) : null}
                      <IconButton
                        size="md"
                        label={`${zhCN.history.removeFromHistory} ${entry.name}`}
                        type="button"
                        className="mp-history-row-action-btn mp-history-item-clear-btn"
                        onClick={(event) => { event.stopPropagation(); openClearItem(entry, event.currentTarget); }}
                      >
                        <Icon name="x" size={14} />
                      </IconButton>
                    </div>
                  </div>
                );
              })}
            </section>
          ))}
        </div>
      ) : null}

      <SelectionActionBar open={showDeleteActions} groups={deleteGroups} />
      {rowContext ? (
        <DriveMenu className="mp-context-menu" label={zhCN.history.rowMenuLabel} anchor={rowContext.anchor}
          point={{ x: rowContext.x, y: rowContext.y }}
          dismissOnAnchorClick
          onClose={(restore) => {
            // CONS-R5: Esc closes the menu and restores focus to the row that opened it.
            if (restore) rowContext.anchor.focus({ preventScroll: true });
            setRowContext(null);
          }}>
          <SelectionActionMenuItems groups={deleteGroupsFor(rowContext.anchor)}
            onSelect={(action) => { setRowContext(null); action.onSelect(); }} />
        </DriveMenu>
      ) : null}
      <HistoryClearDialog
        confirm={confirm}
        onCancel={cancelClearConfirm}
        onConfirm={() => void submitClearConfirm()}
      />
      <HistoryDeleteDialog
        confirm={deleteConfirm}
        onCancel={cancelDeleteConfirm}
        onConfirm={() => void submitDeleteConfirm()}
      />
      {blankContext ? (
        <DriveMenu className="mp-context-menu" label={zhCN.history.blankMenuLabel} anchor={blankContext.anchor} dismissOnAnchorClick
          point={{ x: blankContext.x, y: blankContext.y }}
          onClose={(restore) => { if (restore) blankContext.anchor.focus({ preventScroll: true }); setBlankContext(null); }}>
          <MenuItem onClick={() => { setBlankContext(null); retryLoad(); }}>
            <Icon name="refresh" size={16} />{zhCN.files.refreshLabel}
          </MenuItem>
          {loadStatus === "ready" && entries.length > 0 ? (
            <MenuItem className="mp-menu-danger" onClick={() => { setBlankContext(null); openClearConfirm({ kind: "all" }, blankContext.anchor); }}>
              <Icon name="trash" size={16} />{zhCN.history.clearAll}
            </MenuItem>
          ) : null}
        </DriveMenu>
      ) : null}
    </div>
  );
}

import { useEffect, useLayoutEffect, useMemo, useRef } from "react";
import {
  Button,
  EmptyState,
  FilterChips,
  Icon,
  InlineNotice,
  type CollectionEntry,
} from "../../components";
import type { ThumbnailPort } from "../../components/useThumbnails";
import { useThumbnails } from "../../components/useThumbnails";
import { zhCN } from "../../locales/zh-CN";
import { entryVisual } from "../../domain/entryVisual";
import { HistoryClearDialog } from "./dialogs/HistoryClearDialog";
import { useHistory } from "./hooks/useHistory";
import { formatDurationMs, groupHistoryEntries } from "./state/grouping";
import type {
  HistoryEntry,
  HistoryFilter,
  HistoryPort,
  HistoryPortError,
} from "./state/types";

const systemNow = () => new Date();
const EMPTY_THUMBNAIL_PORT: ThumbnailPort = {};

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
}

const FILTER_OPTIONS: { value: HistoryFilter; label: string }[] = [
  { value: "all", label: zhCN.history.filterAll },
  { value: "resumable", label: zhCN.history.filterResumable },
  { value: "unavailable", label: zhCN.history.filterUnavailable },
];

function formatViewedAt(updatedAt: string): string {
  const date = new Date(updatedAt);
  return Number.isNaN(date.getTime())
    ? "—"
    : new Intl.DateTimeFormat("zh-CN", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" }).format(date);
}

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
}: HistoryPageProps) {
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
    openClearConfirm,
    cancelClearConfirm,
    submitClearConfirm,
  } = useHistory({
    port: historyPort,
    sessionId,
    active,
    reloadToken,
    onSessionChanged,
    onPublishFeedback,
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
    const raf = requestAnimationFrame(() => {
      scroll.scrollTop = savedScrollTop.current;
      scroll.dispatchEvent(new Event("scroll"));
    });
    return () => cancelAnimationFrame(raf);
  }, [active]);

  const groups = useMemo(
    () => groupHistoryEntries(entries, now()),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [entries],
  );

  const renderProgressMeta = (entry: HistoryEntry) => {
    const viewedAt = formatViewedAt(entry.updatedAt);
    if (entry.status === "unavailable") return zhCN.history.unavailableLine(viewedAt);
    if (entry.category === "image" || entry.durationMs <= 0) {
      return zhCN.history.viewedLine(viewedAt);
    }
    const percent = Math.min(100, Math.round((entry.positionMs / entry.durationMs) * 100));
    if (entry.positionMs >= entry.durationMs) {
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

  return (
    <div className="mp-page mp-history-page" ref={pageRef}>
      <div className="mp-content-header mp-history-header">
        <div className="mp-content-title-row">
          <div className="mp-history-title-row">
            <h1 className="mp-page-title" tabIndex={-1}>{zhCN.history.title}</h1>
            <FilterChips ariaLabel={zhCN.history.filterAriaLabel} className="mp-history-chips">
              {FILTER_OPTIONS.map((option) => (
                <button
                  key={option.value}
                  type="button"
                  className="mp-filter-chip"
                  aria-pressed={filter === option.value}
                  onClick={() => changeFilter(option.value)}
                >
                  {option.label}
                </button>
              ))}
            </FilterChips>
          </div>
          <Button
            variant="ghost"
            className="mp-history-clear-all-btn"
            disabled={loadStatus !== "ready" || entries.length === 0}
            onClick={(event: React.MouseEvent<HTMLButtonElement>) =>
              openClearConfirm({ kind: "all" }, event.currentTarget)
            }
          >
            {zhCN.history.clearAll}…
          </Button>
        </div>
      </div>

      {error ? (
        <div className="mp-history-error">
          <InlineNotice
            tone="error"
            message={zhCN.history.loadErrorDesc}
            action={<Button variant="secondary" size="sm" onClick={retryLoad}>{zhCN.history.retryLoad}</Button>}
          />
        </div>
      ) : null}

      {loadStatus === "ready" && !error && entries.length === 0 ? (
        <EmptyState
          icon="clock"
          title={filter === "all" ? zhCN.history.emptyTitle : zhCN.history.filteredEmptyTitle}
          description={filter === "all" ? zhCN.history.emptyDesc : zhCN.history.filteredEmptyDesc}
        />
      ) : null}

      {loadStatus === "loading" && entries.length === 0 ? (
        <EmptyState icon="clock" title={zhCN.files.loadingTitle} description={zhCN.files.loadingDesc} />
      ) : null}

      {loadStatus === "ready" && entries.length > 0 ? (
        <div className="mp-list-panel mp-history-list-panel" role="list">
          {groups.map((group) => (
            <section key={group.key} className="mp-history-group" aria-label={group.label}>
              <h2 className="mp-history-group-title">{group.label}</h2>
              {group.entries.map((entry) => {
                const unavailable = entry.status === "unavailable";
                const completed = !unavailable && entry.durationMs > 0 && entry.positionMs >= entry.durationMs;
                const percent = entry.durationMs > 0
                  ? Math.min(100, Math.round((entry.positionMs / entry.durationMs) * 100))
                  : 0;
                const imageUrl = thumbnailUrls.get(entry.entryId);
                return (
                  <div
                    key={entry.entryId}
                    role="listitem"
                    tabIndex={0}
                    data-entry-id={entry.entryId}
                    data-status={entry.status}
                    className={`mp-file-row mp-history-row${unavailable ? " mp-history-row--unavailable" : ""}`}
                  >
                    <div className={`mp-history-thumb${unavailable ? " mp-history-thumb--unavailable" : ""}`}>
                      {imageUrl && !unavailable ? (
                        <img
                          className="mp-history-thumb-img"
                          src={imageUrl}
                          alt=""
                          loading="lazy"
                          decoding="async"
                          onError={() => onThumbnailError(entry.entryId, imageUrl)}
                        />
                      ) : <Icon name={entryVisual("file", entry.category).icon} size={20} />}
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
                      <div className="mp-history-row-name" title={entry.name}>
                        {entry.name}
                        {unavailable ? <span className="mp-history-unavailable-tag">{zhCN.history.unavailableLabel}</span> : null}
                      </div>
                      <div className="mp-history-row-meta">{renderProgressMeta(entry)}</div>
                    </div>
                    <div className="mp-history-row-actions">
                      {!unavailable ? (
                        <Button
                          variant="primary"
                          size="sm"
                          className="mp-history-resume-btn"
                          onClick={() => onPlayEntry?.(entry)}
                        >
                          {entry.category === "image"
                            ? zhCN.history.openItem
                            : completed ? zhCN.history.replay : zhCN.history.resumePlay}
                        </Button>
                      ) : null}
                      {!unavailable && onOpenContainingFolder ? (
                        <button
                          type="button"
                          className="mp-history-row-action-btn mp-history-open-folder-btn"
                          aria-label={`${zhCN.history.openContainingFolder} ${entry.name}`}
                          title={zhCN.history.openContainingFolder}
                          onClick={() => onOpenContainingFolder(entry)}
                        >
                          <Icon name="folder" size={16} />
                        </button>
                      ) : null}
                      <button
                        type="button"
                        className="mp-history-row-action-btn mp-history-item-clear-btn"
                        aria-label={`${zhCN.history.removeFromHistory} ${entry.name}`}
                        title={zhCN.history.removeFromHistory}
                        onClick={(event) => openClearItem(entry, event.currentTarget)}
                      >
                        <Icon name="x" size={14} />
                      </button>
                    </div>
                  </div>
                );
              })}
            </section>
          ))}
        </div>
      ) : null}

      {hasMore && entries.length > 0 ? (
        <p className="mp-loading-tail" role="status">{loadingMore ? zhCN.files.loadingMore : ""}</p>
      ) : null}

      <HistoryClearDialog
        confirm={confirm}
        onCancel={cancelClearConfirm}
        onConfirm={() => void submitClearConfirm()}
      />
    </div>
  );
}

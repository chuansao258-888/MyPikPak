import { useEffect, useLayoutEffect, useMemo, useRef, type PointerEvent } from "react";
import {
  Button,
  EmptyState,
  FilterChips,
  Icon,
  InlineNotice,
} from "../../components";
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

export interface HistoryPageProps {
  sessionId: string;
  historyPort: HistoryPort;
  active?: boolean;
  reloadToken?: number;
  now?: () => Date;
  onPlayEntry?: (entry: HistoryEntry) => void;
  onSessionChanged?: (error: HistoryPortError, expectedSessionId: string) => void;
  onPublishFeedback?: (message: string, icon?: "check" | "alert") => void;
}

const FILTER_OPTIONS: { value: HistoryFilter; label: string }[] = [
  { value: "all", label: zhCN.history.filterAll },
  { value: "resumable", label: zhCN.history.filterResumable },
  { value: "unavailable", label: zhCN.history.filterUnavailable },
];

export function HistoryPage({
  sessionId,
  historyPort,
  active = true,
  reloadToken = 0,
  now = systemNow,
  onPlayEntry,
  onSessionChanged,
  onPublishFeedback,
}: HistoryPageProps) {
  const {
    entries,
    filter,
    viewMode,
    loadStatus,
    error,
    confirm,
    changeFilter,
    changeViewMode,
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

  const pageRef = useRef<HTMLDivElement>(null);
  const activeRef = useRef(active);
  activeRef.current = active;
  const loadMoreRef = useRef(loadMore);
  loadMoreRef.current = loadMore;
  const savedScrollTop = useRef(0);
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

  const handleViewSwitchPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    event.currentTarget.style.setProperty("--mx", `${event.clientX - rect.left}px`);
    event.currentTarget.style.setProperty("--my", `${event.clientY - rect.top}px`);
  };

  const renderProgressMeta = (entry: HistoryEntry) => {
    if (entry.status === "unavailable") {
      return zhCN.history.unavailableLabel;
    }
    if (entry.category === "image" || entry.durationMs <= 0) {
      return "";
    }
    return zhCN.history.progressWatched(
      formatDurationMs(entry.positionMs),
      formatDurationMs(entry.durationMs),
    );
  };

  const actionLabel = (entry: HistoryEntry) =>
    entry.category === "image" ? zhCN.history.openItem : zhCN.history.resumePlay;

  return (
    <div className="mp-page mp-history-page" ref={pageRef}>
      <div className="mp-content-header mp-history-header">
        <div className="mp-content-title-row">
          <div className="mp-content-title-group">
            <h1 className="mp-page-title" tabIndex={-1}>
              {zhCN.history.title}
            </h1>
            <div
              className="mp-view-toggle mp-lit"
              role="group"
              aria-label={`${zhCN.history.gridViewLabel} / ${zhCN.history.listViewLabel}`}
              onPointerMove={handleViewSwitchPointerMove}
            >
              <button
                type="button"
                className="mp-view-toggle-btn"
                aria-label={zhCN.history.gridViewLabel}
                aria-pressed={viewMode === "grid"}
                onClick={() => changeViewMode("grid")}
              >
                <Icon name="grid" size={16} />
              </button>
              <button
                type="button"
                className="mp-view-toggle-btn"
                aria-label={zhCN.history.listViewLabel}
                aria-pressed={viewMode === "list"}
                onClick={() => changeViewMode("list")}
              >
                <Icon name="list" size={16} />
              </button>
            </div>
          </div>

          <Button
            variant="secondary"
            className="mp-history-clear-all-btn"
            disabled={loadStatus !== "ready" || entries.length === 0}
            onClick={(event: React.MouseEvent<HTMLButtonElement>) =>
              openClearConfirm({ kind: "all" }, event.currentTarget)
            }
          >
            {zhCN.history.clearAll}
          </Button>
        </div>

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

      {error ? (
        <div className="mp-history-error">
          <InlineNotice
            tone="error"
            message={zhCN.history.loadErrorDesc}
            action={
              <Button variant="secondary" size="sm" onClick={retryLoad}>
                {zhCN.history.retryLoad}
              </Button>
            }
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
        <div className="mp-history-groups">
          {groups.map((group) => (
            <section key={group.key} className="mp-history-group" aria-label={group.label}>
              <h2 className="mp-history-group-title">{group.label}</h2>

              {viewMode === "list" ? (
                <div className="mp-list-panel mp-history-list-panel" role="list">
                  {group.entries.map((entry) => {
                    const isResumable = entry.status === "resumable";
                    const visual = entryVisual("file", entry.category);
                    return (
                      <div
                        key={entry.entryId}
                        role="listitem"
                        data-entry-id={entry.entryId}
                        data-status={entry.status}
                        className={`mp-file-row mp-history-row${
                          !isResumable ? " mp-history-row--unavailable" : ""
                        }`}
                      >
                        <div className="mp-file-row-name-cell">
                          <span
                            className={`mp-type-tile mp-cat-${visual.tileClass}`}
                            aria-hidden="true"
                          >
                            <Icon name={visual.icon} size={18} />
                          </span>
                          <span className="mp-file-row-name" title={entry.name}>
                            {entry.name}
                          </span>
                        </div>

                        <span className="mp-history-row-meta">
                          {renderProgressMeta(entry)}
                        </span>

                        <div className="mp-history-row-actions">
                          {isResumable ? (
                            <Button
                              variant="secondary"
                              size="sm"
                              className="mp-history-resume-btn"
                              onClick={() => onPlayEntry?.(entry)}
                            >
                              {actionLabel(entry)}
                            </Button>
                          ) : null}
                          <button
                            type="button"
                            className="mp-history-item-clear-btn"
                            aria-label={`${zhCN.history.clearItem} ${entry.name}`}
                            onClick={(event) =>
                              openClearConfirm(
                                { kind: "item", entryId: entry.entryId },
                                event.currentTarget,
                                entry.name,
                              )
                            }
                          >
                            <Icon name="x" size={14} />
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              ) : (
                <div className="mp-file-grid mp-history-grid" role="list">
                  {group.entries.map((entry) => {
                    const isResumable = entry.status === "resumable";
                    const visual = entryVisual("file", entry.category);
                    return (
                      <article
                        key={entry.entryId}
                        role="listitem"
                        data-entry-id={entry.entryId}
                        data-status={entry.status}
                        className={`mp-file-card mp-history-card${
                          !isResumable ? " mp-history-card--unavailable" : ""
                        }`}
                      >
                        <div className={`mp-file-card-thumb mp-cat-${visual.tileClass}`}>
                          {entry.thumbnailUrl ? (
                            <img
                              src={entry.thumbnailUrl}
                              alt={entry.name}
                              className="mp-history-card-thumb-img"
                            />
                          ) : (
                            <Icon name={visual.icon} size={24} />
                          )}
                        </div>
                        <p className="mp-file-card-name" title={entry.name}>
                          {entry.name}
                        </p>
                        <div className="mp-history-card-footer">
                          <span className="mp-file-card-meta">
                            {renderProgressMeta(entry)}
                          </span>
                          <div className="mp-history-card-actions">
                            {isResumable ? (
                              <Button
                                variant="secondary"
                                size="sm"
                                className="mp-history-resume-btn"
                                onClick={() => onPlayEntry?.(entry)}
                              >
                                {actionLabel(entry)}
                              </Button>
                            ) : null}
                            <button
                              type="button"
                              className="mp-history-item-clear-btn"
                              aria-label={`${zhCN.history.clearItem} ${entry.name}`}
                              onClick={(event) =>
                                openClearConfirm(
                                  { kind: "item", entryId: entry.entryId },
                                  event.currentTarget,
                                  entry.name,
                                )
                              }
                            >
                              <Icon name="x" size={14} />
                            </button>
                          </div>
                        </div>
                      </article>
                    );
                  })}
                </div>
              )}
            </section>
          ))}
        </div>
      ) : null}

      {hasMore && entries.length > 0 ? (
        <p className="mp-loading-tail" role="status">
          {loadingMore ? zhCN.files.loadingMore : ""}
        </p>
      ) : null}

      <HistoryClearDialog
        confirm={confirm}
        onCancel={cancelClearConfirm}
        onConfirm={() => void submitClearConfirm()}
      />
    </div>
  );
}

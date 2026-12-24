import {
  Button,
  EmptyState,
  FileList,
  LoadingState,
  Icon,
  InlineNotice,
  type CollectionEntry,
  type CollectionViewMode,
} from "../../../../components";
import type { DragEvent, Dispatch, RefObject, SetStateAction } from "react";
import { zhCN } from "../../../../locales/zh-CN";
import { isListingEmpty } from "../../../files";
import { beginLoadMore, beginRetryInitial, isMatchingSearchRequest, selectSearchHit } from "../../state/reducer";
import type { SearchIndexStatus, SearchPageState } from "../../state/types";

interface SearchResultsCanvasProps {
  state: SearchPageState;
  setState: Dispatch<SetStateAction<SearchPageState>>;
  indexStatus: SearchIndexStatus | null;
  onRebuild(): void;
  page: RefObject<HTMLDivElement | null>;
  tail: RefObject<HTMLDivElement | null>;
  items: CollectionEntry[];
  /** UI-R68c: submitted-query token; a change must not clone the previous query's rows. */
  scopeKey: string;
  targetScrollTop: number;
  active: boolean;
  viewMode: CollectionViewMode;
  handleOpen(entry: CollectionEntry): void;
  handleLoadMore(): void;
  onContext(entry: CollectionEntry, anchor: HTMLElement, x: number, y: number): void;
  thumbnailUrls: ReadonlyMap<string, string>;
  onThumbnailError: (entryId: string, url: string) => void;
  /** THC-S16: a thumbnail <img> loaded; the upgrade watch stops for it. */
  onThumbnailLoad: (entryId: string) => void;
  collectionMemberships?: ReadonlyMap<string, { count: number; tooltip: string }>;
  onVisibleEntriesChange(entries: readonly CollectionEntry[]): void;
  onItemDragStart?: (event: DragEvent, entryId: string) => void;
  /** CONS-R5 (CON-A-4): shared list keyboard contract forwarded to FileList. */
  onSelectAllKey?: () => void;
  onDeleteKey?: () => void;
  onRenameKey?: () => void;
}

export function SearchResultsCanvas({
  state,
  setState,
  indexStatus,
  onRebuild,
  page,
  tail,
  items,
  scopeKey,
  targetScrollTop,
  active,
  viewMode,
  handleOpen,
  handleLoadMore,
  onContext,
  thumbnailUrls,
  onThumbnailError,
  onThumbnailLoad,
  collectionMemberships,
  onVisibleEntriesChange,
  onItemDragStart,
  onSelectAllKey,
  onDeleteKey,
  onRenameKey,
}: SearchResultsCanvasProps) {
  const nothingQueryableAndIdle = indexStatus !== null
    && indexStatus.phase === "not_built"
    && state.coverage.source === "none"
    && state.items.length === 0
    && state.loadStatus !== "loading"
    && state.loadStatus !== "error";
  // CONS-R10 (CON-P-7): a failed index must never share the screen with 「没有匹配结果」.
  const indexFailed = indexStatus?.phase === "failed";
  const failedReason = indexStatus?.lastError
    ? (zhCN.search.indexErrorReasons[indexStatus.lastError] ?? indexStatus.lastError)
    : zhCN.search.indexErrorUnknown;

  return (
    <div ref={page} className="mp-page-canvas">
      {nothingQueryableAndIdle ? (
        <EmptyState
          icon="clock"
          title={zhCN.search.indexNotBuiltTitle}
          description={zhCN.search.indexNotBuiltDesc}
          action={<Button variant="primary" onClick={onRebuild}><Icon name="refresh" size={16} /><span>{zhCN.search.buildIndex}</span></Button>}
        />
      ) : state.loadStatus === "loading" ? (
        active ? <LoadingState delayMs={0} /> : null
      ) : state.loadStatus === "error" ? (
        <EmptyState
          icon="alert"
          title={zhCN.search.resultsErrorTitle}
          description={zhCN.search.resultsErrorDesc}
          action={state.error?.retry === "manual" ? (
            // CONS-R10/R8: first-load failure without data → 共用失败状态 + 「重试」.
            <Button variant="primary" onClick={() => setState((prev) => beginRetryInitial(prev))}>
              <Icon name="retry" size={16} />
              <span>{zhCN.search.retry}</span>
            </Button>
          ) : undefined}
        />
      ) : isListingEmpty(state) ? (
        // CONS-R10 (CON-P-7): index failed and nothing loaded → failure state, not 「没有匹配结果」.
        indexFailed ? (
          <EmptyState
            icon="alert"
            title={zhCN.search.indexFailedBanner(failedReason)}
            description={zhCN.search.indexFailedEmptyDesc}
            action={(
              <Button variant="primary" onClick={onRebuild}>
                <Icon name="retry" size={16} />
                <span>{zhCN.search.retry}</span>
              </Button>
            )}
          />
        ) : (
          <EmptyState icon="folder" title={zhCN.search.resultsEmptyTitle} description={zhCN.search.resultsEmptyDesc} />
        )
      ) : (
        <>
          <FileList
            active={active}
            restoreScrollTop={targetScrollTop}
            items={items}
            scopeKey={scopeKey}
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
              selectItemLabel: zhCN.shell.components.selectItem,
              pinnedLabel: zhCN.shell.components.pinned,
              pinnedStarredLabel: zhCN.shell.components.pinnedStarred,
            }}
            onSelect={(entryId, modifiers) => setState((prev) => prev.request && !isMatchingSearchRequest(prev, prev.request)
              ? prev
              : selectSearchHit(prev, entryId, modifiers))}
            onOpen={handleOpen}
            onContext={onContext}
            onTailFocus={handleLoadMore}
            thumbnailUrls={thumbnailUrls}
            onThumbnailError={onThumbnailError}
            onThumbnailLoad={onThumbnailLoad}
            collectionMemberships={collectionMemberships}
            onVisibleEntriesChange={onVisibleEntriesChange}
            onItemDragStart={onItemDragStart}
            onSelectAllKey={onSelectAllKey}
            onDeleteKey={onDeleteKey}
            onRenameKey={onRenameKey}
          />
          <div ref={tail} data-pagination-status={state.paginationStatus}>
            {state.error && ["append_error", "reload_required", "stopped_duplicate_cursor"].includes(state.paginationStatus) ? (
              <InlineNotice
                tone={state.paginationStatus === "stopped_duplicate_cursor" ? "warning" : "error"}
                message={zhCN.search.appendFailed}
                action={(
                  // CONS-R10/R8: failure with results already shown → InlineNotice + 「重试」.
                  state.paginationStatus === "reload_required" ? (
                    <Button variant="secondary" size="sm" onClick={() => setState((prev) => beginRetryInitial(prev))}>
                      {zhCN.search.retry}
                    </Button>
                  ) : state.paginationStatus === "append_error" && state.error.retry === "manual" ? (
                    <Button variant="secondary" size="sm" onClick={() => setState((prev) => beginLoadMore(prev, true))}>
                      {zhCN.search.retry}
                    </Button>
                  ) : undefined
                )}
              />
            ) : null}
          </div>
        </>
      )}
    </div>
  );
}

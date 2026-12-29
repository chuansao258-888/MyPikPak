import { useEffect, useState, type RefObject } from "react";
import {
  Button,
  EmptyState,
  ErrorState,
  FileList,
  LoadingState,
  InlineNotice,
  type BreadcrumbItem,
  type CollectionEntry,
} from "../../../components";
import { isSessionChangedError } from "../../../domain/portError";
import { fileListLabels, resolveMessage, zhCN } from "../../../locales/zh-CN";
import { FAST_PAINT_MS } from "../hooks/useDirectoryListing";
import { isListingEmpty } from "../state/selectors";
import type { FilesState } from "../state/types";

interface FilesBodyProps {
  active?: boolean;
  restoreScrollTop?: number | null;
  canList: boolean;
  state: FilesState;
  collectionItems: CollectionEntry[];
  tailRef: RefObject<HTMLDivElement | null>;
  onRetryInitial: () => void;
  onRetryAppend: () => void;
  onNavigateCrumb: (segment: BreadcrumbItem) => void;
  onSelectEntry: (entryId: string, modifiers: { additive: boolean; range: boolean }) => void;
  onClearSelection: () => void;
  onOpenEntry: (entry: CollectionEntry) => void;
  onLoadMore: () => void;
  onContext: (entry: CollectionEntry, anchor: HTMLElement, x: number, y: number) => void;
  thumbnailUrls?: ReadonlyMap<string, string>;
  onThumbnailError?: (entryId: string, url: string) => void;
  /** THC-S16: a thumbnail <img> loaded; the upgrade watch stops for it. */
  onThumbnailLoad?: (entryId: string) => void;
  /** BRW-B18c: rows/cards re-inserted by a trash undo; they carry the restore tint. */
  restoringIds?: ReadonlySet<string>;
  onVisibleEntriesChange?: (items: readonly CollectionEntry[]) => void;
  collectionMemberships?: ReadonlyMap<string, { count: number; tooltip: string }>;
  onItemDragStart?: (event: React.DragEvent, entryId: string) => void;
  suppressArrivalFade?: boolean;
  /** CONS-R5: keyboard contract forwarded to FileList (see listShortcuts.ts). */
  onSelectAllKey?: () => void;
  onDeleteKey?: () => void;
  onRenameKey?: () => void;
}

/** UI-50: 此文件夹为空 is only said of a folder; a filter and the lists of 最近添加 and 已加星标 have their own words. */
function emptyTexts(state: FilesState): { title: string; description: string } {
  const files = zhCN.files;
  if (state.query.filterCategory !== "all") return { title: files.filteredEmptyTitle, description: files.filteredEmptyDesc };
  if (state.facet && state.parentId === null) return files.facetEmpty[state.facet];
  return { title: files.emptyTitle, description: files.emptyDesc };
}

export function FilesBody({
  active = true,
  restoreScrollTop,
  canList,
  state,
  collectionItems,
  tailRef,
  onRetryInitial,
  onRetryAppend,
  onNavigateCrumb,
  onSelectEntry,
  onClearSelection,
  onOpenEntry,
  onLoadMore,
  onContext,
  thumbnailUrls,
  onThumbnailError,
  onThumbnailLoad,
  restoringIds,
  onVisibleEntriesChange,
  collectionMemberships,
  onItemDragStart,
  suppressArrivalFade = false,
  onSelectAllKey,
  onDeleteKey,
  onRenameKey,
}: FilesBodyProps) {
  const isPendingFolder = (entry: CollectionEntry) => entry.id.startsWith("pending:");
  const loading = state.loadStatus === "loading";
  // LC-R1: zero visible rows with a further page pending shows the listing's loading state,
  // never a blank or an empty claim, while a failed further page keeps its tail notice.
  const loadingPendingPage =
    (state.loadStatus === "ready" || state.loadStatus === "empty")
    && collectionItems.length === 0
    && state.nextCursor !== null
    && !state.error
    && !["append_error", "refresh_error", "reload_required", "stopped_duplicate_cursor"].includes(state.paginationStatus);
  // R59-F C6: the notice is mounted only after FAST_PAINT_MS without data;
  // before that the region stays blank (the local answer usually wins).
  const [showLoadingNotice, setShowLoadingNotice] = useState(false);
  useEffect(() => {
    if (!loading) {
      setShowLoadingNotice(false);
      return;
    }
    const timer = window.setTimeout(() => setShowLoadingNotice(true), FAST_PAINT_MS);
    return () => window.clearTimeout(timer);
  }, [loading]);
  if (!canList) {
    return <EmptyState icon="alert" title={zhCN.files.loadErrorTitle} description={resolveMessage("ipc.unsupported_capability")} />;
  }
  if (loading || loadingPendingPage) {
    return (
      <div className="mp-files-loading-placeholder">
        {(loadingPendingPage || showLoadingNotice) && active ? <LoadingState delayMs={0} /> : null}
      </div>
    );
  }
  if (state.loadStatus === "error") {
    return (
      <ErrorState
        title={zhCN.files.loadErrorTitle}
        description={resolveMessage(state.error?.messageKey ?? "drive.load_failed")}
        retryLabel={zhCN.files.retryLoad}
        onRetry={state.error?.retry === "manual" || isSessionChangedError(state.error) ? onRetryInitial : undefined}
        secondaryAction={state.parentId !== null ? (
          <Button variant="secondary" size="sm" onClick={() => onNavigateCrumb({ id: null, name: zhCN.files.rootAncestor })}>
            {zhCN.files.backToRoot}
          </Button>
        ) : undefined}
      />
    );
  }
  if (isListingEmpty(state)) {
    return (
      <EmptyState
        icon="folder"
        {...emptyTexts(state)}
        action={
          state.parentId !== null ? (
            <Button
              variant="secondary"
              onClick={() => onNavigateCrumb({ id: null, name: zhCN.files.rootAncestor })}
            >
              <span>{zhCN.files.backToRoot}</span>
            </Button>
          ) : undefined
        }
      />
    );
  }

  return (
    <>
      <FileList
        active={active}
        restoreScrollTop={restoreScrollTop}
        items={collectionItems}
        selectedIds={state.selectedIds}
        viewMode={state.viewMode}
        scopeKey={`${state.facet ?? "files"}:${state.parentId ?? "root"}:${state.collectionEpoch}`}
        labels={fileListLabels}
        onSelect={(entryId, modifiers) => { if (!entryId.startsWith("pending:")) onSelectEntry(entryId, modifiers); }}
        onClearSelection={onClearSelection}
        onOpen={(entry) => { if (!isPendingFolder(entry)) onOpenEntry(entry); }}
        onTailFocus={onLoadMore}
        onContext={(entry, anchor, x, y) => { if (!isPendingFolder(entry)) onContext(entry, anchor, x, y); }}
        thumbnailUrls={thumbnailUrls}
        onThumbnailError={onThumbnailError}
        onThumbnailLoad={onThumbnailLoad}
        restoringIds={restoringIds}
        onVisibleEntriesChange={onVisibleEntriesChange}
        collectionMemberships={collectionMemberships}
        onItemDragStart={onItemDragStart}
        suppressArrivalFade={suppressArrivalFade}
        onSelectAllKey={onSelectAllKey}
        onDeleteKey={onDeleteKey}
        onRenameKey={onRenameKey}
      />

      <div ref={tailRef} data-pagination-status={state.paginationStatus}>
        {state.error && ["append_error", "refresh_error", "reload_required", "stopped_duplicate_cursor"].includes(state.paginationStatus) ? (
          <InlineNotice
            tone={state.paginationStatus === "stopped_duplicate_cursor" ? "warning" : "error"}
            message={resolveMessage(state.error.messageKey)}
            action={state.paginationStatus === "reload_required" ? (
              <Button variant="secondary" size="sm" onClick={onRetryInitial}>{zhCN.files.reloadInitial}</Button>
            ) : state.paginationStatus === "refresh_error" ? (
              <Button variant="secondary" size="sm" onClick={onRetryInitial}>{zhCN.files.retryLoad}</Button>
            ) : state.paginationStatus === "append_error" && state.error.retry === "manual" ? (
              <Button variant="secondary" size="sm" onClick={onRetryAppend}>
                {zhCN.files.retryAppend}
              </Button>
            ) : undefined}
          />
        ) : null}
      </div>
    </>
  );
}

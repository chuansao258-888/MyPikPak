import type { RefObject } from "react";
import {
  Button,
  EmptyState,
  FileList,
  Icon,
  InlineNotice,
  type BreadcrumbItem,
  type CollectionEntry,
} from "../../../components";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { FilesState } from "../state/types";

interface FilesBodyProps {
  canList: boolean;
  state: FilesState;
  collectionItems: CollectionEntry[];
  tailRef: RefObject<HTMLDivElement | null>;
  onRetryInitial: () => void;
  onRetryAppend: () => void;
  onNavigateCrumb: (segment: BreadcrumbItem) => void;
  onSelectEntry: (entryId: string, additive: boolean) => void;
  onOpenEntry: (entry: CollectionEntry) => void;
  onLoadMore: () => void;
  onContext: (entry: CollectionEntry, anchor: HTMLElement, x: number, y: number) => void;
  onBlankContext: (anchor: HTMLElement, x: number, y: number) => void;
  thumbnailUrls?: ReadonlyMap<string, string>;
  onVisibleEntriesChange?: (items: readonly CollectionEntry[]) => void;
}

export function FilesBody({
  canList,
  state,
  collectionItems,
  tailRef,
  onRetryInitial,
  onRetryAppend,
  onNavigateCrumb,
  onSelectEntry,
  onOpenEntry,
  onLoadMore,
  onContext,
  onBlankContext,
  thumbnailUrls,
  onVisibleEntriesChange,
}: FilesBodyProps) {
  if (!canList) {
    return <EmptyState icon="alert" title={zhCN.files.loadErrorTitle} description={resolveMessage("ipc.unsupported_capability")} />;
  }
  if (state.loadStatus === "loading") {
    return (
      <div className="mp-files-loading-placeholder">
        <EmptyState
          icon="clock"
          title={zhCN.files.loadingTitle}
          description={zhCN.files.loadingDesc}
        />
      </div>
    );
  }
  if (state.loadStatus === "error") {
    return (
      <EmptyState
        icon="alert"
        title={zhCN.files.loadErrorTitle}
        description={resolveMessage(state.error?.messageKey ?? "drive.load_failed")}
        action={
          <div style={{ display: "inline-flex", gap: 10 }}>
            {state.error?.retry === "manual" || state.error?.code === "session_changed" ? (
              <Button variant="primary" onClick={onRetryInitial}>
                <Icon name="retry" size={16} />
                <span>{state.error.code === "session_changed" ? zhCN.files.reloadInitial : zhCN.files.retryLoad}</span>
              </Button>
            ) : null}
            {state.parentId !== null ? (
              <Button
                variant="secondary"
                onClick={() => onNavigateCrumb({ id: null, name: zhCN.files.rootAncestor })}
              >
                <span>{zhCN.files.backToRoot}</span>
              </Button>
            ) : null}
          </div>
        }
      />
    );
  }
  if (state.loadStatus === "empty") {
    return (
      <EmptyState
        icon="folder"
        title={zhCN.files.emptyTitle}
        description={zhCN.files.emptyDesc}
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

  const listLabels = {
    collectionAriaLabel: zhCN.files.collectionAriaLabel,
    colName: zhCN.files.colName,
    colSize: zhCN.files.colSize,
    colModified: zhCN.files.colModified,
    folderKindLabel: zhCN.folderKindLabel,
    starredLabel: zhCN.files.starredLabel,
  };

  return (
    <>
      <FileList
        items={collectionItems}
        selectedIds={state.selectedIds}
        viewMode={state.viewMode}
        labels={listLabels}
        onSelect={onSelectEntry}
        onOpen={onOpenEntry}
        onTailFocus={onLoadMore}
        onContext={onContext}
        onBlankContext={onBlankContext}
        thumbnailUrls={thumbnailUrls}
        onVisibleEntriesChange={onVisibleEntriesChange}
      />

      <div ref={tailRef} data-pagination-status={state.paginationStatus}>
        {state.paginationStatus === "loading_more" ? <p className="mp-loading-tail">{zhCN.files.loadingMore}</p> : null}
        {state.error && ["append_error", "reload_required", "stopped_duplicate_cursor"].includes(state.paginationStatus) ? (
          <InlineNotice
            tone={state.paginationStatus === "stopped_duplicate_cursor" ? "warning" : "error"}
            message={resolveMessage(state.error.messageKey)}
            action={state.paginationStatus === "reload_required" ? (
              <Button variant="secondary" size="sm" onClick={onRetryInitial}>{zhCN.files.reloadInitial}</Button>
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

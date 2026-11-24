import { useMemo } from "react";
import {
  BatchResultNotice,
  Button,
  EmptyState,
  FileList,
  Icon,
  InlineNotice,
  SelectionCount,
  TrashHeaderTools,
} from "../../components";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { toTrashCollectionEntry } from "./state/format";
import { beginTrashLoadMore } from "./state/reducer";
import type { DrivePortError } from "../../domain/drive";
import type { TrashPort } from "./state/types";
import { useTrashListControls } from "./hooks/useTrashListControls";
import { useTrashMutations } from "./hooks/useTrashMutations";
import { useTrashViewState } from "./hooks/useTrashViewState";
import { TrashConfirmDialog } from "./dialogs/TrashConfirmDialog";
import { TrashRepickDialog } from "./dialogs/TrashRepickDialog";

const systemNow = () => new Date();

export interface TrashPageProps {
  sessionId: string;
  trashPort: TrashPort;
  canList?: boolean;
  /** drive_list_folders port for the repick-restore flow (move subtree rules do not apply). */
  listFolders?: (input: {
    parentId: string | null;
    cursor?: string | null;
    expectedSessionId: string;
  }) => Promise<{ items: { id: string; name: string }[]; nextCursor: string | null }>;
  now?: () => Date;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  /** Bumped after restore/delete so the files page re-reads its current directory. */
  onContentRevision?: () => void;
  onPublishFeedback?: (message: string, icon?: "check" | "alert") => void;
}

export function TrashPage({
  sessionId,
  trashPort,
  canList = true,
  listFolders,
  now = systemNow,
  onSessionChanged,
  onContentRevision,
  onPublishFeedback,
}: TrashPageProps) {
  const {
    viewState, state, page, tail, missingParent, setMissingParent, repick, setRepick,
    confirm, setConfirm, batch, setBatch, mountedRef, trashPortRef, onSessionChangedRef,
    onContentRevisionRef, lastActionRef, lastRestoreTargetRef, canRestore, canDelete,
    canEmpty, updateTrash, showToast,
  } = useTrashViewState({
    sessionId, trashPort, canList, onSessionChanged, onContentRevision, onPublishFeedback,
  });

  const {
    handleRetryInitial, handleLoadMore, handleSelectEntry, handleToggleSelectAll,
    handleChangeViewMode, handleViewSwitchPointerMove,
  } = useTrashListControls({ updateTrash });

  const {
    runRestore, startPermanentDelete, startEmpty, submitConfirm, retryFailedBatch,
    reconcileBatch,
  } = useTrashMutations({
    sessionId, viewState, state, confirm, batch, canDelete, canEmpty, page, tail,
    trashPortRef, mountedRef, onSessionChangedRef, onContentRevisionRef, lastActionRef,
    lastRestoreTargetRef, updateTrash, showToast, setMissingParent, setConfirm, setBatch,
    handleLoadMore,
  });

  const collectionItems = useMemo(
    () => state.items.map((item) => toTrashCollectionEntry(item, now())),
    // now() is intentionally unstable per render; the mapping depends only on items
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [state.items],
  );

  const selectionBarOpen = state.selectedIds.length > 0 && (canRestore || canDelete);
  const canEmptyNow =
    canEmpty && state.loadStatus === "ready" && state.discoveredTotalCount > 0;

  const resolveAppendAction = () => {
    if (state.paginationStatus === "reload_required") {
      return (
        <Button variant="secondary" size="sm" onClick={handleRetryInitial}>
          {zhCN.files.reloadInitial}
        </Button>
      );
    }
    if (state.paginationStatus === "append_error" && state.error?.retry === "manual") {
      return (
        <Button
          variant="secondary"
          size="sm"
          onClick={() => updateTrash((prev) => beginTrashLoadMore(prev, true))}
        >
          {zhCN.files.retryAppend}
        </Button>
      );
    }
    return undefined;
  };

  return (
    <div ref={page} className="mp-page">
      <div className="mp-content-header">
        <div className="mp-content-title-row">
          <div className="mp-content-title-group">
            <h1 className="mp-page-title" tabIndex={-1}>{zhCN.trash.title}</h1>
            <div
              className="mp-view-toggle mp-lit"
              role="group"
              aria-label={`${zhCN.files.gridViewLabel} / ${zhCN.files.listViewLabel}`}
              onPointerMove={handleViewSwitchPointerMove}
            >
              <button
                type="button"
                className="mp-view-toggle-btn"
                aria-label={zhCN.files.gridViewLabel}
                aria-pressed={state.viewMode === "grid"}
                onClick={() => handleChangeViewMode("grid")}
              >
                <Icon name="grid" size={20} />
              </button>
              <button
                type="button"
                className="mp-view-toggle-btn"
                aria-label={zhCN.files.listViewLabel}
                aria-pressed={state.viewMode === "list"}
                onClick={() => handleChangeViewMode("list")}
              >
                <Icon name="list" size={20} />
              </button>
            </div>
          </div>

          {state.selectedIds.length > 0 && state.items.length > 0 ? (
            <div className="mp-selection-header">
              <SelectionCount count={state.selectedIds.length} text={zhCN.files.selectionCountText(state.selectedIds.length)} />
              <button
                type="button"
                className="mp-selection-toggle mp-press"
                aria-label={zhCN.files.toggleAllSelectionLabel(
                  state.selectedIds.length === state.items.length &&
                    state.items.every((item) => state.selectedIds.includes(item.id)),
                )}
                title={zhCN.files.toggleAllSelectionLabel(
                  state.selectedIds.length === state.items.length &&
                    state.items.every((item) => state.selectedIds.includes(item.id)),
                )}
                onClick={handleToggleSelectAll}
              >
                <Icon name="minus-circle" size={20} />
              </button>
            </div>
          ) : null}
        </div>
      </div>

      {canList ? (
        <div className="mp-trash-tools-row">
          <TrashHeaderTools
            countText={zhCN.trash.countText(state.discoveredTotalCount)}
            refreshLabel={zhCN.trash.refreshLabel}
            emptyLabel={zhCN.trash.emptyTrashLabel}
            emptyDisabled={!canEmptyNow}
            onRefresh={handleRetryInitial}
            onEmpty={canEmpty ? (origin) => startEmpty(origin) : undefined}
          />
        </div>
      ) : null}

      {canList ? (
        <>
          {missingParent ? (
            <InlineNotice
              tone="warning"
              message={zhCN.trash.originalParentMissingDesc(missingParent.originalPathLabel)}
              action={
                <Button variant="secondary" size="sm" onClick={() => setRepick(missingParent)}>
                  {zhCN.trash.repickRestoreLabel}
                </Button>
              }
            />
          ) : null}

          {state.loadStatus === "loading" ? (
            <EmptyState
              icon="clock"
              title={zhCN.files.loadingTitle}
              description={zhCN.files.loadingDesc}
            />
          ) : state.loadStatus === "error" ? (
            <EmptyState
              icon="alert"
              title={zhCN.trash.loadErrorTitle}
              description={resolveMessage(state.error?.messageKey ?? "trash.load_failed")}
              action={
                state.error?.retry === "manual" || state.error?.code === "session_changed" ? (
                  <Button variant="primary" onClick={handleRetryInitial}>
                    <Icon name="retry" size={16} />
                    <span>{zhCN.files.retryLoad}</span>
                  </Button>
                ) : undefined
              }
            />
          ) : state.loadStatus === "empty" ? (
            <EmptyState
              icon="trash"
              title={zhCN.trash.emptyTitle}
              description={zhCN.trash.emptyDesc}
            />
          ) : (
            <>
              <FileList
                items={collectionItems}
                selectedIds={state.selectedIds}
                viewMode={state.viewMode}
                labels={{
                  collectionAriaLabel: zhCN.trash.collectionAriaLabel,
                  colName: zhCN.trash.colName,
                  colSize: zhCN.trash.colSize,
                  colModified: zhCN.trash.colDeletedAt,
                  folderKindLabel: zhCN.folderKindLabel,
                  starredLabel: zhCN.files.starredLabel,
                }}
                onSelect={handleSelectEntry}
                onOpen={() => undefined}
                onTailFocus={handleLoadMore}
                rowActions={(entry) => {
                  const item = state.items.find((candidate) => candidate.id === entry.id);
                  if (!item || state.viewMode !== "list") return null;
                  return (
                    <>
                      {canRestore ? (
                        <button
                          type="button"
                          className="mp-trash-inline-btn"
                          onClick={() => runRestore([item.id], null)}
                        >
                          {zhCN.trash.restoreThisFileLabel}
                        </button>
                      ) : null}
                      {canDelete ? (
                        <button
                          type="button"
                          className="mp-trash-inline-btn mp-trash-inline-btn--danger"
                          onClick={(event) => startPermanentDelete([item.id], event.currentTarget)}
                        >
                          {zhCN.trash.deleteThisItemLabel}
                        </button>
                      ) : null}
                    </>
                  );
                }}
              />

              <div ref={tail} data-pagination-status={state.paginationStatus}>
                {state.paginationStatus === "loading_more" ? (
                  <p className="mp-loading-tail">{zhCN.files.loadingMore}</p>
                ) : null}
                {state.error &&
                ["append_error", "reload_required", "stopped_duplicate_cursor"].includes(
                  state.paginationStatus,
                ) ? (
                  <InlineNotice
                    tone={state.paginationStatus === "stopped_duplicate_cursor" ? "warning" : "error"}
                    message={resolveMessage(state.error.messageKey)}
                    action={resolveAppendAction()}
                  />
                ) : null}
              </div>
            </>
          )}
        </>
      ) : (
        <EmptyState
          icon="alert"
          title={zhCN.trash.loadErrorTitle}
          description={resolveMessage("ipc.unsupported_capability")}
        />
      )}

      <div className="mp-sr-only" aria-live="polite">
        {state.loadStatus === "ready" || state.loadStatus === "empty"
          ? zhCN.trash.loadedCount(state.items.length)
          : ""}
      </div>

      <div className="mp-selection-bar mp-glass" data-open={selectionBarOpen}
        aria-hidden={!selectionBarOpen} inert={!selectionBarOpen}>
          {canRestore ? (
            <Button
              className="mp-detail-action"
              variant="secondary"
              onClick={() => runRestore(state.selectedIds, null)}
            >
              <Icon name="restore" size={18} />
              <span>{zhCN.trash.restoreLabel}</span>
            </Button>
          ) : null}
          {canDelete ? (
            <Button
              className="mp-detail-action"
              variant="secondary"
              onClick={(event) => startPermanentDelete(state.selectedIds, event.currentTarget)}
            >
              <Icon name="trash" size={18} />
              <span>{zhCN.trash.deletePermanentlyLabel}</span>
            </Button>
          ) : null}
      </div>

      {repick && listFolders ? (
        <TrashRepickDialog
          sessionId={sessionId}
          listFolders={listFolders}
          onSessionChangedRef={onSessionChangedRef}
          onClose={() => setRepick(null)}
          onConfirm={(targetFolderId) => {
            setRepick(null);
            runRestore(repick.entryIds, targetFolderId);
          }}
        />
      ) : null}

      {confirm ? (
        <TrashConfirmDialog
          confirm={confirm}
          onSubmit={submitConfirm}
          onClose={() => setConfirm(null)}
        />
      ) : null}

      {batch ? (
        <BatchResultNotice
          results={batch.results}
          groupSucceededLabel={zhCN.files.batchSucceededLabel}
          groupFailedLabel={zhCN.files.batchFailedLabel}
          groupUnknownLabel={zhCN.files.batchUnknownLabel}
          retryFailedLabel={zhCN.files.retryFailedLabel}
          reconcileLabel={zhCN.files.reconcileLabel}
          closeLabel={zhCN.files.closeLabel}
          onRetryFailed={batch.kind === "restore" || (batch.kind === "delete" && canDelete) ? retryFailedBatch : undefined}
          onReconcile={batch.receipt ? reconcileBatch : undefined}
          onClose={() => setBatch(null)}
        />
      ) : null}

    </div>
  );
}

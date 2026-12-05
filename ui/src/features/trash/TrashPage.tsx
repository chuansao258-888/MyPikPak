import { useMemo, useState } from "react";
import {
  BatchResultNotice,
  Button,
  EmptyState,
  FileList,
  Icon,
  InlineNotice,
  SelectionActionBar,
  SelectionCount,
  PageHeader,
  TrashHeaderTools,
} from "../../components";
import { DriveMenu } from "../../components/DriveMenu";
import { IconButton } from "../../components/IconButton";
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

function TrashRowActions({ item, canRestore, canDelete, onRestore, onDelete }: {
  item: { id: string; name: string }; canRestore: boolean; canDelete: boolean;
  onRestore: () => void; onDelete: (origin: HTMLElement) => void;
}) {
  const [menu, setMenu] = useState<{ anchor: HTMLElement; position: { left: number; top: number } } | null>(null);
  return <>{canRestore ? <Button variant="secondary" size="sm" aria-label={`${zhCN.trash.restoreLabel} ${item.name}`}
      onClick={onRestore}>{zhCN.trash.restoreLabel}</Button> : null}
    {canDelete ? <IconButton size="sm" label={`更多操作 ${item.name}`} onClick={(event) => {
      const rect = event.currentTarget.getBoundingClientRect();
      setMenu({ anchor: event.currentTarget, position: { left: Math.max(8, rect.right - 214), top: Math.min(window.innerHeight - 60, rect.bottom + 6) } });
    }}><Icon name="ellipsis" size={16} /></IconButton> : null}
    {menu ? <DriveMenu className="mp-context-menu" label="回收站条目操作" anchor={menu.anchor}
      position={menu.position} onClose={() => setMenu(null)}>
      <button type="button" role="menuitem" onClick={() => { onDelete(menu.anchor); setMenu(null); }}>{zhCN.trash.deleteLabel}</button>
    </DriveMenu> : null}</>;
}

export interface TrashPageProps {
  sessionId: string;
  trashPort: TrashPort;
  canList?: boolean;
  /** TRH-B01: keep-alive activation; re-entry re-requests page 1 in place. */
  active?: boolean;
  /** TRH-B01: sidebar re-click signal while the page stays mounted. */
  refreshSignal?: number;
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
  active = true,
  refreshSignal = 0,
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
    sessionId, trashPort, canList, active, refreshSignal,
    onSessionChanged, onContentRevision, onPublishFeedback,
  });

  const {
    handleRetryInitial, handleRefresh, handleLoadMore, handleSelectEntry, handleToggleSelectAll,
    handleChangeViewMode, handleViewSwitchPointerMove,
  } = useTrashListControls({ updateTrash });

  const {
    runRestore, startPermanentDelete, startEmpty, submitConfirm, retryFailedBatch,
    reconcileBatch,
  } = useTrashMutations({
    sessionId, active, viewState, state, confirm, batch, canDelete, canEmpty, page, tail,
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
  // TRH-B03: once page 1 has settled, visible rows or a positive count enable 清空;
  // rows are never shown with a disabled 清空.
  const listSettled = state.loadStatus === "ready" || state.loadStatus === "empty";
  const canEmptyNow =
    canEmpty && listSettled && (state.items.length > 0 || state.discoveredTotalCount > 0);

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
      <PageHeader
        title={zhCN.trash.title}
        meta={`${state.discoveredTotalCount} 个项目`}
        controls={<>
            <div
              className="mp-view-toggle mp-lit"
              role="group"
              aria-label={`${zhCN.files.gridViewLabel} / ${zhCN.files.listViewLabel}`}
              onPointerMove={handleViewSwitchPointerMove}
            >
              <IconButton
                size="md"
                label={zhCN.files.gridViewLabel}
                className="mp-view-toggle-btn"
                aria-pressed={state.viewMode === "grid"}
                onClick={() => handleChangeViewMode("grid")}
              >
                <Icon name="grid" size={20} />
              </IconButton>
              <IconButton
                size="md"
                label={zhCN.files.listViewLabel}
                className="mp-view-toggle-btn"
                aria-pressed={state.viewMode === "list"}
                onClick={() => handleChangeViewMode("list")}
              >
                <Icon name="list" size={20} />
              </IconButton>
            </div>
          </>}
        rightSlot={state.selectedIds.length > 0 && state.items.length > 0 ? (
            <div className="mp-selection-header">
              <SelectionCount count={state.selectedIds.length} text={zhCN.files.selectionCountText(state.selectedIds.length)} />
              <IconButton size="sm" className="mp-selection-toggle mp-press"
                label={zhCN.files.toggleAllSelectionLabel(state.selectedIds.length === state.items.length && state.items.every((item) => state.selectedIds.includes(item.id)))}
                onClick={handleToggleSelectAll}>
                <Icon name="minus-circle" size={20} />
              </IconButton>
            </div>
          ) : canList ? <TrashHeaderTools
            countText="" refreshLabel={zhCN.trash.refreshLabel}
            emptyLabel={zhCN.trash.emptyTrashLabel} emptyDisabled={!canEmptyNow} onRefresh={handleRefresh}
            onEmpty={canEmpty ? (origin) => startEmpty(origin) : undefined}
          /> : undefined}
      />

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

          {state.loadStatus === "hydrating" ? null : state.loadStatus === "loading" ? (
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
                onClearSelection={() => updateTrash((prev) => ({ ...prev, selectedIds: [], selectionAnchorId: null }))}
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
                      <TrashRowActions item={item} canRestore={canRestore} canDelete={canDelete}
                        onRestore={() => runRestore([item.id], null)}
                        onDelete={(origin) => startPermanentDelete([item.id], origin)} />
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

      <SelectionActionBar open={selectionBarOpen} groups={[
        canRestore ? [{ id: "restore", icon: <Icon name="restore" size={18} />, label: zhCN.trash.restoreLabel,
          onSelect: () => runRestore(state.selectedIds, null) }] : [],
        canDelete ? [{ id: "delete", icon: <Icon name="trash" size={18} />, label: zhCN.trash.deletePermanentlyLabel,
          tone: "danger", onSelect: () => startPermanentDelete(state.selectedIds, document.activeElement as HTMLElement) }] : [],
      ]} />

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

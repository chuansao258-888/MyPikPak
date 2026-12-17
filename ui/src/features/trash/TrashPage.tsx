import { useCallback, useMemo, useState } from "react";
import {
  BatchResultNotice,
  Button,
  EmptyState,
  ErrorState,
  FeedbackRegion,
  FileList,
  HeaderActionButton,
  Icon,
  InlineNotice,
  LoadingState,
  SelectionActionBar,
  SelectionActionMenuItems,
  SelectionSummary,
  PageHeader,
  SelectAllButton,
  TrashHeaderTools,
  ViewToggle,
} from "../../components";
import { DriveMenu } from "../../components/DriveMenu";
import { useBlankContextMenu } from "../../components/useBlankClickClear";
import { IconButton } from "../../components/IconButton";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { toTrashCollectionEntry } from "./state/format";
import { beginTrashLoadMore } from "./state/reducer";
import type { DrivePortError } from "../../domain/drive";
import type { TrashPort } from "./state/types";
import { useOptionalFeedback } from "../../components";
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
  const [menu, setMenu] = useState<{ anchor: HTMLElement } | null>(null);
  return <>{canRestore ? <Button variant="secondary" size="sm" aria-label={`${zhCN.trash.restoreLabel} ${item.name}`}
      onClick={onRestore}>{zhCN.trash.restoreLabel}</Button> : null}
    {canDelete ? <IconButton size="sm" label={zhCN.trash.moreActions(item.name)} onClick={(event) => {
      setMenu({ anchor: event.currentTarget });
    }}><Icon name="ellipsis" size={16} /></IconButton> : null}
    {menu ? <DriveMenu className="mp-context-menu" label={zhCN.trash.rowMenuLabel} anchor={menu.anchor}
      placement="bottom-end" offset={6} margin={8} onClose={() => setMenu(null)}>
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
  prefetchedSnapshot?: import("./state/types").TrashListOutput | null;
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
  prefetchedSnapshot,
}: TrashPageProps) {
  const feedback = useOptionalFeedback();
  const publishSuccess = useCallback((message: string) => {
    if (onPublishFeedback) onPublishFeedback(message);
    else if (feedback) feedback.publish({ kind: "success", tone: "success", message });
  }, [feedback, onPublishFeedback]);
  const publishError = useCallback((message: string) => {
    if (feedback) feedback.publish({ kind: "error", tone: "error", message, region: "trash", replaceKey: "trash-page" });
  }, [feedback]);
  const {
    viewState, state, page, tail, missingParent, setMissingParent, repick, setRepick,
    confirm, setConfirm, batch, setBatch, mountedRef, trashPortRef, onSessionChangedRef,
    onContentRevisionRef, lastActionRef, lastRestoreTargetRef, canRestore, canDelete,
    canEmpty, updateTrash, showToast, showError, clearError,
  } = useTrashViewState({
    sessionId, trashPort, canList, active, refreshSignal,
    onSessionChanged, onContentRevision, onPublishFeedback: publishSuccess, onPublishError: publishError,
    onClearError: () => feedback?.clearRegion("trash"),
    initialSnapshot: prefetchedSnapshot,
  });

  const {
    handleRetryInitial, handleRefresh, handleLoadMore, handleSelectEntry,
    handleChangeViewMode,
  } = useTrashListControls({ updateTrash });

  const {
    runRestore, startPermanentDelete, startEmpty, submitConfirm, retryFailedBatch,
    reconcileBatch,
  } = useTrashMutations({
    sessionId, active, viewState, state, confirm, batch, canDelete, canEmpty, page, tail,
    trashPortRef, mountedRef, onSessionChangedRef, onContentRevisionRef, lastActionRef,
    lastRestoreTargetRef, updateTrash, showToast, showError, clearError, setMissingParent, setConfirm, setBatch,
    handleLoadMore,
  });

  const collectionItems = useMemo(
    () => state.items.map((item) => toTrashCollectionEntry(item, now(), { dashUnknown: state.viewMode === "list" })),
    // now() is intentionally unstable per render; the mapping depends only on items and view mode.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [state.items, state.viewMode],
  );
  const itemById = useMemo(
    () => new Map(state.items.map((item) => [item.id, item] as const)),
    [state.items],
  );

  // SEL-R3: select-all scope is the loaded rows in display order; O(n) over loaded ids.
  const loadedIds = useMemo(() => state.items.map((item) => item.id), [state.items]);

  const selectionBarOpen = state.selectedIds.length > 0 && (canRestore || canDelete);
  const [context, setContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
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

  const [blankContext, setBlankContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  useBlankContextMenu(page, active && canList, (anchor, x, y) => {
    setBlankContext({ anchor, x, y });
  });

  return (
    <div ref={page} className="mp-page">
      <PageHeader
        title={zhCN.trash.title}
        // TOP-R1: tools (view toggle, refresh) first; the trailing group keeps
        // actions → selection summary, the summary last (DESIGN-PREF-44).
        controls={<><ViewToggle viewMode={state.viewMode} gridLabel={zhCN.files.gridViewLabel}
          listLabel={zhCN.files.listViewLabel} onChange={handleChangeViewMode} />
          {canList ? <TrashHeaderTools countText="" refreshLabel={zhCN.trash.refreshLabel}
            refreshDisabled={state.inFlight !== null}
            emptyLabel="" onRefresh={handleRefresh} /> : null}</>}
        rightSlot={<>
          <div className="mp-header-end">
            {/* SEL-R2: 全选/取消全选 precedes the destructive actions and the trailing summary. */}
            {canList ? <SelectAllButton ids={loadedIds} selectedIds={state.selectedIds} label={zhCN.shell.components.selectAllLabel}
                disabled={state.items.length === 0}
                onChange={(ids) => updateTrash((prev) => ({ ...prev, selectedIds: ids, selectionAnchorId: null }))} /> : null}
            {/* TOP-R2b: selecting never removes a page-level button — 清空回收站 stays;
                the selection actions are appended after it (supersedes TOP-PR-1). */}
            {canList && canEmpty ? <div className="mp-header-actions"><HeaderActionButton
              disabled={!canEmptyNow}
              onClick={(event) => startEmpty(event.currentTarget as HTMLElement)}
            >{zhCN.trash.emptyTrashLabel}</HeaderActionButton></div> : null}
            {state.selectedIds.length > 0 ? <div className="mp-header-actions">
              {canRestore ? <HeaderActionButton onClick={() => runRestore(state.selectedIds, null)}>
                <Icon name="restore" size={14} />
                <span>{zhCN.trash.restoreLabel}</span>
              </HeaderActionButton> : null}
              {canDelete ? <HeaderActionButton tone="danger" onClick={() => startPermanentDelete(state.selectedIds, document.activeElement as HTMLElement)}>
                <Icon name="trash" size={14} />
                <span>{zhCN.trash.deletePermanentlyLabel}</span>
              </HeaderActionButton> : null}
            </div> : null}
            <SelectionSummary count={state.selectedIds.length}
              text={zhCN.files.selectionCountText(state.selectedIds.length)} clearLabel={zhCN.bubble.clearSelection}
              onClear={() => updateTrash((prev) => ({ ...prev, selectedIds: [], selectionAnchorId: null }))} />
          </div>
        </>}
      />

      <FeedbackRegion id="trash" />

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
            <div className="mp-trash-loading">
              <LoadingState label={zhCN.files.loadingTitle} />
              <p className="mp-trash-loading-label">{zhCN.files.loadingTitle}</p>
            </div>
          ) : state.loadStatus === "error" ? (
            <ErrorState
              title={zhCN.trash.loadErrorTitle}
              description={resolveMessage(state.error?.messageKey ?? "trash.load_failed")}
              retryLabel={zhCN.files.retryLoad}
              onRetry={handleRetryInitial}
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
                  selectItemLabel: zhCN.shell.components.selectItem,
                  pinnedLabel: zhCN.shell.components.pinned,
                  pinnedStarredLabel: zhCN.shell.components.pinnedStarred,
                }}
                onSelect={handleSelectEntry}
                onOpen={() => undefined}
                // CONS-R5: Ctrl+A = the 全选 button's loaded scope; Delete = 永久删除, the same
                // confirm as the bottom bar (CONS-R6 → startPermanentDelete). Trash has no rename,
                // so no F2 handler. The old window-level Delete listener is removed (useTrashMutations).
                onSelectAllKey={() => updateTrash((prev) => ({ ...prev, selectedIds: loadedIds, selectionAnchorId: null }))}
                onDeleteKey={canDelete ? () => { if (state.selectedIds.length > 0) startPermanentDelete(state.selectedIds, null); } : undefined}
                onContext={(entry, anchor, x, y) => {
                  if (!state.selectedIds.includes(entry.id)) handleSelectEntry(entry.id, { additive: false, range: false });
                  setContext({ anchor, x, y });
                }}
                onTailFocus={handleLoadMore}
                rowActions={(entry) => {
                  const item = itemById.get(entry.id);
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
      {context ? <DriveMenu className="mp-context-menu" label={zhCN.trash.rowMenuLabel} anchor={context.anchor}
        point={{ x: context.x, y: context.y }}
        onClose={(restore) => { if (restore) context.anchor.focus({ preventScroll: true }); setContext(null); }}>
        <SelectionActionMenuItems groups={[
          canRestore ? [{ id: "restore", icon: <Icon name="restore" size={18} />, label: zhCN.trash.restoreLabel,
            onSelect: () => runRestore(state.selectedIds, null) }] : [],
          canDelete ? [{ id: "delete", icon: <Icon name="trash" size={18} />, label: zhCN.trash.deletePermanentlyLabel,
            tone: "danger" as const, onSelect: () => startPermanentDelete(state.selectedIds, context.anchor) }] : [],
        ]} onSelect={(action) => { setContext(null); action.onSelect(); }} />
      </DriveMenu> : null}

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
          groupSkippedLabel={zhCN.shell.components.batchSkipped}
          groupUnknownLabel={zhCN.files.batchUnknownLabel}
          retryFailedLabel={zhCN.files.retryFailedLabel}
          reconcileLabel={zhCN.files.reconcileLabel}
          closeLabel={zhCN.files.closeLabel}
          onRetryFailed={batch.kind === "restore" || (batch.kind === "delete" && canDelete) ? retryFailedBatch : undefined}
          onReconcile={batch.receipt ? reconcileBatch : undefined}
          onClose={() => setBatch(null)}
        />
      ) : null}

      {blankContext ? (
        <DriveMenu className="mp-context-menu" label={zhCN.trash.blankMenuLabel} anchor={blankContext.anchor} dismissOnAnchorClick
          point={{ x: blankContext.x, y: blankContext.y }}
          onClose={(restore) => { if (restore) blankContext.anchor.focus({ preventScroll: true }); setBlankContext(null); }}>
          <button type="button" role="menuitem" onClick={() => { setBlankContext(null); handleChangeViewMode(state.viewMode === "grid" ? "list" : "grid"); }}>
            <Icon name={state.viewMode === "grid" ? "list" : "grid"} size={16} />{state.viewMode === "grid" ? zhCN.trash.switchToList : zhCN.trash.switchToGrid}
          </button>
          <button type="button" role="menuitem" onClick={() => { setBlankContext(null); handleRefresh(); }}>
            <Icon name="refresh" size={16} />{zhCN.trash.refreshLabel}
          </button>
          {canEmpty && canEmptyNow ? (
            <button type="button" role="menuitem" className="mp-menu-danger" onClick={() => { setBlankContext(null); startEmpty(blankContext.anchor); }}>
              <Icon name="trash" size={16} />{zhCN.trash.emptyTrashLabel}
            </button>
          ) : null}
        </DriveMenu>
      ) : null}

    </div>
  );
}

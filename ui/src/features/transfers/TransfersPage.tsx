import { useLayoutEffect, useRef, useState } from "react";
import { FilterChip, FilterChips } from "../../components/FilterChips";
import { useWindowedList } from "../../components/useWindowedList";
import { Button, EmptyState, ErrorState, HeaderActionButton, Icon, InlineNotice, LoadingState, PageHeader, SegmentedControl, SelectAllButton, SelectionActionBar, SelectionActionMenuItems, SelectionSummary, TaskRow, type SelectionAction } from "../../components";
import { refreshCommand, selectAllCommand, usePagePanel } from "../../components/page";
import { useBlankClickClear } from "../../components/useBlankClickClear";
import { DriveMenu } from "../../components/DriveMenu";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { formatBytes } from "./state/format";
import { TransferDeleteDialog } from "./dialogs/TransferDeleteDialog";
import { TaskStatus } from "./components/TaskStatus";
import { transferRowActions, TransferRowButtons } from "./components/transferRowActions";
import { TransferTotalSpeed } from "./components/TransferTotalSpeed";
import { useTransferControls } from "./hooks/useTransferControls";
import type { ControlSettlement } from "./hooks/useTransferControls";
import { useTaskListNavigation } from "./hooks/useTaskListNavigation";
import { useTransfersSubscription } from "./hooks/useTransfersSubscription";
import { useVisibleTransfers } from "./hooks/useVisibleTransfers";
import {
  beginTransfersReload,
  replaceTransferSelection,
  selectTransferTask,
  setTransferFilter,
} from "./state/reducer";
import type {
  PageNotice,
  TransferFilter,
  TransferPort,
  TransferPortError,
  TransferStateName,
  TransferTask,
} from "./state/types";

const systemNow = () => new Date();
const EMPTY_HUB_TASKS: TransferTask[] = [];
const EMPTY_HUB_OPTIMISTIC: ReadonlyMap<string, { state: TransferStateName; since: number }> = new Map();

export interface TransfersPageProps {
  sessionId: string;
  transferPort: TransferPort;
  canDownload?: boolean;
  canUpload?: boolean;
  queueKind?: "download" | "upload";
  initialFilter?: TransferFilter;
  hubTasks?: TransferTask[];
  hubSnapshotReady?: boolean;
  hubOptimistic?: ReadonlyMap<string, { state: TransferStateName; since: number }>;
  onRetryPending?: (requestId: string) => void;
  onRemovePendingRows?: (tasks: TransferTask[]) => void;
  onOptimisticControl?: (changes: ReadonlyMap<string, TransferStateName>) => ControlSettlement | void;
  onHubReconcile?: (snapshot: { tasks: TransferTask[] }, settledIds?: string[]) => void;
  onQueueChange?: (kind: "download" | "upload") => void;
  onReselectUpload?: (task: TransferTask) => void;
  onReconcileUpload?: (id: string) => Promise<{ outcome: "confirmed" | "unknown" | "failed" }>;
  now?: () => Date;
  onSessionChanged: (error: TransferPortError, expectedSessionId: string) => void;
  onBackToFiles: () => void;
}

export function TransfersPage({
  sessionId,
  transferPort,
  canDownload = true,
  canUpload = false,
  queueKind = "download",
  initialFilter,
  hubTasks = EMPTY_HUB_TASKS,
  hubSnapshotReady = false,
  hubOptimistic = EMPTY_HUB_OPTIMISTIC,
  onRetryPending = () => undefined,
  onRemovePendingRows = () => undefined,
  onOptimisticControl = () => undefined,
  onHubReconcile = () => undefined,
  onQueueChange,
  onReselectUpload,
  onReconcileUpload,
  now = systemNow,
  onSessionChanged,
  onBackToFiles,
}: TransfersPageProps) {
  const upload = queueKind === "upload";
  const canRun = upload ? canUpload : canDownload;
  const uploadLabels = zhCN.uploads;
  // TOP-R4: the same name in the title button, the capsule and the row menu.
  const deleteLabel = upload ? uploadLabels.remove : zhCN.transfers.remove;
  const [notice, setNotice] = useState<PageNotice | null>(null);
  const [deleteSelection, setDeleteSelection] = useState<{ tasks: TransferTask[]; origin: HTMLElement | null } | null>(null);
  const [rowMenu, setRowMenu] = useState<{ task: TransferTask; anchor: HTMLElement; point?: { x: number; y: number } } | null>(null);
  const page = useRef<HTMLDivElement>(null);

  const {
    state, setSyncEpoch, mountedRef, portRef, onSessionChangedRef, updateTransfers, applySnapshot,
  } = useTransfersSubscription({
    sessionId, transferPort, queueKind, initialFilter, hubTasks, hubSnapshotReady, hubOptimistic, onSessionChanged, setNotice,
  });

  const {
    busyIds, runControl, executeDelete, handleReveal, reconcile,
  } = useTransferControls({
    sessionId, portRef, mountedRef, onSessionChangedRef, applySnapshot, updateTransfers, tasks: state.tasks, onOptimisticControl, onHubReconcile, setNotice, onReconcileUpload,
  });

  const requestDelete = (tasks: TransferTask[], origin: HTMLElement | null) => {
    const pending = tasks.filter((task) => task.pendingKind);
    const persistent = tasks.filter((task) => !task.pendingKind);
    if (pending.length > 0) onRemovePendingRows(pending);
    if (persistent.length > 0) setDeleteSelection({ tasks: persistent, origin });
  };

  useLayoutEffect(() => {
    page.current?.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
  }, []);

  const {
    visible, currentTasks, selectedTasks, pauseCandidates, resumeCandidates,
    retryCandidates, activeCount, completedCount,
  } = useVisibleTransfers({ state, queueKind, upload, busyIds });
  const deleteSelected = () => requestDelete(selectedTasks, document.activeElement as HTMLElement);
  const selectionActions: SelectionAction[][] = [[{
    id: "delete", icon: <Icon name="trash" />, label: deleteLabel, tone: "danger", onSelect: deleteSelected,
  }]];
  // CONS-R4: a right click on one of several selected rows acts on them all; every other row menu
  // (right click or the … button) holds the actions of its own row.
  const rowGroups = (task: TransferTask, origin: HTMLElement | null) => transferRowActions(task, { upload, canRun }, {
    onRetryPending,
    onControl: (id, action) => runControl([id], action),
    onReconcile: onReconcileUpload ? (id) => void reconcile(id) : undefined,
    onReselect: onReselectUpload,
    onReveal: handleReveal,
    onDelete: (target) => requestDelete([target], origin),
  });
  const rowMenuGroups = !rowMenu ? []
    : rowMenu.point && selectedTasks.length > 1 ? selectionActions : rowGroups(rowMenu.task, rowMenu.anchor);

  const windowed = useWindowedList(visible.length, 56);
  const { itemRefs, handleArrowNav, registerRef } = useTaskListNavigation(visible, windowed.scrollToIndex);

  const handleFilter = (filter: TransferFilter) => updateTransfers((prev) => setTransferFilter(prev, filter));
  const handleRetryLoad = () => {
    updateTransfers((prev) => beginTransfersReload(prev));
    setSyncEpoch((n) => n + 1);
  };

  const handleClearKey = useBlankClickClear(page, () => updateTransfers((prev) => ({ ...prev, selectedIds: [] })));
  const filterChips = (
    <FilterChips ariaLabel={zhCN.transfers.filterGroupLabel}>
      {(["active", "completed", ...(upload ? ["failed" as const] : [])] as const).map((filter) => (
        <FilterChip key={filter} selected={state.filter === filter} className="mp-press"
          onClick={() => handleFilter(filter)}>
          {filter === "failed" ? uploadLabels.failed : upload && filter === "active"
            ? uploadLabels.active : zhCN.transfers.filter[filter]}
        </FilterChip>
      ))}
    </FilterChips>
  );
  // TOP-R2b: selecting never removes a page-level button — 全选 / 全部暂停 / 全部继续
  // and the queue segmented control stay visible; the selection delete action and the
  // standard summary (no select-all toggle) are appended after them. Measured on the
  // worst case (upload queue, segmented control, 取消全选 selected) the full-label row
  // fits one line at 980, so no icon-only collapse is needed.
  const visibleIds = visible.map((task) => task.transferId);
  const selectIds = (ids: string[]) => updateTransfers((prev) => replaceTransferSelection(prev, ids));
  const pauseAll = () => runControl(pauseCandidates.map((task) => task.transferId), "pause");
  const resumeAll = () => runControl(resumeCandidates.map((task) => task.transferId), "resume");
  // A refresh reads a new snapshot and keeps the rows; only a failed page starts over with 正在读取.
  const refresh = () => (state.loadStatus === "error" ? handleRetryLoad() : setSyncEpoch((n) => n + 1));
  const pageMenu = usePagePanel({
    page, menuLabel: zhCN.transfers.blankMenuLabel,
    commands: [
      refreshCommand({ label: zhCN.files.refreshLabel, disabled: state.loadStatus === "loading", onSelect: refresh }),
      selectAllCommand({ ids: visibleIds, selectedIds: state.selectedIds, onChange: selectIds, label: zhCN.shell.components.selectAllLabel }),
      { id: "pause-all", icon: "pause", label: zhCN.transfers.pauseAll, disabled: pauseCandidates.length === 0, onSelect: pauseAll },
      canRun && { id: "resume-all", icon: "play", label: zhCN.transfers.resumeAll, disabled: resumeCandidates.length === 0, onSelect: resumeAll },
    ],
    selection: { count: selectedTasks.length, onDelete: deleteSelected },
  });
  const pageActions = (
    <SelectAllButton ids={visibleIds} selectedIds={state.selectedIds} label={zhCN.shell.components.selectAllLabel}
      onChange={selectIds} disabled={visible.length === 0} />
  );
  const pauseResumeActions = (
    <>
      <HeaderActionButton disabled={pauseCandidates.length === 0} onClick={pauseAll}>
        <Icon name="pause" size={14} />
        <span>{zhCN.transfers.pauseAll}</span>
      </HeaderActionButton>
      {canRun ? (
        <HeaderActionButton disabled={resumeCandidates.length === 0} onClick={resumeAll}>
          <Icon name="play" size={14} />
          <span>{zhCN.transfers.resumeAll}</span>
        </HeaderActionButton>
      ) : null}
    </>
  );
  const headerEnd = (
    <div className="mp-header-end">
      <div className="mp-header-actions" role="group" aria-label={zhCN.transfers.collectionAriaLabel}>
        {pageActions}
        {pauseResumeActions}
      </div>
      {selectedTasks.length > 0 ? (
        <div className="mp-header-actions">
          <HeaderActionButton tone="danger"
            onClick={deleteSelected}>
            <Icon name="trash" size={14} />
            <span>{deleteLabel}</span>
          </HeaderActionButton>
        </div>
      ) : null}
      {/* SEL-A01 (CONS-R1): the count and every bulk target read the one visible-intersected set. */}
      <SelectionSummary count={selectedTasks.length}
        text={zhCN.transfers.selectionCountText(selectedTasks.length)} clearLabel={zhCN.bubble.clearSelection}
        onClear={() => updateTransfers((prev) => ({ ...prev, selectedIds: [] }))} />
    </div>
  );
  // AUD-R07: one Set per render keeps row selection O(1) on thousand-item queues.
  const selectedIdSet = new Set(state.selectedIds);
  return (
    <div ref={page} className="mp-transfers-page mp-page">
      <PageHeader
        title={zhCN.transfers.title}
        meta={undefined}
        controls={canUpload && onQueueChange ? (
          <SegmentedControl className="mp-transfer-scope mp-lit" ariaLabel={zhCN.transfers.queueSwitchAriaLabel}
            value={queueKind} onChange={onQueueChange}
            options={[
              { value: "download", label: uploadLabels.downloadTab },
              { value: "upload", label: uploadLabels.title },
            ]} />
        ) : undefined}
        rightSlot={headerEnd}
        filters={<div className="mp-transfers-filter-row">
          {filterChips}
          <TransferTotalSpeed tasks={currentTasks} upload={upload} />
        </div>}
      />
      {/* CON-R-6 (CONS-R5): the selection bar is rendered AFTER the list in the DOM so
          Tab reaches its buttons at the end of the list instead of jumping back to the
          header/filter chips; it stays fixed-position visually. */}

      <div className="mp-page-canvas">
      {notice ? (notice.tone === "error" && notice.retry ? (
        <ErrorState
          variant="inline"
          title={notice.message}
          description={notice.message}
          retryLabel={zhCN.transfers.retry}
          onRetry={notice.retry}
        />
      ) : (
        <InlineNotice tone={notice.tone} message={notice.message} />
      )) : null}

      {state.loadStatus === "loading" ? (
        <LoadingState label={zhCN.transfers.loadingTitle} />
      ) : state.loadStatus === "error" ? (
        <ErrorState title={zhCN.transfers.loadErrorTitle}
          description={upload && state.error?.messageKey === "transfer.sync_failed"
            ? uploadLabels.syncFailed : resolveMessage(state.error?.messageKey ?? "ipc.failed")}
          retryLabel={zhCN.transfers.retryLoad}
          onRetry={handleRetryLoad} />
      ) : visible.length === 0 ? (
        upload ? (
          <EmptyState icon="doc" title={uploadLabels.empty} description={uploadLabels.emptyDescription}
            action={<Button variant="secondary" onClick={onBackToFiles}>{zhCN.transfers.backToFiles}</Button>} />
        ) : state.filter === "active" ? (
          <EmptyState icon="download" title={zhCN.transfers.emptyActiveTitle}
            description={zhCN.transfers.emptyActiveDesc}
            action={
              <Button variant="secondary" onClick={onBackToFiles}>{zhCN.transfers.backToFiles}</Button>
            } />
        ) : (
          <EmptyState icon="check" title={zhCN.transfers.emptyCompletedTitle}
            description={zhCN.transfers.emptyCompletedDesc} />
        )
      ) : (
        <div ref={windowed.ref} style={windowed.style} className="mp-task-list mp-glass-panel" role="listbox" aria-multiselectable="true"
          aria-label={zhCN.transfers.collectionAriaLabel}
          onKeyDown={(event) => {
            handleClearKey(event);
            if (event.key === "Home" || event.key === "End") {
              event.preventDefault();
              const target = event.key === "End" ? visible.at(-1) : visible[0];
              if (target) {
                const index = event.key === "End" ? visible.length - 1 : 0;
                const element = itemRefs.current.get(target.transferId);
                if (element) element.focus();
                else { windowed.scrollToIndex(index); requestAnimationFrame(() => itemRefs.current.get(target.transferId)?.focus()); }
              }
            }
          }}>
          {visible.slice(windowed.start, windowed.end).map((task) => (
            <TaskRow
              key={task.transferId}
              taskId={task.transferId}
              name={task.name}
              failureReason={task.state === "failed"
                ? resolveMessage(task.error?.messageKey ?? "transfer.source_failed")
                : task.error ? resolveMessage(task.error.messageKey) : undefined}
              category={task.category}
              metaText={`${formatBytes(task.totalBytes ?? task.transferredBytes)} · ${task.destinationLabel}`}
              state={task.state}
              selected={selectedIdSet.has(task.transferId)}
              selectItemLabel={zhCN.shell.components.selectItem}
              onSelect={(id, additive) => updateTransfers((prev) => selectTransferTask(prev, id, additive))}
              onContextMenu={(id, anchor, x, y) => {
                if (!selectedIdSet.has(id)) updateTransfers((prev) => selectTransferTask(prev, id, false));
                setRowMenu({ task, anchor, point: { x, y } });
              }}
              onArrowNav={handleArrowNav}
              itemRef={registerRef(task.transferId)}
              trailing={<TaskStatus task={task} now={now} />}
              actions={<TransferRowButtons task={task} actions={rowGroups(task, null)[0] ?? []}
                onMore={(anchor) => setRowMenu({ task, anchor })} />}
            />
          ))}
        </div>
      )}
      {/* CON-R-2 (CONS-R5): DriveMenu hands back restoreFocus; the page returns it to the
          anchor row — same contract as the files/trash pages. */}
      {rowMenu ? <DriveMenu className="mp-context-menu" label={zhCN.transfers.menuLabel} anchor={rowMenu.anchor}
        placement={rowMenu.point ? "bottom-start" : "bottom-end"} point={rowMenu.point}
        onClose={(restore) => { if (restore) rowMenu.anchor.focus({ preventScroll: true }); setRowMenu(null); }}>
        <SelectionActionMenuItems groups={rowMenuGroups} onSelect={(action) => { setRowMenu(null); action.onSelect(); }} />
      </DriveMenu> : null}
      {pageMenu}
      </div>
      <SelectionActionBar menuLabel={zhCN.shell.components.selectionMenuLabel} open={selectedTasks.length > 0} groups={selectionActions} />

      {upload && canRun && retryCandidates.length > 0 ? (
        <Button variant="primary" onClick={() => runControl(retryCandidates.map((task) => task.transferId), "retry")}>
          {uploadLabels.retryFailed}
        </Button>
      ) : null}
      <div className="mp-sr-only" aria-live="polite">
        {state.loadStatus === "ready" ? upload ? zhCN.transfers.liveSummaryUpload(activeCount, completedCount)
          : zhCN.transfers.liveSummary(activeCount, completedCount) : ""}
      </div>

      {deleteSelection ? (
        <TransferDeleteDialog
          tasks={deleteSelection.tasks}
          originElement={deleteSelection.origin}
          onExecute={(tasks, deleteLocalFiles) => executeDelete(tasks, deleteLocalFiles)}
          onClose={() => setDeleteSelection(null)}
        />
      ) : null}
    </div>
  );
}

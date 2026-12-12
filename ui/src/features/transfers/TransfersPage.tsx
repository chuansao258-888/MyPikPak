import { useLayoutEffect, useRef, useState } from "react";
import { FilterChips } from "../../components/FilterChips";
import { useWindowedList } from "../../components/useWindowedList";
import { Button, EmptyState, HeaderActionButton, Icon, IconButton, InlineNotice, PageHeader, SegmentedControl, SelectAllButton, SelectionActionBar, SelectionActionMenuItems, SelectionSummary, TaskRow, type SelectionAction } from "../../components";
import { useBlankClickClear } from "../../components/useBlankClickClear";
import { handleListShortcut } from "../../components/listShortcuts";
import { DriveMenu } from "../../components/DriveMenu";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { formatBytes } from "./state/format";
import { TransferDeleteDialog } from "./dialogs/TransferDeleteDialog";
import { TaskStatus } from "./components/TaskStatus";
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
import { isActiveState } from "./state/types";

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
  const [rowMenu, setRowMenu] = useState<{ task: TransferTask; anchor: HTMLElement; position: { left: number; top: number } } | null>(null);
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
  const [contextMenu, setContextMenu] = useState<{ task: TransferTask; anchor: HTMLElement; position: { left: number; top: number } } | null>(null);
  const selectionActions: SelectionAction[][] = [[{
    id: "delete", icon: <Icon name="trash" />, label: deleteLabel,
    tone: "danger", onSelect: () => requestDelete(selectedTasks, document.activeElement as HTMLElement),
  }]];

  const windowed = useWindowedList(visible.length, 56);
  const { itemRefs, handleArrowNav, registerRef } = useTaskListNavigation(visible, windowed.scrollToIndex);

  const handleFilter = (filter: TransferFilter) => updateTransfers((prev) => setTransferFilter(prev, filter));
  const handleRetryLoad = () => {
    updateTransfers((prev) => beginTransfersReload(prev));
    setSyncEpoch((n) => n + 1);
  };

  const rowActions = (task: TransferTask) => {
    if (task.pendingKind) {
      return <>
        {task.pendingKind !== "preparing" ? (
          <button type="button" className="mp-task-btn mp-task-btn--primary"
            onClick={() => task.pendingRequestId && onRetryPending(task.pendingRequestId)}>
            <Icon name="retry" size={14} /><span>{zhCN.transfers.retry}</span>
          </button>
        ) : null}
        <IconButton size="sm" className="mp-task-icon-action"
          label={`${zhCN.files.more} ${task.name}`}
          onClick={(event) => {
            const rect = event.currentTarget.getBoundingClientRect();
            setRowMenu({ task, anchor: event.currentTarget, position: { left: Math.max(8, rect.right - 214), top: Math.min(window.innerHeight - 60, rect.bottom + 6) } });
          }}><Icon name="ellipsis" size={16} /></IconButton>
      </>;
    }
    return (
      <>
        {isActiveState(task.state) ? (
          <IconButton size="sm" label={`${zhCN.transfers.pause} ${task.name}`} className="mp-task-icon-action"
            disabled={task.state === "pausing"}
            onClick={() => runControl([task.transferId], "pause")}>
            <Icon name="pause" size={16} />
          </IconButton>
        ) : null}
        {task.state === "paused" && canRun && !(upload && task.error?.code === "source_unreadable") ? (
          <button type="button" className="mp-task-btn mp-task-btn--primary"
            onClick={() => runControl([task.transferId], "resume")}>
            <Icon name="play" size={14} />
            <span>{zhCN.transfers.resume}</span>
          </button>
        ) : null}
        {task.state === "failed" && canRun && (!upload || task.error?.retry === "manual") ? (
          <button type="button" className="mp-task-btn mp-task-btn--primary"
            onClick={() => runControl([task.transferId], "retry")}>
            <Icon name="retry" size={14} />
            <span>{zhCN.transfers.retry}</span>
          </button>
        ) : null}
        {upload && onReconcileUpload && task.error?.code === "outcome_unknown" ? (
          <IconButton size="sm" className="mp-task-icon-action"
            label={`${uploadLabels.reconcile} ${task.name}`} onClick={() => reconcile(task.transferId)}>
            <Icon name="refresh" size={14} />
          </IconButton>
        ) : null}
        {upload && onReselectUpload && (task.error?.code === "source_changed"
          || (task.state === "paused" && task.error?.code === "source_unreadable")) ? (
          <button type="button" className="mp-task-btn mp-task-btn--primary"
            onClick={() => onReselectUpload(task)}>{uploadLabels.reselect}</button>
        ) : null}
        {!upload && task.state === "completed" ? (
          <button type="button" className="mp-task-btn mp-task-btn--primary"
            onClick={() => handleReveal(task)}>
            <Icon name="folder-open" size={14} />
            <span>{zhCN.transfers.reveal}</span>
          </button>
        ) : null}
        <IconButton size="sm" className="mp-task-icon-action"
          label={`${zhCN.files.more} ${task.name}`}
          onClick={(event) => {
            const rect = event.currentTarget.getBoundingClientRect();
            setRowMenu({ task, anchor: event.currentTarget, position: { left: Math.max(8, rect.right - 214), top: Math.min(window.innerHeight - 60, rect.bottom + 6) } });
          }}><Icon name="ellipsis" size={16} /></IconButton>
      </>
    );
  };

  const handleClearKey = useBlankClickClear(page, () => updateTransfers((prev) => ({ ...prev, selectedIds: [] })));
  const filterChips = (
    <FilterChips ariaLabel={zhCN.transfers.filterGroupLabel}>
      {(["active", "completed", ...(upload ? ["failed" as const] : [])] as const).map((filter) => (
        <button type="button" key={filter} className="mp-filter-chip mp-press"
          aria-pressed={state.filter === filter} onClick={() => handleFilter(filter)}>
          {filter === "failed" ? uploadLabels.failed : upload && filter === "active"
            ? uploadLabels.active : zhCN.transfers.filter[filter]}
        </button>
      ))}
    </FilterChips>
  );
  // TOP-R2b: selecting never removes a page-level button — 全选 / 全部暂停 / 全部继续
  // and the queue segmented control stay visible; the selection delete action and the
  // standard summary (no select-all toggle) are appended after them. Measured on the
  // worst case (upload queue, segmented control, 取消全选 selected) the full-label row
  // fits one line at 980, so no icon-only collapse is needed.
  const pageActions = (
    <SelectAllButton ids={visible.map((task) => task.transferId)} selectedIds={state.selectedIds}
      onChange={(ids) => updateTransfers((prev) => replaceTransferSelection(prev, ids))}
      disabled={visible.length === 0} />
  );
  const pauseResumeActions = (
    <>
      <HeaderActionButton disabled={pauseCandidates.length === 0}
        onClick={() => runControl(pauseCandidates.map((task) => task.transferId), "pause")}>
        <Icon name="pause" size={14} />
        <span>{zhCN.transfers.pauseAll}</span>
      </HeaderActionButton>
      {canRun ? (
        <HeaderActionButton disabled={resumeCandidates.length === 0}
          onClick={() => runControl(resumeCandidates.map((task) => task.transferId), "resume")}>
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
            onClick={() => requestDelete(selectedTasks, document.activeElement as HTMLElement)}>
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
          <SegmentedControl className="mp-transfer-scope mp-lit" ariaLabel="传输队列"
            value={queueKind} onChange={onQueueChange}
            options={[
              { value: "download", label: uploadLabels.downloadTab },
              { value: "upload", label: uploadLabels.title },
            ]} />
        ) : undefined}
        rightSlot={headerEnd}
      />
      {/* CON-R-6 (CONS-R5): the selection bar is rendered AFTER the list in the DOM so
          Tab reaches its buttons at the end of the list instead of jumping back to the
          header/filter chips; it stays fixed-position visually. */}

      <div className="mp-page-canvas">
      <div className="mp-transfers-filter-row">
        {filterChips}
        <TransferTotalSpeed tasks={currentTasks} upload={upload} />
      </div>

      {notice ? (
        <InlineNotice tone={notice.tone} message={notice.message}
          action={notice.retry ? (
            <Button variant="secondary" size="sm" onClick={notice.retry}>{zhCN.transfers.retry}</Button>
          ) : undefined} />
      ) : null}

      {state.loadStatus === "loading" ? (
        <EmptyState icon="clock" title={zhCN.transfers.loadingTitle} description={zhCN.transfers.loadingDesc} />
      ) : state.loadStatus === "error" ? (
        <EmptyState icon="alert" title={zhCN.transfers.loadErrorTitle}
          description={resolveMessage(state.error?.messageKey ?? "ipc.failed")}
          action={state.error?.retry === "manual" ? (
            <Button variant="primary" onClick={handleRetryLoad}>
              <Icon name="retry" size={16} />
              <span>{zhCN.transfers.retryLoad}</span>
            </Button>
          ) : undefined} />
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
            // CONS-R5: Ctrl/Cmd+A selects the same ids as the 全选 button; Delete runs the
            // page's primary removal — the same requestDelete the bottom bar uses (CONS-R6).
            // Transfers has no rename capability, so F2 is intentionally not wired.
            if (handleListShortcut(event, {
              onSelectAll: () => updateTransfers((prev) => replaceTransferSelection(prev, visible.map((task) => task.transferId))),
              onDelete: () => requestDelete(selectedTasks, document.activeElement as HTMLElement),
            })) return;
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
              onSelect={(id, additive) => updateTransfers((prev) => selectTransferTask(prev, id, additive))}
              onContextMenu={(id, anchor, x, y) => {
                if (!selectedIdSet.has(id)) updateTransfers((prev) => selectTransferTask(prev, id, false));
                setContextMenu({ task, anchor, position: { left: Math.max(8, Math.min(x, window.innerWidth - 223)), top: Math.max(0, Math.min(y, window.innerHeight - 100)) } });
              }}
              onArrowNav={handleArrowNav}
              itemRef={registerRef(task.transferId)}
              trailing={<TaskStatus task={task} now={now} />}
              actions={rowActions(task)}
            />
          ))}
        </div>
      )}
      {/* CON-R-2 (CONS-R5): DriveMenu hands back restoreFocus; the page returns it to the
          anchor row — same contract as the files/trash pages. */}
      {rowMenu ? <DriveMenu className="mp-context-menu" label="传输操作" anchor={rowMenu.anchor}
        position={rowMenu.position} onClose={(restore) => { if (restore) rowMenu.anchor.focus({ preventScroll: true }); setRowMenu(null); }}>
        <button type="button" role="menuitem" onClick={() => {
          requestDelete([rowMenu.task], rowMenu.anchor);
          setRowMenu(null);
        }}>{upload ? uploadLabels.remove : zhCN.transfers.remove}</button>
      </DriveMenu> : null}
      {contextMenu ? <DriveMenu className="mp-context-menu" label="传输操作" anchor={contextMenu.anchor}
        position={contextMenu.position} onClose={(restore) => { if (restore) contextMenu.anchor.focus({ preventScroll: true }); setContextMenu(null); }}>
        <SelectionActionMenuItems groups={selectionActions} onSelect={(action) => { setContextMenu(null); action.onSelect(); }} />
      </DriveMenu> : null}
      </div>
      <SelectionActionBar open={selectedTasks.length > 0} groups={selectionActions} />

      {upload && canRun && retryCandidates.length > 0 ? (
        <Button variant="primary" onClick={() => runControl(retryCandidates.map((task) => task.transferId), "retry")}>
          {uploadLabels.retryFailed}
        </Button>
      ) : null}
      <div className="mp-sr-only" aria-live="polite">
        {state.loadStatus === "ready" ? upload ? `${activeCount} 项未完成上传，${completedCount} 项已完成`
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

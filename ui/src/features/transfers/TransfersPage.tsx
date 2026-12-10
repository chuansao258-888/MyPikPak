import { useLayoutEffect, useRef, useState } from "react";
import { FilterChips } from "../../components/FilterChips";
import { useWindowedList } from "../../components/useWindowedList";
import { Button, EmptyState, Icon, IconButton, InlineNotice, PageHeader, SegmentedControl, SelectionActionBar, SelectionActionMenuItems, SelectionSummary, TaskRow, type SelectionAction } from "../../components";
import { useBlankClickClear } from "../../components/useBlankClickClear";
import { DriveMenu } from "../../components/DriveMenu";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { formatBytes } from "./state/format";
import { TransferDeleteDialog } from "./dialogs/TransferDeleteDialog";
import { TaskStatus } from "./components/TaskStatus";
import { useTransferControls } from "./hooks/useTransferControls";
import { useTaskListNavigation } from "./hooks/useTaskListNavigation";
import { useTransfersSubscription } from "./hooks/useTransfersSubscription";
import { useVisibleTransfers } from "./hooks/useVisibleTransfers";
import {
  beginTransfersReload,
  selectTransferTask,
  setTransferFilter,
  toggleSelectAllVisible,
} from "./state/reducer";
import type {
  PageNotice,
  TransferFilter,
  TransferPort,
  TransferPortError,
  TransferTask,
} from "./state/types";
import { isActiveState } from "./state/types";

const systemNow = () => new Date();

export interface TransfersPageProps {
  sessionId: string;
  transferPort: TransferPort;
  canDownload?: boolean;
  canUpload?: boolean;
  queueKind?: "download" | "upload";
  initialFilter?: TransferFilter;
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
  const [notice, setNotice] = useState<PageNotice | null>(null);
  const [deleteSelection, setDeleteSelection] = useState<{ tasks: TransferTask[]; origin: HTMLElement | null } | null>(null);
  const [rowMenu, setRowMenu] = useState<{ task: TransferTask; anchor: HTMLElement; position: { left: number; top: number } } | null>(null);
  const page = useRef<HTMLDivElement>(null);

  const {
    state, setSyncEpoch, mountedRef, portRef, onSessionChangedRef, updateTransfers, applySnapshot,
  } = useTransfersSubscription({
    sessionId, transferPort, queueKind, initialFilter, onSessionChanged, setNotice,
  });

  const { busyIds, runControl, handleReveal, reconcile } = useTransferControls({
    sessionId, portRef, mountedRef, onSessionChangedRef, applySnapshot, setNotice, onReconcileUpload,
  });

  useLayoutEffect(() => {
    page.current?.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
  }, []);

  const {
    visible, selectedTasks, allVisibleSelected, pauseCandidates, resumeCandidates,
    retryCandidates, activeCount, completedCount,
  } = useVisibleTransfers({ state, queueKind, upload, busyIds });
  const [contextMenu, setContextMenu] = useState<{ task: TransferTask; anchor: HTMLElement; position: { left: number; top: number } } | null>(null);
  const selectionActions: SelectionAction[][] = [[{
    id: "delete", icon: <Icon name="trash" />, label: upload ? uploadLabels.remove : zhCN.transfers.deleteSelected,
    tone: "danger", onSelect: () => setDeleteSelection({ tasks: selectedTasks, origin: document.activeElement as HTMLElement }),
  }]];

  const windowed = useWindowedList(visible.length, 56);
  const { itemRefs, handleArrowNav, registerRef } = useTaskListNavigation(visible, windowed.scrollToIndex);

  const handleFilter = (filter: TransferFilter) => updateTransfers((prev) => setTransferFilter(prev, filter));
  const handleRetryLoad = () => {
    updateTransfers((prev) => beginTransfersReload(prev));
    setSyncEpoch((n) => n + 1);
  };

  const rowActions = (task: TransferTask) => {
    const busy = busyIds.includes(task.transferId);
    return (
      <>
        {isActiveState(task.state) ? (
          <IconButton size="sm" label={`${zhCN.transfers.pause} ${task.name}`} className="mp-task-icon-action"
            disabled={task.state === "pausing" || busy}
            onClick={() => runControl([task.transferId], "pause")}>
            <Icon name="pause" size={16} />
          </IconButton>
        ) : null}
        {task.state === "paused" && canRun && !(upload && task.error?.code === "source_unreadable") ? (
          <button type="button" className="mp-task-btn mp-task-btn--primary"
            disabled={busy}
            onClick={() => runControl([task.transferId], "resume")}>
            <Icon name="play" size={14} />
            <span>{zhCN.transfers.resume}</span>
          </button>
        ) : null}
        {task.state === "failed" && canRun && (!upload || task.error?.retry === "manual") ? (
          <button type="button" className="mp-task-btn mp-task-btn--primary" disabled={busy}
            onClick={() => runControl([task.transferId], "retry")}>
            <Icon name="retry" size={14} />
            <span>{zhCN.transfers.retry}</span>
          </button>
        ) : null}
        {upload && onReconcileUpload && task.error?.code === "outcome_unknown" ? (
          <IconButton size="sm" className="mp-task-icon-action" disabled={busy}
            label={`${uploadLabels.reconcile} ${task.name}`} onClick={() => reconcile(task.transferId)}>
            <Icon name="refresh" size={14} />
          </IconButton>
        ) : null}
        {upload && onReselectUpload && (task.error?.code === "source_changed"
          || (task.state === "paused" && task.error?.code === "source_unreadable")) ? (
          <button type="button" className="mp-task-btn mp-task-btn--primary" disabled={busy}
            onClick={() => onReselectUpload(task)}>{uploadLabels.reselect}</button>
        ) : null}
        {!upload && task.state === "completed" ? (
          <button type="button" className="mp-task-btn mp-task-btn--primary"
            onClick={() => handleReveal(task)}>
            <Icon name="folder-open" size={14} />
            <span>{zhCN.transfers.reveal}</span>
          </button>
        ) : null}
        <IconButton size="sm" className="mp-task-icon-action" disabled={busy}
          label={`${zhCN.files.more} ${task.name}`}
          onClick={(event) => {
            const rect = event.currentTarget.getBoundingClientRect();
            setRowMenu({ task, anchor: event.currentTarget, position: { left: Math.max(8, rect.right - 214), top: Math.min(window.innerHeight - 60, rect.bottom + 6) } });
          }}><Icon name="ellipsis" size={16} /></IconButton>
      </>
    );
  };

  const handleClearKey = useBlankClickClear(page, () => updateTransfers((prev) => ({ ...prev, selectedIds: [] })));
  const selectionSummary = state.selectedIds.length > 0 ? (
    <SelectionSummary count={state.selectedIds.length}
      text={zhCN.transfers.selectionCountText(state.selectedIds.length)} clearLabel={zhCN.bubble.clearSelection}
      onClear={() => updateTransfers((prev) => ({ ...prev, selectedIds: [] }))}
      selectAll={{
        checked: allVisibleSelected,
        label: zhCN.transfers.toggleAllSelectionLabel(allVisibleSelected),
        onToggle: () => updateTransfers((prev) => toggleSelectAllVisible(prev)),
        disabled: visible.length === 0,
      }} />
  ) : null;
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
  const headerActions = (
    <div className="mp-transfers-actions" role="group" aria-label={zhCN.transfers.collectionAriaLabel}>
      <Button variant="secondary" size="sm" disabled={visible.length === 0}
        onClick={() => updateTransfers((prev) => toggleSelectAllVisible(prev))}>
        {zhCN.transfers.toggleAllSelectionLabel(allVisibleSelected)}
      </Button>
      <Button variant="secondary" size="sm" disabled={pauseCandidates.length === 0}
        onClick={() => runControl(pauseCandidates.map((task) => task.transferId), "pause")}>
        <Icon name="pause" size={14} />
        <span>{zhCN.transfers.pauseAll}</span>
      </Button>
      {canRun ? (
        <Button variant="secondary" size="sm" disabled={resumeCandidates.length === 0}
          onClick={() => runControl(resumeCandidates.map((task) => task.transferId), "resume")}>
          <Icon name="play" size={14} />
          <span>{zhCN.transfers.resumeAll}</span>
        </Button>
      ) : null}
    </div>
  );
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
        rightSlot={state.selectedIds.length > 0 ? undefined : headerActions}
      />
      <SelectionActionBar open={state.selectedIds.length > 0} groups={selectionActions} />

      <div className="mp-page-canvas">
      <div className="mp-transfers-filter-row">{filterChips}{selectionSummary}</div>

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
              selected={state.selectedIds.includes(task.transferId)}
              onSelect={(id, additive) => updateTransfers((prev) => selectTransferTask(prev, id, additive))}
              onContextMenu={(id, anchor, x, y) => {
                if (!state.selectedIds.includes(id)) updateTransfers((prev) => selectTransferTask(prev, id, false));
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
      {rowMenu ? <DriveMenu className="mp-context-menu" label="传输操作" anchor={rowMenu.anchor}
        position={rowMenu.position} onClose={() => setRowMenu(null)}>
        <button type="button" role="menuitem" onClick={() => {
          setDeleteSelection({ tasks: [rowMenu.task], origin: rowMenu.anchor });
          setRowMenu(null);
        }}>{upload ? uploadLabels.remove : zhCN.transfers.remove}</button>
      </DriveMenu> : null}
      {contextMenu ? <DriveMenu className="mp-context-menu" label="传输操作" anchor={contextMenu.anchor}
        position={contextMenu.position} onClose={() => setContextMenu(null)}>
        <SelectionActionMenuItems groups={selectionActions} onSelect={(action) => { setContextMenu(null); action.onSelect(); }} />
      </DriveMenu> : null}
      </div>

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
          sessionId={sessionId}
          transferPort={transferPort}
          originElement={deleteSelection.origin}
          onClose={() => setDeleteSelection(null)}
          onSnapshot={(snapshot) => applySnapshot(snapshot)}
          onNotice={(tone, message) => setNotice({ tone, message })}
          onSessionChanged={(error, expectedSessionId) => onSessionChangedRef.current(error, expectedSessionId)}
        />
      ) : null}
    </div>
  );
}

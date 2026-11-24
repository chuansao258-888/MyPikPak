import { useLayoutEffect, useRef, useState } from "react";
import { FilterChips } from "../../components/FilterChips";
import { Button, EmptyState, Icon, InlineNotice, TaskRow } from "../../components";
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

  const { itemRefs, handleArrowNav, registerRef } = useTaskListNavigation(visible);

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
          <button type="button" className="mp-task-btn"
            disabled={task.state === "pausing" || busy}
            aria-label={`${zhCN.transfers.pause} ${task.name}`}
            onClick={() => runControl([task.transferId], "pause")}>
            <Icon name="pause" size={14} />
            <span>{zhCN.transfers.pause}</span>
          </button>
        ) : null}
        {task.state === "paused" && canRun && !(upload && task.error?.code === "source_unreadable") ? (
          <button type="button" className="mp-task-btn" disabled={busy}
            aria-label={`${zhCN.transfers.resume} ${task.name}`}
            onClick={() => runControl([task.transferId], "resume")}>
            <Icon name="play" size={14} />
            <span>{zhCN.transfers.resume}</span>
          </button>
        ) : null}
        {task.state === "failed" && canRun && (!upload || task.error?.retry === "manual") ? (
          <button type="button" className="mp-task-btn" disabled={busy}
            aria-label={`${zhCN.transfers.retry} ${task.name}`}
            onClick={() => runControl([task.transferId], "retry")}>
            <Icon name="retry" size={14} />
            <span>{zhCN.transfers.retry}</span>
          </button>
        ) : null}
        {upload && onReconcileUpload && task.error?.code === "outcome_unknown" ? (
          <button type="button" className="mp-task-btn" disabled={busy}
            aria-label={`${uploadLabels.reconcile} ${task.name}`} onClick={() => reconcile(task.transferId)}>
            <Icon name="refresh" size={14} /><span>{uploadLabels.reconcile}</span>
          </button>
        ) : null}
        {upload && onReselectUpload && (task.error?.code === "source_changed"
          || (task.state === "paused" && task.error?.code === "source_unreadable")) ? (
          <button type="button" className="mp-task-btn" disabled={busy}
            aria-label={`${uploadLabels.reselect} ${task.name}`} onClick={() => onReselectUpload(task)}>
            <span>{uploadLabels.reselect}</span>
          </button>
        ) : null}
        {!upload && task.state === "completed" ? (
          <button type="button" className="mp-task-btn mp-task-btn--reveal"
            aria-label={`${zhCN.transfers.reveal} ${task.name}`}
            onClick={() => handleReveal(task)}>
            <Icon name="folder-open" size={14} />
            <span>{zhCN.transfers.reveal}</span>
          </button>
        ) : null}
        <button type="button" className="mp-task-btn mp-task-btn--danger" disabled={busy}
          aria-label={`${upload ? uploadLabels.remove : zhCN.transfers.remove} ${task.name}`}
          onClick={(event) => setDeleteSelection({ tasks: [task], origin: event.currentTarget })}>
          <Icon name="trash" size={14} />
          <span>{upload ? uploadLabels.remove : zhCN.transfers.remove}</span>
        </button>
      </>
    );
  };

  return (
    <div ref={page} className="mp-transfers-page">
      <div className="mp-content-header">
        <div className="mp-content-title-row">
          <div className="mp-content-title-group">
            <h1 className="mp-page-title" tabIndex={-1}>{upload ? uploadLabels.queueTitle : zhCN.transfers.title}</h1>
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
              {selectedTasks.length > 0 ? (
                <Button variant="secondary" size="sm" className="mp-btn--danger-tint"
                  onClick={(event) => setDeleteSelection({ tasks: selectedTasks, origin: event.currentTarget })}>
                  <Icon name="trash" size={14} />
                  <span>{upload ? uploadLabels.remove : zhCN.transfers.deleteSelected}</span>
                </Button>
              ) : null}
            </div>
          </div>
          {state.selectedIds.length > 0 ? (
            <div className="mp-selection-header">
              <span>{zhCN.transfers.selectionCountText(state.selectedIds.length)}</span>
              <button type="button" className="mp-selection-toggle mp-press"
                aria-label={zhCN.transfers.toggleAllSelectionLabel(allVisibleSelected)}
                title={zhCN.transfers.toggleAllSelectionLabel(allVisibleSelected)}
                onClick={() => updateTransfers((prev) => toggleSelectAllVisible(prev))}>
                <Icon name="minus-circle" size={20} />
              </button>
            </div>
          ) : null}
        </div>
        <div className="mp-breadcrumb-row">{upload ? uploadLabels.queuePath : zhCN.transfers.subtitle}</div>
      </div>

      {canUpload && onQueueChange ? (
        <FilterChips ariaLabel="传输队列" className="mp-queue-tabs">
          {(["download", "upload"] as const).map((kind) => (
            <button type="button" key={kind} className="mp-filter-chip mp-press"
              aria-pressed={queueKind === kind} onClick={() => onQueueChange(kind)}>
              {kind === "upload" ? uploadLabels.title : uploadLabels.downloadTab}
            </button>
          ))}
        </FilterChips>
      ) : null}
      <FilterChips ariaLabel={zhCN.transfers.filterGroupLabel}>
        {(["active", "completed", ...(upload ? ["failed" as const] : [])] as const).map((filter) => (
          <button type="button" key={filter} className="mp-filter-chip mp-press"
            aria-pressed={state.filter === filter} onClick={() => handleFilter(filter)}>
            {filter === "failed" ? uploadLabels.failed : upload && filter === "active"
              ? uploadLabels.active : zhCN.transfers.filter[filter]}
          </button>
        ))}
      </FilterChips>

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
        <div className="mp-task-list mp-glass-panel" role="listbox" aria-multiselectable="true"
          aria-label={zhCN.transfers.collectionAriaLabel}
          onKeyDown={(event) => {
            if (event.key === "Home" || event.key === "End") {
              event.preventDefault();
              const target = event.key === "End" ? visible.at(-1) : visible[0];
              if (target) itemRefs.current.get(target.transferId)?.focus();
            }
          }}>
          {visible.map((task) => (
            <TaskRow
              key={task.transferId}
              taskId={task.transferId}
              name={task.name}
              category={task.category}
              metaText={`${formatBytes(task.totalBytes ?? task.transferredBytes)} · ${task.destinationLabel}`}
              state={task.state}
              selected={state.selectedIds.includes(task.transferId)}
              onSelect={(id, additive) => updateTransfers((prev) => selectTransferTask(prev, id, additive))}
              onArrowNav={handleArrowNav}
              itemRef={registerRef(task.transferId)}
              trailing={<TaskStatus task={task} now={now} />}
              actions={rowActions(task)}
            />
          ))}
        </div>
      )}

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

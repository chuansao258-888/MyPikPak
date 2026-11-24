import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { FilterChips } from "../../components/FilterChips";
import { Button, EmptyState, Icon, InlineNotice, ProgressBar, TaskRow } from "../../components";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { formatBytes, formatCompletedAt } from "./format";
import { TransferDeleteDialog } from "./TransferDeleteDialog";
import {
  applyTransferEvent,
  applyTransferSnapshot,
  beginTransfersReload,
  createInitialTransfersState,
  parseTransferEvent,
  parseTransferPortError,
  parseTransferSnapshot,
  selectTransferTask,
  setTransferFilter,
  settleTransfersFailure,
  toggleSelectAllVisible,
  visibleTransferTasks,
} from "./reducer";
import type {
  TransferControlAction,
  TransferFilter,
  TransferPort,
  TransferPortError,
  TransferTask,
  TransfersState,
} from "./types";
import { isActiveState } from "./types";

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

interface PageNotice {
  tone: "info" | "error";
  message: string;
  retry?: () => void;
}

function TaskStatus({ task, now }: { task: TransferTask; now: () => Date }) {
  const prevState = useRef(task.state);
  const [fadeOut, setFadeOut] = useState(false);
  useEffect(() => {
    const prev = prevState.current;
    prevState.current = task.state;
    if (task.state === "completed" && isActiveState(prev)) {
      setFadeOut(true);
      const timer = setTimeout(() => setFadeOut(false), 200);
      return () => clearTimeout(timer);
    }
  }, [task.state]);

  if (task.state === "completed") {
    return (
      <span className="mp-task-status">
        <span className="mp-task-status-text">
          <Icon name="check" size={14} className="mp-task-check" />
          {zhCN.transfers.completedAt(formatCompletedAt(task.completedAt, now()))}
        </span>
        {fadeOut ? <ProgressBar value={1} className="mp-progress--exit" /> : null}
      </span>
    );
  }
  if (task.state === "failed") {
    return (
      <span className="mp-task-status">
        <span className="mp-task-status-text mp-task-status-text--error">
          {resolveMessage(task.error?.messageKey ?? "transfer.source_failed")}
        </span>
      </span>
    );
  }
  const fraction =
    task.totalBytes !== null && task.totalBytes > 0
      ? Math.min(1, task.transferredBytes / task.totalBytes)
      : null;
  const percent = fraction === null ? null : Math.floor(fraction * 100);
  const stateLabel = task.queueKind === "upload" && task.state === "running"
    ? zhCN.uploads.running : zhCN.transfers.state[task.state];
  return (
    <span className="mp-task-status">
      <span className="mp-task-status-text">
        {stateLabel}
        {percent !== null && task.state !== "queued" ? ` ${percent}%` : ""}
      </span>
      {task.state === "paused" && task.error ? (
        <span className="mp-task-status-text">{resolveMessage(task.error.messageKey)}</span>
      ) : null}
      <ProgressBar
        value={task.state === "queued" ? null : fraction}
        label={`${task.name} ${stateLabel}`}
      />
    </span>
  );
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
  const [state, setState] = useState<TransfersState>(() => ({
    ...createInitialTransfersState(sessionId),
    queueKind,
    ...(initialFilter ? { filter: initialFilter } : {}),
  }));
  const [notice, setNotice] = useState<PageNotice | null>(null);
  const [deleteSelection, setDeleteSelection] = useState<{ tasks: TransferTask[]; origin: HTMLElement | null } | null>(null);
  const [busyIds, setBusyIds] = useState<string[]>([]);
  const controlInFlight = useRef(new Set<string>());
  const [syncEpoch, setSyncEpoch] = useState(0);
  const upload = queueKind === "upload";
  const canRun = upload ? canUpload : canDownload;
  const uploadLabels = zhCN.uploads;
  const page = useRef<HTMLDivElement>(null);
  const itemRefs = useRef<Map<string, HTMLElement>>(new Map());
  const mountedRef = useRef(true);
  const portRef = useRef(transferPort);
  portRef.current = transferPort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  const updateTransfers = useCallback((updater: (prev: TransfersState) => TransfersState) => {
    setState((prev) => updater(prev));
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const applySnapshot = useCallback((raw: unknown) => {
    const parsed = parseTransferSnapshot(raw);
    if (!parsed) {
      setNotice({ tone: "error", message: resolveMessage("transfer.invalid_response") });
      return;
    }
    if (parsed.sessionId !== sessionId) return;
    updateTransfers((prev) => applyTransferSnapshot(prev, parsed));
  }, [sessionId, updateTransfers]);

  useEffect(() => {
    let disposed = false;
    const report = (error: unknown) => {
      if (disposed) return;
      const parsed = parseTransferPortError(error);
      if (parsed.code === "session_changed") {
        onSessionChangedRef.current(parsed, sessionId);
        return;
      }
      updateTransfers((prev) => settleTransfersFailure(prev, parsed));
    };
    const unsubscribe = portRef.current.subscribe({
      expectedSessionId: sessionId,
      onError: report,
      onEvent: (raw) => {
        if (disposed) return;
        const event = parseTransferEvent(raw);
        if (!event) {
          report({ code: "transfer_invalid_response", messageKey: "transfer.invalid_response", retry: "manual" });
          return;
        }
        if (event.sessionId !== sessionId) return;
        if (event.kind === "resync_required") {
          void portRef.current.getSnapshot({ expectedSessionId: sessionId }).then(
            (result) => { if (!disposed) applySnapshot(result); },
            report,
          );
          return;
        }
        updateTransfers((prev) => applyTransferEvent(prev, event).state);
      },
    });
    return () => {
      disposed = true;
      unsubscribe();
    };
  }, [sessionId, syncEpoch, applySnapshot, updateTransfers]);

  useLayoutEffect(() => {
    page.current?.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
  }, []);

  const runControl = useCallback((requestedIds: string[], action: TransferControlAction) => {
    const pending = controlInFlight.current;
    const transferIds = requestedIds.filter((id) => !pending.has(id));
    if (transferIds.length === 0) return;
    for (const id of transferIds) pending.add(id);
    setBusyIds([...pending]);
    const release = () => {
      for (const id of transferIds) pending.delete(id);
      setBusyIds([...pending]);
    };
    void portRef.current.controlTask({ transferIds, action, expectedSessionId: sessionId }).then(
      (result) => {
        if (!mountedRef.current) return;
        release();
        applySnapshot(result.snapshot);
        if (result.skippedCount > 0) {
          setNotice({ tone: "info", message: zhCN.transfers.skippedCount(result.skippedCount) });
        }
      },
      (error) => {
        if (!mountedRef.current) return;
        release();
        const parsed = parseTransferPortError(error);
        if (parsed.code === "session_changed") {
          onSessionChangedRef.current(parsed, sessionId);
          return;
        }
        setNotice({
          tone: "error",
          message: resolveMessage(parsed.messageKey),
          retry: parsed.retry === "manual" ? () => runControl(transferIds, action) : undefined,
        });
      },
    );
  }, [sessionId, applySnapshot]);

  const handleReveal = (task: TransferTask) => {
    void portRef.current.reveal({ transferId: task.transferId, expectedSessionId: sessionId }).then(
      (result) => {
        if (!mountedRef.current) return;
        if (result.status === "missing_or_replaced") {
          setNotice({ tone: "error", message: zhCN.transfers.revealMissing(result.targetName) });
        } else {
          setNotice(null);
        }
      },
      (error) => {
        if (!mountedRef.current) return;
        const parsed = parseTransferPortError(error);
        if (parsed.code === "session_changed") {
          onSessionChangedRef.current(parsed, sessionId);
          return;
        }
        if (parsed.code === "transfer_not_found") {
          void portRef.current.getSnapshot({ expectedSessionId: sessionId }).then(
            (raw) => { if (mountedRef.current) applySnapshot(raw); },
            () => undefined,
          );
        }
        setNotice({ tone: "error", message: resolveMessage(parsed.messageKey) });
      },
    );
  };

  const visible = visibleTransferTasks(state);
  const currentTasks = state.tasks.filter((task) => (task.queueKind ?? "download") === queueKind);
  const selectedTasks = currentTasks.filter((task) => state.selectedIds.includes(task.transferId));
  const allVisibleSelected = visible.length > 0 && visible.every((task) => state.selectedIds.includes(task.transferId));
  const pauseCandidates = currentTasks.filter((task) =>
    (task.state === "queued" || task.state === "running") && !busyIds.includes(task.transferId));
  const resumeCandidates = currentTasks.filter((task) => task.state === "paused"
    && !(upload && task.error?.code === "source_unreadable") && !busyIds.includes(task.transferId));
  const retryCandidates = currentTasks.filter((task) =>
    task.state === "failed" && task.error?.retry === "manual" && !busyIds.includes(task.transferId));
  const activeCount = currentTasks.filter((task) => task.state !== "completed").length;
  const completedCount = currentTasks.length - activeCount;

  const handleArrowNav = (currentId: string, direction: "next" | "prev") => {
    const index = visible.findIndex((task) => task.transferId === currentId);
    if (index === -1) return;
    const target = visible[direction === "next" ? Math.min(visible.length - 1, index + 1) : Math.max(0, index - 1)];
    if (target) itemRefs.current.get(target.transferId)?.focus();
  };

  const registerRef = (id: string) => (el: HTMLElement | null) => {
    if (el) itemRefs.current.set(id, el);
    else itemRefs.current.delete(id);
  };

  const handleFilter = (filter: TransferFilter) => updateTransfers((prev) => setTransferFilter(prev, filter));
  const handleRetryLoad = () => {
    updateTransfers((prev) => beginTransfersReload(prev));
    setSyncEpoch((n) => n + 1);
  };

  const reconcile = (id: string) => {
    if (!onReconcileUpload || controlInFlight.current.has(id)) return;
    controlInFlight.current.add(id);
    setBusyIds([...controlInFlight.current]);
    void onReconcileUpload(id).then(
      ({ outcome }) => {
        if (!mountedRef.current) return;
        setNotice({ tone: "info", message: outcome === "confirmed" ? uploadLabels.reconcileConfirmed
          : outcome === "failed" ? uploadLabels.reconcileFailed : uploadLabels.reconcileUnknown });
      },
      (error: unknown) => {
        if (!mountedRef.current) return;
        const parsed = parseTransferPortError(error);
        if (parsed.code === "session_changed") onSessionChangedRef.current(parsed, sessionId);
        else setNotice({ tone: "error", message: resolveMessage(parsed.messageKey) });
      },
    ).finally(() => {
      controlInFlight.current.delete(id);
      if (mountedRef.current) setBusyIds([...controlInFlight.current]);
    });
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

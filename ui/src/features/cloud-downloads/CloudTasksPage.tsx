import { useEffect, useMemo, useRef, useState } from "react";
import { FilterChips } from "../../components/FilterChips";
import { useWindowedList } from "../../components/useWindowedList";
import {
  Button,
  Dialog,
  EmptyState,
  Icon,
  IconButton,
  InlineNotice,
  PageHeader,
  ProgressBar,
  Toast,
  type IconName,
} from "../../components";
import { DriveMenu } from "../../components/DriveMenu";
import { useBlankContextMenu } from "../../components/useBlankClickClear";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import type {
  CloudPort,
  CloudPortError,
  CloudSnapshot,
  CloudTask,
  PendingSubmission,
} from "./state/types";
import { cloudProgress, isCloudTaskActive } from "./state/types";
import { formatByteSize } from "../../domain/format";
import { entryVisual } from "../../domain/entryVisual";
import { useCloudTasks } from "./hooks/useCloudTasks";

const labels = zhCN.cloud;

type Filter = "active" | "completed" | "failed";

export interface CloudTasksPageProps {
  sessionId: string;
  port: CloudPort;
  snapshot: CloudSnapshot | null;
  snapshotError: CloudPortError | null;
  canCreate: boolean;
  canRemove: boolean;
  canReconcile: boolean;
  initialFilter?: Filter;
  refreshToken: number;
  onNewTask: (origin: HTMLElement | null) => void;
  onSessionChanged: (error: CloudPortError, expectedSessionId: string) => void;
  onPublishFeedback?: (message: string, icon?: IconName) => void;
  prefetchedPage?: import("./state/types").CloudPage | null;
}

export function CloudTasksPage({
  sessionId,
  port,
  snapshot,
  snapshotError,
  canCreate,
  canRemove,
  canReconcile,
  initialFilter = "active",
  refreshToken,
  onNewTask,
  onSessionChanged,
  onPublishFeedback,
  prefetchedPage,
}: CloudTasksPageProps) {
  const {
    tasks, setTasks, pending, setPending, nextCursor, status, append, error,
    notice, setNotice, handleFailure, loadFirst, loadMore,
  } = useCloudTasks({ sessionId, port, snapshot, refreshToken, onSessionChanged, initialPage: prefetchedPage });
  const [filter, setFilter] = useState<Filter>(initialFilter);
  const [removeTarget, setRemoveTarget] = useState<CloudTask | null>(null);
  const [removeOrigin, setRemoveOrigin] = useState<HTMLElement | null>(null);
  const [removeMenu, setRemoveMenu] = useState<{ task: CloudTask; anchor: HTMLElement; position: { left: number; top: number } } | null>(null);
  const [busyRemove, setBusyRemove] = useState(false);
  const [reconciling, setReconciling] = useState<string | null>(null);
  const [toast, setToast] = useState<{ id: number; message: string; icon: IconName } | null>(null);
  const toastSeq = useRef(0);

  useEffect(() => {
    if (!snapshotError) return;
    setNotice((prev) => prev ?? {
      tone: snapshotError.code === "session_changed" ? "error" : "warning",
      message: resolveMessage(snapshotError.messageKey),
    });
  }, [snapshotError]);

  const showToast = (message: string, icon: IconName = "check") => {
    if (onPublishFeedback) onPublishFeedback(message, icon);
    else {
      toastSeq.current += 1;
      setToast({ id: toastSeq.current, message, icon });
    }
  };

  const snapshotActive = useMemo(
    () => new Map((snapshot?.active ?? []).map((task) => [task.taskId, task] as const)),
    [snapshot],
  );
  const snapshotUnresolved = useMemo(
    () => new Map((snapshot?.unresolved ?? []).map((task) => [task.taskId, task] as const)),
    [snapshot],
  );
  const liveTasks = useMemo(
    () => tasks.map((task) =>
      snapshotActive.get(task.taskId) ?? snapshotUnresolved.get(task.taskId) ?? task),
    [tasks, snapshotActive, snapshotUnresolved],
  );

  const visible = useMemo(
    () => liveTasks.filter((task) =>
      filter === "active" ? isCloudTaskActive(task.state)
        : filter === "completed" ? task.state === "completed"
          : task.state === "failed"),
    [liveTasks, filter],
  );
  const windowed = useWindowedList(visible.length, 80);
  const unresolved = snapshot?.unresolved ?? liveTasks.filter((task) => task.state === "outcome_unknown");

  const resumeWatching = async () => {
    try {
      await port.setPolling({ expectedSessionId: sessionId, enabled: true });
      showToast(labels.watchResumed);
    } catch (raw) {
      setNotice({ tone: "error", message: resolveMessage(handleFailure(raw).messageKey) });
    }
  };

  const reconcilePending = async (item: PendingSubmission) => {
    if (reconciling) return;
    setReconciling(item.operationId);
    setNotice(null);
    try {
      const result = await port.reconcileSubmission({ expectedSessionId: sessionId, operationId: item.operationId });
      if (result.outcome === "confirmed") {
        setPending((prev) => prev.filter((entry) => entry.operationId !== item.operationId));
        showToast(labels.reconcileConfirmedToast);
        void loadFirst(true);
      } else if (result.outcome === "failed") {
        setPending((prev) => prev.filter((entry) => entry.operationId !== item.operationId));
        showToast(labels.reconcileFailedToast, "alert");
        void loadFirst(true);
      } else {
        setNotice({ tone: "warning", message: labels.reconcileUnknown });
      }
    } catch (raw) {
      setNotice({ tone: "error", message: resolveMessage(handleFailure(raw).messageKey) });
    } finally {
      setReconciling(null);
    }
  };

  const confirmRemove = async () => {
    if (!removeTarget || busyRemove) return;
    setBusyRemove(true);
    try {
      const removed = await port.removeTask({ expectedSessionId: sessionId, taskId: removeTarget.taskId });
      setRemoveTarget(null);
      if (removed) {
        setTasks((prev) => prev.filter((task) => task.taskId !== removeTarget.taskId));
        showToast(labels.removedToast);
      } else {
        setNotice({ tone: "info", message: labels.removedAlready });
      }
      void loadFirst(true);
    } catch (raw) {
      setRemoveTarget(null);
      setNotice({ tone: "error", message: resolveMessage(handleFailure(raw).messageKey) });
    } finally {
      setBusyRemove(false);
    }
  };

  const emptyFor = (current: Filter) => current === "active"
    ? { icon: "download" as const, title: labels.emptyActiveTitle, description: labels.emptyActiveDesc }
    : current === "completed"
      ? { icon: "check" as const, title: labels.emptyCompletedTitle, description: labels.emptyCompletedDesc }
      : { icon: "alert" as const, title: labels.emptyFailedTitle, description: labels.emptyFailedDesc };

  const pageRef = useRef<HTMLDivElement>(null);
  const [blankContext, setBlankContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  useBlankContextMenu(pageRef, true, (anchor, x, y) => {
    setRemoveMenu(null);
    setBlankContext({ anchor, x, y });
  });

  return (
    <div className="mp-cloud-page mp-page" ref={pageRef}>
      <PageHeader
        title={labels.tasksTitle}
        meta={labels.tasksSubtitle}
        controls={<div className="mp-transfers-actions" role="group" aria-label={labels.actionsAria}>
              {canCreate ? (
                <Button variant="primary" size="sm" onClick={(event) => onNewTask(event.currentTarget)}>
                  <Icon name="plus" size={14} /><span>{labels.newTask}</span>
                </Button>
              ) : null}
              <IconButton size="sm" className="mp-glass mp-lit mp-press" label={labels.refresh} disabled={status === "loading"}
                onClick={() => void loadFirst()}>
                <Icon name="refresh" size={15} />
              </IconButton>
            </div>}
      />

      {snapshot?.unavailable ? (
        <InlineNotice tone="warning" message={labels.pollingUnavailable}
          action={<Button variant="secondary" size="sm" onClick={() => void loadFirst()}>{labels.manualRefresh}</Button>} />
      ) : null}
      {snapshot && !snapshot.polling ? (
        <InlineNotice tone="warning" message={labels.watchingStopped}
          action={<Button variant="secondary" size="sm" onClick={() => void resumeWatching()}>{labels.resumeWatching}</Button>} />
      ) : null}
      {notice ? (
        <InlineNotice tone={notice.tone} message={notice.message}
          action={<Button variant="secondary" size="sm" onClick={() => setNotice(null)}>{labels.dismiss}</Button>} />
      ) : null}

      {pending.length > 0 ? (
        <section className="mp-cloud-pending mp-glass-panel" aria-label={labels.pendingTitle}>
          <header>
            <h2>{labels.pendingTitle}</h2>
            <small>{labels.pendingHint}</small>
          </header>
          <ul>
            {pending.map((item) => (
              <li key={item.operationId} className="mp-cloud-pending-row">
                <Icon name="alert" size={16} />
                <span>{labels.pendingLine(item.lineIndex)}</span>
                {canReconcile ? (
                  <Button variant="secondary" size="sm" disabled={reconciling === item.operationId}
                    onClick={() => void reconcilePending(item)}>{labels.reconcile}</Button>
                ) : null}
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      {unresolved.length > 0 ? (
        <section className="mp-cloud-pending mp-glass-panel" aria-label={labels.unresolvedTitle}>
          <header>
            <h2>{labels.unresolvedTitle}</h2>
            <small>{labels.unresolvedHint}</small>
          </header>
          <ul>
            {unresolved.map((task) => (
              <li key={task.taskId} className="mp-cloud-pending-row">
                <Icon name="alert" size={16} />
                <span className="mp-cloud-pending-name" title={task.fileName}>{task.fileName}</span>
                <Button variant="secondary" size="sm" onClick={() => void loadFirst()}>{labels.refresh}</Button>
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      <div className="mp-page-canvas">
      <FilterChips ariaLabel={labels.filterGroupLabel}>
        {(["active", "completed", "failed"] as const).map((item) => (
          <button type="button" key={item} className="mp-filter-chip mp-press"
            aria-pressed={filter === item} onClick={() => setFilter(item)}>
            {labels.filter[item]}
          </button>
        ))}
      </FilterChips>

      {status === "hydrating" ? null : status === "loading" ? (
        <EmptyState icon="clock" title={labels.loadingTitle} description={labels.loadingDesc} />
      ) : status === "error" ? (
        <EmptyState icon="alert" title={labels.loadErrorTitle}
          description={resolveMessage(error?.messageKey ?? "ipc.failed")}
          action={<Button variant="primary" onClick={() => void loadFirst()}>
            <Icon name="retry" size={16} /><span>{labels.retryLoad}</span>
          </Button>} />
      ) : visible.length === 0 ? (
        <EmptyState icon={emptyFor(filter).icon} title={emptyFor(filter).title}
          description={emptyFor(filter).description}
          action={filter === "active" && canCreate
            ? <Button variant="secondary" onClick={(event) => onNewTask(event.currentTarget)}>{labels.newTask}</Button>
            : undefined} />
      ) : (
        <div ref={windowed.ref} style={windowed.style} className={`mp-cloud-task-list mp-glass-panel${visible.length > 60 ? " mp-cloud-task-list--windowed" : ""}`} role="list" aria-label={labels.collectionAriaLabel}>
          {visible.slice(windowed.start, windowed.end).map((task) => (
            <div key={task.taskId} role="listitem" className="mp-cloud-task" data-state={task.state}
              data-task-id={task.taskId}>
              <span className={`mp-task-tile mp-tile-${entryVisual(task.kind).tileClass}`} aria-hidden="true">
                <Icon name={entryVisual(task.kind).icon} size={16} />
              </span>
              <span className="mp-cloud-task-info">
                <span className="mp-cloud-task-name" title={task.fileName}>{task.fileName}</span>
                <span className="mp-cloud-task-meta">
                  {labels.kindLabel[task.kind]} · {formatByteSize(task.sizeBytes, "file", "—")}
                </span>
                {isCloudTaskActive(task.state) ? (
                  <ProgressBar
                    value={task.progressPermille === 0 && (task.state === "queued" || task.state === "running") ? null : cloudProgress(task)}
                    label={labels.progressLabel(task.fileName)}
                  />
                ) : task.errorCode ? (
                  <span className="mp-cloud-task-error">{labels.errorText(task.errorCode)}</span>
                ) : null}
              </span>
              <span className="mp-cloud-task-status">
                {isCloudTaskActive(task.state) && task.progressPermille > 0
                  ? `${labels.state[task.state]} ${Math.min(100, Math.round(task.progressPermille / 10))}%`
                  : labels.state[task.state]}
              </span>
              <span className="mp-cloud-task-actions">
                {task.state === "failed" ? (
                  <Button variant="secondary" size="sm" title={labels.resubmitHint}
                    onClick={(event) => onNewTask(event.currentTarget)}>{labels.resubmit}</Button>
                ) : null}
                {canRemove && !isCloudTaskActive(task.state) ? (
                  <IconButton size="sm" label={`更多操作 ${task.fileName}`} onClick={(event) => {
                    const rect = event.currentTarget.getBoundingClientRect();
                    setRemoveMenu({ task, anchor: event.currentTarget,
                      position: { left: Math.max(8, rect.right - 214), top: Math.min(window.innerHeight - 60, rect.bottom + 6) } });
                  }}><Icon name="ellipsis" size={16} /></IconButton>
                ) : null}
              </span>
            </div>
          ))}
        </div>
      )}
      {removeMenu ? <DriveMenu className="mp-context-menu" label="云下载记录操作" anchor={removeMenu.anchor}
        position={removeMenu.position} onClose={() => setRemoveMenu(null)}>
        <button type="button" role="menuitem" onClick={() => {
          setRemoveOrigin(removeMenu.anchor);
          setRemoveTarget(removeMenu.task);
          setRemoveMenu(null);
        }}>{labels.removeRecord}</button>
      </DriveMenu> : null}

      {status === "ready" && nextCursor !== null ? (
        <div className="mp-cloud-load-more">
          <Button variant="secondary" size="sm" disabled={append === "loading"}
            onClick={() => void loadMore()}>
            {append === "loading" ? labels.loadingMore : labels.loadMore}
          </Button>
        </div>
      ) : null}
      {append === "error" ? (
        <InlineNotice tone="warning" message={labels.appendError}
          action={<Button variant="secondary" size="sm" onClick={() => void loadMore()}>{labels.appendRetry}</Button>} />
      ) : null}
      {append === "stopped" ? (
        <InlineNotice tone="warning" message={labels.appendStopped}
          action={<Button variant="secondary" size="sm" onClick={() => void loadFirst()}>{labels.reload}</Button>} />
      ) : null}
      {status === "ready" ? (
        <p className="mp-cloud-loaded-count">{labels.loadedCount(liveTasks.length)}</p>
      ) : null}
      </div>

      <Dialog open={removeTarget !== null} closeDisabled={busyRemove} labelledBy="cloud-remove-title"
        className="mp-cloud-confirm mp-dialog-panel--alert" originElement={removeOrigin} onClose={() => setRemoveTarget(null)}>
        <header className="mp-dialog-header">
          <h2 id="cloud-remove-title">{labels.removeTitle}</h2>
        </header>
        <div className="mp-dialog-body">
          <p className="mp-dialog-desc">{labels.removeBody}</p>
          {removeTarget ? <p className="mp-cloud-remove-name" title={removeTarget.fileName}>{removeTarget.fileName}</p> : null}
        </div>
        <footer className="mp-dialog-footer">
          <Button variant="secondary" data-dialog-cancel>{labels.keep}</Button>
          {/* CONS-R13: 删除云下载任务 confirm is a danger-tint secondary. */}
          <Button variant="secondary" className="mp-btn--danger-tint" disabled={busyRemove} onClick={() => void confirmRemove()}>{labels.removeConfirm}</Button>
        </footer>
      </Dialog>

      {blankContext ? (
        <DriveMenu className="mp-context-menu" label="云任务空白处操作" anchor={blankContext.anchor} dismissOnAnchorClick
          position={{ left: Math.max(8, Math.min(blankContext.x, window.innerWidth - 223)), top: Math.max(8, Math.min(blankContext.y, window.innerHeight - 110)) }}
          onClose={(restore) => { if (restore) blankContext.anchor.focus({ preventScroll: true }); setBlankContext(null); }}>
          {canCreate ? (
            <button type="button" role="menuitem" onClick={() => { setBlankContext(null); onNewTask(blankContext.anchor); }}>
              <Icon name="plus" size={16} />{labels.newTask}
            </button>
          ) : null}
          <button type="button" role="menuitem" onClick={() => { setBlankContext(null); void loadFirst(); }}>
            <Icon name="refresh" size={16} />{labels.refresh}
          </button>
        </DriveMenu>
      ) : null}

      {!onPublishFeedback && toast ? (
        <Toast key={toast.id} message={toast.message} icon={toast.icon} onDone={() => setToast(null)} />
      ) : null}
    </div>
  );
}

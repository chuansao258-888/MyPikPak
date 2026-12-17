import { useEffect, useMemo, useRef, useState } from "react";
import { FilterChips } from "../../components/FilterChips";
import { useWindowedList } from "../../components/useWindowedList";
import {
  Button,
  EmptyState,
  ErrorState,
  Icon,
  IconButton,
  InlineNotice,
  LoadingState,
  PageHeader,
  ProgressBar,
  type IconName,
} from "../../components";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { DriveMenu } from "../../components/DriveMenu";
import { Truncate } from "../../components/Truncate";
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
import { useOptionalFeedback } from "./hooks/useOptionalFeedback";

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
  const feedback = useOptionalFeedback();
  const [filter, setFilter] = useState<Filter>(initialFilter);
  const [removeTarget, setRemoveTarget] = useState<CloudTask | null>(null);
  const [removeOrigin, setRemoveOrigin] = useState<HTMLElement | null>(null);
  const [removeMenu, setRemoveMenu] = useState<{ task: CloudTask; anchor: HTMLElement } | null>(null);
  const [busyRemove, setBusyRemove] = useState(false);
  const [reconciling, setReconciling] = useState<string | null>(null);
  const [resuming, setResuming] = useState(false);

  useEffect(() => {
    if (!snapshotError) return;
    setNotice((prev) => prev ?? {
      tone: snapshotError.code === "session_changed" ? "error" : "warning",
      message: resolveMessage(snapshotError.messageKey),
    });
  }, [snapshotError]);

  const publishSuccess = (message: string) => {
    if (feedback) {
      feedback.publish({ kind: "success", message });
      return;
    }
    if (onPublishFeedback) {
      onPublishFeedback(message, "check");
      return;
    }
    setNotice({ tone: "info", message });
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
    if (resuming) return;
    setResuming(true);
    try {
      await port.setPolling({ expectedSessionId: sessionId, enabled: true });
      publishSuccess(labels.watchResumed);
    } catch (raw) {
      setNotice({ tone: "error", message: resolveMessage(handleFailure(raw).messageKey) });
    } finally {
      setResuming(false);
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
        publishSuccess(labels.reconcileConfirmedToast);
        void loadFirst(true);
      } else if (result.outcome === "failed") {
        setPending((prev) => prev.filter((entry) => entry.operationId !== item.operationId));
        setNotice({ tone: "warning", message: labels.reconcileFailedToast });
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
        publishSuccess(labels.removedToast);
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
              <IconButton size="sm" className="mp-glass mp-lit mp-press" label={labels.refresh} pending={status === "loading"}
                onClick={() => void loadFirst()}>
                <Icon name="refresh" size={15} />
              </IconButton>
            </div>}
      />

      {snapshot?.unavailable ? (
        <InlineNotice tone="warning" message={labels.pollingUnavailable}
          action={<Button variant="secondary" size="sm" pending={status === "loading"} onClick={() => void loadFirst()}>{labels.manualRefresh}</Button>} />
      ) : null}
      {snapshot && !snapshot.polling ? (
        <InlineNotice tone="warning" message={labels.watchingStopped}
          action={<Button variant="secondary" size="sm" pending={resuming} onClick={() => void resumeWatching()}>{labels.resumeWatching}</Button>} />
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
                  <Button variant="secondary" size="sm" pending={reconciling === item.operationId}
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
                <Truncate className="mp-cloud-pending-name" text={task.fileName} />
                <Button variant="secondary" size="sm" pending={status === "loading"} onClick={() => void loadFirst()}>{labels.refresh}</Button>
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
        <div className="mp-empty-region"><LoadingState label={labels.loadingTitle} /></div>
      ) : status === "error" ? (
        <ErrorState title={labels.loadErrorTitle}
          description={resolveMessage(error?.messageKey ?? "ipc.failed")}
          retryLabel={labels.retryLoad}
          onRetry={() => void loadFirst()} />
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
                <Truncate className="mp-cloud-task-name" text={task.fileName} />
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
                  <IconButton size="sm" label={labels.moreAction(task.fileName)} onClick={(event) => {
                    setRemoveMenu({ task, anchor: event.currentTarget });
                  }}><Icon name="ellipsis" size={16} /></IconButton>
                ) : null}
              </span>
            </div>
          ))}
        </div>
      )}
      {removeMenu ? <DriveMenu className="mp-context-menu" label={labels.removeMenuLabel} anchor={removeMenu.anchor} placement="bottom-end"
        onClose={(restore) => { if (restore) removeMenu.anchor.focus({ preventScroll: true }); setRemoveMenu(null); }}>
        <button type="button" role="menuitem" onClick={() => {
          setRemoveOrigin(removeMenu.anchor);
          setRemoveTarget(removeMenu.task);
          setRemoveMenu(null);
        }}>{labels.removeRecord}</button>
      </DriveMenu> : null}

      {status === "ready" && nextCursor !== null ? (
        <div className="mp-cloud-load-more">
          <Button variant="secondary" size="sm" pending={append === "loading"}
            onClick={() => void loadMore()}>
            {append === "loading" ? labels.loadingMore : labels.loadMore}
          </Button>
        </div>
      ) : null}
      {append === "error" ? (
        <ErrorState variant="inline" title={labels.appendError} description={labels.appendError}
          retryLabel={labels.appendRetry} onRetry={() => void loadMore()} />
      ) : null}
      {append === "stopped" ? (
        <InlineNotice tone="warning" message={labels.appendStopped}
          action={<Button variant="secondary" size="sm" pending={status === "loading"} onClick={() => void loadFirst()}>{labels.reload}</Button>} />
      ) : null}
      {status === "ready" ? (
        <p className="mp-cloud-loaded-count">{labels.loadedCount(liveTasks.length)}</p>
      ) : null}
      </div>

      {removeTarget ? (
        <ConfirmDialog
          open
          tier="destructive"
          title={labels.removeTitle}
          className="mp-cloud-confirm mp-dialog-panel--alert"
          confirmLabel={labels.removeConfirm}
          cancelLabel={labels.keep}
          pending={busyRemove}
          originElement={removeOrigin}
          onClose={() => setRemoveTarget(null)}
          onConfirm={() => { void confirmRemove(); }}
        >
          <p className="mp-dialog-desc">{labels.removeBody}</p>
          <Truncate as="p" className="mp-cloud-remove-name" text={removeTarget.fileName} />
        </ConfirmDialog>
      ) : null}

      {blankContext ? (
        <DriveMenu className="mp-context-menu" label={labels.blankMenuLabel} anchor={blankContext.anchor} dismissOnAnchorClick
          point={{ x: blankContext.x, y: blankContext.y }}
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
    </div>
  );
}

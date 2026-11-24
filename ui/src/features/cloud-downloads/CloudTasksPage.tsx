import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { FilterChips } from "../../components/FilterChips";
import {
  Button,
  Dialog,
  EmptyState,
  Icon,
  InlineNotice,
  ProgressBar,
  Toast,
  type IconName,
} from "../../components";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import type {
  CloudPort,
  CloudPortError,
  CloudSnapshot,
  CloudTask,
  PendingSubmission,
} from "./types";
import { cloudProgress, isCloudTaskActive } from "./types";
import { formatByteSize } from "../../domain/format";
import type { CloudTaskKind } from "../../domain/cloud";

const labels = zhCN.cloud;

type Filter = "active" | "completed" | "failed";
type LoadStatus = "loading" | "ready" | "error";
type AppendStatus = "idle" | "loading" | "error" | "exhausted" | "stopped";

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
}

const kindIcon = (kind: CloudTaskKind): IconName => (kind === "torrent" ? "archive" : "other");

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
}: CloudTasksPageProps) {
  const [tasks, setTasks] = useState<CloudTask[]>([]);
  const [pending, setPending] = useState<PendingSubmission[]>([]);
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [filter, setFilter] = useState<Filter>(initialFilter);
  const [status, setStatus] = useState<LoadStatus>("loading");
  const [append, setAppend] = useState<AppendStatus>("idle");
  const [error, setError] = useState<CloudPortError | null>(null);
  const [removeTarget, setRemoveTarget] = useState<CloudTask | null>(null);
  const [removeOrigin, setRemoveOrigin] = useState<HTMLElement | null>(null);
  const [busyRemove, setBusyRemove] = useState(false);
  const [reconciling, setReconciling] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ tone: "info" | "warning" | "error"; message: string } | null>(null);
  const [toast, setToast] = useState<{ id: number; message: string; icon: IconName } | null>(null);
  const toastSeq = useRef(0);
  const epoch = useRef(0);
  const inFlight = useRef(false);
  const seenCursors = useRef(new Set<string>());
  const tasksRef = useRef<CloudTask[]>([]);
  tasksRef.current = tasks;
  const prevActive = useRef<string[]>([]);
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  const handleFailure = useCallback((raw: unknown): CloudPortError => {
    const failure = raw as CloudPortError;
    if (failure.code === "session_changed") onSessionChangedRef.current(failure, sessionId);
    return failure;
  }, [sessionId]);

  const loadFirst = useCallback(async (silent = false) => {
    const scope = ++epoch.current;
    if (!silent) {
      setStatus("loading");
      setError(null);
    }
    try {
      const page = await port.listTasks({ expectedSessionId: sessionId, cursor: null });
      if (epoch.current !== scope) return;
      setTasks(page.tasks);
      setPending(page.pending);
      setNextCursor(page.nextCursor);
      seenCursors.current = new Set();
      setAppend(page.nextCursor === null ? "exhausted" : "idle");
      setStatus("ready");
      if (!silent) setNotice(null);
    } catch (raw) {
      if (epoch.current !== scope) return;
      const failure = handleFailure(raw);
      if (silent) return;
      setError(failure);
      setStatus("error");
    }
  }, [port, sessionId, handleFailure]);

  useEffect(() => {
    void loadFirst();
    return () => {
      epoch.current += 1;
      inFlight.current = false;
    };
  }, [loadFirst, refreshToken]);

  const loadMore = useCallback(async () => {
    if (inFlight.current || nextCursor === null) return;
    const cursor = nextCursor;
    if (seenCursors.current.has(cursor)) {
      setNextCursor(null);
      setAppend("stopped");
      return;
    }
    inFlight.current = true;
    setAppend("loading");
    const scope = epoch.current;
    try {
      const page = await port.listTasks({ expectedSessionId: sessionId, cursor });
      if (epoch.current !== scope) return;
      seenCursors.current.add(cursor);
      setTasks((prev) => {
        const known = new Set(prev.map((task) => task.taskId));
        return [...prev, ...page.tasks.filter((task) => !known.has(task.taskId))];
      });
      setPending((prev) => {
        const known = new Set(prev.map((item) => item.operationId));
        return [...prev, ...page.pending.filter((item) => !known.has(item.operationId))];
      });
      if (page.nextCursor !== null && seenCursors.current.has(page.nextCursor)) {
        setNextCursor(null);
        setAppend("stopped");
      } else {
        setNextCursor(page.nextCursor);
        setAppend(page.nextCursor === null ? "exhausted" : "idle");
      }
    } catch (raw) {
      if (epoch.current !== scope) return;
      handleFailure(raw);
      setAppend("error");
    } finally {
      if (epoch.current === scope) inFlight.current = false;
    }
  }, [port, sessionId, nextCursor, handleFailure]);

  useEffect(() => {
    if (!snapshot) return;
    const activeIds = snapshot.active.map((task) => task.taskId);
    const known = new Set(tasksRef.current.map((task) => task.taskId));
    const vanished = prevActive.current.some((id) => !activeIds.includes(id));
    const introduced = activeIds.some((id) => !known.has(id));
    prevActive.current = activeIds;
    if (status === "ready" && (vanished || introduced)) {
      void loadFirst(true);
    }
  }, [snapshot?.revision, snapshot, status, loadFirst]);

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

  const liveTasks = useMemo(() => tasks.map((task) => {
    const live = snapshot?.active.find((item) => item.taskId === task.taskId) ??
      snapshot?.unresolved.find((item) => item.taskId === task.taskId);
    return live ?? task;
  }), [tasks, snapshot]);

  const visible = liveTasks.filter((task) =>
    filter === "active" ? isCloudTaskActive(task.state)
      : filter === "completed" ? task.state === "completed"
        : task.state === "failed");
  const unresolved = snapshot?.unresolved ?? liveTasks.filter((task) => task.state === "outcome_unknown");

  const stopWatching = async () => {
    try {
      await port.setPolling({ expectedSessionId: sessionId, enabled: false });
      showToast(labels.watchStopped, "pause");
    } catch (raw) {
      setNotice({ tone: "error", message: resolveMessage(handleFailure(raw).messageKey) });
    }
  };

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

  return (
    <div className="mp-cloud-page">
      <div className="mp-content-header">
        <div className="mp-content-title-row">
          <div className="mp-content-title-group">
            <h1 className="mp-page-title" tabIndex={-1}>{labels.tasksTitle}</h1>
            <div className="mp-transfers-actions" role="group" aria-label={labels.actionsAria}>
              {canCreate ? (
                <Button variant="primary" size="sm" onClick={(event) => onNewTask(event.currentTarget)}>
                  <Icon name="plus" size={14} /><span>{labels.newTask}</span>
                </Button>
              ) : null}
              <Button variant="secondary" size="sm" disabled={status === "loading"}
                onClick={() => void loadFirst()}>
                <Icon name="refresh" size={14} /><span>{labels.refresh}</span>
              </Button>
              {snapshot?.polling ? (
                <Button variant="secondary" size="sm" onClick={() => void stopWatching()}>{labels.stopWatching}</Button>
              ) : snapshot && !snapshot.polling ? (
                <Button variant="secondary" size="sm" onClick={() => void resumeWatching()}>{labels.resumeWatching}</Button>
              ) : null}
            </div>
          </div>
        </div>
        <div className="mp-breadcrumb-row">{labels.tasksSubtitle}</div>
      </div>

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

      <FilterChips ariaLabel={labels.filterGroupLabel}>
        {(["active", "completed", "failed"] as const).map((item) => (
          <button type="button" key={item} className="mp-filter-chip mp-press"
            aria-pressed={filter === item} onClick={() => setFilter(item)}>
            {labels.filter[item]}
          </button>
        ))}
      </FilterChips>

      {status === "loading" ? (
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
        <div className="mp-cloud-task-list mp-glass-panel" role="list" aria-label={labels.collectionAriaLabel}>
          {visible.map((task) => (
            <div key={task.taskId} role="listitem" className="mp-cloud-task" data-state={task.state}
              data-task-id={task.taskId}>
              <span className="mp-task-tile mp-tile-other" aria-hidden="true">
                <Icon name={kindIcon(task.kind)} size={16} />
              </span>
              <span className="mp-cloud-task-info">
                <span className="mp-cloud-task-name" title={task.fileName}>{task.fileName}</span>
                <span className="mp-cloud-task-meta">
                  {labels.kindLabel[task.kind]} · {formatByteSize(task.sizeBytes, "file", "—")} · {labels.state[task.state]}
                </span>
                {isCloudTaskActive(task.state) ? (
                  <ProgressBar value={cloudProgress(task)} label={labels.progressLabel(task.fileName)} />
                ) : task.errorCode ? (
                  <span className="mp-cloud-task-error">{labels.errorText(task.errorCode)}</span>
                ) : null}
              </span>
              <span className="mp-cloud-task-status">{labels.state[task.state]}</span>
              <span className="mp-cloud-task-actions">
                {task.state === "failed" ? (
                  <Button variant="secondary" size="sm" title={labels.resubmitHint}
                    onClick={(event) => onNewTask(event.currentTarget)}>{labels.resubmit}</Button>
                ) : null}
                {canRemove && !isCloudTaskActive(task.state) ? (
                  <Button variant="secondary" size="sm" className="mp-btn--danger-tint"
                    onClick={(event) => {
                      setRemoveOrigin(event.currentTarget);
                      setRemoveTarget(task);
                    }}>{labels.removeRecord}</Button>
                ) : null}
              </span>
            </div>
          ))}
        </div>
      )}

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

      <Dialog open={removeTarget !== null} closeDisabled={busyRemove} labelledBy="cloud-remove-title"
        className="mp-cloud-confirm" originElement={removeOrigin} onClose={() => setRemoveTarget(null)}>
        <header className="mp-dialog-header">
          <h2 id="cloud-remove-title">{labels.removeTitle}</h2>
        </header>
        <div className="mp-dialog-body">
          <p>{labels.removeBody}</p>
          {removeTarget ? <p className="mp-cloud-remove-name" title={removeTarget.fileName}>{removeTarget.fileName}</p> : null}
        </div>
        <footer className="mp-dialog-footer">
          <Button variant="secondary" data-dialog-cancel>{labels.keep}</Button>
          <Button variant="primary" disabled={busyRemove} onClick={() => void confirmRemove()}>{labels.removeConfirm}</Button>
        </footer>
      </Dialog>

      {!onPublishFeedback && toast ? (
        <Toast key={toast.id} message={toast.message} icon={toast.icon} onDone={() => setToast(null)} />
      ) : null}
    </div>
  );
}

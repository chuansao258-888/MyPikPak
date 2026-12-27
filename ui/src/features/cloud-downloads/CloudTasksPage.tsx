import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { FilterChip, FilterChips } from "../../components/FilterChips";
import { MenuItem } from "../../components/MenuItem";
import { useBlankClickClear } from "../../components/useBlankClickClear";
import { useTaskListNavigation } from "../../components/useTaskListNavigation";
import { useWindowedList } from "../../components/useWindowedList";
import {
  Button,
  EmptyState,
  ErrorState,
  Icon,
  IconButton,
  InlineNotice,
  LoadingState,
  PagedListFooter,
  PageHeader,
  ProgressBar,
  SelectAllButton,
  SelectionActionBar,
  SelectionCircle,
  SelectionSummary,
  SpaceNotice,
  type IconName,
  type SelectionAction,
} from "../../components";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { DriveMenu } from "../../components/DriveMenu";
import { Truncate } from "../../components/Truncate";
import { refreshCommand, selectAllCommand, usePagePanel } from "../../components/page";
import { PAGE_KEYS } from "../../components/shortcuts";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import type {
  CloudPort,
  CloudPortError,
  CloudSnapshot,
  CloudTask,
  CloudTaskFilter,
  PendingSubmission,
} from "./state/types";
import { cloudProgress, isCloudTaskActive } from "./state/types";
import { formatByteSize } from "../../domain/format";
import { driveSpaceCode } from "../../domain/driveSpace";
import { entryVisual } from "../../domain/entryVisual";
import { useCloudRemoval } from "./hooks/useCloudRemoval";
import { useCloudSelection } from "./hooks/useCloudSelection";
import { useCloudTasks } from "./hooks/useCloudTasks";
import { useEmptyListFill } from "./hooks/useEmptyListFill";
import { useOptionalFeedback } from "../../components";

const labels = zhCN.cloud;

export interface CloudTasksPageProps {
  sessionId: string;
  port: CloudPort;
  snapshot: CloudSnapshot | null;
  snapshotError: CloudPortError | null;
  canCreate: boolean;
  canRemove: boolean;
  canReconcile: boolean;
  initialFilter?: CloudTaskFilter;
  onFilterChange?: (filter: CloudTaskFilter) => void;
  /** SCT-1: the control with the segments of 传输. */
  segments?: ReactNode;
  refreshToken: number;
  onPageReady?: (page: HTMLElement | null) => void;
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
  onFilterChange,
  segments,
  refreshToken,
  onNewTask,
  onPageReady,
  onSessionChanged,
  onPublishFeedback,
  prefetchedPage,
}: CloudTasksPageProps) {
  const {
    tasks, setTasks, pending, setPending, nextCursor, status, append, inFlight, error,
    notice, setNotice, handleFailure, loadFirst, loadMore,
  } = useCloudTasks({ sessionId, port, snapshot, refreshToken, onSessionChanged, initialPage: prefetchedPage });
  const feedback = useOptionalFeedback();
  const [filter, setFilter] = useState<CloudTaskFilter>(initialFilter);
  const [removeMenu, setRemoveMenu] = useState<{ task: CloudTask; anchor: HTMLElement; point?: { x: number; y: number } } | null>(null);
  const [reconciling, setReconciling] = useState<string | null>(null);
  const [resuming, setResuming] = useState(false);
  const pageRef = useRef<HTMLDivElement>(null);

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

  const selectionAddRef = useRef<(ids: readonly string[]) => void>(() => undefined);
  const removal = useCloudRemoval({
    sessionId,
    port,
    canRemove,
    setTasks,
    setNotice,
    handleFailure,
    loadFirst,
    publishSuccess,
    onFailed: (ids) => selectionAddRef.current(ids),
  });
  const { visible, loadedCount, unresolved } = useMemo(() => {
    const available = liveTasks.filter((task) => !removal.removing.has(task.taskId));
    return {
      loadedCount: available.length,
      visible: available.filter((task) =>
        filter === "active" ? isCloudTaskActive(task.state)
          : filter === "completed" ? task.state === "completed"
            : task.state === "failed"),
      unresolved: (snapshot?.unresolved ?? available.filter((task) => task.state === "outcome_unknown"))
        .filter((task) => !removal.removing.has(task.taskId)),
    };
  }, [liveTasks, filter, removal.removing, snapshot?.unresolved]);
  const visibleIds = useMemo(() => visible.map((task) => task.taskId), [visible]);
  const selection = useCloudSelection(visibleIds);
  selectionAddRef.current = selection.add;
  const hasMore = status === "ready" && nextCursor !== null;
  const { filling, loadNext } = useEmptyListFill({ cursor: hasMore && visible.length === 0 ? nextCursor : null, filter, inFlight, append, loadMore });
  const windowed = useWindowedList(visible.length, 80);
  const { handleArrowNav, registerRef, handleFocusCapture, rememberFocus } = useTaskListNavigation(visibleIds, windowed.scrollToIndex);
  const selectedTasks = useMemo(
    () => visible.filter((task) => selection.selectedIdSet.has(task.taskId)),
    [visible, selection.selectedIdSet],
  );
  const selectedRemovable = selectedTasks.filter(removal.isRemovable);
  const selectedCount = selection.selectedIds.length;
  const removeSelected = () => removal.remove(selectedRemovable, document.activeElement instanceof HTMLElement ? document.activeElement : null);
  const selectionActions: SelectionAction[][] = [[{
    id: "delete",
    icon: <Icon name="trash" />,
    label: zhCN.transfers.remove,
    tone: "danger",
    disabled: removal.busy || selectedRemovable.length === 0,
    onSelect: removeSelected,
  }]];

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

  const emptyFor = (current: CloudTaskFilter) => current === "active"
    ? { icon: "download" as const, title: labels.emptyActiveTitle, description: labels.emptyActiveDesc }
    : current === "completed"
      ? { icon: "check" as const, title: labels.emptyCompletedTitle, description: labels.emptyCompletedDesc }
      : { icon: "alert" as const, title: labels.emptyFailedTitle, description: labels.emptyFailedDesc };

  // A dialog that closes with the way in gives its focus back in the same flush, before this runs.
  useEffect(() => { onPageReady?.(pageRef.current); }, [onPageReady]);
  const handleClearKey = useBlankClickClear(pageRef, selection.clear, selectedCount > 0);
  const pageMenu = usePagePanel({
    page: pageRef, menuLabel: labels.blankMenuLabel,
    commands: [
      canCreate && { id: "new-task", icon: "plus", label: labels.newTask, onSelect: onNewTask },
      refreshCommand({ label: labels.refresh, disabled: status === "loading", onSelect: () => void loadFirst() }),
      selectAllCommand({
        ids: visibleIds,
        selectedIds: selection.selectedIds,
        onChange: selection.replace,
        disabled: visibleIds.length === 0,
        label: zhCN.shell.components.selectAllLabel,
      }),
    ],
    selection: { count: selectedCount, onDelete: removeSelected },
  });
  const rowMenuTargets = removeMenu
    ? (selection.selectedIdSet.has(removeMenu.task.taskId) ? selectedTasks : [removeMenu.task])
    : [];
  const rowMenuRemovable = rowMenuTargets.filter(removal.isRemovable);
  const rowMenuDeleteDisabled = removal.busy || rowMenuRemovable.length === 0;

  return (
    <div className="mp-cloud-page mp-page" ref={pageRef} onKeyDown={handleClearKey}>
      <PageHeader
        title={zhCN.transfers.title}
        meta={labels.tasksSubtitle}
        controls={segments}
        controlsPlacement="start"
        rightSlot={<div className="mp-header-end">
          <div className="mp-header-actions" role="group" aria-label={labels.actionsAria}>
            <SelectAllButton
              ids={visibleIds}
              selectedIds={selection.selectedIds}
              label={zhCN.shell.components.selectAllLabel}
              onChange={selection.replace}
              disabled={visibleIds.length === 0}
            />
            {canCreate ? (
              <Button variant="primary" size="sm" onClick={(event) => onNewTask(event.currentTarget)}>
                <Icon name="plus" size={14} /><span>{labels.newTask}</span>
              </Button>
            ) : null}
            <IconButton size="sm" className="mp-glass mp-lit mp-press" label={labels.refresh} shortcut={PAGE_KEYS.refresh} pending={status === "loading"}
              onClick={() => void loadFirst()}>
              <Icon name="refresh" size={15} />
            </IconButton>
          </div>
          <SelectionSummary
            count={selectedCount}
            text={zhCN.transfers.selectionCountText(selectedCount)}
            clearLabel={zhCN.bubble.clearSelection}
            onClear={selection.clear}
          />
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
          <FilterChip key={item} selected={filter === item} className="mp-press"
            onClick={() => { setFilter(item); onFilterChange?.(item); }}>
            {labels.filter[item]}
          </FilterChip>
        ))}
      </FilterChips>

      {status === "hydrating" ? null : status === "loading" || filling ? (
        <LoadingState label={labels.loadingTitle} />
      ) : status === "error" ? (
        <ErrorState title={labels.loadErrorTitle}
          description={resolveMessage(error?.messageKey ?? "ipc.failed")}
          retryLabel={labels.retryLoad}
          onRetry={() => void loadFirst()} />
      ) : visible.length === 0 && append === "error" ? null : visible.length === 0 ? (
        <EmptyState icon={emptyFor(filter).icon} title={emptyFor(filter).title}
          description={emptyFor(filter).description}
          action={filter === "active" && canCreate
            ? <Button variant="secondary" onClick={(event) => onNewTask(event.currentTarget)}>{labels.newTask}</Button>
            : undefined} />
      ) : (
        <div
          ref={windowed.ref}
          style={windowed.style}
          className={`mp-cloud-task-list mp-glass-panel${visible.length > 60 ? " mp-cloud-task-list--windowed" : ""}${selectedCount > 0 ? " mp-selecting" : ""}`}
          role="listbox"
          aria-multiselectable="true"
          aria-label={labels.collectionAriaLabel}
          onFocusCapture={handleFocusCapture}
        >
          {visible.slice(windowed.start, windowed.end).map((task) => {
            const spaceCode = driveSpaceCode(task.errorCode);
            const selected = selection.selectedIdSet.has(task.taskId);
            return (
            <div
              key={task.taskId}
              ref={registerRef(task.taskId)}
              role="option"
              tabIndex={0}
              aria-selected={selected}
              className="mp-cloud-task"
              data-state={task.state}
              data-task-id={task.taskId}
              onClick={(event) => {
                if ((event.target as Element).closest("button")) return;
                selection.select(task.taskId, {
                  additive: event.ctrlKey || event.metaKey,
                  range: event.shiftKey,
                });
              }}
              onKeyDown={(event) => {
                if (event.target !== event.currentTarget) return;
                if (event.key === " ") {
                  event.preventDefault();
                  selection.select(task.taskId, { additive: true, range: false });
                } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                  event.preventDefault();
                  handleArrowNav(task.taskId, event.key === "ArrowDown" ? "next" : "prev");
                }
              }}
              onContextMenu={(event) => {
                event.preventDefault();
                rememberFocus(task.taskId);
                if (!selected) selection.select(task.taskId, { additive: false, range: false });
                setRemoveMenu({ task, anchor: event.currentTarget, point: { x: event.clientX, y: event.clientY } });
              }}>
              <span className="mp-selection-tile">
                <span className={`mp-task-tile mp-tile-${entryVisual(task.kind).tileClass}`} aria-hidden="true">
                  <Icon name={entryVisual(task.kind).icon} size={16} />
                </span>
                <SelectionCircle
                  badge
                  entryId={task.taskId}
                  name={task.fileName}
                  label={zhCN.shell.components.selectItem(task.fileName)}
                  selected={selected}
                  onSelect={selection.select}
                />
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
                  spaceCode
                    ? <SpaceNotice code={spaceCode} labels={zhCN.driveSpace} size="sm" refreshOnMount={false} />
                    : <span className="mp-cloud-task-error">{labels.errorText(task.errorCode)}</span>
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
                {removal.isRemovable(task) ? (
                  <IconButton size="sm" tone="danger" label={`${labels.removeRecord} ${task.fileName}`} onClick={(event) => {
                    removal.remove([task], event.currentTarget);
                  }}><Icon name="trash" size={16} /></IconButton>
                ) : null}
              </span>
            </div>
            );
          })}
        </div>
      )}
      {removeMenu ? <DriveMenu className="mp-context-menu" label={labels.removeMenuLabel} anchor={removeMenu.anchor}
        placement={removeMenu.point ? "bottom-start" : "bottom-end"} point={removeMenu.point}
        onClose={(restore) => { if (restore) removeMenu.anchor.focus({ preventScroll: true }); setRemoveMenu(null); }}>
        <MenuItem className="mp-menu-danger" disabled={rowMenuDeleteDisabled} onClick={() => {
          const origin = removeMenu.anchor;
          setRemoveMenu(null);
          removal.remove(rowMenuRemovable, origin);
        }}><Icon name="trash" size={16} />{zhCN.transfers.remove}</MenuItem>
      </DriveMenu> : null}

      <PagedListFooter
        // UI-63: without a row the button comes back when the pages stop loading by themselves; a failed page has its own button.
        hasMore={hasMore && !filling && (visible.length > 0 || append !== "error")}
        append={append}
        onLoadMore={loadNext}
        onReload={() => void loadFirst()}
        reloadPending={status === "loading"}
        labels={labels}
      />
      {status === "ready" && visible.length > 0 ? (
        <p className="mp-cloud-loaded-count">{labels.loadedCount(loadedCount)}</p>
      ) : null}
      </div>

      <SelectionActionBar
        menuLabel={zhCN.shell.components.selectionMenuLabel}
        open={selectedCount > 0}
        groups={selectionActions}
      />

      {removal.confirm ? (
        <ConfirmDialog
          open
          tier="destructive"
          title={removal.confirm.tasks.length === 1
            ? labels.removeTitle
            : labels.removeManyTitle(removal.confirm.tasks.length)}
          className="mp-cloud-confirm mp-dialog-panel--alert"
          confirmLabel={labels.removeConfirm}
          cancelLabel={labels.keep}
          originElement={removal.confirm.origin}
          onClose={removal.closeConfirm}
          onConfirm={removal.confirmRemoval}
        >
          <p className="mp-dialog-desc">{labels.removeBody}</p>
          {removal.confirm.tasks.length === 1 ? (
            <Truncate as="p" className="mp-cloud-remove-name" text={removal.confirm.tasks[0]!.fileName} />
          ) : null}
        </ConfirmDialog>
      ) : null}

      {pageMenu}
    </div>
  );
}

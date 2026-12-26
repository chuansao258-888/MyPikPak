import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { FilterChip, FilterChips } from "../../components/FilterChips";
import { useNarrowerThan } from "../../components/useNarrowerThan";
import { useTaskListNavigation } from "../../components/useTaskListNavigation";
import { useWindowedList } from "../../components/useWindowedList";
import { Button, EmptyState, ErrorState, HeaderActionButton, Icon, IconButton, InlineNotice, LoadingState, PageHeader, queryPageHeading, SelectAllButton, SelectionActionBar, SelectionActionMenuItems, SelectionSummary, TaskRow, type SelectionAction } from "../../components";
import { refreshCommand, selectAllCommand, usePagePanel } from "../../components/page";
import { useBlankClickClear } from "../../components/useBlankClickClear";
import { DriveMenu } from "../../components/DriveMenu";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { formatBytes } from "./state/format";
import { TransferDeleteDialog } from "./dialogs/TransferDeleteDialog";
import { TaskStatus } from "./components/TaskStatus";
import { transferRowActions, TransferRowButtons } from "./components/transferRowActions";
import { TransferTotalSpeed } from "./components/TransferTotalSpeed";
import { UploadFolderSummary } from "./components/UploadFolderSummary";
import {
  FolderFailuresPanel,
  FolderJobButtons,
  FolderJobStatus,
  folderJobMenuActions,
  folderJobMetaText,
  folderJobTaskRowState,
  type FolderJobHandlers,
} from "./components/FolderJobRow";
import { useTransferControls } from "./hooks/useTransferControls";
import type { ControlSettlement } from "./hooks/useTransferControls";
import { useTransfersSubscription } from "./hooks/useTransfersSubscription";
import { useVisibleTransfers } from "./hooks/useVisibleTransfers";
import { useFolderJobsState } from "./hooks/useFolderJobsState";
import { useFolderFailures } from "./hooks/useFolderFailures";
import {
  beginTransfersReload,
  replaceTransferSelection,
  selectTransferTask,
  setTransferFilter,
} from "./state/reducer";
import {
  canStillSendFolderJobs,
  folderRowId,
  isFolderJobActive,
  isFolderJobCancelOnly,
  jobIdFromRowId,
  visibleFolderJobs,
  type UploadFolderJob,
  type UploadFolderJobsPort,
  type UploadFolderTotal,
  type UploadFolders,
  type UploadPace,
} from "./state/folderJobs";
import type {
  PageNotice,
  TransferFilter,
  TransferPort,
  TransferPortError,
  TransferStateName,
  TransferTask,
} from "./state/types";

const systemNow = () => new Date();
const focusHeading = (page: HTMLElement | null) => queryPageHeading(page)?.focus({ preventScroll: true });
/** Page widths that hold four segments beside a selection: with every label, and with 全部暂停 and 全部继续 as icons. */
const LABELLED_ACTIONS_WIDTH = 990;
const FULL_SELECTION_WIDTH = 840;
const EMPTY_HUB_TASKS: TransferTask[] = [];
const EMPTY_HUB_OPTIMISTIC: ReadonlyMap<string, { state: TransferStateName; since: number }> = new Map();

type VisibleRow =
  | { kind: "folder"; id: string; job: UploadFolderJob }
  | { kind: "task"; id: string; task: TransferTask };

type RowMenuTarget =
  | { kind: "task"; task: TransferTask; anchor: HTMLElement; point?: { x: number; y: number } }
  | { kind: "folder"; job: UploadFolderJob; anchor: HTMLElement; point?: { x: number; y: number } };

export interface TransfersPageProps {
  sessionId: string;
  transferPort: TransferPort;
  folderJobsPort?: UploadFolderJobsPort;
  canDownload?: boolean;
  canUpload?: boolean;
  queueKind?: "download" | "upload";
  initialFilter?: TransferFilter;
  onFilterChange?: (filter: TransferFilter) => void;
  /** SCT-1: the control with the segments of 传输. */
  segments?: ReactNode;
  /** Puts the focus where the way in wants it; the title gets it by default. */
  onPageReady?: (page: HTMLElement | null) => void;
  hubTasks?: TransferTask[];
  hubSnapshotReady?: boolean;
  hubOptimistic?: ReadonlyMap<string, { state: TransferStateName; since: number }>;
  hubFolderJobs?: UploadFolderJob[];
  hubUploadPace?: UploadPace;
  hubUploadFolderTotal?: UploadFolderTotal;
  onRetryPending?: (requestId: string) => void;
  onRemovePendingRows?: (tasks: TransferTask[]) => void;
  onOptimisticControl?: (changes: ReadonlyMap<string, TransferStateName>) => ControlSettlement | void;
  onHubReconcile?: (snapshot: { tasks: TransferTask[] }, settledIds?: string[]) => void;
  onHubFolderReconcile?: (snapshot: UploadFolders) => void;
  onReselectUpload?: (task: TransferTask) => void;
  onReconcileUpload?: (id: string) => Promise<{ outcome: "confirmed" | "unknown" | "failed" }>;
  onOpenUploadFolder?: (folderId: string | null, name: string) => void;
  now?: () => Date;
  onSessionChanged: (error: TransferPortError, expectedSessionId: string) => void;
  onBackToFiles: () => void;
}

export function TransfersPage({
  sessionId,
  transferPort,
  folderJobsPort,
  canDownload = true,
  canUpload = false,
  queueKind = "download",
  initialFilter,
  onFilterChange,
  segments,
  onPageReady = focusHeading,
  hubTasks = EMPTY_HUB_TASKS,
  hubSnapshotReady = false,
  hubOptimistic = EMPTY_HUB_OPTIMISTIC,
  hubFolderJobs,
  hubUploadPace,
  hubUploadFolderTotal,
  onRetryPending = () => undefined,
  onRemovePendingRows = () => undefined,
  onOptimisticControl = () => undefined,
  onHubReconcile = () => undefined,
  onHubFolderReconcile,
  onReselectUpload,
  onReconcileUpload,
  onOpenUploadFolder,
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
  const [rowMenu, setRowMenu] = useState<RowMenuTarget | null>(null);
  const [selectedFolderIds, setSelectedFolderIds] = useState<string[]>([]);
  const page = useRef<HTMLDivElement>(null);

  const {
    folderJobs,
    uploadPace,
    uploadFolderTotal,
    removingFolderIds,
    applyFolderEvent,
    handleResyncRequired,
    runFolderControl,
  } = useFolderJobsState({
    sessionId,
    upload,
    folderJobsPort,
    hubFolderJobs,
    hubUploadPace,
    hubUploadFolderTotal,
    onHubFolderReconcile,
    onSessionChanged,
    setNotice,
  });

  const {
    state, setSyncEpoch, mountedRef, portRef, onSessionChangedRef, updateTransfers, applySnapshot,
  } = useTransfersSubscription({
    sessionId, transferPort, queueKind, initialFilter, hubTasks, hubSnapshotReady, hubOptimistic,
    onFolderEvent: hubFolderJobs !== undefined ? undefined : applyFolderEvent,
    onResyncFolders: hubFolderJobs !== undefined ? undefined : handleResyncRequired,
    onSessionChanged, setNotice,
  });

  const {
    busyIds, runControl, executeDelete, handleReveal, reconcile,
  } = useTransferControls({
    sessionId, portRef, mountedRef, onSessionChangedRef, applySnapshot, updateTransfers, tasks: state.tasks, onOptimisticControl, onHubReconcile, setNotice, onReconcileUpload,
  });

  const {
    visible, currentTasks, selectedTasks, pauseCandidates, resumeCandidates,
    retryCandidates, activeCount: taskActiveCount, completedCount: taskCompletedCount,
  } = useVisibleTransfers({ state, queueKind, upload, busyIds });

  const visibleFolders = useMemo(
    () => (upload ? visibleFolderJobs(folderJobs, state.filter, removingFolderIds) : []),
    [upload, folderJobs, state.filter, removingFolderIds],
  );

  // LUPUI2-8: follow the visible list so filtering out a settled job closes its failure panel.
  const failures = useFolderFailures({
    sessionId,
    folderJobsPort,
    folderJobs: visibleFolders,
    onSessionChanged,
  });

  const requestDelete = (tasks: TransferTask[], origin: HTMLElement | null) => {
    const pending = tasks.filter((task) => task.pendingKind);
    const persistent = tasks.filter((task) => !task.pendingKind);
    if (pending.length > 0) onRemovePendingRows(pending);
    if (persistent.length > 0) setDeleteSelection({ tasks: persistent, origin });
  };

  const compactActions = useNarrowerThan(page, LABELLED_ACTIONS_WIDTH);
  const compactSelection = useNarrowerThan(page, FULL_SELECTION_WIDTH);

  // A dialog that closes with the way in gives its focus back in the same flush, before this runs.
  useEffect(() => { onPageReady(page.current); }, [onPageReady]);

  // CONS-R1: keep selected folder job ids narrowed to the visible filtered set.
  useEffect(() => {
    const visibleFolderSet = new Set(visibleFolders.map((job) => job.jobId));
    setSelectedFolderIds((prev) => {
      const next = prev.filter((id) => visibleFolderSet.has(id));
      return next.length === prev.length ? prev : next;
    });
  }, [visibleFolders]);

  const selectedFolderIdSet = useMemo(() => new Set(selectedFolderIds), [selectedFolderIds]);
  const selectedFolderJobs = useMemo(
    () => visibleFolders.filter((job) => selectedFolderIdSet.has(job.jobId)),
    [visibleFolders, selectedFolderIdSet],
  );

  const visibleRows = useMemo<VisibleRow[]>(() => [
    ...visibleFolders.map((job): VisibleRow => ({ kind: "folder", id: folderRowId(job.jobId), job })),
    ...visible.map((task): VisibleRow => ({ kind: "task", id: task.transferId, task })),
  ], [visibleFolders, visible]);

  const visibleIds = useMemo(() => visibleRows.map((row) => row.id), [visibleRows]);
  const selectedRowIds = useMemo(
    () => [...selectedFolderIds.map(folderRowId), ...state.selectedIds],
    [selectedFolderIds, state.selectedIds],
  );
  const selectedCount = selectedTasks.length + selectedFolderJobs.length;

  // LUPUI2-16: a closed pace without folder jobs keeps the header batch buttons and shows only the gate line.
  const hasFolderJobs = upload && folderJobs.length > 0;
  const showFolderSummary = upload && (folderJobs.length > 0 || uploadPace.state === "closed");
  const folderActiveCount = upload ? folderJobs.filter((job) => job.state !== "done").length : 0;
  const folderCompletedCount = upload ? folderJobs.filter((job) => job.state === "done" && job.filesFailed === 0).length : 0;
  const activeCount = taskActiveCount + folderActiveCount;
  const completedCount = taskCompletedCount + folderCompletedCount;

  const clearSelection = () => {
    setSelectedFolderIds([]);
    updateTransfers((prev) => ({ ...prev, selectedIds: [] }));
  };

  const selectIds = (ids: string[]) => {
    const nextFolders: string[] = [];
    const nextTasks: string[] = [];
    for (const id of ids) {
      const jobId = jobIdFromRowId(id);
      if (jobId !== null) nextFolders.push(jobId);
      else nextTasks.push(id);
    }
    setSelectedFolderIds(nextFolders);
    updateTransfers((prev) => replaceTransferSelection(prev, nextTasks));
  };

  const selectFolderRow = (jobId: string, additive: boolean) => {
    if (!additive) {
      updateTransfers((prev) => (prev.selectedIds.length ? { ...prev, selectedIds: [] } : prev));
      setSelectedFolderIds([jobId]);
      return;
    }
    setSelectedFolderIds((prev) =>
      prev.includes(jobId) ? prev.filter((id) => id !== jobId) : [...prev, jobId],
    );
  };

  const selectTaskRow = (taskId: string, additive: boolean) => {
    if (!additive && selectedFolderIds.length > 0) setSelectedFolderIds([]);
    updateTransfers((prev) => selectTransferTask(prev, taskId, additive));
  };

  const deleteSelected = () => {
    if (selectedFolderJobs.length > 0) {
      const toCancel = selectedFolderJobs.filter((job) => job.state !== "done").map((job) => job.jobId);
      const toRemove = selectedFolderJobs.filter((job) => job.state === "done").map((job) => job.jobId);
      if (toCancel.length > 0) runFolderControl(toCancel, "cancel");
      if (toRemove.length > 0) runFolderControl(toRemove, "remove");
      setSelectedFolderIds([]);
    }
    if (selectedTasks.length > 0) {
      requestDelete(selectedTasks, document.activeElement as HTMLElement);
    }
  };

  const selectionActions: SelectionAction[][] = [[{
    id: "delete", icon: <Icon name="trash" />, label: deleteLabel, tone: "danger", onSelect: deleteSelected,
  }]];

  const folderHandlers: FolderJobHandlers = {
    onOpenFolder: onOpenUploadFolder
      ? (job) => onOpenUploadFolder(job.targetFolderId, job.name)
      : undefined,
    onPause: (jobId) => runFolderControl([jobId], "pause"),
    onResume: (jobId) => runFolderControl([jobId], "resume"),
    onCancel: (jobId) => runFolderControl([jobId], "cancel"),
    onRetryFailed: (jobId) => {
      failures.collapseFailures(jobId);
      runFolderControl([jobId], "retry_failed");
    },
    onRemove: (jobId) => runFolderControl([jobId], "remove"),
    onToggleFailures: failures.toggleFailures,
  };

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
    : rowMenu.point && selectedCount > 1
      ? selectionActions
      : rowMenu.kind === "folder"
        ? folderJobMenuActions(
            rowMenu.job,
            { canRun, pace: uploadPace, failuresOpen: failures.expandedJobId === rowMenu.job.jobId },
            folderHandlers,
          )
        : rowGroups(rowMenu.task, rowMenu.anchor);

  // The open panel reports its height before the first paint; a reset after it would lose the value.
  const [expandedPanelHeight, setExpandedPanelHeight] = useState(0);

  const expandedIndex = useMemo(() => {
    if (!failures.expandedJobId) return -1;
    return visibleRows.findIndex((row) => row.kind === "folder" && row.job.jobId === failures.expandedJobId);
  }, [visibleRows, failures.expandedJobId]);

  const windowed = useWindowedList(
    visibleRows.length,
    56,
    expandedIndex >= 0 ? { index: expandedIndex, height: expandedPanelHeight } : undefined,
  );
  const {
    itemRefs, handleArrowNav, registerRef, handleFocusCapture, rememberFocus, focusNearest,
  } = useTaskListNavigation(visibleIds, windowed.scrollToIndex);

  const handleFilter = (filter: TransferFilter) => {
    updateTransfers((prev) => setTransferFilter(prev, filter));
    onFilterChange?.(filter);
  };
  const handleRetryLoad = () => {
    updateTransfers((prev) => beginTransfersReload(prev));
    setSyncEpoch((n) => n + 1);
  };

  const handleClearKey = useBlankClickClear(page, clearSelection);
  const filterOptions: readonly TransferFilter[] = upload
    ? ["all", "active", "completed", "failed"]
    : ["active", "completed"];
  const filterLabel = (filter: TransferFilter): string => {
    if (filter === "all") return uploadLabels.all;
    if (filter === "failed") return uploadLabels.failed;
    if (upload && filter === "active") return uploadLabels.active;
    return zhCN.transfers.filter[filter];
  };
  const filterChips = (
    <FilterChips ariaLabel={zhCN.transfers.filterGroupLabel}>
      {filterOptions.map((filter) => (
        <FilterChip key={filter} selected={state.filter === filter} className="mp-press"
          onClick={() => handleFilter(filter)}>
          {filterLabel(filter)}
        </FilterChip>
      ))}
    </FilterChips>
  );

  const pauseAll = () => {
    if (upload && folderJobs.some((job) => isFolderJobActive(job))) {
      runFolderControl([], "pause");
    }
    if (pauseCandidates.length > 0) {
      runControl(pauseCandidates.map((task) => task.transferId), "pause");
    }
  };
  const hasResumableFolder = folderJobs.some((job) =>
    job.state === "paused" || (job.state === "stopped" && !isFolderJobCancelOnly(job)),
  );
  const resumeAll = () => {
    if (upload && (uploadPace.state === "closed" || hasResumableFolder)) {
      runFolderControl([], "resume");
    }
    if (resumeCandidates.length > 0) {
      runControl(resumeCandidates.map((task) => task.transferId), "resume");
    }
  };
  const clearCompletedFolders = () => {
    const cleanDoneIds = folderJobs
      .filter((job) => job.state === "done" && job.filesFailed === 0)
      .map((job) => job.jobId);
    if (cleanDoneIds.length > 0) runFolderControl(cleanDoneIds, "remove");
  };

  const canPauseAny = pauseCandidates.length > 0 || (upload && canStillSendFolderJobs(folderJobs, uploadPace));
  const canResumeAny = resumeCandidates.length > 0
    || (upload && (uploadPace.state === "closed" || hasResumableFolder));

  // A refresh reads a new snapshot and keeps the rows; only a failed page starts over with 正在读取.
  const refresh = () => (state.loadStatus === "error" ? handleRetryLoad() : setSyncEpoch((n) => n + 1));
  const pageMenu = usePagePanel({
    page, menuLabel: zhCN.transfers.blankMenuLabel,
    commands: [
      refreshCommand({ label: zhCN.files.refreshLabel, disabled: state.loadStatus === "loading", onSelect: refresh }),
      selectAllCommand({ ids: visibleIds, selectedIds: selectedRowIds, onChange: selectIds, label: zhCN.shell.components.selectAllLabel }),
      { id: "pause-all", icon: "pause", label: zhCN.transfers.pauseAll, disabled: !canPauseAny, onSelect: pauseAll },
      canRun && { id: "resume-all", icon: "play", label: zhCN.transfers.resumeAll, disabled: !canResumeAny, onSelect: resumeAll },
    ],
    selection: { count: selectedCount, onDelete: deleteSelected },
  });
  const pageActions = (
    <SelectAllButton ids={visibleIds} selectedIds={selectedRowIds} label={zhCN.shell.components.selectAllLabel}
      onChange={selectIds} disabled={visibleRows.length === 0} />
  );
  // When folder jobs are present, batch pause/resume/clear live in UploadFolderSummary;
  // single-upload and download views keep them in the title row (TOP-R2b).
  const pauseResumeActions = hasFolderJobs ? null : compactActions ? (
    <>
      <IconButton size="sm" label={zhCN.transfers.pauseAll} disabled={pauseCandidates.length === 0} onClick={pauseAll}>
        <Icon name="pause" size={16} />
      </IconButton>
      {canRun ? (
        <IconButton size="sm" label={zhCN.transfers.resumeAll} disabled={resumeCandidates.length === 0} onClick={resumeAll}>
          <Icon name="play" size={16} />
        </IconButton>
      ) : null}
    </>
  ) : (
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
      {selectedCount > 0 ? (
        <div className="mp-header-actions">
          {compactSelection ? (
            <IconButton size="sm" tone="danger" label={deleteLabel} onClick={deleteSelected}><Icon name="trash" size={16} /></IconButton>
          ) : (
            <HeaderActionButton tone="danger"
              onClick={deleteSelected}>
              <Icon name="trash" size={14} />
              <span>{deleteLabel}</span>
            </HeaderActionButton>
          )}
        </div>
      ) : null}
      {/* SEL-A01 (CONS-R1): the count and every bulk target read the one visible-intersected set. */}
      <SelectionSummary count={selectedCount}
        text={compactSelection ? String(selectedCount) : zhCN.transfers.selectionCountText(selectedCount)}
        ariaLabel={zhCN.transfers.selectionCountText(selectedCount)} clearLabel={zhCN.bubble.clearSelection}
        onClear={clearSelection} />
    </div>
  );
  // AUD-R07: one Set per render keeps row selection O(1) on thousand-item queues.
  const selectedIdSet = new Set(state.selectedIds);
  const showLoading = state.loadStatus === "loading" && !hasFolderJobs;
  const showError = state.loadStatus === "error" && !hasFolderJobs;
  const listAriaLabel = hasFolderJobs ? uploadLabels.folderListAria : zhCN.transfers.collectionAriaLabel;
  const expandedInSlice = expandedIndex >= windowed.start && expandedIndex < windowed.end;
  const expandedRow = expandedInSlice ? visibleRows[expandedIndex] : undefined;
  const expandedJob = expandedRow?.kind === "folder" ? expandedRow.job : null;
  const failureList = expandedJob ? failures.list : null;

  const renderVisibleRow = (row: VisibleRow) => {
    if (row.kind === "folder") {
      const { job } = row;
      const failuresOpen = failures.expandedJobId === job.jobId;
      return (
        <TaskRow
          key={row.id}
          taskId={row.id}
          name={job.name}
          category="folder"
          metaText={folderJobMetaText(job)}
          state={folderJobTaskRowState(job)}
          selected={selectedFolderIdSet.has(job.jobId)}
          expanded={failuresOpen}
          selectItemLabel={zhCN.shell.components.selectItem}
          onSelect={(_id, additive) => selectFolderRow(job.jobId, additive)}
          onContextMenu={(_id, anchor, x, y) => {
            rememberFocus(row.id);
            if (!selectedFolderIdSet.has(job.jobId)) selectFolderRow(job.jobId, false);
            setRowMenu({ kind: "folder", job, anchor, point: { x, y } });
          }}
          onArrowNav={handleArrowNav}
          itemRef={registerRef(row.id)}
          trailing={<FolderJobStatus job={job} pace={uploadPace} />}
          actions={
            <FolderJobButtons
              job={job}
              pace={uploadPace}
              canRun={canRun}
              failuresOpen={failuresOpen}
              onMore={(anchor) => {
                rememberFocus(row.id);
                setRowMenu({ kind: "folder", job, anchor });
              }}
              handlers={folderHandlers}
            />
          }
        />
      );
    }
    const { task } = row;
    return (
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
        onSelect={selectTaskRow}
        onContextMenu={(id, anchor, x, y) => {
          rememberFocus(id);
          if (!selectedIdSet.has(id)) selectTaskRow(id, false);
          setRowMenu({ kind: "task", task, anchor, point: { x, y } });
        }}
        onArrowNav={handleArrowNav}
        itemRef={registerRef(task.transferId)}
        trailing={<TaskStatus task={task} now={now} />}
        actions={<TransferRowButtons task={task} actions={rowGroups(task, null)[0] ?? []}
          onMore={(anchor) => {
            rememberFocus(task.transferId);
            setRowMenu({ kind: "task", task, anchor });
          }} />}
      />
    );
  };

  return (
    <div ref={page} className="mp-transfers-page mp-page">
      <PageHeader
        title={zhCN.transfers.title}
        meta={undefined}
        controls={segments}
        controlsPlacement="start"
        rightSlot={headerEnd}
        filters={<div className="mp-transfers-filter-row">
          {filterChips}
          {!hasFolderJobs ? <TransferTotalSpeed tasks={currentTasks} upload={upload} /> : null}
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

      {showFolderSummary ? (
        <UploadFolderSummary
          jobs={folderJobs}
          total={uploadFolderTotal}
          pace={uploadPace}
          canRun={canRun}
          now={now}
          onPauseAll={pauseAll}
          onResumeAll={resumeAll}
          onClearCompleted={clearCompletedFolders}
        />
      ) : null}

      {showLoading ? (
        <LoadingState label={zhCN.transfers.loadingTitle} />
      ) : showError ? (
        <ErrorState title={zhCN.transfers.loadErrorTitle}
          description={upload && state.error?.messageKey === "transfer.sync_failed"
            ? uploadLabels.syncFailed : resolveMessage(state.error?.messageKey ?? "ipc.failed")}
          retryLabel={zhCN.transfers.retryLoad}
          onRetry={handleRetryLoad} />
      ) : visibleRows.length === 0 ? (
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
        <div
          ref={windowed.ref}
          style={windowed.style}
          className="mp-task-list mp-glass-panel"
          role={expandedJob ? undefined : "listbox"}
          aria-multiselectable={expandedJob ? undefined : "true"}
          aria-label={expandedJob ? undefined : listAriaLabel}
          onFocusCapture={handleFocusCapture}
          onKeyDown={(event) => {
            handleClearKey(event);
            if (event.key === "Home" || event.key === "End") {
              event.preventDefault();
              const target = event.key === "End" ? visibleRows.at(-1) : visibleRows[0];
              if (target) {
                const index = event.key === "End" ? visibleRows.length - 1 : 0;
                const element = itemRefs.current.get(target.id);
                if (element) element.focus();
                else { windowed.scrollToIndex(index); requestAnimationFrame(() => itemRefs.current.get(target.id)?.focus()); }
              }
            }
          }}
        >
          {/* F14: keep role="region" outside role="listbox" with identical layout when expanded. */}
          {expandedJob ? (
            <>
              <div role="listbox" aria-multiselectable="true" aria-label={listAriaLabel}>
                {visibleRows.slice(windowed.start, expandedIndex + 1).map(renderVisibleRow)}
              </div>
              <FolderFailuresPanel
                job={expandedJob}
                items={failureList?.items ?? []}
                nextCursor={failureList?.nextCursor ?? null}
                loading={failureList?.loading ?? false}
                error={failureList?.error ?? null}
                canRun={canRun}
                onRetryFailed={folderHandlers.onRetryFailed}
                onLoadMore={failures.loadMoreFailures}
                onRetryLoad={failures.retryLoadFailures}
                onHeightChange={setExpandedPanelHeight}
              />
              {expandedIndex + 1 < windowed.end ? (
                <div role="listbox" aria-multiselectable="true" aria-label={listAriaLabel}>
                  {visibleRows.slice(expandedIndex + 1, windowed.end).map(renderVisibleRow)}
                </div>
              ) : null}
            </>
          ) : (
            visibleRows.slice(windowed.start, windowed.end).map(renderVisibleRow)
          )}
        </div>
      )}
      {/* CON-R-2 (CONS-R5) / F8: return focus to the anchor, or to the nearest surviving row if removed. */}
      {rowMenu ? <DriveMenu className="mp-context-menu" label={zhCN.transfers.menuLabel} anchor={rowMenu.anchor}
        placement={rowMenu.point ? "bottom-start" : "bottom-end"} point={rowMenu.point}
        onClose={(restore) => {
          if (restore) {
            if (rowMenu.anchor.isConnected) rowMenu.anchor.focus({ preventScroll: true });
            else focusNearest();
          }
          setRowMenu(null);
        }}>
        <SelectionActionMenuItems groups={rowMenuGroups} onSelect={(action) => { setRowMenu(null); action.onSelect(); }} />
      </DriveMenu> : null}
      {pageMenu}
      </div>
      <SelectionActionBar menuLabel={zhCN.shell.components.selectionMenuLabel} open={selectedCount > 0} groups={selectionActions} />

      {upload && canRun && retryCandidates.length > 0 ? (
        <Button variant="primary" onClick={() => runControl(retryCandidates.map((task) => task.transferId), "retry")}>
          {uploadLabels.retryFailed}
        </Button>
      ) : null}
      <div className="mp-sr-only" aria-live="polite">
        {state.loadStatus === "ready" || hasFolderJobs ? upload ? zhCN.transfers.liveSummaryUpload(activeCount, completedCount)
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

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { FilterChip, FilterChips } from "../../components/FilterChips";
import { useNarrowerThan } from "../../components/useNarrowerThan";
import { useTaskListNavigation } from "../../components/useTaskListNavigation";
import { useWindowedList } from "../../components/useWindowedList";
import { Button, EmptyState, ErrorState, HeaderActionButton, Icon, IconButton, InlineNotice, LoadingState, PageHeader, queryPageHeading, SelectAllButton, selectInList, SelectionActionBar, SelectionActionMenuItems, SelectionSummary, TaskRow, type SelectionAction } from "../../components";
import { refreshCommand, selectAllCommand, usePagePanel } from "../../components/page";
import { useBlankClickClear } from "../../components/useBlankClickClear";
import { DriveMenu } from "../../components/DriveMenu";
import { formatCount } from "../../domain/format";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { formatBytes } from "./state/format";
import { TransferDeleteDialog } from "./dialogs/TransferDeleteDialog";
import { TaskStatus } from "./components/TaskStatus";
import { transferRowActions, TransferRowButtons } from "./components/transferRowActions";
import { TransferTotalSpeed } from "./components/TransferTotalSpeed";
import { UploadFolderSummary } from "./components/UploadFolderSummary";
import {
  canOpenFolderFiles,
  FolderJobButtons,
  FolderJobStatus,
  folderJobMenuActions,
  folderJobMetaText,
  folderJobTaskRowState,
  type FolderJobHandlers,
} from "./components/FolderJobRow";
import {
  FolderFilesPage,
  useFolderFilesViewState,
  type FolderFilesScrollPlaces,
  type TransfersFolderFilesView,
} from "./folderFiles";
import { useTransferControls } from "./hooks/useTransferControls";
import type { ControlSettlement } from "./hooks/useTransferControls";
import { useTransfersSubscription } from "./hooks/useTransfersSubscription";
import { useVisibleTransfers } from "./hooks/useVisibleTransfers";
import { useFolderJobsState } from "./hooks/useFolderJobsState";
import {
  beginTransfersReload,
  replaceTransferSelection,
  setTransferFilter,
  visibleTransferTasks,
} from "./state/reducer";
import { effectiveUploadKind, type UploadKind } from "./state/uploadKind";
import {
  canStillSendFolderJobs,
  folderRowId,
  isFolderJobActive,
  isFolderJobCancelOnly,
  jobIdFromRowId,
  visibleFolderJobs,
  type UploadFolderFileFilter,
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
/** Page widths that hold four segments beside a selection: with every label, and with 全部暂停 and 全部开始 as icons. */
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
  folderFilesView?: TransfersFolderFilesView;
  folderFilesScrollRef?: RefObject<FolderFilesScrollPlaces>;
  onFolderFilesViewChange?: (updater: (prev: TransfersFolderFilesView) => TransfersFolderFilesView) => void;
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
  folderFilesView,
  folderFilesScrollRef,
  onFolderFilesViewChange,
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
  const [deleteSelection, setDeleteSelection] = useState<{ tasks: TransferTask[]; origin?: HTMLElement | null } | null>(null);
  const [rowMenu, setRowMenu] = useState<RowMenuTarget | null>(null);
  const [selectedFolderIds, setSelectedFolderIds] = useState<string[]>([]);
  const [uploadKind, setUploadKind] = useState<UploadKind | null>(null);
  const localFolderView = useFolderFilesViewState(sessionId);
  const activeFolderView = folderFilesView ?? localFolderView.view;
  const setFolderView = onFolderFilesViewChange ?? localFolderView.setView;
  const activeScrollRef = folderFilesScrollRef ?? localFolderView.scrollRef;
  const page = useRef<HTMLDivElement>(null);
  const anchor = useRef<string | null>(null);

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

  const visibleFolders = useMemo(
    () => (upload ? visibleFolderJobs(folderJobs, state.filter, removingFolderIds) : []),
    [upload, folderJobs, state.filter, removingFolderIds],
  );
  const visible = useMemo(() => visibleTransferTasks(state), [state]);
  const effectiveKind = upload ? effectiveUploadKind(uploadKind, visibleFolders.length, visible.length) : null;
  const {
    shownTasks, currentTasks, selectedTasks, pauseCandidates, resumeCandidates,
    retryCandidates, activeCount: taskActiveCount, completedCount: taskCompletedCount,
  } = useVisibleTransfers({ state, queueKind, upload, busyIds, visible, uploadKind: effectiveKind });
  const shownFolders = useMemo(
    () => effectiveKind === "files" ? [] : visibleFolders,
    [effectiveKind, visibleFolders],
  );
  const singleFiles = useMemo(
    () => upload
      ? currentTasks.filter((task) => !state.optimisticRemoving.has(task.transferId)).length
      : 0,
    [currentTasks, state.optimisticRemoving, upload],
  );

  const openFolderJob = useMemo(
    () => (upload && activeFolderView.jobId
      ? folderJobs.find((job) => job.jobId === activeFolderView.jobId) ?? null
      : null),
    [upload, activeFolderView.jobId, folderJobs],
  );

  // LC-106 R4: when the open folder leaves the list (cancelled, removed), go back automatically.
  const seenOpenJobIdRef = useRef<string | null>(null);
  useEffect(() => {
    if (!upload || !activeFolderView.jobId) {
      seenOpenJobIdRef.current = null;
      return;
    }
    if (folderJobs.some((job) => job.jobId === activeFolderView.jobId)) {
      seenOpenJobIdRef.current = activeFolderView.jobId;
      return;
    }
    if (seenOpenJobIdRef.current === activeFolderView.jobId || folderJobs.length > 0) {
      seenOpenJobIdRef.current = null;
      activeScrollRef.current.scrollTop = 0;
      setFolderView((prev) => ({ ...prev, jobId: null, filter: null }));
    }
  }, [upload, activeFolderView.jobId, folderJobs, setFolderView, activeScrollRef]);

  const openFolderFiles = (job: UploadFolderJob) => {
    if (!canOpenFolderFiles(job)) return;
    const scroller = page.current?.closest<HTMLElement>(".mp-content-scroll");
    activeScrollRef.current.listScrollTop = scroller ? Math.max(0, scroller.scrollTop) : activeScrollRef.current.listScrollTop;
    activeScrollRef.current.scrollTop = 0;
    const defaultFilter: UploadFolderFileFilter = job.filesFailed > 0 ? "failed" : "all";
    setFolderView((prev) => ({
      ...prev,
      jobId: job.jobId,
      filter: defaultFilter,
    }));
  };

  const closeFolderFiles = () => {
    activeScrollRef.current.scrollTop = 0;
    setFolderView((prev) => ({ ...prev, jobId: null, filter: null }));
  };

  // Restore the list scroll place (including 0) in layout phase when returning from FolderFilesPage.
  const wasViewingFolderRef = useRef(Boolean(openFolderJob));
  useLayoutEffect(() => {
    const viewingFolder = Boolean(openFolderJob);
    if (wasViewingFolderRef.current && !viewingFolder) {
      const scroller = page.current?.closest<HTMLElement>(".mp-content-scroll");
      if (scroller) scroller.scrollTop = activeScrollRef.current.listScrollTop;
    }
    wasViewingFolderRef.current = viewingFolder;
  }, [openFolderJob, activeScrollRef]);

  const requestDelete = (tasks: TransferTask[], origin?: HTMLElement | null) => {
    const pending = tasks.filter((task) => task.pendingKind);
    const persistent = tasks.filter((task) => !task.pendingKind);
    if (pending.length > 0) onRemovePendingRows(pending);
    if (persistent.length > 0) setDeleteSelection({ tasks: persistent, origin });
  };

  const compactActions = useNarrowerThan(page, LABELLED_ACTIONS_WIDTH);
  const compactSelection = useNarrowerThan(page, FULL_SELECTION_WIDTH);

  // A dialog that closes with the way in gives its focus back in the same flush, before this runs.
  useEffect(() => { onPageReady(page.current); }, [onPageReady]);

  // CONS-R1: hidden rows leave both local folder selection and reducer task selection.
  useEffect(() => {
    const visibleFolderSet = new Set(shownFolders.map((job) => job.jobId));
    setSelectedFolderIds((prev) => {
      const next = prev.filter((id) => visibleFolderSet.has(id));
      return next.length === prev.length ? prev : next;
    });
    const visibleTaskSet = new Set(shownTasks.map((task) => task.transferId));
    updateTransfers((prev) => {
      const next = prev.selectedIds.filter((id) => visibleTaskSet.has(id));
      return next.length === prev.selectedIds.length ? prev : replaceTransferSelection(prev, next);
    });
  }, [shownFolders, shownTasks, updateTransfers]);

  const selectedFolderIdSet = useMemo(() => new Set(selectedFolderIds), [selectedFolderIds]);
  const selectedFolderJobs = useMemo(
    () => shownFolders.filter((job) => selectedFolderIdSet.has(job.jobId)),
    [shownFolders, selectedFolderIdSet],
  );

  const visibleRows = useMemo<VisibleRow[]>(() => [
    ...shownFolders.map((job): VisibleRow => ({ kind: "folder", id: folderRowId(job.jobId), job })),
    ...shownTasks.map((task): VisibleRow => ({ kind: "task", id: task.transferId, task })),
  ], [shownFolders, shownTasks]);

  const visibleIds = useMemo(() => visibleRows.map((row) => row.id), [visibleRows]);
  const visibleIdSet = useMemo(() => new Set(visibleIds), [visibleIds]);
  const selectedRowIds = useMemo(
    () => [...selectedFolderIds.map(folderRowId), ...state.selectedIds].filter((id) => visibleIdSet.has(id)),
    [selectedFolderIds, state.selectedIds, visibleIdSet],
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
    anchor.current = null;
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

  const selectRow = (rowId: string, additive: boolean, range = false) => {
    const next = selectInList(
      visibleIds,
      { selectedIds: selectedRowIds, anchorId: anchor.current },
      rowId,
      { additive, range },
    );
    anchor.current = next.anchorId;
    selectIds(next.selectedIds);
  };

  useEffect(() => {
    anchor.current = null;
  }, [state.filter, queueKind, uploadKind, effectiveKind]);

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
    onViewFiles: openFolderFiles,
    onPause: (jobId) => runFolderControl([jobId], "pause"),
    onResume: (jobId) => runFolderControl([jobId], "resume"),
    onCancel: (jobId) => runFolderControl([jobId], "cancel"),
    onRetryFailed: (jobId) => runFolderControl([jobId], "retry_failed"),
    onRemove: (jobId) => runFolderControl([jobId], "remove"),
  };

  // CONS-R4: a right click on one of several selected rows acts on them all; every other row menu
  // (right click or the … button) holds the actions of its own row.
  const rowGroups = (task: TransferTask, origin?: HTMLElement | null) => transferRowActions(task, { upload, canRun }, {
    onRetryPending,
    onControl: (id, action) => runControl([id], action),
    onReconcile: onReconcileUpload ? (id) => void reconcile(id) : undefined,
    onReselect: onReselectUpload,
    onReveal: !upload || onOpenUploadFolder ? (target) => {
      if (upload && target.targetFolderId) onOpenUploadFolder?.(target.targetFolderId, target.name);
      else if (!upload) handleReveal(target);
    } : undefined,
    onDelete: (target) => requestDelete([target], origin),
  });
  const rowMenuGroups = !rowMenu ? []
    : rowMenu.point && selectedCount > 1 && (rowMenu.kind === "folder" ? selectedFolderIdSet.has(rowMenu.job.jobId) : state.selectedIds.includes(rowMenu.task.transferId))
      ? selectionActions
    : rowMenu.kind === "folder"
        ? folderJobMenuActions(
            rowMenu.job,
            { canRun, pace: uploadPace },
            folderHandlers,
          )
        : rowGroups(rowMenu.task, rowMenu.anchor);

  const windowed = useWindowedList(visibleRows.length, 56);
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
  const handleUploadKind = (kind: UploadKind) => {
    setUploadKind(effectiveKind === kind ? null : kind);
  };
  const kindChips = upload && visibleFolders.length > 0 && visible.length > 0 ? (
    <FilterChips ariaLabel={uploadLabels.kindFilterLabel}>
      {(["folders", "files"] as const).map((kind) => (
        <FilterChip key={kind} selected={effectiveKind === kind} className="mp-press"
          onClick={() => handleUploadKind(kind)}>
          {kind === "folders"
            ? uploadLabels.folderKind(formatCount(visibleFolders.length))
            : uploadLabels.singleFileKind(formatCount(visible.length))}
        </FilterChip>
      ))}
    </FilterChips>
  ) : null;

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

  const canPauseAny = pauseCandidates.length > 0
    || (upload && canStillSendFolderJobs(folderJobs, uploadPace));
  const canResumeAny = canRun && (resumeCandidates.length > 0
    || (upload && (uploadPace.state === "closed" || hasResumableFolder)));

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
      <IconButton size="sm" label={zhCN.transfers.pauseAll} disabled={!canPauseAny} onClick={pauseAll}>
        <Icon name="pause" size={16} />
      </IconButton>
      {canRun ? (
        <IconButton size="sm" label={zhCN.transfers.resumeAll} disabled={!canResumeAny} onClick={resumeAll}>
          <Icon name="play" size={16} />
        </IconButton>
      ) : null}
    </>
  ) : (
    <>
      <HeaderActionButton disabled={!canPauseAny} onClick={pauseAll}>
        <Icon name="pause" size={14} />
        <span>{zhCN.transfers.pauseAll}</span>
      </HeaderActionButton>
      {canRun ? (
        <HeaderActionButton disabled={!canResumeAny} onClick={resumeAll}>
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

  const renderVisibleRow = (row: VisibleRow) => {
    if (row.kind === "folder") {
      const { job } = row;
      return (
        <TaskRow
          key={row.id}
          taskId={row.id}
          name={job.name}
          category="folder"
          metaText={folderJobMetaText(job)}
          state={folderJobTaskRowState(job)}
          selected={selectedFolderIdSet.has(job.jobId)}
          selectItemLabel={zhCN.shell.components.selectItem}
          onSelect={(_id, additive, range) => selectRow(folderRowId(job.jobId), additive, range)}
          onDoubleClick={canOpenFolderFiles(job) ? () => openFolderFiles(job) : undefined}
          onActivate={canOpenFolderFiles(job) ? () => openFolderFiles(job) : undefined}
          onContextMenu={(_id, menuAnchor, x, y) => {
            rememberFocus(row.id);
            if (!selectedFolderIdSet.has(job.jobId)) selectRow(folderRowId(job.jobId), false);
            setRowMenu({ kind: "folder", job, anchor: menuAnchor, point: { x, y } });
          }}
          onArrowNav={handleArrowNav}
          itemRef={registerRef(row.id)}
          trailing={<FolderJobStatus job={job} pace={uploadPace} />}
          actions={
            <FolderJobButtons
              job={job}
              pace={uploadPace}
              canRun={canRun}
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
        onSelect={selectRow}
        onContextMenu={(id, menuAnchor, x, y) => {
          rememberFocus(id);
          if (!selectedIdSet.has(id)) selectRow(id, false);
          setRowMenu({ kind: "task", task, anchor: menuAnchor, point: { x, y } });
        }}
        onArrowNav={handleArrowNav}
        itemRef={registerRef(task.transferId)}
        trailing={<TaskStatus task={task} now={now} />}
        actions={<TransferRowButtons task={task} actions={rowGroups(task).flat()} />}
      />
    );
  };

  if (openFolderJob) {
    const activeFilter: UploadFolderFileFilter = activeFolderView.filter ?? (openFolderJob.filesFailed > 0 ? "failed" : "all");
    return (
      <FolderFilesPage
        sessionId={sessionId}
        job={openFolderJob}
        pace={uploadPace}
        canRun={canRun}
        filter={activeFilter}
        initialScrollTop={activeScrollRef.current.scrollTop}
        folderJobsPort={folderJobsPort}
        onFilterChange={(next) => {
          activeScrollRef.current.scrollTop = 0;
          setFolderView((prev) => ({ ...prev, filter: next }));
        }}
        onScrollTopChange={(scrollTop) => {
          activeScrollRef.current.scrollTop = scrollTop;
        }}
        onBack={closeFolderFiles}
        onPause={folderHandlers.onPause}
        onResume={folderHandlers.onResume}
        onRetryFailed={folderHandlers.onRetryFailed}
        onOpenFolder={folderHandlers.onOpenFolder}
        onSessionChanged={onSessionChanged}
        now={now}
      />
    );
  }

  return (
    <div ref={page} className="mp-transfers-page mp-page">
      <PageHeader
        title={zhCN.transfers.title}
        meta={undefined}
        controls={segments}
        controlsPlacement="start"
        rightSlot={headerEnd}
        filters={<div className="mp-transfers-filter-row">
          <div className="mp-transfers-filter-groups">
            {filterChips}
            {kindChips}
          </div>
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
          canPauseAll={canPauseAny}
          canResumeAll={canResumeAny}
          singleFiles={singleFiles}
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
          className={`mp-task-list mp-glass-panel${selectedCount > 0 ? " mp-selecting" : ""}`}
          role="listbox"
          aria-multiselectable="true"
          aria-label={listAriaLabel}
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
          {visibleRows.slice(windowed.start, windowed.end).map(renderVisibleRow)}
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

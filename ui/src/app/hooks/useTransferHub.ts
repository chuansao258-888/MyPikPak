import { useCallback, useEffect, useMemo, useRef, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import { useOptionalFeedback } from "../../components/feedback";
import type { CloudSnapshot } from "../../domain/cloud";
import type { DrivePortError } from "../../domain/drive";
import { byNewestEnd } from "../../domain/queues";
import type { CloudPort } from "../../features/cloud-downloads";
import type { DriveEntry } from "../../features/files";
import type { QueueSectionSummary, QueueSummary } from "../../features/floating-bubble";
import {
  EMPTY_UPLOAD_FOLDER_TOTAL,
  EMPTY_UPLOAD_PACE,
  applyFolderEnqueued,
  applyFolderSnapshot,
  applyFolderStreamEvent,
  createFolderSyncState,
  folderRowId,
  countsAsTransfer,
  isFolderJobActive,
  isFolderJobFailed,
  parseTransferPortError,
  transferFailureMessageKey,
  type EnqueueResult,
  type FolderSyncState,
  type TransferFilter,
  type TransferPort,
  type TransferStateName,
  type TransferTask,
  type UploadFolderJob,
  type UploadFolderJobsPort,
  type UploadFolderScanEvent,
  type UploadFolderTotal,
  type UploadFolders,
  type UploadPace,
} from "../../features/transfers";
import { createQueueHub } from "../../ipc/queueHub";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import type { AppRoute } from "../routes";
import { applyOptimisticTransfers, clearOptimisticTransfers, setOptimisticTransfersBatch, type OptimisticTransferMap } from "./optimisticTransfers";
import { FOLDER_QUOTA_REFRESH_MIN_MS } from "./useStorageRefresh";
import { clearPendingDownload, findPendingDownload, markPendingDownload, revokeRequestId, upsertPendingDownload, type PendingDownload } from "./pendingDownloads";

type EnqueueAck = () => (() => void) | void;

const BUBBLE_FOLDER_LIMIT = 50;
const MAX_FOLDER_RESYNC_RETRIES = 2;

interface UseTransferHubOptions {
  sessionId: string | undefined;
  activeSessionIdRef: MutableRefObject<string | null>;
  transferPort?: TransferPort;
  folderJobsPort?: UploadFolderJobsPort;
  onFolderScan?: (event: UploadFolderScanEvent) => void;
  canDownload: boolean;
  canUpload: boolean;
  cloudPort?: CloudPort;
  canListCloud: boolean;
  cloudSnapshot: CloudSnapshot | null;
  askBeforeDownload?: boolean;
  setActivePage: Dispatch<SetStateAction<AppRoute>>;
  setContentRevision: Dispatch<SetStateAction<number>>;
  onSessionChanged?: (error: DrivePortError, expectedSessionId: string) => void;
  /** ACC-Q01: quota refresh after uploads turn completed; TRF-U06 coalesces
   * uploads' completions to at most one call per second (no contentRevision
   * bump — the listing refreshes from the published DriveChange). */
  onUploadCompleted?: () => void;
  /** UX-1: show in-place feedback toast instead of jumping to transfers page; returns its toast key. */
  onEnqueuedNotice?: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => number | void;
  /** UX-01: withdraw the optimistic enqueue toast when the enqueue is fully rejected or fails. */
  onWithdrawNotice?: (key: number) => void;
}

export function useTransferHub({
  sessionId,
  activeSessionIdRef,
  transferPort,
  folderJobsPort,
  onFolderScan,
  canDownload,
  canUpload,
  cloudPort,
  canListCloud,
  cloudSnapshot,
  askBeforeDownload = true,
  setActivePage,
  onSessionChanged = () => undefined,
  onUploadCompleted,
  onEnqueuedNotice,
  onWithdrawNotice,
}: UseTransferHubOptions) {
  const [downloadRequest, setDownloadRequest] = useState<{ entries: DriveEntry[]; onEnqueued?: EnqueueAck } | null>(null);
  const feedback = useOptionalFeedback();
  const acknowledgedRef = useRef<Set<string>>(new Set());
  const rollbacksRef = useRef<Map<string, () => void>>(new Map());
  const enqueueNoticeKeysRef = useRef<Map<string, number>>(new Map());
  const [transferNotice, setTransferNotice] = useState<string | null>(null);
  const [transferSnapshotReady, setTransferSnapshotReady] = useState(false);
  const [queueKind, setQueueKind] = useState<"upload" | "download">("download");
  const [transferFilter, setTransferFilter] = useState<TransferFilter | undefined>();
  const [transferEpoch, setTransferEpoch] = useState(0);
  const [transferTasks, setTransferTasks] = useState<TransferTask[]>([]);
  const [folderJobs, setFolderJobs] = useState<UploadFolderJob[]>([]);
  const [uploadPace, setUploadPace] = useState<UploadPace>(EMPTY_UPLOAD_PACE);
  const [uploadFolderTotal, setUploadFolderTotal] = useState<UploadFolderTotal>(EMPTY_UPLOAD_FOLDER_TOTAL);
  const folderSyncRef = useRef<FolderSyncState>(createFolderSyncState());
  const folderResyncInFlightRef = useRef(false);
  const folderResyncPendingRef = useRef(false);
  const folderResyncAttemptsRef = useRef(0);
  const completedFoldersRef = useRef<Set<string>>(new Set());
  const folderJobsInitializedRef = useRef(false);
  const onFolderScanRef = useRef(onFolderScan);
  onFolderScanRef.current = onFolderScan;
  const onUploadCompletedRef = useRef(onUploadCompleted);
  onUploadCompletedRef.current = onUploadCompleted;
  const uploadCompletedTimerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const folderCompletedTimerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const folderCompletedAtRef = useRef(Number.NEGATIVE_INFINITY);
  const [pendingDownloads, setPendingDownloads] = useState<PendingDownload[]>([]);
  const pendingDownloadsRef = useRef<PendingDownload[]>([]);
  const revokedRequestIdsRef = useRef<Set<string>>(new Set());
  const [optimisticOverrides, setOptimisticOverrides] = useState<OptimisticTransferMap>(new Map());
  const optimisticOverridesRef = useRef<OptimisticTransferMap>(new Map());
  // R04: the last authoritative (un-optimistic) rows and their revision, so a failed
  // control can withdraw its override and fall back to this data instead of guessing.
  const authoritativeTasksRef = useRef<TransferTask[]>([]);
  const authoritativeRevisionRef = useRef(0);
  // R04: a per-id generation token lets a stale settle closure clear only the override
  // it created, never a newer one ("旧操作不得清后发覆盖").
  const optimisticTokensRef = useRef<Map<string, number>>(new Map());
  const optimisticTokenSeqRef = useRef(0);

  const updatePendingDownloads = useCallback((update: (items: PendingDownload[]) => PendingDownload[]) => {
    const next = update(pendingDownloadsRef.current);
    pendingDownloadsRef.current = next;
    setPendingDownloads(next);
  }, []);

  const scheduleUploadCompleted = useCallback(() => {
    if (uploadCompletedTimerRef.current !== undefined) return;
    uploadCompletedTimerRef.current = setTimeout(() => {
      uploadCompletedTimerRef.current = undefined;
      onUploadCompletedRef.current?.();
    }, 1000);
  }, []);

  // LUP-B17: hundreds of folders finish one after the other; the first is told at once,
  // the ones after it together, once a minute.
  const scheduleFolderCompleted = useCallback(() => {
    if (folderCompletedTimerRef.current !== undefined) return;
    const wait = folderCompletedAtRef.current + FOLDER_QUOTA_REFRESH_MIN_MS - Date.now();
    folderCompletedTimerRef.current = setTimeout(() => {
      folderCompletedTimerRef.current = undefined;
      folderCompletedAtRef.current = Date.now();
      onUploadCompletedRef.current?.();
    }, Math.max(1000, wait));
  }, []);

  const cancelUploadCompleted = useCallback(() => {
    for (const ref of [uploadCompletedTimerRef, folderCompletedTimerRef]) {
      if (ref.current !== undefined) clearTimeout(ref.current);
      ref.current = undefined;
    }
  }, []);

  const commitFolderSync = useCallback((next: FolderSyncState) => {
    folderSyncRef.current = next;
    setFolderJobs(next.jobs);
    setUploadPace(next.pace);
    setUploadFolderTotal(next.total);
  }, []);

  // F13: clear id when a job leaves `done` so re-completion after retry triggers quota refresh.
  const syncCompletedFolders = useCallback((jobs: readonly UploadFolderJob[], notify: boolean) => {
    const doneIds = new Set<string>();
    for (const job of jobs) {
      if (job.state === "done") {
        doneIds.add(job.jobId);
        if (!completedFoldersRef.current.has(job.jobId)) {
          completedFoldersRef.current.add(job.jobId);
          if (notify) scheduleFolderCompleted();
        }
      } else {
        completedFoldersRef.current.delete(job.jobId);
      }
    }
    for (const id of [...completedFoldersRef.current]) {
      if (!doneIds.has(id)) completedFoldersRef.current.delete(id);
    }
  }, [scheduleFolderCompleted]);

  const resyncFoldersRef = useRef<() => void>(() => undefined);
  const resyncFolders = useCallback(() => {
    if (!folderJobsPort || !sessionId) return;
    if (folderResyncInFlightRef.current) {
      folderResyncPendingRef.current = true;
      return;
    }
    folderResyncInFlightRef.current = true;
    folderResyncPendingRef.current = false;
    const expected = sessionId;
    void folderJobsPort.getUploadFolders({ expectedSessionId: expected }).then(
      (snapshot) => {
        if (activeSessionIdRef.current !== expected) return;
        const result = applyFolderSnapshot(folderSyncRef.current, snapshot);
        if (result.applied) {
          folderResyncAttemptsRef.current = 0;
          commitFolderSync(result.state);
          syncCompletedFolders(result.state.jobs, folderJobsInitializedRef.current);
          folderJobsInitializedRef.current = true;
        } else if (result.needsResync && folderResyncAttemptsRef.current < MAX_FOLDER_RESYNC_RETRIES) {
          folderResyncAttemptsRef.current += 1;
          folderResyncPendingRef.current = true;
        }
      },
      () => undefined,
    ).finally(() => {
      if (activeSessionIdRef.current !== expected) return;
      folderResyncInFlightRef.current = false;
      if (folderResyncPendingRef.current) {
        folderResyncPendingRef.current = false;
        resyncFoldersRef.current();
      }
    });
  }, [activeSessionIdRef, commitFolderSync, folderJobsPort, sessionId, syncCompletedFolders]);
  resyncFoldersRef.current = resyncFolders;

  const queue = useMemo(() => transferPort && sessionId
    ? createQueueHub(transferPort, sessionId, () => resyncFoldersRef.current()) : transferPort, [transferPort, sessionId]);

  useEffect(() => {
    setQueueKind("download");
    setTransferFilter(undefined);
    setTransferEpoch(0);
    setTransferSnapshotReady(false);
    pendingDownloadsRef.current = [];
    setPendingDownloads([]);
    revokedRequestIdsRef.current = new Set();
    setOptimisticOverrides(new Map());
    optimisticOverridesRef.current = new Map();
    authoritativeTasksRef.current = [];
    authoritativeRevisionRef.current = 0;
    optimisticTokensRef.current = new Map();
    optimisticTokenSeqRef.current = 0;
    acknowledgedRef.current = new Set();
    rollbacksRef.current = new Map();
    enqueueNoticeKeysRef.current = new Map();
    setTransferTasks([]);
    folderSyncRef.current = createFolderSyncState();
    folderResyncInFlightRef.current = false;
    folderResyncPendingRef.current = false;
    folderResyncAttemptsRef.current = 0;
    completedFoldersRef.current = new Set();
    folderJobsInitializedRef.current = false;
    cancelUploadCompleted();
    folderCompletedAtRef.current = Number.NEGATIVE_INFINITY;
    setFolderJobs([]);
    setUploadPace(EMPTY_UPLOAD_PACE);
    setUploadFolderTotal(EMPTY_UPLOAD_FOLDER_TOTAL);
  }, [cancelUploadCompleted, sessionId]);

  useEffect(() => {
    if (!folderJobsPort || !sessionId) return;
    resyncFolders();
  }, [folderJobsPort, sessionId, resyncFolders]);

  useEffect(() => {
    if (!queue || !sessionId) {
      setTransferTasks([]);
      setTransferSnapshotReady(false);
      return;
    }
    let tasks = new Map<string, TransferTask>();
    const completed = new Set<string>();
    let initialized = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const flush = () => {
      if (timer !== undefined) clearTimeout(timer);
      timer = undefined;
      if (activeSessionIdRef.current === sessionId) {
        const raw = [...tasks.values()];
        authoritativeTasksRef.current = raw;
        setTransferTasks(raw);
      }
    };
    const unsubscribe = queue.subscribe({
      expectedSessionId: sessionId,
      onEvent: (event) => {
        if (activeSessionIdRef.current !== event.sessionId) return;
        if (event.kind === "folder_scan") {
          onFolderScanRef.current?.(event);
          return;
        }
        if (event.kind === "pace" || event.kind === "folders") {
          const result = applyFolderStreamEvent(folderSyncRef.current, event);
          folderSyncRef.current = result.state;
          if (result.applied) {
            commitFolderSync(result.state);
            if (event.kind === "folders") {
              folderJobsInitializedRef.current = true;
              for (const id of event.removed) completedFoldersRef.current.delete(id);
              for (const job of event.changed) {
                if (job.state === "done") {
                  if (!completedFoldersRef.current.has(job.jobId)) {
                    completedFoldersRef.current.add(job.jobId);
                    scheduleFolderCompleted();
                  }
                } else {
                  completedFoldersRef.current.delete(job.jobId);
                }
              }
            }
          }
          if (result.needsResync) resyncFoldersRef.current();
          return;
        }
        let immediate = true;
        if (event.kind === "snapshot") {
          tasks = new Map(event.tasks.map((task) => [task.transferId, task]));
          // §2.8: the hub's revision -1 placeholder is not an authoritative snapshot.
          setTransferSnapshotReady(event.revision >= 0);
        } else if (event.kind === "delta") {
          if (event.update.type === "task") {
            const previous = tasks.get(event.update.task.transferId);
            immediate = !previous || previous.state !== event.update.task.state ||
              !["running", "queued", "pausing"].includes(event.update.task.state);
            tasks.set(event.update.task.transferId, event.update.task);
          } else {
            tasks.delete(event.update.transferId);
          }
        } else {
          return;
        }
        if (event.revision >= 0) authoritativeRevisionRef.current = Math.max(authoritativeRevisionRef.current, event.revision);
        const observed = event.kind === "delta" && event.update.type === "task"
          ? [event.update.task] : event.kind === "snapshot" ? event.tasks : [];
        for (const task of observed) {
          if (task.queueKind !== "upload" || task.state !== "completed" || completed.has(task.transferId)) continue;
          completed.add(task.transferId);
          if (initialized) scheduleUploadCompleted();
        }
        initialized = true;
        if (immediate) flush();
        else if (timer === undefined) timer = setTimeout(flush, 200);
      },
    });
    return () => {
      if (timer !== undefined) clearTimeout(timer);
      cancelUploadCompleted();
      unsubscribe();
    };
  }, [activeSessionIdRef, cancelUploadCompleted, commitFolderSync, queue, scheduleFolderCompleted, scheduleUploadCompleted, sessionId]);

  const pendingRows = useMemo<TransferTask[]>(() => pendingDownloads
    .filter((pending) => pending.sessionId === sessionId && !pending.revoked)
    .flatMap((pending) => pending.entries.map((entry) => {
      const failure = pending.failures?.find((item) => item.entryId === entry.id);
      const isRejected = pending.status === "rejected";
      const error = isRejected && failure
        ? { code: failure.code, messageKey: transferFailureMessageKey(failure.code), retry: "manual" as const }
        : pending.status === "notAdded" ? pending.error : undefined;
      return {
        transferId: `pending:${pending.requestId}:${entry.id}`,
        queueKind: "download" as const,
        sourceEntryId: entry.id,
        name: entry.name,
        category: entry.category,
        transferredBytes: 0,
        totalBytes: entry.kind === "file" ? entry.sizeBytes : null,
        speedBytesPerSec: null,
        state: isRejected ? "failed" as const : pending.status === "preparing" ? "preparing" as const : "notAdded" as const,
        destinationLabel: zhCN.shell.app.download,
        completedAt: null,
        canDeleteLocalFile: false,
        pendingKind: pending.status,
        pendingRequestId: pending.requestId,
        pendingEntryIds: pending.entryIds,
        ...(error ? { error } : {}),
      };
    })), [pendingDownloads, sessionId]);
  const hubTransferTasks = useMemo(() => applyOptimisticTransfers(transferTasks, optimisticOverrides), [transferTasks, optimisticOverrides]);
  const transferRows = useMemo(() => [...hubTransferTasks, ...pendingRows], [hubTransferTasks, pendingRows]);

  const reconcileFolderJobs = useCallback((snapshot: UploadFolders) => {
    const result = applyFolderSnapshot(folderSyncRef.current, snapshot);
    if (!result.applied) return;
    commitFolderSync(result.state);
    syncCompletedFolders(result.state.jobs, folderJobsInitializedRef.current);
    folderJobsInitializedRef.current = true;
  }, [commitFolderSync, syncCompletedFolders]);

  const applyEnqueuedFolders = useCallback((folders: readonly UploadFolderJob[]) => {
    if (folders.length === 0) return;
    const next = applyFolderEnqueued(folderSyncRef.current, folders);
    if (next === folderSyncRef.current) return;
    commitFolderSync(next);
  }, [commitFolderSync]);

  const clearHubOptimistic = useCallback((ids: string[]) => {
    const next = clearOptimisticTransfers(optimisticOverridesRef.current, ids);
    if (next !== optimisticOverridesRef.current) {
      optimisticOverridesRef.current = next;
      setOptimisticOverrides(next);
    }
    for (const id of ids) optimisticTokensRef.current.delete(id);
  }, []);

  const reconcileHubSnapshot = useCallback((snapshot: { tasks: TransferTask[]; revision?: number }, settledIds: string[] = []) => {
    if (settledIds.length > 0) {
      const next = clearOptimisticTransfers(optimisticOverridesRef.current, settledIds);
      if (next !== optimisticOverridesRef.current) {
        optimisticOverridesRef.current = next;
        setOptimisticOverrides(next);
      }
      for (const id of settledIds) optimisticTokensRef.current.delete(id);
    }
    const revision = snapshot.revision;
    // R04: only a late command settle can be stale; never let it overwrite fresher authoritative rows.
    if (typeof revision === "number" && revision >= 0) {
      if (revision < authoritativeRevisionRef.current) return;
      authoritativeRevisionRef.current = revision;
    }
    authoritativeTasksRef.current = snapshot.tasks;
    setTransferTasks(snapshot.tasks);
  }, []);

  // R04/R07: apply a whole control batch (one update, single scan) and return a settle closure.
  // The controls lane invokes the closure on every completion path, independent of whether the
  // transfers page is still mounted. Uploads and unknown rows are left untouched.
  const setHubOptimistic = useCallback((changes: ReadonlyMap<string, TransferStateName>) => {
    const capturedSessionId = sessionId;
    const applied = new Map<string, number>();
    const rawIndex = new Map(authoritativeTasksRef.current.map((task) => [task.transferId, task] as const));
    const eligible = new Map<string, TransferStateName>();
    for (const [id, state] of changes) {
      const task = rawIndex.get(id);
      if (!task || task.queueKind === "upload") continue;
      eligible.set(id, state);
      const token = ++optimisticTokenSeqRef.current;
      optimisticTokensRef.current.set(id, token);
      applied.set(id, token);
    }
    if (applied.size > 0) {
      const next = setOptimisticTransfersBatch(optimisticOverridesRef.current, eligible);
      optimisticOverridesRef.current = next;
      setOptimisticOverrides(next);
    }
    return (snapshot: { tasks: TransferTask[]; revision?: number } | null) => {
      if (activeSessionIdRef.current !== capturedSessionId) return;
      const settledIds = [...applied]
        .filter(([id, token]) => optimisticTokensRef.current.get(id) === token)
        .map(([id]) => id);
      if (settledIds.length > 0) {
        const next = clearOptimisticTransfers(optimisticOverridesRef.current, settledIds);
        if (next !== optimisticOverridesRef.current) {
          optimisticOverridesRef.current = next;
          setOptimisticOverrides(next);
        }
        for (const id of settledIds) optimisticTokensRef.current.delete(id);
      }
      if (!snapshot) {
        // R04: the read-only snapshot also failed, so keep the last authoritative rows and just withdraw.
        setTransferTasks(authoritativeTasksRef.current);
        return;
      }
      reconcileHubSnapshot(snapshot);
    };
  }, [activeSessionIdRef, reconcileHubSnapshot, sessionId]);

  const queueSummary = useMemo<QueueSummary | null>(() => {
    if (!sessionId) return null;
    // BUB-2a: every tab carries its full list; the panel scrolls instead of
    // truncating, so nothing is silently hidden from the bubble.
    const sectionFor = (kind: "upload" | "download"): QueueSectionSummary => {
      const actualScoped = hubTransferTasks.filter((task) => (task.queueKind ?? "download") === kind);
      const scoped = kind === "download" ? [...actualScoped, ...pendingRows] : actualScoped;
      const active = scoped.filter((task) =>
        task.state === "preparing" || task.state === "queued" || task.state === "running" || task.state === "pausing");
      const taskRecent = active.map((task) => ({
        taskId: task.transferId,
        ...(task.pendingRequestId ? { pendingRequestId: task.pendingRequestId } : {}),
        name: task.name,
        state: task.state,
        source: kind,
        progressPercent: task.totalBytes && task.totalBytes > 0
          ? Math.min(100, Math.round((task.transferredBytes / task.totalBytes) * 100))
          : undefined,
      }));
      if (kind !== "upload" || folderJobs.length === 0) {
        return {
          activeCount: active.length,
          completedCount: scoped.filter((task) => task.state === "completed").length,
          failedCount: scoped.filter((task) => task.state === "failed" || task.state === "notAdded").length,
          recent: taskRecent,
        };
      }
      // LUP-B34 + F9: each folder job counts as ONE row; list at most 50 in LUP-B35 order.
      const activeFolders = folderJobs.filter((job) => isFolderJobActive(job));
      const completedFolders = folderJobs.filter((job) => job.state === "done" && job.filesFailed === 0);
      const failedFolders = folderJobs.filter((job) => !isFolderJobActive(job) && isFolderJobFailed(job));
      const visibleActiveFolders = activeFolders.slice(0, BUBBLE_FOLDER_LIMIT);
      const hiddenFolderCount = Math.max(0, activeFolders.length - visibleActiveFolders.length);
      const folderRecent = visibleActiveFolders.map((job) => ({
        taskId: folderRowId(job.jobId),
        name: job.name,
        state: job.state === "running" ? "running" : "queued",
        source: "upload" as const,
        isFolder: true,
        folderDone: false,
        progressPercent: job.filesTotal !== null && job.filesTotal > 0
          ? Math.min(100, Math.round((job.filesDone / job.filesTotal) * 100))
          : undefined,
      }));
      return {
        activeCount: active.length + activeFolders.length,
        // LC-70: paused folders that still send; 「注销」 names them, the lists do not.
        pausedSendingCount: folderJobs.filter((job) => !isFolderJobActive(job) && countsAsTransfer(job)).length,
        completedCount: scoped.filter((task) => task.state === "completed").length + completedFolders.length,
        failedCount: scoped.filter((task) => task.state === "failed" || task.state === "notAdded").length + failedFolders.length,
        recent: [...folderRecent, ...taskRecent],
        ...(hiddenFolderCount > 0 ? { hiddenFolderCount } : {}),
      };
    };
    const cloud: QueueSectionSummary | undefined = cloudPort && canListCloud && cloudSnapshot ? {
      activeCount: cloudSnapshot.active.length,
      completedCount: cloudSnapshot.completedCount,
      failedCount: cloudSnapshot.failedCount,
      unresolvedCount: cloudSnapshot.unresolved.length,
      transferredBytes: cloudSnapshot.transferredBytes,
      totalBytes: cloudSnapshot.totalBytes,
      recent: [...cloudSnapshot.active, ...cloudSnapshot.unresolved]
        .map((task) => ({
          taskId: task.taskId,
          name: task.fileName,
          state: task.state,
          source: "cloud" as const,
          progressPercent: task.progressPermille > 0
            ? Math.min(100, Math.round(task.progressPermille / 10))
            : undefined,
        })),
    } : undefined;
    const upload = canUpload ? sectionFor("upload") : undefined;
    const download = transferPort && canDownload ? sectionFor("download") : undefined;
    // BUB-2a + F9: merge finished/failed rows; cap folder jobs at 50 in LUP-B35 order.
    const finishedFolders = canUpload
      ? folderJobs.filter((job) => job.state === "done" || (!isFolderJobActive(job) && isFolderJobFailed(job)))
      : [];
    const visibleFinishedFolders = finishedFolders.slice(0, BUBBLE_FOLDER_LIMIT);
    const completedHiddenFolderCount = Math.max(0, finishedFolders.length - visibleFinishedFolders.length);
    const completedRows = [
      ...visibleFinishedFolders.map((job) => ({
        taskId: folderRowId(job.jobId),
        name: job.name,
        state: isFolderJobFailed(job) ? "failed" : "completed",
        source: "upload" as const,
        isFolder: true,
        folderDone: job.state === "done",
        completedAt: job.completedAtMs !== null ? new Date(job.completedAtMs).toISOString() : null,
      })),
      ...([...hubTransferTasks, ...pendingRows]
        .filter((task) => ["completed", "failed", "notAdded"].includes(task.state))
        .reverse()
        .map((task) => ({
          taskId: task.transferId,
          ...(task.pendingRequestId ? { pendingRequestId: task.pendingRequestId } : {}),
          name: task.name,
          state: task.state,
          source: (task.queueKind ?? "download") === "upload"
            ? "upload" as const : "download" as const,
          completedAt: task.completedAt,
        }))),
      ...(cloudSnapshot?.finished ?? []).map((task) => ({
        taskId: task.taskId, name: task.fileName, state: task.state, source: "cloud" as const, completedAt: task.completedAt,
      })),
    ].sort(byNewestEnd);
    return {
      sessionId,
      cloud,
      upload,
      download,
      completedRows,
      ...(completedHiddenFolderCount > 0 ? { completedHiddenFolderCount } : {}),
    };
  }, [sessionId, cloudPort, canListCloud, cloudSnapshot, canUpload, transferPort, canDownload, hubTransferTasks, pendingRows, folderJobs]);

  const viewTransfersAction = useCallback(() => ({
    label: zhCN.shell.app.view,
    onClick: () => { setQueueKind("download"); setTransferFilter(undefined); setActivePage("transfers"); },
  }), [setActivePage]);

  const clearRevokedRequest = useCallback((requestId: string) => {
    const next = new Set(revokedRequestIdsRef.current);
    next.delete(requestId);
    revokedRequestIdsRef.current = next;
  }, []);

  const publishErrorNotice = useCallback((message: string, action?: { label: string; onClick: () => void }) => {
    if (feedback) feedback.publish({ kind: "error", tone: "error", message, action, region: "app" });
  }, [feedback]);

  const acknowledgeEnqueued = useCallback((requestId: string, onEnqueued?: EnqueueAck) => {
    if (!onEnqueued || acknowledgedRef.current.has(requestId)) return;
    acknowledgedRef.current.add(requestId);
    const rollback = onEnqueued();
    if (typeof rollback === "function") rollbacksRef.current.set(requestId, rollback);
  }, []);

  const clearAcknowledgement = useCallback((requestId: string) => {
    acknowledgedRef.current.delete(requestId);
    rollbacksRef.current.delete(requestId);
  }, []);

  const rollbackSelection = useCallback((requestId: string) => {
    acknowledgedRef.current.delete(requestId);
    const rollback = rollbacksRef.current.get(requestId);
    rollbacksRef.current.delete(requestId);
    rollback?.();
  }, []);

  const forgetEnqueueNotice = useCallback((requestId: string) => {
    enqueueNoticeKeysRef.current.delete(requestId);
  }, []);

  const withdrawEnqueueNotice = useCallback((requestId: string) => {
    const key = enqueueNoticeKeysRef.current.get(requestId);
    if (key === undefined) return;
    enqueueNoticeKeysRef.current.delete(requestId);
    onWithdrawNotice?.(key);
  }, [onWithdrawNotice]);

  const finishEnqueue = useCallback(async (
    pending: PendingDownload,
    result: EnqueueResult,
  ) => {
    if (activeSessionIdRef.current !== pending.sessionId) {
      clearAcknowledgement(pending.requestId);
      forgetEnqueueNotice(pending.requestId);
      updatePendingDownloads((items) => clearPendingDownload(items, pending.requestId));
      clearRevokedRequest(pending.requestId);
      return;
    }
    reconcileHubSnapshot(result.snapshot);
    setTransferSnapshotReady(true);
    const wasRevoked = revokedRequestIdsRef.current.has(pending.requestId);
    updatePendingDownloads((items) => clearPendingDownload(items, pending.requestId));
    if (wasRevoked) {
      clearAcknowledgement(pending.requestId);
      forgetEnqueueNotice(pending.requestId);
      if (result.acceptedTransferIds.length > 0 && transferPort) {
        try {
          const cancelled = await transferPort.controlTask({
            transferIds: result.acceptedTransferIds,
            action: "cancel",
            expectedSessionId: pending.sessionId,
          });
          reconcileHubSnapshot(cancelled.snapshot);
        } catch {
          try {
            const snapshot = await transferPort.getSnapshot({ expectedSessionId: pending.sessionId });
            reconcileHubSnapshot(snapshot);
          } catch { /* keep the placeholder hidden; a later queue event reconciles the hub */ }
        }
      }
      clearRevokedRequest(pending.requestId);
      return;
    }

    const skippedExisting = result.skippedExistingCount ?? 0;
    const allSkippedExisting = skippedExisting > 0 && result.partialFailures.length === 0;
    // With no enqueued files, replace the provisional toast. Only a failed
    // or empty operation needs its selection back.
    if (result.acceptedTransferIds.length === 0) {
      if (allSkippedExisting) clearAcknowledgement(pending.requestId);
      else rollbackSelection(pending.requestId);
      withdrawEnqueueNotice(pending.requestId);
    } else {
      clearAcknowledgement(pending.requestId);
      forgetEnqueueNotice(pending.requestId);
    }
    const rejectedIds = new Set(result.partialFailures.map((failure) => failure.entryId));
    if (rejectedIds.size > 0) {
      const rejectedEntries = pending.entries.filter((entry) => rejectedIds.has(entry.id));
      const rejectedPending: PendingDownload = {
        ...pending,
        entries: rejectedEntries,
        entryIds: rejectedEntries.map((entry) => entry.id),
        status: "rejected",
        revoked: false,
        failures: result.partialFailures.map(({ entryId, code }) => ({ entryId, code })),
      };
      updatePendingDownloads((items) => upsertPendingDownload(items, rejectedPending));
      const notice = zhCN.transfers.partialFailed(result.partialFailures.map((failure) => failure.name).join("、"));
      setTransferNotice(null);
      publishErrorNotice(notice, viewTransfersAction());
    } else if (result.acceptedTransferIds.length > 0) {
      // UX-01: the success toast was already shown on click; a second one would re-animate (flash).
      setTransferNotice(null);
    } else if (skippedExisting > 0) {
      // FB-24: every file already exists on disk; nothing was enqueued.
      setTransferNotice(null);
      onEnqueuedNotice?.(zhCN.transfers.skippedExisting, "check", viewTransfersAction());
    } else {
      const notice = zhCN.transfers.downloadDialog.emptyFolderReason;
      setTransferNotice(notice);
      setQueueKind("download");
      setTransferFilter(undefined);
      setActivePage("transfers");
    }
    if (skippedExisting > 0 && result.acceptedTransferIds.length > 0) {
      onEnqueuedNotice?.(zhCN.transfers.skippedExisting, "check", viewTransfersAction());
    }
  }, [activeSessionIdRef, clearAcknowledgement, clearRevokedRequest, forgetEnqueueNotice, onEnqueuedNotice, publishErrorNotice, reconcileHubSnapshot, rollbackSelection, setActivePage, transferPort, updatePendingDownloads, viewTransfersAction, withdrawEnqueueNotice]);

  const failEnqueue = useCallback((pending: PendingDownload, raw: unknown) => {
    const error = parseTransferPortError(raw);
    if (error.code === "session_changed") {
      clearAcknowledgement(pending.requestId);
      forgetEnqueueNotice(pending.requestId);
      updatePendingDownloads((items) => clearPendingDownload(items, pending.requestId));
      clearRevokedRequest(pending.requestId);
      onSessionChanged(error, pending.sessionId);
      return;
    }
    rollbackSelection(pending.requestId);
    withdrawEnqueueNotice(pending.requestId);
    updatePendingDownloads((items) => markPendingDownload(items, pending.requestId, "notAdded", { error }));
    const notice = resolveMessage(error.messageKey);
    setTransferNotice(null);
    publishErrorNotice(notice, viewTransfersAction());
  }, [clearAcknowledgement, clearRevokedRequest, forgetEnqueueNotice, onSessionChanged, publishErrorNotice, rollbackSelection, updatePendingDownloads, viewTransfersAction, withdrawEnqueueNotice]);

  const enqueuePending = useCallback((pending: PendingDownload, destinationGrant: string) => {
    if (!transferPort) return;
    const request = { ...pending, destinationGrant };
    updatePendingDownloads((items) => markPendingDownload(items, pending.requestId, "preparing", { destinationGrant, error: undefined }));
    void transferPort.enqueueDownload({
      entryIds: pending.entryIds,
      destinationGrant,
      expectedSessionId: pending.sessionId,
      requestId: pending.requestId,
    }).then((result) => finishEnqueue(request, result), (error: unknown) => failEnqueue(request, error));
  }, [failEnqueue, finishEnqueue, transferPort, updatePendingDownloads]);

  const prepareAndEnqueue = useCallback((pending: PendingDownload, onEnqueued?: EnqueueAck) => {
    if (!transferPort) return;
    void transferPort.prepareDestination({ expectedSessionId: pending.sessionId }).then((destination) => {
      if (activeSessionIdRef.current !== pending.sessionId) {
        clearAcknowledgement(pending.requestId);
        forgetEnqueueNotice(pending.requestId);
        updatePendingDownloads((items) => clearPendingDownload(items, pending.requestId));
        clearRevokedRequest(pending.requestId);
        return;
      }
      if (destination.fellBack) {
        forgetEnqueueNotice(pending.requestId);
        updatePendingDownloads((items) => clearPendingDownload(items, pending.requestId));
        clearRevokedRequest(pending.requestId);
        setDownloadRequest({ entries: pending.entries, onEnqueued });
        return;
      }
      // UX-01 / FB-06: confirm clears the selection optimistically in frame 0.
      acknowledgeEnqueued(pending.requestId, onEnqueued);
      enqueuePending(pending, destination.destinationGrant);
    }, (error: unknown) => failEnqueue(pending, error));
  }, [acknowledgeEnqueued, activeSessionIdRef, clearAcknowledgement, clearRevokedRequest, enqueuePending, failEnqueue, forgetEnqueueNotice, transferPort, updatePendingDownloads]);

  const startDownload = useCallback((entries: DriveEntry[], destination?: { destinationGrant: string; destinationLabel: string }, onEnqueued?: EnqueueAck) => {
    if (!transferPort || !canDownload || !sessionId || entries.length === 0) return;
    const entryIds = entries.map((entry) => entry.id);
    // FB-24 / FB-24b: reuse the existing pending + active-queue dedupe; never create a duplicate.
    const activeInQueue = authoritativeTasksRef.current.some(
      (task) =>
        (task.state === "queued" || task.state === "running" || task.state === "pausing") &&
        entryIds.includes(task.sourceEntryId),
    );
    if (findPendingDownload(pendingDownloadsRef.current, entryIds)) {
      onEnqueuedNotice?.(zhCN.shell.app.downloadQueued, "check", viewTransfersAction());
      return;
    }
    if (activeInQueue) {
      publishErrorNotice(zhCN.transfers.duplicateActive, viewTransfersAction());
      return;
    }
    const pending: PendingDownload = {
      requestId: crypto.randomUUID(),
      sessionId,
      entries,
      entryIds,
      destinationKey: destination?.destinationGrant ?? "",
      status: "preparing",
      revoked: false,
      ...(destination ? { destinationGrant: destination.destinationGrant } : {}),
    };
    pendingDownloadsRef.current = upsertPendingDownload(pendingDownloadsRef.current, pending);
    setPendingDownloads(pendingDownloadsRef.current);
    setTransferNotice(null);
    const noticeKey = onEnqueuedNotice?.(zhCN.transfers.enqueuedToast(entries.length), "check", viewTransfersAction());
    if (typeof noticeKey === "number") enqueueNoticeKeysRef.current.set(pending.requestId, noticeKey);
    if (destination) {
      acknowledgeEnqueued(pending.requestId, onEnqueued);
      enqueuePending(pending, destination.destinationGrant);
    } else {
      prepareAndEnqueue(pending, onEnqueued);
    }
  }, [acknowledgeEnqueued, canDownload, enqueuePending, onEnqueuedNotice, prepareAndEnqueue, publishErrorNotice, sessionId, transferPort, viewTransfersAction]);

  const retryPendingDownload = useCallback((requestId: string) => {
    const pending = pendingDownloadsRef.current.find((item) => item.requestId === requestId);
    if (!pending) return;
    if (pending.status === "rejected") {
      updatePendingDownloads((items) => clearPendingDownload(items, requestId));
      const destination = pending.destinationGrant ? { destinationGrant: pending.destinationGrant, destinationLabel: zhCN.shell.app.download } : undefined;
      startDownload(pending.entries, destination);
      return;
    }
    const retry = { ...pending, status: "preparing" as const, revoked: false };
    updatePendingDownloads((items) => upsertPendingDownload(items, retry));
    clearRevokedRequest(requestId);
    if (pending.destinationGrant) enqueuePending(retry, pending.destinationGrant);
    else prepareAndEnqueue(retry);
  }, [clearRevokedRequest, enqueuePending, prepareAndEnqueue, startDownload, updatePendingDownloads]);

  // AUD-R01: deleting a pending download must never use enqueue/prepare to probe an
  // un-added state. Definite failures just clear locally; still-in-flight requests are
  // marked so a late accepted result cancels exactly once (finishEnqueue); an unknown
  // result is reconciled read-only via getSnapshot and keeps an indeterminate notice.
  const revokePendingDownload = useCallback((requestIds: string[]) => {
    const target = new Set(requestIds);
    const victims = pendingDownloadsRef.current.filter((item) => target.has(item.requestId));
    if (victims.length === 0) return;
    let nextRevoked = revokedRequestIdsRef.current;
    let hasIndeterminate = false;
    for (const item of victims) {
      if (item.status === "preparing") {
        nextRevoked = revokeRequestId(nextRevoked, item.requestId);
      } else if (item.status === "notAdded" && item.error && item.error.retry !== "none") {
        hasIndeterminate = true;
      }
    }
    revokedRequestIdsRef.current = nextRevoked;
    updatePendingDownloads((items) => items.filter((item) => !target.has(item.requestId)));
    if (hasIndeterminate) {
      setTransferNotice(resolveMessage("drive.mutation_unknown"));
      if (transferPort && sessionId) {
        void transferPort.getSnapshot({ expectedSessionId: sessionId }).then(
          (snapshot) => { if (activeSessionIdRef.current === sessionId) reconcileHubSnapshot(snapshot); },
          () => undefined,
        );
      }
    }
  }, [activeSessionIdRef, reconcileHubSnapshot, sessionId, transferPort, updatePendingDownloads]);

  const removePendingRows = useCallback((tasks: TransferTask[]) => {
    const rejectedIds = tasks.filter((task) => task.pendingKind === "rejected").map((task) => task.pendingRequestId).filter((id): id is string => Boolean(id));
    const requestIds = tasks.filter((task) => task.pendingKind !== "rejected").map((task) => task.pendingRequestId).filter((id): id is string => Boolean(id));
    if (rejectedIds.length) updatePendingDownloads((items) => items.filter((item) => !rejectedIds.includes(item.requestId)));
    if (requestIds.length) revokePendingDownload([...new Set(requestIds)]);
  }, [revokePendingDownload, updatePendingDownloads]);

  const handleDownload = useCallback((entries: DriveEntry[], onEnqueued?: EnqueueAck) => {
    if (!transferPort || !canDownload || entries.length === 0) return;
    if (!askBeforeDownload) {
      startDownload(entries, undefined, onEnqueued);
      return;
    }
    setDownloadRequest({ entries, onEnqueued });
  }, [transferPort, canDownload, askBeforeDownload, startDownload]);

  const handleEnqueued = useCallback((result: EnqueueResult, onEnqueued?: EnqueueAck) => {
    setDownloadRequest(null);
    reconcileHubSnapshot(result.snapshot);
    if (result.acceptedTransferIds.length > 0) onEnqueued?.();
  }, [reconcileHubSnapshot]);

  const handleTransfersNav = useCallback(() => {
    setQueueKind("download");
    setTransferFilter(undefined);
    setActivePage("transfers");
  }, [setActivePage]);

  const openTransfersQueue = useCallback((kind: "upload" | "download", filter?: TransferFilter) => {
    setQueueKind(kind);
    setTransferFilter(filter);
    setTransferEpoch((n) => n + 1);
    setActivePage("transfers");
  }, [setActivePage]);

  return {
    queue,
    queueSummary,
    transferTasks,
    transferRows,
    transferSnapshotReady,
    folderJobs,
    uploadPace,
    uploadFolderTotal,
    reconcileFolderJobs,
    applyEnqueuedFolders,
    pendingDownloads,
    retryPendingDownload,
    revokePendingDownload,
    removePendingRows,
    setHubOptimistic,
    clearHubOptimistic,
    reconcileHubSnapshot,
    optimisticOverrides,
    downloadRequest,
    setDownloadRequest,
    transferNotice,
    setTransferNotice,
    queueKind,
    setQueueKind,
    transferFilter,
    setTransferFilter,
    transferEpoch,
    setTransferEpoch,
    handleDownload,
    startDownload,
    handleEnqueued,
    handleTransfersNav,
    openTransfersQueue,
  };
}

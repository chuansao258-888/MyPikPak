import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { isSessionChangedError } from "../../../domain/portError";
import { resolveMessage } from "../../../locales/zh-CN";
import {
  EMPTY_UPLOAD_PACE,
  applyFolderSnapshot,
  applyFolderStreamEvent,
  computeFolderTotal,
  createFolderSyncState,
  isFolderJobActive,
  sortFolderJobs,
  type FolderSyncState,
  type UploadFolderControlAction,
  type UploadFolderJob,
  type UploadFolderJobsPort,
  type UploadFolderStreamEvent,
  type UploadFolderTotal,
  type UploadFolders,
  type UploadPace,
} from "../state/folderJobs";
import { parseTransferPortError } from "../state/reducer";
import type { PageNotice, TransferPortError } from "../state/types";

const MAX_RESYNC_RETRIES = 2;

interface FolderJobOptimisticPatch {
  state?: UploadFolderJob["state"];
  speedBps?: number;
  filesFailed?: number;
  reason?: string | null;
  token: number;
}

interface PendingControlIntent {
  key: string;
  lockKeys: string[];
  jobIds: string[];
  action: UploadFolderControlAction;
  token: number;
  affectedIds: string[];
}

export interface UseFolderJobsStateParams {
  sessionId: string;
  upload: boolean;
  folderJobsPort?: UploadFolderJobsPort;
  hubFolderJobs?: readonly UploadFolderJob[];
  hubFolderRevision?: number;
  hubUploadPace?: UploadPace;
  hubUploadFolderTotal?: UploadFolderTotal;
  onHubFolderReconcile?: (snapshot: UploadFolders) => void;
  onSessionChanged: (error: TransferPortError, expectedSessionId: string) => void;
  setNotice: Dispatch<SetStateAction<PageNotice | null>>;
}

// reuse-ignore: optimistic folder-job control hook (LUP-U3/UX-01), not a batch result notice
export function useFolderJobsState({
  sessionId,
  upload,
  folderJobsPort,
  hubFolderJobs,
  hubFolderRevision,
  hubUploadPace,
  hubUploadFolderTotal,
  onHubFolderReconcile,
  onSessionChanged,
  setNotice,
}: UseFolderJobsStateParams) {
  const initialSync = createFolderSyncState({
    revision: hubFolderRevision,
    jobs: hubFolderJobs,
    pace: hubUploadPace,
    total: hubUploadFolderTotal,
  });
  const [rawJobs, setRawJobs] = useState<UploadFolderJob[]>(() => initialSync.jobs);
  const [rawPace, setRawPace] = useState<UploadPace>(() => initialSync.pace);
  const [rawTotal, setRawTotal] = useState<UploadFolderTotal>(() => initialSync.total);
  const [patches, setPatches] = useState<Map<string, FolderJobOptimisticPatch>>(() => new Map());
  const [removingIds, setRemovingIds] = useState<Map<string, number>>(() => new Map());
  const [paceOverride, setPaceOverride] = useState<{ pace: UploadPace; token: number } | null>(null);

  const mountedRef = useRef(true);
  const sessionEpochRef = useRef(0);
  const syncRef = useRef<FolderSyncState>(initialSync);
  const resyncInFlightRef = useRef(false);
  const resyncPendingRef = useRef(false);
  const resyncAttemptsRef = useRef(0);
  const tokenSeqRef = useRef(0);
  const inFlightRef = useRef(new Set<string>());
  const pendingIntentsRef = useRef(new Map<string, PendingControlIntent>());
  const portRef = useRef(folderJobsPort);
  portRef.current = folderJobsPort;
  const hubManagedRef = useRef(hubFolderJobs !== undefined);
  hubManagedRef.current = hubFolderJobs !== undefined;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const onHubReconcileRef = useRef(onHubFolderReconcile);
  onHubReconcileRef.current = onHubFolderReconcile;

  const commitSync = useCallback((next: FolderSyncState) => {
    syncRef.current = next;
    setRawJobs(next.jobs);
    setRawPace(next.pace);
    setRawTotal(next.total);
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);

  useEffect(() => {
    sessionEpochRef.current += 1;
    resyncInFlightRef.current = false;
    resyncPendingRef.current = false;
    resyncAttemptsRef.current = 0;
    pendingIntentsRef.current = new Map();
    inFlightRef.current = new Set();
    setPatches(new Map());
    setRemovingIds(new Map());
    setPaceOverride(null);
    if (!hubManagedRef.current) {
      commitSync(createFolderSyncState());
    }
  }, [sessionId, commitSync]);

  useEffect(() => {
    if (hubFolderJobs === undefined) return;
    if (hubFolderRevision !== undefined && hubFolderRevision >= 0 && hubFolderRevision < syncRef.current.revision) {
      return;
    }
    const sorted = sortFolderJobs(hubFolderJobs);
    const nextRev = hubFolderRevision !== undefined && hubFolderRevision >= 0
      ? Math.max(syncRef.current.revision, hubFolderRevision)
      : syncRef.current.revision;
    const nextPace = hubUploadPace ?? syncRef.current.pace;
    const nextTotal = hubUploadFolderTotal
      ?? (sorted.length > 0 ? computeFolderTotal(sorted, syncRef.current.total) : syncRef.current.total);
    commitSync({
      revision: nextRev,
      minRevision: Math.max(syncRef.current.minRevision, nextRev),
      jobs: sorted,
      pace: nextPace,
      total: nextTotal,
    });
  }, [hubFolderJobs, hubFolderRevision, hubUploadPace, hubUploadFolderTotal, commitSync]);

  const resyncFoldersRef = useRef<() => void>(() => undefined);

  const applyAuthoritative = useCallback((snapshot: UploadFolders): boolean => {
    onHubReconcileRef.current?.(snapshot);
    const result = applyFolderSnapshot(syncRef.current, snapshot);
    if (result.applied) {
      resyncAttemptsRef.current = 0;
      commitSync(result.state);
      return true;
    }
    if (result.needsResync && !hubManagedRef.current && resyncAttemptsRef.current < MAX_RESYNC_RETRIES) {
      resyncAttemptsRef.current += 1;
      resyncFoldersRef.current();
    }
    return false;
  }, [commitSync]);

  const resyncFolders = useCallback(() => {
    const port = portRef.current;
    if (!port) return;
    if (resyncInFlightRef.current) {
      resyncPendingRef.current = true;
      return;
    }
    resyncInFlightRef.current = true;
    resyncPendingRef.current = false;
    const capturedEpoch = sessionEpochRef.current;
    void port.getUploadFolders({ expectedSessionId: sessionId }).then(
      (snapshot) => {
        if (!mountedRef.current || sessionEpochRef.current !== capturedEpoch) return;
        applyAuthoritative(snapshot);
      },
      (raw: unknown) => {
        if (!mountedRef.current || sessionEpochRef.current !== capturedEpoch) return;
        const parsed = parseTransferPortError(raw);
        if (isSessionChangedError(parsed)) onSessionChangedRef.current(parsed, sessionId);
      },
    ).finally(() => {
      if (!mountedRef.current || sessionEpochRef.current !== capturedEpoch) return;
      resyncInFlightRef.current = false;
      if (resyncPendingRef.current) {
        resyncPendingRef.current = false;
        resyncFoldersRef.current();
      }
    });
  }, [sessionId, applyAuthoritative]);
  resyncFoldersRef.current = resyncFolders;

  // Load initial snapshot when rendered standalone (or before the hub has fetched).
  useEffect(() => {
    if (!upload || !folderJobsPort || hubFolderJobs !== undefined) return;
    resyncFolders();
  }, [upload, folderJobsPort, hubFolderJobs, sessionId, resyncFolders]);

  const applyFolderEvent = useCallback((event: UploadFolderStreamEvent) => {
    if (event.sessionId !== sessionId) return;
    if (event.kind !== "folders" && event.kind !== "pace") return;
    const result = applyFolderStreamEvent(syncRef.current, event);
    syncRef.current = result.state;
    if (result.applied) commitSync(result.state);
    if (result.needsResync && !hubManagedRef.current) resyncFoldersRef.current();
  }, [sessionId, commitSync]);

  const handleResyncRequired = useCallback(() => {
    if (!upload || hubManagedRef.current) return;
    resyncFoldersRef.current();
  }, [upload]);

  const jobs = useMemo<UploadFolderJob[]>(() => {
    if (patches.size === 0 && removingIds.size === 0) return rawJobs;
    return rawJobs
      .filter((job) => !removingIds.has(job.jobId))
      .map((job) => {
        const patch = patches.get(job.jobId);
        if (!patch) return job;
        return {
          ...job,
          ...(patch.state !== undefined ? { state: patch.state } : {}),
          ...(patch.speedBps !== undefined ? { speedBps: patch.speedBps } : {}),
          ...(patch.filesFailed !== undefined ? { filesFailed: patch.filesFailed } : {}),
          ...(patch.reason !== undefined ? { reason: patch.reason } : {}),
        };
      });
  }, [rawJobs, patches, removingIds]);

  const pace = paceOverride ? paceOverride.pace : rawPace;

  const total = useMemo<UploadFolderTotal>(() => {
    if (patches.size === 0 && removingIds.size === 0 && !paceOverride) {
      return rawJobs.length > 0 && rawTotal.foldersTotal === 0
        ? computeFolderTotal(rawJobs, rawTotal)
        : rawTotal;
    }
    return computeFolderTotal(jobs, rawTotal);
  }, [jobs, rawJobs, rawTotal, patches, removingIds, paceOverride]);

  const jobsRef = useRef(jobs);
  jobsRef.current = jobs;

  const clearOptimisticIntent = useCallback((intent: PendingControlIntent) => {
    if (!mountedRef.current) return;
    if (intent.affectedIds.length > 0) {
      setPatches((prev) => {
        let changed = false;
        const next = new Map(prev);
        for (const id of intent.affectedIds) {
          if (next.get(id)?.token === intent.token) { next.delete(id); changed = true; }
        }
        return changed ? next : prev;
      });
      setRemovingIds((prev) => {
        let changed = false;
        const next = new Map(prev);
        for (const id of intent.affectedIds) {
          if (next.get(id) === intent.token) { next.delete(id); changed = true; }
        }
        return changed ? next : prev;
      });
    }
    if (intent.jobIds.length === 0 && intent.action === "resume") {
      setPaceOverride((prev) => (prev?.token === intent.token ? null : prev));
    }
  }, []);

  const applyOptimisticIntent = useCallback((
    jobIds: string[],
    action: UploadFolderControlAction,
    token: number,
  ): string[] => {
    const current = jobsRef.current;
    const targetJobs = jobIds.length === 0
      ? current
      : current.filter((job) => jobIds.includes(job.jobId));
    const affectedIds: string[] = [];

    // UX-01: same-frame optimistic state update before the port replies.
    if (action === "cancel" || action === "remove") {
      const toHide = jobIds.length === 0
        ? targetJobs.filter((job) =>
            action === "cancel" ? job.state !== "done" : job.state === "done" && job.filesFailed === 0,
          ).map((job) => job.jobId)
        : targetJobs.map((job) => job.jobId);
      affectedIds.push(...toHide);
      if (toHide.length > 0) {
        setRemovingIds((prev) => {
          const next = new Map(prev);
          for (const id of toHide) next.set(id, token);
          return next;
        });
        setPatches((prev) => {
          let changed = false;
          const next = new Map(prev);
          for (const id of toHide) {
            if (next.delete(id)) changed = true;
          }
          return changed ? next : prev;
        });
      }
    } else if (action === "pause") {
      const nextPatches = new Map<string, FolderJobOptimisticPatch>();
      for (const job of targetJobs) {
        if (!isFolderJobActive(job)) continue;
        nextPatches.set(job.jobId, { state: "paused", speedBps: 0, token });
        affectedIds.push(job.jobId);
      }
      if (nextPatches.size > 0) {
        setPatches((prev) => new Map([...prev, ...nextPatches]));
      }
    } else if (action === "resume") {
      if (jobIds.length === 0) {
        setPaceOverride({ pace: EMPTY_UPLOAD_PACE, token });
      }
      const nextPatches = new Map<string, FolderJobOptimisticPatch>();
      for (const job of targetJobs) {
        if (job.state !== "paused" && job.state !== "stopped") continue;
        nextPatches.set(job.jobId, { state: "waiting", reason: null, token });
        affectedIds.push(job.jobId);
      }
      if (nextPatches.size > 0) {
        setPatches((prev) => new Map([...prev, ...nextPatches]));
      }
    } else if (action === "retry_failed") {
      const nextPatches = new Map<string, FolderJobOptimisticPatch>();
      for (const job of targetJobs) {
        if (job.filesFailed <= 0) continue;
        nextPatches.set(job.jobId, { state: "waiting", filesFailed: 0, reason: null, token });
        affectedIds.push(job.jobId);
      }
      if (nextPatches.size > 0) {
        setPatches((prev) => new Map([...prev, ...nextPatches]));
      }
    }
    return affectedIds;
  }, []);

  const isLocked = (lockKeys: readonly string[], isAll: boolean): boolean =>
    inFlightRef.current.has("__all__")
    || (isAll && inFlightRef.current.size > 0)
    || lockKeys.some((key) => inFlightRef.current.has(key));

  const dispatchRef = useRef<(intent: PendingControlIntent) => void>(() => undefined);

  const drainPending = useCallback(() => {
    for (const [key, queued] of [...pendingIntentsRef.current.entries()]) {
      if (isLocked(queued.lockKeys, queued.jobIds.length === 0)) continue;
      pendingIntentsRef.current.delete(key);
      dispatchRef.current(queued);
    }
  }, []);

  const dispatchControl = useCallback((intent: PendingControlIntent) => {
    const port = portRef.current;
    if (!port) return;
    for (const key of intent.lockKeys) inFlightRef.current.add(key);
    const capturedEpoch = sessionEpochRef.current;

    const release = () => {
      for (const key of intent.lockKeys) inFlightRef.current.delete(key);
    };

    void port.controlUploadFolders({
      expectedSessionId: sessionId,
      jobIds: intent.jobIds,
      action: intent.action,
    }).then(
      (snapshot) => {
        release();
        if (!mountedRef.current || sessionEpochRef.current !== capturedEpoch) return;
        applyAuthoritative(snapshot);
        clearOptimisticIntent(intent);
        drainPending();
      },
      (raw: unknown) => {
        release();
        if (!mountedRef.current || sessionEpochRef.current !== capturedEpoch) return;
        clearOptimisticIntent(intent);
        const failure = parseTransferPortError(raw);
        if (isSessionChangedError(failure)) {
          pendingIntentsRef.current.clear();
          onSessionChangedRef.current(failure, sessionId);
          return;
        }
        // F10: if the user already queued a newer wish for this target, let it run.
        if (pendingIntentsRef.current.has(intent.key)) {
          drainPending();
          return;
        }
        const retryAction = failure.retry === "manual"
          ? () => runFolderControlRef.current(intent.jobIds, intent.action)
          : undefined;
        setNotice({ tone: "error", message: resolveMessage(failure.messageKey), retry: retryAction });
        resyncFoldersRef.current();
        drainPending();
      },
    );
  }, [sessionId, applyAuthoritative, clearOptimisticIntent, drainPending, setNotice]);
  dispatchRef.current = dispatchControl;

  const runFolderControlRef = useRef<(jobIds: string[], action: UploadFolderControlAction) => void>(() => undefined);

  // F10: last wish wins — a click while in flight updates optimistically and sends next.
  const runFolderControl = useCallback((
    jobIds: string[],
    action: UploadFolderControlAction,
  ) => {
    if (!portRef.current) return;
    const isAll = jobIds.length === 0;
    const lockKeys = isAll ? ["__all__"] : jobIds;
    const key = isAll ? "__all__" : [...jobIds].sort().join(",");

    const superseded = pendingIntentsRef.current.get(key);
    if (superseded) {
      pendingIntentsRef.current.delete(key);
      clearOptimisticIntent(superseded);
    }

    const token = ++tokenSeqRef.current;
    const affectedIds = applyOptimisticIntent(jobIds, action, token);
    const intent: PendingControlIntent = { key, lockKeys, jobIds, action, token, affectedIds };

    if (isLocked(lockKeys, isAll)) {
      pendingIntentsRef.current.set(key, intent);
      return;
    }
    dispatchControl(intent);
  }, [applyOptimisticIntent, clearOptimisticIntent, dispatchControl]);
  runFolderControlRef.current = runFolderControl;

  return {
    folderJobs: jobs,
    uploadPace: pace,
    uploadFolderTotal: total,
    removingFolderIds: removingIds,
    applyFolderEvent,
    handleResyncRequired,
    runFolderControl,
  };
}

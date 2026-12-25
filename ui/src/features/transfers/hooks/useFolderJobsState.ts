import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { isSessionChangedError } from "../../../domain/portError";
import { resolveMessage } from "../../../locales/zh-CN";
import {
  EMPTY_UPLOAD_FOLDER_TOTAL,
  EMPTY_UPLOAD_PACE,
  computeFolderTotal,
  isFolderJobActive,
  mergeFolderJobs,
  sortFolderJobs,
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

interface FolderJobOptimisticPatch {
  state?: UploadFolderJob["state"];
  speedBps?: number;
  filesFailed?: number;
  reason?: string | null;
  token: number;
}

export interface UseFolderJobsStateParams {
  sessionId: string;
  upload: boolean;
  folderJobsPort?: UploadFolderJobsPort;
  hubFolderJobs?: readonly UploadFolderJob[];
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
  hubUploadPace,
  hubUploadFolderTotal,
  onHubFolderReconcile,
  onSessionChanged,
  setNotice,
}: UseFolderJobsStateParams) {
  const [rawJobs, setRawJobs] = useState<UploadFolderJob[]>(() =>
    hubFolderJobs ? sortFolderJobs(hubFolderJobs) : [],
  );
  const [rawPace, setRawPace] = useState<UploadPace>(() => hubUploadPace ?? EMPTY_UPLOAD_PACE);
  const [rawTotal, setRawTotal] = useState<UploadFolderTotal>(() =>
    hubUploadFolderTotal ?? (hubFolderJobs?.length ? computeFolderTotal(hubFolderJobs) : EMPTY_UPLOAD_FOLDER_TOTAL),
  );
  const [patches, setPatches] = useState<Map<string, FolderJobOptimisticPatch>>(() => new Map());
  const [removingIds, setRemovingIds] = useState<Map<string, number>>(() => new Map());
  const [paceOverride, setPaceOverride] = useState<{ pace: UploadPace; token: number } | null>(null);

  const mountedRef = useRef(true);
  const tokenSeqRef = useRef(0);
  const inFlightRef = useRef(new Set<string>());
  const portRef = useRef(folderJobsPort);
  portRef.current = folderJobsPort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const onHubReconcileRef = useRef(onHubFolderReconcile);
  onHubReconcileRef.current = onHubFolderReconcile;

  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);

  useEffect(() => {
    setPatches(new Map());
    setRemovingIds(new Map());
    setPaceOverride(null);
    inFlightRef.current = new Set();
  }, [sessionId]);

  useEffect(() => {
    if (hubFolderJobs !== undefined) setRawJobs(sortFolderJobs(hubFolderJobs));
  }, [hubFolderJobs]);

  useEffect(() => {
    if (hubUploadPace !== undefined) setRawPace(hubUploadPace);
  }, [hubUploadPace]);

  useEffect(() => {
    if (hubUploadFolderTotal !== undefined) setRawTotal(hubUploadFolderTotal);
  }, [hubUploadFolderTotal]);

  const applyAuthoritative = useCallback((snapshot: UploadFolders) => {
    const sorted = sortFolderJobs(snapshot.jobs);
    setRawJobs(sorted);
    setRawPace(snapshot.pace);
    setRawTotal(snapshot.total);
    onHubReconcileRef.current?.({ ...snapshot, jobs: sorted });
  }, []);

  // Load initial snapshot when rendered standalone (or before the hub has fetched).
  useEffect(() => {
    if (!upload || !folderJobsPort || hubFolderJobs !== undefined) return;
    let active = true;
    void folderJobsPort.getUploadFolders({ expectedSessionId: sessionId }).then(
      (snapshot) => {
        if (active && mountedRef.current) applyAuthoritative(snapshot);
      },
      (raw: unknown) => {
        if (!active || !mountedRef.current) return;
        const parsed = parseTransferPortError(raw);
        if (isSessionChangedError(parsed)) onSessionChangedRef.current(parsed, sessionId);
      },
    );
    return () => { active = false; };
  }, [upload, folderJobsPort, hubFolderJobs, sessionId, applyAuthoritative]);

  const applyFolderEvent = useCallback((event: UploadFolderStreamEvent) => {
    if (event.sessionId !== sessionId) return;
    if (event.kind === "folders") {
      setRawJobs((prev) => mergeFolderJobs(prev, event.changed, event.removed));
      setRawTotal(event.total);
    } else if (event.kind === "pace") {
      setRawPace(event.pace);
    }
  }, [sessionId]);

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

  const runFolderControl = useCallback((
    jobIds: string[],
    action: UploadFolderControlAction,
  ) => {
    const port = portRef.current;
    if (!port) return;
    const lockKeys = jobIds.length === 0 ? ["__all__"] : jobIds;
    if (lockKeys.some((key) => inFlightRef.current.has(key))) return;
    for (const key of lockKeys) inFlightRef.current.add(key);

    const token = ++tokenSeqRef.current;
    const current = jobsRef.current;
    const targetJobs = jobIds.length === 0
      ? current
      : current.filter((job) => jobIds.includes(job.jobId));
    const affectedIds: string[] = [];

    // UX-01: same-frame optimistic state update before the port replies.
    if (action === "cancel" || action === "remove") {
      const toHide = jobIds.length === 0
        ? targetJobs.filter((job) => action === "cancel" ? job.state !== "done" : job.state === "done").map((job) => job.jobId)
        : targetJobs.map((job) => job.jobId);
      affectedIds.push(...toHide);
      if (toHide.length > 0) {
        setRemovingIds((prev) => {
          const next = new Map(prev);
          for (const id of toHide) next.set(id, token);
          return next;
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

    const clearOptimistic = () => {
      if (!mountedRef.current) return;
      if (affectedIds.length > 0) {
        setPatches((prev) => {
          let changed = false;
          const next = new Map(prev);
          for (const id of affectedIds) {
            if (next.get(id)?.token === token) { next.delete(id); changed = true; }
          }
          return changed ? next : prev;
        });
        setRemovingIds((prev) => {
          let changed = false;
          const next = new Map(prev);
          for (const id of affectedIds) {
            if (next.get(id) === token) { next.delete(id); changed = true; }
          }
          return changed ? next : prev;
        });
      }
      if (jobIds.length === 0 && action === "resume") {
        setPaceOverride((prev) => (prev?.token === token ? null : prev));
      }
    };

    const release = () => {
      for (const key of lockKeys) inFlightRef.current.delete(key);
    };

    const refresh = () => {
      void port.getUploadFolders({ expectedSessionId: sessionId }).then(
        (snapshot) => {
          if (mountedRef.current) applyAuthoritative(snapshot);
        },
        () => undefined,
      );
    };

    void port.controlUploadFolders({ expectedSessionId: sessionId, jobIds, action }).then(
      (snapshot) => {
        release();
        if (snapshot && mountedRef.current) applyAuthoritative(snapshot);
        clearOptimistic();
        if (!snapshot) refresh();
      },
      (raw: unknown) => {
        release();
        clearOptimistic();
        const failure = parseTransferPortError(raw);
        if (isSessionChangedError(failure)) {
          if (mountedRef.current) onSessionChangedRef.current(failure, sessionId);
          return;
        }
        const retryAction = failure.retry === "manual"
          ? () => runFolderControl(jobIds, action)
          : undefined;
        if (mountedRef.current) {
          setNotice({ tone: "error", message: resolveMessage(failure.messageKey), retry: retryAction });
        }
        refresh();
      },
    );
  }, [sessionId, applyAuthoritative, setNotice]);

  return {
    folderJobs: jobs,
    uploadPace: pace,
    uploadFolderTotal: total,
    removingFolderIds: removingIds,
    applyFolderEvent,
    runFolderControl,
  };
}

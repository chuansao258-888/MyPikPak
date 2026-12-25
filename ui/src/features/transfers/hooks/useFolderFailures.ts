import { useCallback, useEffect, useRef, useState } from "react";
import { isSessionChangedError } from "../../../domain/portError";
import { resolveMessage } from "../../../locales/zh-CN";
import type {
  UploadFolderFailure,
  UploadFolderJob,
  UploadFolderJobsPort,
} from "../state/folderJobs";
import { parseTransferPortError } from "../state/reducer";
import type { TransferPortError } from "../state/types";

export interface FolderFailureBucket {
  items: UploadFolderFailure[];
  nextCursor: string | null;
  loading: boolean;
  error: string | null;
}

const EMPTY_BUCKET: FolderFailureBucket = {
  items: [],
  nextCursor: null,
  loading: false,
  error: null,
};

function appendUniqueFailures(
  existing: readonly UploadFolderFailure[],
  incoming: readonly UploadFolderFailure[],
): UploadFolderFailure[] {
  const seen = new Set(existing.map((item) => item.taskId));
  const merged = [...existing];
  for (const item of incoming) {
    if (!seen.has(item.taskId)) {
      seen.add(item.taskId);
      merged.push(item);
    }
  }
  return merged;
}

export function useFolderFailures({
  sessionId,
  folderJobsPort,
  folderJobs,
  onSessionChanged,
}: {
  sessionId: string;
  folderJobsPort?: UploadFolderJobsPort;
  folderJobs: readonly UploadFolderJob[];
  onSessionChanged: (error: TransferPortError, expectedSessionId: string) => void;
}) {
  // F2: at most one failure list is open at a time.
  const [expandedJobId, setExpandedJobId] = useState<string | null>(null);
  const [buckets, setBuckets] = useState<Map<string, FolderFailureBucket>>(() => new Map());
  const mountedRef = useRef(true);
  const expandedJobIdRef = useRef<string | null>(null);
  expandedJobIdRef.current = expandedJobId;
  const bucketsRef = useRef(buckets);
  bucketsRef.current = buckets;
  const reqGenRef = useRef<Map<string, number>>(new Map());
  const prevFailedCountsRef = useRef<Map<string, number>>(new Map());
  const portRef = useRef(folderJobsPort);
  portRef.current = folderJobsPort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);

  useEffect(() => {
    reqGenRef.current = new Map();
    prevFailedCountsRef.current = new Map();
    expandedJobIdRef.current = null;
    setExpandedJobId(null);
    setBuckets(new Map());
  }, [sessionId]);

  const fetchPage = useCallback((jobId: string, cursor: string | null) => {
    const port = portRef.current;
    if (!port) return;
    const gen = (reqGenRef.current.get(jobId) ?? 0) + 1;
    reqGenRef.current.set(jobId, gen);
    setBuckets((prev) => {
      const next = new Map(prev);
      const current = next.get(jobId) ?? EMPTY_BUCKET;
      next.set(jobId, {
        items: cursor === null ? [] : current.items,
        nextCursor: cursor === null ? null : current.nextCursor,
        loading: true,
        error: null,
      });
      return next;
    });
    void port.listUploadFolderFailures({ expectedSessionId: sessionId, jobId, cursor }).then(
      (page) => {
        if (!mountedRef.current || reqGenRef.current.get(jobId) !== gen) return;
        setBuckets((prev) => {
          const next = new Map(prev);
          const current = next.get(jobId) ?? EMPTY_BUCKET;
          next.set(jobId, {
            items: cursor === null
              ? appendUniqueFailures([], page.items)
              : appendUniqueFailures(current.items, page.items),
            nextCursor: page.nextCursor,
            loading: false,
            error: null,
          });
          return next;
        });
      },
      (raw: unknown) => {
        if (!mountedRef.current || reqGenRef.current.get(jobId) !== gen) return;
        const parsed = parseTransferPortError(raw);
        if (isSessionChangedError(parsed)) {
          onSessionChangedRef.current(parsed, sessionId);
          return;
        }
        setBuckets((prev) => {
          const next = new Map(prev);
          const current = next.get(jobId) ?? EMPTY_BUCKET;
          next.set(jobId, {
            ...current,
            loading: false,
            error: resolveMessage(parsed.messageKey),
          });
          return next;
        });
      },
    );
  }, [sessionId]);

  // F4: collapse when a job has no failures left; invalidate cached buckets when filesFailed changes.
  useEffect(() => {
    const nextCounts = new Map<string, number>();
    for (const job of folderJobs) nextCounts.set(job.jobId, job.filesFailed);

    const changedIds: string[] = [];
    for (const [id, prevCount] of prevFailedCountsRef.current) {
      if (nextCounts.get(id) !== prevCount) changedIds.push(id);
    }
    for (const [id, nextCount] of nextCounts) {
      if (prevFailedCountsRef.current.has(id) && prevFailedCountsRef.current.get(id) !== nextCount) {
        if (!changedIds.includes(id)) changedIds.push(id);
      }
    }
    prevFailedCountsRef.current = nextCounts;

    const currentOpen = expandedJobIdRef.current;
    if (currentOpen !== null && (nextCounts.get(currentOpen) ?? 0) <= 0) {
      expandedJobIdRef.current = null;
      setExpandedJobId(null);
    }

    if (changedIds.length > 0) {
      for (const id of changedIds) {
        reqGenRef.current.set(id, (reqGenRef.current.get(id) ?? 0) + 1);
      }
      setBuckets((prev) => {
        let mutated = false;
        const next = new Map(prev);
        for (const id of changedIds) {
          if (next.delete(id)) mutated = true;
        }
        return mutated ? next : prev;
      });
      if (currentOpen !== null && changedIds.includes(currentOpen) && (nextCounts.get(currentOpen) ?? 0) > 0) {
        fetchPage(currentOpen, null);
      }
    }
  }, [folderJobs, fetchPage]);

  // F3: read current expansion outside the state updater so StrictMode never double-fetches.
  const toggleFailures = useCallback((jobId: string) => {
    if (expandedJobIdRef.current === jobId) {
      expandedJobIdRef.current = null;
      setExpandedJobId(null);
      return;
    }
    expandedJobIdRef.current = jobId;
    setExpandedJobId(jobId);
    fetchPage(jobId, null);
  }, [fetchPage]);

  const collapseFailures = useCallback((jobId: string) => {
    if (expandedJobIdRef.current !== jobId) return;
    expandedJobIdRef.current = null;
    setExpandedJobId(null);
  }, []);

  const loadMoreFailures = useCallback((jobId: string) => {
    const bucket = bucketsRef.current.get(jobId);
    if (!bucket || bucket.loading || bucket.nextCursor === null) return;
    fetchPage(jobId, bucket.nextCursor);
  }, [fetchPage]);

  // F4: guard retry with loading so a page-0 reset cannot interleave with an in-flight read.
  const retryLoadFailures = useCallback((jobId: string) => {
    if (bucketsRef.current.get(jobId)?.loading) return;
    fetchPage(jobId, null);
  }, [fetchPage]);

  return {
    expandedJobId,
    buckets,
    toggleFailures,
    collapseFailures,
    loadMoreFailures,
    retryLoadFailures,
  };
}

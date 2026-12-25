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
  const [expandedIds, setExpandedIds] = useState<Set<string>>(() => new Set());
  const [buckets, setBuckets] = useState<Map<string, FolderFailureBucket>>(() => new Map());
  const mountedRef = useRef(true);
  const portRef = useRef(folderJobsPort);
  portRef.current = folderJobsPort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);

  useEffect(() => {
    setExpandedIds(new Set());
    setBuckets(new Map());
  }, [sessionId]);

  // Collapse a job's failure list once it no longer has failures (e.g. after retry).
  useEffect(() => {
    const failedIds = new Set(folderJobs.filter((job) => job.filesFailed > 0).map((job) => job.jobId));
    setExpandedIds((prev) => {
      let changed = false;
      const next = new Set<string>();
      for (const id of prev) {
        if (failedIds.has(id)) next.add(id);
        else changed = true;
      }
      return changed ? next : prev;
    });
  }, [folderJobs]);

  const fetchPage = useCallback((jobId: string, cursor: string | null) => {
    const port = portRef.current;
    if (!port) return;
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
        if (!mountedRef.current) return;
        setBuckets((prev) => {
          const next = new Map(prev);
          const current = next.get(jobId) ?? EMPTY_BUCKET;
          next.set(jobId, {
            items: cursor === null ? page.items : [...current.items, ...page.items],
            nextCursor: page.nextCursor,
            loading: false,
            error: null,
          });
          return next;
        });
      },
      (raw: unknown) => {
        if (!mountedRef.current) return;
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

  const toggleFailures = useCallback((jobId: string) => {
    setExpandedIds((prev) => {
      const next = new Set(prev);
      if (next.has(jobId)) {
        next.delete(jobId);
        return next;
      }
      next.add(jobId);
      fetchPage(jobId, null);
      return next;
    });
  }, [fetchPage]);

  const collapseFailures = useCallback((jobId: string) => {
    setExpandedIds((prev) => {
      if (!prev.has(jobId)) return prev;
      const next = new Set(prev);
      next.delete(jobId);
      return next;
    });
  }, []);

  const loadMoreFailures = useCallback((jobId: string) => {
    const bucket = buckets.get(jobId);
    if (!bucket || bucket.loading || bucket.nextCursor === null) return;
    fetchPage(jobId, bucket.nextCursor);
  }, [buckets, fetchPage]);

  const retryLoadFailures = useCallback((jobId: string) => {
    fetchPage(jobId, null);
  }, [fetchPage]);

  return {
    expandedIds,
    buckets,
    toggleFailures,
    collapseFailures,
    loadMoreFailures,
    retryLoadFailures,
  };
}

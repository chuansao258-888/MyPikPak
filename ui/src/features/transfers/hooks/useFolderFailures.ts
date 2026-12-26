import { useCallback, useEffect, useRef, useState } from "react";
import { useCursorPagination } from "../../../components/useCursorPagination";
import { isSessionChangedError } from "../../../domain/portError";
import { resolveMessage } from "../../../locales/zh-CN";
import {
  isFolderJobActive,
  type UploadFolderFailure,
  type UploadFolderJob,
  type UploadFolderJobsPort,
} from "../state/folderJobs";
import { parseTransferPortError } from "../state/reducer";
import type { TransferPortError } from "../state/types";

export interface FolderFailureList {
  items: UploadFolderFailure[];
  nextCursor: string | null;
  loading: boolean;
  error: string | null;
}

const NO_ITEMS: UploadFolderFailure[] = [];

/** The failed files of one folder job, page by page. One list is open at a
 *  time (F2); the shared pagination drops every answer of a closed list. */
// reuse-ignore: runs on useCursorPagination; adds which list is open and when it is read again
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
  const [expandedJobId, setExpandedJobId] = useState<string | null>(null);
  const [items, setItems] = useState<UploadFolderFailure[]>(NO_ITEMS);
  const [error, setError] = useState<string | null>(null);
  const { nextCursor, appendStatus, inFlight, runFirst, loadMore, reset, invalidate, isInFlight } = useCursorPagination({ scopeKey: sessionId });
  const expandedRef = useRef<string | null>(null);
  const loadedKeyRef = useRef<string | null>(null);
  const appendStatusRef = useRef(appendStatus);
  appendStatusRef.current = appendStatus;
  const portRef = useRef(folderJobsPort);
  portRef.current = folderJobsPort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  const close = useCallback(() => {
    expandedRef.current = null;
    loadedKeyRef.current = null;
    setExpandedJobId(null);
    setItems(NO_ITEMS);
    setError(null);
    reset();
  }, [reset]);

  useEffect(() => {
    close();
    return invalidate;
  }, [sessionId, close, invalidate]);

  const fetchPage = useCallback((jobId: string, first: boolean) => {
    const port = portRef.current;
    if (!port) return;
    setError(null);
    const load = (cursor: string | null) =>
      port.listUploadFolderFailures({ expectedSessionId: sessionId, jobId, cursor });
    const onError = (raw: unknown) => {
      const parsed = parseTransferPortError(raw);
      if (isSessionChangedError(parsed)) onSessionChangedRef.current(parsed, sessionId);
      else setError(resolveMessage(parsed.messageKey));
    };
    if (first) {
      void runFirst(() => load(null), { onError, onPage: (page) => setItems(page.items) });
      return;
    }
    void loadMore(load, {
      onError,
      onPage: (page) => setItems((old) => {
        const known = new Set(old.map((item) => item.taskId));
        return [...old, ...page.items.filter((item) => !known.has(item.taskId))];
      }),
    });
  }, [sessionId, runFirst, loadMore]);

  // LUPUI2-8 / LUPUI2-18: close if the job leaves the visible list or has no failures;
  // fetch once on open, skip automatic re-reads while running, and reload from cursor=null on settle.
  const expandedJob = expandedJobId === null
    ? undefined
    : folderJobs.find((job) => job.jobId === expandedJobId);
  const expandedState = expandedJob?.state ?? null;
  const expandedCompletedAt = expandedJob?.completedAtMs ?? null;
  const failedCount = expandedJob?.filesFailed ?? 0;
  useEffect(() => {
    if (expandedJobId === null) return;
    if (expandedState === null || failedCount <= 0) {
      close();
      return;
    }
    const active = isFolderJobActive({ state: expandedState });
    if (loadedKeyRef.current === null) {
      loadedKeyRef.current = active
        ? "active"
        : `${expandedState}:${expandedCompletedAt ?? ""}:${failedCount}`;
      fetchPage(expandedJobId, true);
      return;
    }
    if (active) {
      loadedKeyRef.current = "active";
      return;
    }
    const settledKey = `${expandedState}:${expandedCompletedAt ?? ""}:${failedCount}`;
    if (loadedKeyRef.current === settledKey) return;
    loadedKeyRef.current = settledKey;
    fetchPage(expandedJobId, true);
  }, [expandedJobId, expandedState, expandedCompletedAt, failedCount, close, fetchPage]);

  // F3: the open list is read from the ref, so StrictMode never reads twice.
  const toggleFailures = useCallback((jobId: string) => {
    const open = expandedRef.current === jobId;
    close();
    if (open) return;
    expandedRef.current = jobId;
    loadedKeyRef.current = null;
    setExpandedJobId(jobId);
  }, [close]);

  const collapseFailures = useCallback((jobId: string) => {
    if (expandedRef.current === jobId) close();
  }, [close]);

  const loadMoreFailures = useCallback((jobId: string) => {
    if (expandedRef.current === jobId) fetchPage(jobId, false);
  }, [fetchPage]);

  // F4 / LUPUI2-9: retry never crosses an in-flight read and repeats page 2+ on append failure.
  const retryLoadFailures = useCallback((jobId: string) => {
    if (expandedRef.current === jobId && !isInFlight()) {
      fetchPage(jobId, appendStatusRef.current !== "error");
    }
  }, [fetchPage, isInFlight]);

  const list: FolderFailureList | null = expandedJobId === null ? null : { items, nextCursor, loading: inFlight, error };
  return { expandedJobId, list, toggleFailures, collapseFailures, loadMoreFailures, retryLoadFailures };
}

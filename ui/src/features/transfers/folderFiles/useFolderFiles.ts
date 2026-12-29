import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { isSessionChangedError } from "../../../domain/portError";
import { resolveMessage } from "../../../locales/zh-CN";
import type {
  UploadFolderFileFilter,
  UploadFolderFilesPage,
  UploadFolderJob,
  UploadFolderJobsPort,
} from "../state/folderJobs";
import { parseTransferPortError } from "../state/reducer";
import type { TransferPortError } from "../state/types";

export type UploadFolderFileItem = UploadFolderFilesPage["items"][number];
export type UploadFolderFileCounts = UploadFolderFilesPage["counts"];

const MAX_WINDOW_LIMIT = 200;

export function initialFolderFileCounts(job: UploadFolderJob): UploadFolderFileCounts {
  const sending = job.state === "running" && job.filesTotal !== null && job.filesDone + job.filesFailed < job.filesTotal ? 1 : 0;
  const done = job.filesDone;
  const failed = job.filesFailed;
  const waiting = job.filesTotal !== null
    ? Math.max(0, job.filesTotal - done - failed - sending)
    : 0;
  return { sending, waiting, done, failed };
}

export function totalForFilter(counts: UploadFolderFileCounts, filter: UploadFolderFileFilter): number {
  if (filter === "all") return counts.sending + counts.waiting + counts.done + counts.failed;
  return counts[filter];
}

export interface UseFolderFilesOptions {
  sessionId: string;
  job: UploadFolderJob;
  filter: UploadFolderFileFilter;
  offset: number;
  limit: number;
  folderJobsPort?: UploadFolderJobsPort;
  onSessionChanged: (error: TransferPortError, expectedSessionId: string) => void;
}

export interface UseFolderFilesResult {
  sourceReadable: boolean;
  counts: UploadFolderFileCounts;
  total: number;
  itemsByIndex: ReadonlyMap<number, UploadFolderFileItem>;
  loading: boolean;
  error: string | null;
  hasAnswered: boolean;
  retry: () => void;
}

/**
 * Reads only the visible window of a folder upload job.
 * The first question of a visit asks with `fresh: true`; every later one sends `fresh: false`.
 */
// reuse-ignore: windowed fetch hook for upload folder files; distinct from cloud FileList
export function useFolderFiles({
  sessionId,
  job,
  filter,
  offset,
  limit,
  folderJobsPort,
  onSessionChanged,
}: UseFolderFilesOptions): UseFolderFilesResult {
  const [sourceReadable, setSourceReadable] = useState(true);
  const [counts, setCounts] = useState<UploadFolderFileCounts>(() => initialFolderFileCounts(job));
  const [hasAnswered, setHasAnswered] = useState(false);
  const [itemsByIndex, setItemsByIndex] = useState<Map<number, UploadFolderFileItem>>(() => new Map());
  const [loading, setLoading] = useState(Boolean(folderJobsPort?.listUploadFolderFiles));
  const [error, setError] = useState<string | null>(null);
  const [retryToken, setRetryToken] = useState(0);

  const mountedRef = useRef(true);
  const reqSeqRef = useRef(0);
  const visitedKeyRef = useRef<string | null>(null);
  const lastRequestKeyRef = useRef<string | null>(null);
  const cacheScopeRef = useRef(`${sessionId}:${job.jobId}:${filter}`);
  const portRef = useRef(folderJobsPort);
  portRef.current = folderJobsPort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);

  // Reset per-filter rows when switching job, session or chip; keep counts so chips do not jump.
  const cacheScope = `${sessionId}:${job.jobId}:${filter}`;
  if (cacheScopeRef.current !== cacheScope) {
    const sameJob = cacheScopeRef.current.startsWith(`${sessionId}:${job.jobId}:`);
    cacheScopeRef.current = cacheScope;
    setItemsByIndex(new Map());
    setError(null);
    if (!sameJob) {
      setSourceReadable(true);
      setCounts(initialFolderFileCounts(job));
      setHasAnswered(false);
    }
  }

  // Only re-ask when a folders change event updates the job or the window/filter moves.
  const jobRevisionKey = `${job.state}:${job.filesDone}:${job.filesFailed}:${job.bytesDone}:${job.filesTotal ?? ""}:${job.speedBps}:${job.reason ?? ""}`;
  const clampedOffset = Math.max(0, Math.floor(offset));
  const clampedLimit = Math.max(1, Math.min(MAX_WINDOW_LIMIT, Math.floor(limit)));
  const visitKey = `${sessionId}:${job.jobId}`;

  useEffect(() => {
    const port = portRef.current;
    if (!port?.listUploadFolderFiles) {
      setLoading(false);
      return;
    }

    const requestKey = `${visitKey}:${filter}:${clampedOffset}:${clampedLimit}:${jobRevisionKey}:${retryToken}`;
    if (lastRequestKeyRef.current === requestKey) {
      return;
    }
    lastRequestKeyRef.current = requestKey;

    const fresh = visitedKeyRef.current !== visitKey;
    visitedKeyRef.current = visitKey;
    const seq = ++reqSeqRef.current;
    const expectedScope = `${sessionId}:${job.jobId}:${filter}`;
    setLoading(true);
    setError(null);

    void port.listUploadFolderFiles({
      expectedSessionId: sessionId,
      jobId: job.jobId,
      filter,
      offset: clampedOffset,
      limit: clampedLimit,
      fresh,
    }).then(
      (page) => {
        if (!mountedRef.current || reqSeqRef.current !== seq || cacheScopeRef.current !== expectedScope) return;
        setSourceReadable(page.sourceReadable);
        setCounts(page.counts);
        setHasAnswered(true);
        setLoading(false);
        setItemsByIndex((prev) => {
          const next = new Map(prev);
          for (const key of next.keys()) {
            if (key >= page.total) next.delete(key);
          }
          page.items.forEach((item, index) => {
            next.set(clampedOffset + index, item);
          });
          return next;
        });
      },
      (raw: unknown) => {
        if (!mountedRef.current || reqSeqRef.current !== seq || cacheScopeRef.current !== expectedScope) return;
        setLoading(false);
        const parsed = parseTransferPortError(raw);
        if (isSessionChangedError(parsed)) {
          onSessionChangedRef.current(parsed, sessionId);
          return;
        }
        setError(resolveMessage(parsed.messageKey));
      },
    );
  }, [sessionId, job.jobId, filter, clampedOffset, clampedLimit, jobRevisionKey, retryToken, visitKey]);

  const total = useMemo(() => totalForFilter(counts, filter), [counts, filter]);
  const retry = useCallback(() => setRetryToken((n) => n + 1), []);

  return {
    sourceReadable,
    counts,
    total,
    itemsByIndex,
    loading,
    error,
    hasAnswered,
    retry,
  };
}

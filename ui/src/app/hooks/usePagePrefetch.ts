import { useEffect, useRef, useState } from "react";
import type { WorkspacePagesProps } from "../WorkspacePages/props";
import type { TrashListOutput } from "../../features/trash";
import type { SharePage } from "../../features/shares";
import type { HistoryListResult } from "../../features/history";
import type { CloudPage } from "../../features/cloud-downloads";

export interface PrefetchedPageSnapshots {
  sessionId: string;
  trash: TrashListOutput | null;
  shares: SharePage | null;
  history: HistoryListResult | null;
  cloud: CloudPage | null;
}

const cache = new Map<string, PrefetchedPageSnapshots>();
const cacheKey = (sessionId: string, page: string) => `${sessionId}|${page}`;

export function clearPagePrefetch(sessionId: string, page?: string) {
  if (page) cache.delete(cacheKey(sessionId, page));
  else for (const key of cache.keys()) if (key.startsWith(`${sessionId}|`)) cache.delete(key);
}

/** Idle snapshot reads run after first paint and are scoped to the active session. */
export function usePagePrefetch(props: WorkspacePagesProps): PrefetchedPageSnapshots {
  const { sessionId, trashPort, sharePort, historyPort, cloudPort, contentRevision, trashRevision, historyReloadToken } = props;
  const revisionKey = `${sessionId}:${contentRevision}:${trashRevision}:${historyReloadToken ?? 0}:${props.cloud.cloudRefreshToken}`;
  const [snapshots, setSnapshots] = useState<PrefetchedPageSnapshots>(() => ({
    sessionId,
    trash: cache.get(cacheKey(sessionId, "trash"))?.trash ?? null,
    shares: cache.get(cacheKey(sessionId, "shares"))?.shares ?? null,
    history: cache.get(cacheKey(sessionId, "history"))?.history ?? null,
    cloud: cache.get(cacheKey(sessionId, "cloud"))?.cloud ?? null,
  }));
  const attempted = useRef<string | null>(null);
  const previousSession = useRef(sessionId);
  useEffect(() => {
    let cancelled = false;
    if (previousSession.current !== sessionId) {
      clearPagePrefetch(previousSession.current);
      previousSession.current = sessionId;
      attempted.current = null;
    }
    const run = async () => {
      if (attempted.current === revisionKey) return;
      attempted.current = revisionKey;
      clearPagePrefetch(sessionId);
      const result: PrefetchedPageSnapshots = { sessionId, trash: null, shares: null, history: null, cloud: null };
      const reads = await Promise.allSettled([
        trashPort?.loadSnapshot?.({ expectedSessionId: sessionId, cursor: null, rediscover: false }) ?? Promise.resolve(null),
        sharePort?.loadSnapshot?.({ expectedSessionId: sessionId, statusFilter: "all" }) ?? Promise.resolve(null),
        historyPort?.snapshot?.({ expectedSessionId: sessionId, filter: "all" }) ?? Promise.resolve(null),
        cloudPort?.loadSnapshot?.({ expectedSessionId: sessionId }) ?? Promise.resolve(null),
      ]);
      if (cancelled) return;
      result.trash = reads[0].status === "fulfilled" ? reads[0].value : null;
      result.shares = reads[1].status === "fulfilled" ? reads[1].value : null;
      result.history = reads[2].status === "fulfilled" ? reads[2].value : null;
      result.cloud = reads[3].status === "fulfilled" ? reads[3].value : null;
      cache.set(cacheKey(sessionId, "trash"), { sessionId, trash: result.trash, shares: null, history: null, cloud: null });
      cache.set(cacheKey(sessionId, "shares"), { sessionId, trash: null, shares: result.shares, history: null, cloud: null });
      cache.set(cacheKey(sessionId, "history"), { sessionId, trash: null, shares: null, history: result.history, cloud: null });
      cache.set(cacheKey(sessionId, "cloud"), { sessionId, trash: null, shares: null, history: null, cloud: result.cloud });
      setSnapshots(result);
    };
    const w = window as Window & { requestIdleCallback?: (callback: () => void, options?: { timeout: number }) => number; cancelIdleCallback?: (id: number) => void };
    if ((import.meta.env.MODE === "test" || import.meta.env.DEV) && new URLSearchParams(window.location.search).get("noPreload") === "1") return;
    const id = w.requestIdleCallback ? w.requestIdleCallback(() => void run(), { timeout: 2_000 }) : window.setTimeout(() => void run(), 1_200);
    return () => { cancelled = true; w.cancelIdleCallback?.(id); window.clearTimeout(id); };
  }, [sessionId, trashPort, sharePort, historyPort, cloudPort, revisionKey]);
  return snapshots.sessionId === sessionId ? snapshots : { sessionId, trash: null, shares: null, history: null, cloud: null };
}

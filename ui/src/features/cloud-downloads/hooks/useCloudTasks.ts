import { useCallback, useEffect, useRef, useState } from "react";
import { useCursorPagination, type CursorAppendStatus } from "../../../components";
import { parsePortError } from "../../../domain/portError";
import type {
  CloudPage,
  CloudPort,
  CloudPortError,
  CloudSnapshot,
  CloudTask,
  PendingSubmission,
} from "../state/types";

export type LoadStatus = "hydrating" | "loading" | "ready" | "error";
export type AppendStatus = CursorAppendStatus;

export interface UseCloudTasksArgs {
  sessionId: string;
  port: CloudPort;
  snapshot: CloudSnapshot | null;
  refreshToken: number;
  onSessionChanged: (error: CloudPortError, expectedSessionId: string) => void;
  initialPage?: CloudPage | null;
}

export function useCloudTasks({
  sessionId,
  port,
  snapshot,
  refreshToken,
  onSessionChanged,
  initialPage,
}: UseCloudTasksArgs) {
  const [tasks, setTasks] = useState<CloudTask[]>(() => initialPage?.tasks ?? []);
  const [pending, setPending] = useState<PendingSubmission[]>(() => initialPage?.pending ?? []);
  const [status, setStatus] = useState<LoadStatus>(initialPage ? "ready" : "hydrating");
  const [error, setError] = useState<CloudPortError | null>(null);
  const [notice, setNotice] = useState<{ tone: "info" | "warning" | "error"; message: string } | null>(null);
  const hydratedSession = useRef<string | null>(initialPage ? sessionId : null);
  const tasksRef = useRef<CloudTask[]>([]);
  tasksRef.current = tasks;
  const prevActive = useRef<string[]>([]);
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const scopeKey = JSON.stringify([sessionId, refreshToken]);
  const {
    nextCursor,
    appendStatus,
    inFlight,
    runFirst,
    loadMore: loadMorePage,
    hydrate,
    invalidate,
  } = useCursorPagination({ scopeKey });

  const handleFailure = useCallback((raw: unknown): CloudPortError => {
    const failure = parsePortError(raw, { code: "ipc_failed", messageKey: "ipc.failed" });
    if (failure.code === "session_changed") onSessionChangedRef.current(failure, sessionId);
    return failure;
  }, [sessionId]);

  const loadFirst = useCallback(async (silent = false) => {
    if (!silent) {
      setStatus("loading");
      setError(null);
    }
    await runFirst(
      () => port.listTasks({ expectedSessionId: sessionId, cursor: null }),
      {
        onPage: (page: CloudPage) => {
          setTasks(page.tasks);
          setPending(page.pending);
          setStatus("ready");
          if (!silent) setNotice(null);
        },
        onError: (raw) => {
          const failure = handleFailure(raw);
          if (silent) return;
          setError(failure);
          setStatus("error");
        },
      },
    );
  }, [port, sessionId, handleFailure, runFirst]);

  useEffect(() => {
    let cancelled = false;
    const boot = async () => {
      if (initialPage && hydratedSession.current === sessionId) {
        hydrate(initialPage.nextCursor);
        await loadFirst(true);
        return;
      }
      if (hydratedSession.current !== sessionId && port.loadSnapshot) {
        let snapshot: CloudPage | null = null;
        try {
          snapshot = await port.loadSnapshot({ expectedSessionId: sessionId });
        } catch {
          snapshot = null;
        }
        if (cancelled) return;
        hydratedSession.current = sessionId;
        if (snapshot) {
          // STU-B04: paint the persisted first page, then revalidate silently.
          setTasks(snapshot.tasks);
          setPending(snapshot.pending);
          hydrate(snapshot.nextCursor);
          setStatus("ready");
          await loadFirst(true);
          return;
        }
      } else {
        hydratedSession.current = sessionId;
      }
      await loadFirst(hydratedSession.current === sessionId && tasksRef.current.length > 0);
    };
    void boot();
    return () => {
      cancelled = true;
      invalidate();
    };
  }, [loadFirst, refreshToken, sessionId, port, hydrate, invalidate, initialPage]);

  const loadMore = useCallback(async () => {
    await loadMorePage(
      (cursor) => port.listTasks({ expectedSessionId: sessionId, cursor }),
      {
        onPage: (page: CloudPage) => {
          setTasks((prev) => {
            const known = new Set(prev.map((task) => task.taskId));
            return [...prev, ...page.tasks.filter((task) => !known.has(task.taskId))];
          });
          setPending((prev) => {
            const known = new Set(prev.map((item) => item.operationId));
            return [...prev, ...page.pending.filter((item) => !known.has(item.operationId))];
          });
        },
        onError: (raw) => {
          handleFailure(raw);
        },
      },
    );
  }, [port, sessionId, handleFailure, loadMorePage]);

  useEffect(() => {
    if (!snapshot) return;
    const activeIds = snapshot.active.map((task) => task.taskId);
    const known = new Set(tasksRef.current.map((task) => task.taskId));
    const vanished = prevActive.current.some((id) => !activeIds.includes(id));
    const introduced = activeIds.some((id) => !known.has(id));
    prevActive.current = activeIds;
    if (status === "ready" && (vanished || introduced)) {
      void loadFirst(true);
    }
  }, [snapshot?.revision, snapshot, status, loadFirst]);

  return { tasks, setTasks, pending, setPending, nextCursor, status, append: appendStatus, inFlight, error, notice, setNotice, handleFailure, loadFirst, loadMore };
}

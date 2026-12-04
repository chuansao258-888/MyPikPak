import { useCallback, useEffect, useRef, useState } from "react";
import type {
  CloudPage,
  CloudPort,
  CloudPortError,
  CloudSnapshot,
  CloudTask,
  PendingSubmission,
} from "../state/types";

export type LoadStatus = "hydrating" | "loading" | "ready" | "error";
export type AppendStatus = "idle" | "loading" | "error" | "exhausted" | "stopped";

export interface UseCloudTasksArgs {
  sessionId: string;
  port: CloudPort;
  snapshot: CloudSnapshot | null;
  refreshToken: number;
  onSessionChanged: (error: CloudPortError, expectedSessionId: string) => void;
}

export function useCloudTasks({
  sessionId,
  port,
  snapshot,
  refreshToken,
  onSessionChanged,
}: UseCloudTasksArgs) {
  const [tasks, setTasks] = useState<CloudTask[]>([]);
  const [pending, setPending] = useState<PendingSubmission[]>([]);
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [status, setStatus] = useState<LoadStatus>("hydrating");
  const [append, setAppend] = useState<AppendStatus>("idle");
  const [error, setError] = useState<CloudPortError | null>(null);
  const [notice, setNotice] = useState<{ tone: "info" | "warning" | "error"; message: string } | null>(null);
  const epoch = useRef(0);
  const inFlight = useRef(false);
  const hydratedSession = useRef<string | null>(null);
  const seenCursors = useRef(new Set<string>());
  const tasksRef = useRef<CloudTask[]>([]);
  tasksRef.current = tasks;
  const prevActive = useRef<string[]>([]);
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  const handleFailure = useCallback((raw: unknown): CloudPortError => {
    const failure = raw as CloudPortError;
    if (failure.code === "session_changed") onSessionChangedRef.current(failure, sessionId);
    return failure;
  }, [sessionId]);

  const loadFirst = useCallback(async (silent = false) => {
    const scope = ++epoch.current;
    if (!silent) {
      setStatus("loading");
      setError(null);
    }
    try {
      const page = await port.listTasks({ expectedSessionId: sessionId, cursor: null });
      if (epoch.current !== scope) return;
      setTasks(page.tasks);
      setPending(page.pending);
      setNextCursor(page.nextCursor);
      seenCursors.current = new Set();
      setAppend(page.nextCursor === null ? "exhausted" : "idle");
      setStatus("ready");
      if (!silent) setNotice(null);
    } catch (raw) {
      if (epoch.current !== scope) return;
      const failure = handleFailure(raw);
      if (silent) return;
      setError(failure);
      setStatus("error");
    }
  }, [port, sessionId, handleFailure]);

  useEffect(() => {
    let cancelled = false;
    const boot = async () => {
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
          setNextCursor(snapshot.nextCursor);
          seenCursors.current = new Set();
          setAppend(snapshot.nextCursor === null ? "exhausted" : "idle");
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
      epoch.current += 1;
      inFlight.current = false;
    };
  }, [loadFirst, refreshToken, sessionId, port]);

  const loadMore = useCallback(async () => {
    if (inFlight.current || nextCursor === null) return;
    const cursor = nextCursor;
    if (seenCursors.current.has(cursor)) {
      setNextCursor(null);
      setAppend("stopped");
      return;
    }
    inFlight.current = true;
    setAppend("loading");
    const scope = epoch.current;
    try {
      const page = await port.listTasks({ expectedSessionId: sessionId, cursor });
      if (epoch.current !== scope) return;
      seenCursors.current.add(cursor);
      setTasks((prev) => {
        const known = new Set(prev.map((task) => task.taskId));
        return [...prev, ...page.tasks.filter((task) => !known.has(task.taskId))];
      });
      setPending((prev) => {
        const known = new Set(prev.map((item) => item.operationId));
        return [...prev, ...page.pending.filter((item) => !known.has(item.operationId))];
      });
      if (page.nextCursor !== null && seenCursors.current.has(page.nextCursor)) {
        setNextCursor(null);
        setAppend("stopped");
      } else {
        setNextCursor(page.nextCursor);
        setAppend(page.nextCursor === null ? "exhausted" : "idle");
      }
    } catch (raw) {
      if (epoch.current !== scope) return;
      handleFailure(raw);
      setAppend("error");
    } finally {
      if (epoch.current === scope) inFlight.current = false;
    }
  }, [port, sessionId, nextCursor, handleFailure]);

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

  return { tasks, setTasks, pending, setPending, nextCursor, status, append, error, notice, setNotice, handleFailure, loadFirst, loadMore };
}

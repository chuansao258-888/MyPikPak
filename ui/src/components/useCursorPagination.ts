import { useCallback, useLayoutEffect, useRef, useState } from "react";

export type CursorAppendStatus = "idle" | "loading" | "error" | "exhausted" | "stopped";

/** The chain only needs the cursor; pages keep their full domain shape. */
export interface CursorPage {
  nextCursor: string | null;
}

export interface CursorPageMeta {
  /** True for load-more pages, false for the first page of a scope. */
  append: boolean;
  /** Cursor used for the request; null for a first page. */
  cursor: string | null;
  /** Epoch of the request that produced this page. */
  epoch: number;
  /** The page's next cursor was already seen, so pagination stopped as a loop. */
  stopped: boolean;
  /** Resolved cursor after loop detection; null when stopped or exhausted. */
  nextCursor: string | null;
}

export interface CursorErrorMeta {
  append: boolean;
  cursor: string | null;
  epoch: number;
  action: "stop" | "error";
}

export interface CursorHandlers<TPage extends CursorPage> {
  /** Return an override to pin the cursor (e.g. a silent refresh that keeps later pages). */
  onPage?: (page: TPage, meta: CursorPageMeta) => { nextCursor?: string | null } | void;
  onError?: (error: unknown, meta: CursorErrorMeta) => void;
  /** Return "stop" to end the chain silently instead of surfacing an error status. */
  classifyError?: (error: unknown) => "stop" | "error";
  /** First pages only: keep the existing seen-cursor set (silent refresh over retained pages). */
  resetSeen?: boolean;
}

export interface CursorPagination {
  nextCursor: string | null;
  appendStatus: CursorAppendStatus;
  inFlight: boolean;
  runFirst: <TPage extends CursorPage>(
    load: () => Promise<TPage>,
    handlers?: CursorHandlers<TPage>,
  ) => Promise<void>;
  loadMore: <TPage extends CursorPage>(
    load: (cursor: string) => Promise<TPage>,
    handlers?: CursorHandlers<TPage>,
  ) => Promise<void>;
  /** Cancel in-flight work and drop the chain. */
  reset: () => void;
  /** Cancel in-flight work without clearing the chain (unmount / effect cleanup). */
  invalidate: () => void;
  /** Seed the chain from a cached snapshot without fetching. */
  hydrate: (nextCursor: string | null) => void;
  currentEpoch: () => number;
  getCursor: () => string | null;
  isInFlight: () => boolean;
  hasSeenCursor: () => boolean;
}

/**
 * Shared cursor-chain state (FE-P2-01): single-flight appends, `seenCursors` loop
 * detection, epoch cancellation on scope reset, and idle/loading/error/exhausted/stopped
 * transitions. Consumers keep their own items, status and error mapping through
 * `onPage`/`onError`, so their external APIs stay unchanged.
 */
export function useCursorPagination({ scopeKey }: { scopeKey: string }): CursorPagination {
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [appendStatus, setAppendStatus] = useState<CursorAppendStatus>("idle");
  const [inFlight, setInFlight] = useState(false);
  const cursorRef = useRef<string | null>(null);
  const appendRef = useRef<CursorAppendStatus>("idle");
  const inFlightRef = useRef(false);
  const seenRef = useRef<Set<string>>(new Set());
  const epochRef = useRef(0);
  const scopeRef = useRef(scopeKey);

  const commitCursor = useCallback((value: string | null) => {
    cursorRef.current = value;
    setNextCursor(value);
  }, []);
  const commitAppend = useCallback((value: CursorAppendStatus) => {
    appendRef.current = value;
    setAppendStatus(value);
  }, []);
  const commitInFlight = useCallback((value: boolean) => {
    inFlightRef.current = value;
    setInFlight(value);
  }, []);

  // A scope change invalidates every in-flight completion before the consumer's
  // effect runs (layout effects fire in call order, so this precedes consumer effects).
  useLayoutEffect(() => {
    if (scopeRef.current === scopeKey) return;
    scopeRef.current = scopeKey;
    epochRef.current += 1;
    seenRef.current = new Set();
    inFlightRef.current = false;
    setInFlight(false);
    cursorRef.current = null;
    setNextCursor(null);
    appendRef.current = "idle";
    setAppendStatus("idle");
  }, [scopeKey]);

  const reset = useCallback(() => {
    epochRef.current += 1;
    seenRef.current = new Set();
    commitInFlight(false);
    commitCursor(null);
    commitAppend("idle");
  }, [commitAppend, commitCursor, commitInFlight]);

  const invalidate = useCallback(() => {
    epochRef.current += 1;
    commitInFlight(false);
  }, [commitInFlight]);

  const hydrate = useCallback((cursor: string | null) => {
    seenRef.current = new Set();
    commitInFlight(false);
    commitCursor(cursor);
    commitAppend(cursor === null ? "exhausted" : "idle");
  }, [commitAppend, commitCursor, commitInFlight]);

  const runFirst = useCallback(async <TPage extends CursorPage>(
    load: () => Promise<TPage>,
    handlers: CursorHandlers<TPage> = {},
  ): Promise<void> => {
    const epoch = ++epochRef.current;
    if (handlers.resetSeen !== false) seenRef.current = new Set();
    commitInFlight(true);
    commitAppend("idle");
    try {
      const page = await load();
      if (epoch !== epochRef.current) return;
      let resolved: string | null = page.nextCursor;
      commitCursor(resolved);
      commitAppend(resolved === null ? "exhausted" : "idle");
      const override = handlers.onPage?.(page, {
        append: false, cursor: null, epoch, stopped: false, nextCursor: resolved,
      });
      if (epoch !== epochRef.current) return;
      if (override && "nextCursor" in override) {
        resolved = override.nextCursor ?? null;
        commitCursor(resolved);
        commitAppend(resolved === null ? "exhausted" : "idle");
      }
    } catch (error) {
      if (epoch !== epochRef.current) return;
      const action = handlers.classifyError?.(error) ?? "error";
      commitAppend(action === "stop" ? "stopped" : "idle");
      if (action === "stop") commitCursor(null);
      handlers.onError?.(error, { append: false, cursor: null, epoch, action });
    } finally {
      if (epoch === epochRef.current) commitInFlight(false);
    }
  }, [commitAppend, commitCursor, commitInFlight]);

  const loadMore = useCallback(async <TPage extends CursorPage>(
    load: (cursor: string) => Promise<TPage>,
    handlers: CursorHandlers<TPage> = {},
  ): Promise<void> => {
    if (inFlightRef.current) return;
    const cursor = cursorRef.current;
    if (cursor === null) return;
    if (seenRef.current.has(cursor)) {
      commitCursor(null);
      commitAppend("stopped");
      return;
    }
    const epoch = epochRef.current;
    commitInFlight(true);
    commitAppend("loading");
    try {
      const page = await load(cursor);
      if (epoch !== epochRef.current) return;
      seenRef.current.add(cursor);
      const duplicate = page.nextCursor !== null && seenRef.current.has(page.nextCursor);
      let resolved: string | null = duplicate ? null : page.nextCursor;
      commitCursor(resolved);
      commitAppend(duplicate ? "stopped" : resolved === null ? "exhausted" : "idle");
      const override = handlers.onPage?.(page, {
        append: true, cursor, epoch, stopped: duplicate, nextCursor: resolved,
      });
      if (epoch !== epochRef.current) return;
      if (override && "nextCursor" in override) {
        resolved = override.nextCursor ?? null;
        commitCursor(resolved);
        commitAppend(resolved === null ? "exhausted" : "idle");
      }
    } catch (error) {
      if (epoch !== epochRef.current) return;
      const action = handlers.classifyError?.(error) ?? "error";
      // Keep the cursor on a normal error so the caller's retry can reuse it.
      commitAppend(action === "stop" ? "stopped" : "error");
      if (action === "stop") commitCursor(null);
      handlers.onError?.(error, { append: true, cursor, epoch, action });
    } finally {
      if (epoch === epochRef.current) commitInFlight(false);
    }
  }, [commitAppend, commitCursor, commitInFlight]);

  const currentEpoch = useCallback(() => epochRef.current, []);
  const getCursor = useCallback(() => cursorRef.current, []);
  const isInFlight = useCallback(() => inFlightRef.current, []);
  const hasSeenCursor = useCallback(() => seenRef.current.size > 0, []);

  return {
    nextCursor,
    appendStatus,
    inFlight,
    runFirst,
    loadMore,
    reset,
    invalidate,
    hydrate,
    currentEpoch,
    getCursor,
    isInFlight,
    hasSeenCursor,
  };
}

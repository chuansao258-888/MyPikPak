import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useCursorPagination } from "../../../components";
import type { DrivePortError } from "../../files";
import { shareError } from "../components/ShareFeedback";
import type { SessionChanged, ShareFilter, SharePage, SharePort } from "../state/types";

interface LoadState {
  page: SharePage | null;
  status: "hydrating" | "loading" | "ready" | "appending" | "initial_error" | "append_error" | "reload" | "duplicate" | "refresh_error";
  error: DrivePortError | null;
}

const hydrating: LoadState = { page: null, status: "hydrating", error: null };
const loading: LoadState = { page: null, status: "loading", error: null };

export function useSharePages(
  list: SharePort["list"],
  sessionId: string,
  filter: ShareFilter,
  onSessionChanged: SessionChanged,
  revision: number,
  active = true,
  loadSnapshot?: SharePort["loadSnapshot"],
  prefetchedSnapshot?: SharePage | null,
) {
  const [load, setLoad] = useState(hydrating);
  const loadRef = useRef(load);
  loadRef.current = load;
  const page = useRef<HTMLDivElement>(null);
  const tail = useRef<HTMLDivElement>(null);
  const page1Ids = useRef(new Set<string>());
  const prevKey = useRef<{
    sessionId: string;
    filter: ShareFilter;
    list: SharePort["list"];
  } | null>(null);
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const prevRevision = useRef(revision);
  const prevActive = useRef(active);
  const pendingFullLoad = useRef(false);
  const scopeKey = JSON.stringify([sessionId, filter]);
  const {
    nextCursor,
    runFirst,
    loadMore: loadMorePage,
    reset: resetPagination,
    invalidate,
    hydrate: hydrateCursor,
    currentEpoch,
    getCursor,
    isInFlight,
    hasSeenCursor,
  } = useCursorPagination({ scopeKey });

  const fetch = useCallback(async (cursor: string | null, options?: { silent?: boolean; forceSilent?: boolean }) => {
    if (!list) return;
    const silent = Boolean(options?.silent) && !cursor
      && (options?.forceSilent === true || loadRef.current.page !== null);
    if (!silent && isInFlight()) return;
    const hadLaterPages = hasSeenCursor();
    const previousCursor = getCursor();
    if (cursor === null) {
      if (!silent) setLoad(loading);
      await runFirst(
        () => list({ expectedSessionId: sessionId, statusFilter: filter, cursor: null }),
        {
          // A silent refresh that keeps later pages must keep their cursors marked as seen.
          resetSeen: !(silent && hadLaterPages),
          onPage: (result, meta) => {
            const newPage1Ids = new Set(result.items.map((item) => item.id));
            const prevPage1Ids = page1Ids.current;
            page1Ids.current = newPage1Ids;
            const keepLater = silent && hadLaterPages && meta.nextCursor !== null && loadRef.current.page !== null;
            setLoad((previous) => {
              if (silent && previous.page && hadLaterPages && meta.nextCursor !== null) {
                const laterItems = previous.page.items.filter(
                  (item) => !prevPage1Ids.has(item.id) && !newPage1Ids.has(item.id),
                );
                return {
                  page: {
                    ...result,
                    items: [...result.items, ...laterItems],
                    nextCursor: previous.page.nextCursor,
                  },
                  status: "ready",
                  error: null,
                };
              }
              return { page: { ...result, nextCursor: meta.nextCursor }, status: "ready", error: null };
            });
            return keepLater ? { nextCursor: previousCursor } : undefined;
          },
          onError: (failure) => {
            const error = shareError(failure, sessionId, onSessionChangedRef.current);
            if (silent) {
              // STU-B04: a failed silent refresh keeps the snapshot and shows no
              // error, unless there was no snapshot to paint.
              setLoad((previous) => previous.page
                ? { ...previous, error: null, status: "ready" }
                : { ...previous, error, status: "refresh_error" });
            } else {
              setLoad({ ...loading, error, status: "initial_error" });
            }
          },
        },
      );
      return;
    }
    const appending = { ...loadRef.current, status: "appending" as const, error: null };
    loadRef.current = appending;
    setLoad(appending);
    await loadMorePage(
      (next) => list({ expectedSessionId: sessionId, statusFilter: filter, cursor: next }),
      {
        onPage: (result, meta) => {
          const previous = loadRef.current;
          const items = new Map(previous.page?.items.map((item) => [item.id, item]));
          for (const item of result.items) items.set(item.id, item);
          const next: LoadState = {
            page: { ...result, items: [...items.values()], nextCursor: meta.nextCursor },
            status: meta.stopped ? "duplicate" : "ready",
            error: null,
          };
          loadRef.current = next;
          setLoad(next);
        },
        onError: (failure) => {
          const error = shareError(failure, sessionId, onSessionChangedRef.current);
          const invalidCursor = Boolean(cursor) && ["invalid_input", "pagination_limit"].includes(error.code);
          const next: LoadState = { ...loadRef.current, error, status: invalidCursor ? "reload" : "append_error" };
          loadRef.current = next;
          setLoad(next);
        },
      },
    );
  }, [filter, list, sessionId, runFirst, loadMorePage, isInFlight, hasSeenCursor, getCursor]);

  // STU-B04: paint the persisted first page, then reconcile from the server
  // silently. No snapshot (or a failed snapshot read) keeps the old loading read.
  const hydrate = useCallback(async () => {
    const requested = currentEpoch();
    // AUD-R08: the prefetch is an "all" read, so it may only be painted under the
    // "all" filter; other filters read their own persisted page.
    if (filter === "all" && prefetchedSnapshot) {
      page1Ids.current = new Set(prefetchedSnapshot.items.map((item) => item.id));
      hydrateCursor(prefetchedSnapshot.nextCursor);
      setLoad({ page: prefetchedSnapshot, status: "ready", error: null });
      await fetch(null, { silent: true, forceSilent: true });
      return;
    }
    if (loadSnapshot) {
      try {
        const snapshot = await loadSnapshot({ expectedSessionId: sessionId, statusFilter: filter });
        if (currentEpoch() !== requested) return;
        if (snapshot) {
          page1Ids.current = new Set(snapshot.items.map((item) => item.id));
          hydrateCursor(snapshot.nextCursor);
          setLoad({ page: snapshot, status: "ready", error: null });
          await fetch(null, { silent: true, forceSilent: true });
          return;
        }
      } catch {
        // Best-effort snapshot; fall through to the regular server read.
      }
    }
    if (currentEpoch() !== requested) return;
    await fetch(null, { silent: false });
  }, [fetch, filter, sessionId, loadSnapshot, currentEpoch, hydrateCursor, prefetchedSnapshot]);

  useLayoutEffect(() => {
    const keyChanged =
      prevKey.current === null ||
      prevKey.current.sessionId !== sessionId ||
      prevKey.current.filter !== filter ||
      prevKey.current.list !== list;
    const revisionChanged = prevRevision.current !== revision;
    const activated = !prevActive.current && active;

    prevKey.current = { sessionId, filter, list };
    prevRevision.current = revision;
    prevActive.current = active;

    if (keyChanged) {
      resetPagination();
      page1Ids.current.clear();
      setLoad(active ? loading : hydrating);
      if (active) {
        pendingFullLoad.current = false;
        void hydrate();
      } else {
        pendingFullLoad.current = true;
      }
    } else if (activated) {
      if (pendingFullLoad.current || loadRef.current.page === null) {
        pendingFullLoad.current = false;
        void hydrate();
      } else {
        void fetch(null, { silent: true });
      }
    } else if (revisionChanged && active) {
      void fetch(null, { silent: loadRef.current.page !== null });
    }
  }, [fetch, hydrate, revision, active, sessionId, filter, list, resetPagination]);

  useEffect(() => () => {
    invalidate();
    prevKey.current = null;
  }, [invalidate]);

  useEffect(() => {
    const cursor = load.page?.nextCursor;
    const scroll = page.current?.closest(".mp-content-scroll");
    const sentinel = tail.current;
    if (!active || !cursor || load.status !== "ready" || !scroll || !sentinel) return;
    const check = () => {
      const current = loadRef.current;
      const nextCursor = current.page?.nextCursor;
      if (current.status !== "ready" || !nextCursor) return;
      if (scroll.clientHeight > 0 && sentinel.getBoundingClientRect().top <= scroll.getBoundingClientRect().bottom) {
        void fetch(nextCursor);
      }
    };
    scroll.addEventListener("scroll", check, { passive: true });
    const resize = typeof ResizeObserver !== "undefined" ? new ResizeObserver(check) : null;
    resize?.observe(scroll);
    check();
    return () => { scroll.removeEventListener("scroll", check); resize?.disconnect(); };
  }, [load, fetch, active]);

  // The chain owns the cursor; keep the page projection in sync for the table/tail.
  const visibleLoad = load.page && load.page.nextCursor !== nextCursor
    ? { ...load, page: { ...load.page, nextCursor } }
    : load;
  return { load: visibleLoad, page, tail, fetch };
}

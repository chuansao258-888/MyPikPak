import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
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
) {
  const [load, setLoad] = useState(hydrating);
  const loadRef = useRef(load);
  loadRef.current = load;
  const page = useRef<HTMLDivElement>(null);
  const tail = useRef<HTMLDivElement>(null);
  const epoch = useRef(0);
  const inFlight = useRef(false);
  const used = useRef(new Set<string>());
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

  const fetch = useCallback(async (cursor: string | null, options?: { silent?: boolean; forceSilent?: boolean }) => {
    if (!list) return;
    const silent = Boolean(options?.silent) && !cursor
      && (options?.forceSilent === true || loadRef.current.page !== null);
    if (!silent && inFlight.current) return;
    if (silent && inFlight.current) {
      epoch.current += 1;
      inFlight.current = false;
    }
    inFlight.current = true;
    const requested = epoch.current;
    if (!silent) {
      setLoad((previous) => cursor ? { ...previous, status: "appending", error: null } : loading);
    }
    try {
      const result = await list({ expectedSessionId: sessionId, statusFilter: filter, cursor });
      if (epoch.current !== requested) return;
      if (cursor) {
        used.current.add(cursor);
        const duplicate = result.nextCursor !== null && used.current.has(result.nextCursor);
        setLoad((previous) => {
          const items = new Map(previous.page?.items.map((item) => [item.id, item]));
          for (const item of result.items) items.set(item.id, item);
          return {
            page: { ...result, items: [...items.values()], nextCursor: duplicate ? null : result.nextCursor },
            status: duplicate ? "duplicate" : "ready",
            error: null,
          };
        });
      } else {
        const newPage1Ids = new Set(result.items.map((item) => item.id));
        const prevPage1Ids = page1Ids.current;
        page1Ids.current = newPage1Ids;
        setLoad((previous) => {
          if (silent && previous.page) {
            const hasLaterPages = used.current.size > 0;
            if (hasLaterPages && result.nextCursor !== null) {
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
            used.current.clear();
          }
          return { page: result, status: "ready", error: null };
        });
      }
    } catch (failure) {
      if (epoch.current !== requested) return;
      const error = shareError(failure, sessionId, onSessionChangedRef.current);
      if (silent) {
        // STU-B04: a failed silent refresh keeps the snapshot and shows no
        // error, unless there was no snapshot to paint.
        setLoad((previous) => previous.page
          ? { ...previous, error: null, status: "ready" }
          : { ...previous, error, status: "refresh_error" });
      } else {
        const invalidCursor = cursor && ["invalid_input", "pagination_limit"].includes(error.code);
        setLoad((previous) => ({ ...previous, error, status: invalidCursor ? "reload" : cursor ? "append_error" : "initial_error" }));
      }
    } finally { if (epoch.current === requested) inFlight.current = false; }
  }, [filter, sessionId, list]);

  // STU-B04: paint the persisted first page, then reconcile from the server
  // silently. No snapshot (or a failed snapshot read) keeps the old loading read.
  const hydrate = useCallback(async () => {
    const requested = epoch.current;
    if (loadSnapshot) {
      try {
        const snapshot = await loadSnapshot({ expectedSessionId: sessionId, statusFilter: filter });
        if (epoch.current !== requested) return;
        if (snapshot) {
          page1Ids.current = new Set(snapshot.items.map((item) => item.id));
          used.current.clear();
          setLoad({ page: snapshot, status: "ready", error: null });
          await fetch(null, { silent: true, forceSilent: true });
          return;
        }
      } catch {
        // Best-effort snapshot; fall through to the regular server read.
      }
    }
    if (epoch.current !== requested) return;
    await fetch(null, { silent: false });
  }, [fetch, filter, sessionId, loadSnapshot]);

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
      epoch.current += 1;
      used.current.clear();
      page1Ids.current.clear();
      inFlight.current = false;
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
  }, [fetch, hydrate, revision, active, sessionId, filter, list]);

  useEffect(() => () => {
    epoch.current += 1;
    prevKey.current = null;
    inFlight.current = false;
  }, []);

  useEffect(() => {
    const cursor = load.page?.nextCursor;
    const scroll = page.current?.closest(".mp-content-scroll");
    const sentinel = tail.current;
    if (!active || !cursor || load.status !== "ready" || !scroll || !sentinel) return;
    const check = () => {
      if (scroll.clientHeight > 0 && sentinel.getBoundingClientRect().top <= scroll.getBoundingClientRect().bottom) {
        void fetch(cursor);
      }
    };
    scroll.addEventListener("scroll", check, { passive: true });
    const resize = typeof ResizeObserver !== "undefined" ? new ResizeObserver(check) : null;
    resize?.observe(scroll);
    check();
    return () => { scroll.removeEventListener("scroll", check); resize?.disconnect(); };
  }, [load, fetch, active]);

  return { load, page, tail, fetch };
}

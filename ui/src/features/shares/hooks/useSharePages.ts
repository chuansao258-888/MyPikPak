import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { DrivePortError } from "../../files";
import { shareError } from "../components/ShareFeedback";
import type { SessionChanged, ShareFilter, SharePage, SharePort } from "../state/types";

interface LoadState {
  page: SharePage | null;
  status: "loading" | "ready" | "appending" | "initial_error" | "append_error" | "reload" | "duplicate";
  error: DrivePortError | null;
}

const loading: LoadState = { page: null, status: "loading", error: null };

export function useSharePages(list: SharePort["list"], sessionId: string, filter: ShareFilter,
  onSessionChanged: SessionChanged, revision: number) {
  const [load, setLoad] = useState(loading);
  const page = useRef<HTMLDivElement>(null);
  const tail = useRef<HTMLDivElement>(null);
  const epoch = useRef(0);
  const inFlight = useRef(false);
  const used = useRef(new Set<string>());
  const fetch = useCallback(async (cursor: string | null) => {
    if (!list || inFlight.current) return;
    inFlight.current = true;
    const requested = epoch.current;
    setLoad((previous) => cursor ? { ...previous, status: "appending", error: null } : loading);
    try {
      const result = await list({ expectedSessionId: sessionId, statusFilter: filter, cursor });
      if (epoch.current !== requested) return;
      if (cursor) used.current.add(cursor);
      const duplicate = result.nextCursor !== null && used.current.has(result.nextCursor);
      setLoad((previous) => {
        const items = new Map(cursor ? previous.page?.items.map((item) => [item.id, item]) : undefined);
        for (const item of result.items) items.set(item.id, item);
        return { page: { ...result, items: [...items.values()], nextCursor: duplicate ? null : result.nextCursor },
          status: duplicate ? "duplicate" : "ready", error: null };
      });
    } catch (failure) {
      if (epoch.current !== requested) return;
      const error = shareError(failure, sessionId, onSessionChanged);
      const invalidCursor = cursor && ["invalid_input", "pagination_limit"].includes(error.code);
      setLoad((previous) => ({ ...previous, error, status: invalidCursor ? "reload" : cursor ? "append_error" : "initial_error" }));
    } finally { if (epoch.current === requested) inFlight.current = false; }
  }, [filter, sessionId, list, onSessionChanged]);

  useLayoutEffect(() => {
    epoch.current += 1;
    used.current.clear();
    inFlight.current = false;
    void fetch(null);
    return () => { epoch.current += 1; };
  }, [fetch, revision]);

  useEffect(() => {
    const cursor = load.page?.nextCursor;
    const scroll = page.current?.closest(".mp-content-scroll");
    const sentinel = tail.current;
    if (!cursor || load.status !== "ready" || !scroll || !sentinel) return;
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
  }, [load, fetch]);

  return { load, page, tail, fetch };
}

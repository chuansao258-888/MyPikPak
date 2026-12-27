import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { LOADING_STATE_DELAY_MS } from "../../../components";
import type { LibraryWork } from "../../../domain/library";
import type { useLibraryWorks } from "./useLibraryWorks";

type WorksList = Pick<ReturnType<typeof useLibraryWorks>, "scopeKey" | "works" | "knownWorks" | "loaded" | "error">;

export interface WallRows {
  /** What the wall paints: the rows of the current filter and sort, or for a moment the ones before. */
  rows: LibraryWork[];
  /** The rows are the ones before: they are painted, but nobody can click, open or select them. */
  held: boolean;
  /** Delay of the loading state; none when the held rows have used it up already. */
  loadingDelayMs: number;
}

/** V12 (BRW-B21a): after a change of filter, sort or place the painted rows stay until the answer, at most
 *  as long as the loading state waits, so that no empty frame stands between two filled walls. Only rows that
 *  were on the screen are kept, and a failed read takes them away. */
export function useWallRows(list: WorksList, wallOpen: boolean, holdUntilAnswer = false): WallRows {
  const waiting = wallOpen && list.works.length === 0 && !list.loaded && !list.error;
  const [expired, setExpired] = useState(false);
  const painted = useRef(false);
  const held = waiting && (!expired || holdUntilAnswer) && painted.current;
  const rows = held ? list.knownWorks : list.works;
  useLayoutEffect(() => { painted.current = wallOpen && rows.length > 0; });
  useEffect(() => {
    if (!waiting) setExpired(false);
    if (!held || holdUntilAnswer) return undefined;
    const timer = window.setTimeout(() => setExpired(true), LOADING_STATE_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [held, holdUntilAnswer, list.scopeKey, waiting]);
  return { rows, held, loadingDelayMs: expired ? 0 : LOADING_STATE_DELAY_MS };
}

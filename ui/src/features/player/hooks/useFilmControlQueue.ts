import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type MutableRefObject,
} from "react";
import type { OpenedPlayback, PlaybackPort, PlaybackSessionKey } from "../../viewer";
import type { PlayerStateAction } from "../state/reducer";
import type { PlayerPhase, PlayerPort, PlayerState } from "../state/types";

export type FilmControlAction = "step_prev" | "step_next" | "select";

export interface FilmControlPendingNav {
  targetEntryId: string;
  seq: number;
}

interface PendingCoalesced {
  selectEntryId: string | null;
  delta: number;
}

export interface FilmControlQueueDeps {
  portRef: MutableRefObject<PlaybackPort>;
  playerPortRef: MutableRefObject<PlayerPort | undefined>;
  mountedRef: MutableRefObject<boolean>;
  activeSessionIdRef: MutableRefObject<string>;
  activeKeyRef: MutableRefObject<PlaybackSessionKey | null>;
  openedRef: MutableRefObject<OpenedPlayback | null>;
  playerStateRef: MutableRefObject<PlayerState>;
  staleResyncAttemptedRef: MutableRefObject<boolean>;
  mapOpened: (opened: OpenedPlayback, prev?: PlayerState) => PlayerState;
  dispatch: Dispatch<PlayerStateAction>;
  setOpened: (opened: OpenedPlayback) => void;
  setBoundary: (boundary: "first" | "last" | null) => void;
  handleSessionError: (
    err: unknown,
    reqSessionId: string,
    reqKey?: PlaybackSessionKey | null,
  ) => Promise<boolean>;
  phase: PlayerPhase;
}

function clampIndex(index: number, length: number): number {
  return Math.min(Math.max(index, 0), length - 1);
}

export function useFilmControlQueue(deps: FilmControlQueueDeps) {
  const depsRef = useRef(deps);
  depsRef.current = deps;

  const [pendingNav, setPendingNavState] = useState<FilmControlPendingNav | null>(null);
  const pendingNavRef = useRef<FilmControlPendingNav | null>(pendingNav);
  pendingNavRef.current = pendingNav;

  const inFlightRef = useRef<{ landingIndex: number } | null>(null);
  const pendingRef = useRef<PendingCoalesced | null>(null);
  // True while a presented switch session is still `loading`; its transition
  // out of loading (the cover's existing fade) is what clears the nav state.
  const awaitingStartRef = useRef(false);

  const setNav = useCallback((targetEntryId: string) => {
    if (pendingNavRef.current?.targetEntryId === targetEntryId) return;
    const next = { targetEntryId, seq: (pendingNavRef.current?.seq ?? 0) + 1 };
    pendingNavRef.current = next;
    setPendingNavState(next);
  }, []);

  const clearNav = useCallback(() => {
    if (pendingNavRef.current === null) return;
    pendingNavRef.current = null;
    setPendingNavState(null);
  }, []);

  const dispatchControl = useCallback(
    async (action: FilmControlAction, targetEntryId: string | undefined, landingIndex: number) => {
      const d = depsRef.current;
      const key = d.activeKeyRef.current;
      if (!key) return;
      inFlightRef.current = { landingIndex };
      try {
        const nextOpened = await d.portRef.current.control({
          playbackId: key.playbackId,
          windowId: key.windowId,
          generation: key.generation,
          action,
          ...(targetEntryId !== undefined ? { entryId: targetEntryId } : {}),
          expectedSessionId: d.activeSessionIdRef.current,
        });
        if (!d.mountedRef.current) return;
        d.staleResyncAttemptedRef.current = false;
        const nextKey: PlaybackSessionKey = {
          playbackId: nextOpened.playbackId,
          windowId: nextOpened.windowId,
          generation: nextOpened.generation,
        };
        // VWR-B16: the returned key/opened snapshot is always authoritative,
        // even when this result is superseded for presentation.
        d.activeKeyRef.current = nextKey;
        d.openedRef.current = nextOpened;
        d.setOpened(nextOpened);
        inFlightRef.current = null;

        const pending = pendingRef.current;
        pendingRef.current = null;
        if (pending) {
          const { items, currentIndex: landedIndex } = nextOpened.film;
          let targetIndex: number;
          if (pending.selectEntryId) {
            const selectIndex = items.findIndex((item) => item.entryId === pending.selectEntryId);
            targetIndex = selectIndex < 0 ? -1 : clampIndex(selectIndex + pending.delta, items.length);
          } else {
            targetIndex =
              pending.delta === 0
                ? landedIndex
                : clampIndex(landedIndex + pending.delta, items.length);
          }
          const coalescedTargetId =
            targetIndex >= 0
              ? items[targetIndex]?.entryId
              : (pending.selectEntryId ?? undefined);
          if (coalescedTargetId && coalescedTargetId !== nextOpened.entryId) {
            // Superseded: skip presentation, dispatch the coalesced target
            // from the adopted key; the cover stays on the final target.
            setNav(coalescedTargetId);
            void dispatchControl(
              "select",
              coalescedTargetId,
              targetIndex >= 0 ? targetIndex : nextOpened.film.currentIndex,
            );
            return;
          }
        }

        const portState = d.playerPortRef.current?.getInitialState?.(nextKey);
        const nextState = portState ?? d.mapOpened(nextOpened, d.playerStateRef.current);
        d.dispatch({ type: "hydrate", state: nextState });
        if (nextState.phase === "loading") {
          awaitingStartRef.current = true;
        } else {
          awaitingStartRef.current = false;
          clearNav();
        }
      } catch (err) {
        inFlightRef.current = null;
        pendingRef.current = null;
        awaitingStartRef.current = false;
        clearNav();
        if (d.mountedRef.current) {
          await d.handleSessionError(err, d.activeSessionIdRef.current, key);
        }
      }
    },
    [clearNav, setNav],
  );

  const requestFilmControl = useCallback(
    (action: FilmControlAction, targetEntryId?: string) => {
      const d = depsRef.current;
      const current = d.openedRef.current;
      if (!current || !d.activeKeyRef.current) return;
      const { currentIndex, items } = current.film;
      if (items.length === 0) return;

      if (!inFlightRef.current) {
        let landingIndex: number;
        let navEntryId: string;
        if (action === "select") {
          if (!targetEntryId || targetEntryId === current.entryId) {
            d.setBoundary(null);
            return;
          }
          landingIndex = clampIndex(items.findIndex((item) => item.entryId === targetEntryId), items.length);
          navEntryId = targetEntryId;
        } else {
          landingIndex = currentIndex + (action === "step_next" ? 1 : -1);
          if (landingIndex < 0) {
            d.setBoundary("first");
            return;
          }
          if (landingIndex >= items.length) {
            d.setBoundary("last");
            return;
          }
          navEntryId = items[landingIndex]?.entryId ?? current.entryId;
        }
        d.setBoundary(null);
        // PV1-B01: a new presented switch starts fresh; the previous session's
        // start (still awaited here) must not clear the new target's cover.
        awaitingStartRef.current = false;
        // VWR-B16: pendingNav is set synchronously in the click handler so the
        // cover renders in this same render, before any IPC settles.
        setNav(navEntryId);
        void dispatchControl(action, action === "select" ? targetEntryId : undefined, landingIndex);
        return;
      }

      // A control is in flight: coalesce instead of dropping the click.
      if (action === "select") {
        if (!targetEntryId || targetEntryId === pendingNavRef.current?.targetEntryId) return;
        pendingRef.current = { selectEntryId: targetEntryId, delta: 0 };
        setNav(targetEntryId);
        return;
      }
      const step = action === "step_next" ? 1 : -1;
      const p = pendingRef.current ?? { selectEntryId: null, delta: 0 };
      const baseIndex = p.selectEntryId
        ? Math.max(0, items.findIndex((item) => item.entryId === p.selectEntryId!))
        : inFlightRef.current.landingIndex;
      const projected = clampIndex(baseIndex + p.delta + step, items.length);
      p.delta = projected - baseIndex;
      pendingRef.current = p;
      if (p.delta === 0 && !p.selectEntryId) {
        pendingRef.current = null;
        return;
      }
      const navEntryId = items[projected]?.entryId;
      if (navEntryId) setNav(navEntryId);
    },
    [dispatchControl, setNav],
  );

  useEffect(() => {
    // PV1-B01: never clear the nav while a control is in flight; its settle
    // path owns the cover for the (possibly new) target.
    if (awaitingStartRef.current && !inFlightRef.current && deps.phase !== "loading") {
      awaitingStartRef.current = false;
      clearNav();
    }
  }, [deps.phase, clearNav]);

  const resetControlQueue = useCallback(() => {
    inFlightRef.current = null;
    pendingRef.current = null;
    awaitingStartRef.current = false;
    clearNav();
  }, [clearNav]);

  return { pendingNav, requestFilmControl, resetControlQueue };
}

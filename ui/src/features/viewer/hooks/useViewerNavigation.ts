import { useCallback, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import { zhCN } from "../../../locales/zh-CN";
import type { ImageTransformAction } from "../state/transform";
import type { OpenedPlayback, PlaybackPort, PlaybackSessionKey } from "../state/types";

export function useViewerNavigation({
  openedRef, activeKeyRef, activeEntryIdRef, mountedRef, activeSessionIdRef, stepInFlightRef, pendingStepDeltaRef,
  inFlightLandingIndexRef, openSeqRef, staleResyncAttemptedRef, portRef, closeKeyOnce, syncOpened,
  dispatchTransform, setBoundary, setRecovered, setActionNotice, setSessionClosedCode,
  onSessionChanged, resyncViaBootstrap, fetchImageForKey,
}: {
  openedRef: MutableRefObject<OpenedPlayback | null>;
  activeKeyRef: MutableRefObject<PlaybackSessionKey | null>;
  activeEntryIdRef: MutableRefObject<string>;
  mountedRef: MutableRefObject<boolean>;
  activeSessionIdRef: MutableRefObject<string>;
  stepInFlightRef: MutableRefObject<boolean>;
  pendingStepDeltaRef: MutableRefObject<number>;
  inFlightLandingIndexRef: MutableRefObject<number>;
  openSeqRef: MutableRefObject<number>;
  staleResyncAttemptedRef: MutableRefObject<boolean>;
  portRef: MutableRefObject<PlaybackPort>;
  closeKeyOnce: (key: PlaybackSessionKey, reqSessionId: string) => void;
  syncOpened: (next: OpenedPlayback | null) => void;
  dispatchTransform: Dispatch<ImageTransformAction>;
  setBoundary: Dispatch<SetStateAction<"first" | "last" | null>>;
  setRecovered: Dispatch<SetStateAction<boolean>>;
  setActionNotice: Dispatch<SetStateAction<string | null>>;
  setSessionClosedCode: Dispatch<SetStateAction<string | null>>;
  onSessionChanged?: (error: unknown, expectedSessionId: string) => void;
  resyncViaBootstrap: (reqSessionId: string, fallbackEntryId?: string) => Promise<void>;
  fetchImageForKey: (key: PlaybackSessionKey, reqSessionId: string, markRecovery: boolean) => Promise<void>;
}) {
  const runSerializedControl = useCallback(
    async function runControl(
      action: "step_prev" | "step_next" | "select",
      targetEntryId?: string,
    ): Promise<void> {
      const current = openedRef.current;
      const key = activeKeyRef.current;
      if (!current || !key) return;

      const { currentIndex, items } = current.film;
      if (stepInFlightRef.current) {
        if (action === "step_prev" || action === "step_next") {
          // VWR-FS-03: coalesce rapid step clicks relative to the in-flight landing index,
          // clamped to the film bounds, instead of dropping them.
          const base = inFlightLandingIndexRef.current;
          const delta = action === "step_next" ? 1 : -1;
          const target = Math.min(Math.max(base + pendingStepDeltaRef.current + delta, 0), items.length - 1);
          pendingStepDeltaRef.current = target - base;
        }
        return;
      }
      if (action === "step_prev" && currentIndex <= 0) { setBoundary("first"); return; }
      if (action === "step_next" && currentIndex >= items.length - 1) { setBoundary("last"); return; }
      if (action === "select" && targetEntryId === current.entryId) { setBoundary(null); return; }

      stepInFlightRef.current = true;
      inFlightLandingIndexRef.current = action === "select"
        ? Math.max(0, items.findIndex((item) => item.entryId === targetEntryId))
        : currentIndex + (action === "step_next" ? 1 : -1);
      const takePendingStepTarget = (reqSessionId: string): string | undefined => {
        const pending = pendingStepDeltaRef.current;
        pendingStepDeltaRef.current = 0;
        if (pending === 0 || !mountedRef.current || activeSessionIdRef.current !== reqSessionId) return undefined;
        const snapshot = openedRef.current;
        if (!snapshot) return undefined;
        const { currentIndex: landedIndex, items: landedItems } = snapshot.film;
        const targetIndex = Math.min(Math.max(landedIndex + pending, 0), landedItems.length - 1);
        const target = landedItems[targetIndex]?.entryId;
        if (!target || target === (snapshot.entryId || landedItems[landedIndex]?.entryId)) return undefined;
        return target;
      };
      const reqSessionId = activeSessionIdRef.current;
      const seq = ++openSeqRef.current;
      setBoundary(null);
      setRecovered(false);
      setActionNotice(null);

      try {
        const nextOpened = await portRef.current.control({
          playbackId: key.playbackId,
          windowId: key.windowId,
          generation: key.generation,
          action,
          ...(targetEntryId !== undefined ? { entryId: targetEntryId } : {}),
          expectedSessionId: reqSessionId,
        });
        stepInFlightRef.current = false;
        const nextKey: PlaybackSessionKey = {
          playbackId: nextOpened.playbackId,
          windowId: nextOpened.windowId,
          generation: nextOpened.generation,
        };
        if (!mountedRef.current || activeSessionIdRef.current !== reqSessionId) {
          pendingStepDeltaRef.current = 0;
          closeKeyOnce(nextKey, reqSessionId);
          return;
        }
        if (openSeqRef.current !== seq) {
          // VWR-B20b: playback_control advanced the generation on the live session; a later
          // sequence (bootstrap resync) superseded this result but the backend record is still
          // the one in use, so closing nextKey would destroy the live session.
          pendingStepDeltaRef.current = 0;
          return;
        }
        staleResyncAttemptedRef.current = false;
        activeKeyRef.current = nextKey;
        activeEntryIdRef.current = nextOpened.entryId || nextOpened.film.items[nextOpened.film.currentIndex]?.entryId || "";
        syncOpened(nextOpened);
        dispatchTransform({ type: "reset" });
        if (nextOpened.state === "failed") {
          setActionNotice(zhCN.viewer.stepFailed);
        } else {
          // MU-22: image fetch runs asynchronously after stepInFlightRef is released.
          void fetchImageForKey(nextKey, reqSessionId, false);
        }
        const pendingTarget = takePendingStepTarget(reqSessionId);
        if (pendingTarget) await runControl("select", pendingTarget);
      } catch (err) {
        stepInFlightRef.current = false;
        if (!mountedRef.current || activeSessionIdRef.current !== reqSessionId || openSeqRef.current !== seq) {
          pendingStepDeltaRef.current = 0;
          return;
        }
        const code = (err as { code?: string })?.code;
        if (code === "session_changed") {
          pendingStepDeltaRef.current = 0;
          setSessionClosedCode("session_changed");
          onSessionChanged?.(err, reqSessionId);
          return;
        }
        if (code === "stale_session") {
          pendingStepDeltaRef.current = 0;
          void resyncViaBootstrap(reqSessionId, current.entryId);
          return;
        }
        setActionNotice(zhCN.viewer.stepFailed);
        const pendingTarget = takePendingStepTarget(reqSessionId);
        if (pendingTarget) await runControl("select", pendingTarget);
      }
    },
    [closeKeyOnce, fetchImageForKey, onSessionChanged, resyncViaBootstrap],
  );

  return runSerializedControl;
}

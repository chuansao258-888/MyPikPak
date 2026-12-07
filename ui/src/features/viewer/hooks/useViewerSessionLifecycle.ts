import { useEffect, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import { zhCN } from "../../../locales/zh-CN";
import { evaluatePlaybackEvent } from "../state/sessionHelpers";
import type { ImageTransformAction } from "../state/transform";
import type { OpenedPlayback, PlaybackEventDto, PlaybackImageResult, PlaybackPort, PlaybackSessionKey, ViewerLoadStatus } from "../state/types";

export function useViewerSessionLifecycle({
  entryId, sessionId, currentKey, initialOpenedRef, activeKeyRef, activeEntryIdRef, activeSessionIdRef,
  mountedRef, portRef, openSeqRef, imageSeqRef, prefetchEpochRef, stepInFlightRef, pendingStepDeltaRef,
  closeKeyOnce, revokeThumbPreview, revokeCurrentImage, clearPrefetchCache, syncOpened, fetchImageForKey,
  openEntry, resyncViaBootstrap, setOpened, setImage, setBoundary, setRecovered, setActionNotice,
  setLoadStatus, setKeepLongEdge, setSessionClosedCode, loadStatusRef, dispatchTransform, onSessionChanged,
}: {
  entryId: string; sessionId: string; currentKey: PlaybackSessionKey | null;
  initialOpenedRef: MutableRefObject<OpenedPlayback | undefined>;
  activeKeyRef: MutableRefObject<PlaybackSessionKey | null>; activeEntryIdRef: MutableRefObject<string>;
  activeSessionIdRef: MutableRefObject<string>; mountedRef: MutableRefObject<boolean>; portRef: MutableRefObject<PlaybackPort>;
  openSeqRef: MutableRefObject<number>; imageSeqRef: MutableRefObject<number>; prefetchEpochRef: MutableRefObject<number>;
  stepInFlightRef: MutableRefObject<boolean>; pendingStepDeltaRef: MutableRefObject<number>;
  closeKeyOnce: (key: PlaybackSessionKey, reqSessionId: string) => void;
  revokeThumbPreview: () => void; revokeCurrentImage: () => void; clearPrefetchCache: () => void;
  syncOpened: (next: OpenedPlayback | null) => void;
  fetchImageForKey: (key: PlaybackSessionKey, reqSessionId: string, markRecovery: boolean) => Promise<void>;
  openEntry: (targetEntryId: string, reqSessionId: string) => Promise<void>;
  resyncViaBootstrap: (reqSessionId: string, fallbackEntryId?: string) => Promise<void>;
  setOpened: Dispatch<SetStateAction<OpenedPlayback | null>>; setImage: Dispatch<SetStateAction<PlaybackImageResult | null>>;
  setBoundary: Dispatch<SetStateAction<"first" | "last" | null>>; setRecovered: Dispatch<SetStateAction<boolean>>;
  setActionNotice: Dispatch<SetStateAction<string | null>>; setLoadStatus: Dispatch<SetStateAction<ViewerLoadStatus>>;
  setKeepLongEdge: Dispatch<SetStateAction<boolean>>; setSessionClosedCode: Dispatch<SetStateAction<string | null>>;
  loadStatusRef: MutableRefObject<ViewerLoadStatus>;
  dispatchTransform: Dispatch<ImageTransformAction>; onSessionChanged?: (error: unknown, expectedSessionId: string) => void;
}) {
  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);
  useEffect(() => {
    const reqSessionId = sessionId;
    stepInFlightRef.current = false;
    pendingStepDeltaRef.current = 0;
    activeKeyRef.current = null;
    activeEntryIdRef.current = entryId;
    prefetchEpochRef.current += 1;
    revokeThumbPreview();
    revokeCurrentImage();
    clearPrefetchCache();
    syncOpened(null);
    setImage(null);
    setBoundary(null);
    setRecovered(false);
    setActionNotice(null);
    setLoadStatus("loading");
    dispatchTransform({ type: "reset" });

    if (initialOpenedRef.current && initialOpenedRef.current.entryId === entryId) {
      const preopened = initialOpenedRef.current;
      const preKey: PlaybackSessionKey = {
        playbackId: preopened.playbackId,
        windowId: preopened.windowId,
        generation: preopened.generation,
      };
      activeKeyRef.current = preKey;
      activeEntryIdRef.current = preopened.entryId || entryId;
      syncOpened(preopened);
      if (preopened.state === "failed") {
        setLoadStatus("failed");
      } else {
        void fetchImageForKey(preKey, reqSessionId, false);
      }
    } else {
      void openEntry(entryId, reqSessionId);
    }

    return () => {
      openSeqRef.current += 1;
      imageSeqRef.current += 1;
      prefetchEpochRef.current += 1;
      stepInFlightRef.current = false;
      pendingStepDeltaRef.current = 0;
      const prevKey = activeKeyRef.current;
      activeKeyRef.current = null;
      if (prevKey) closeKeyOnce(prevKey, reqSessionId);
      revokeThumbPreview();
      revokeCurrentImage();
      clearPrefetchCache();
    };
  }, [entryId, sessionId, openEntry, closeKeyOnce, revokeCurrentImage, revokeThumbPreview, clearPrefetchCache]);

  useEffect(() => {
    if (!currentKey) return;
    // VWR-B20a: one backend subscription per (playbackId, windowId). `playback_control`
    // advances the generation on the live SessionRecord, so re-subscribing per generation
    // races the control command and produces spurious stale_session errors.
    const subscribedKey: PlaybackSessionKey = {
      playbackId: currentKey.playbackId,
      windowId: currentKey.windowId,
      generation: currentKey.generation,
    };
    const unsubscribe = portRef.current.subscribeEvents(
      subscribedKey,
      (event: PlaybackEventDto) => {
        const disposition = evaluatePlaybackEvent(activeKeyRef.current, event, loadStatusRef.current);
        if (disposition.ignore) return;
        if (disposition.adoptedKey) {
          activeKeyRef.current = disposition.adoptedKey;
          setOpened((prev) => (prev ? { ...prev, generation: event.generation } : prev));
          if (disposition.shouldRefetchImage) {
            void fetchImageForKey(disposition.adoptedKey, activeSessionIdRef.current, true);
          }
        }
        if (disposition.keepLongEdge !== undefined) {
          setKeepLongEdge(disposition.keepLongEdge);
        } else if (disposition.film) {
          const nextFilm = disposition.film;
          setOpened((prev) => (prev ? { ...prev, film: nextFilm } : prev));
        } else if (disposition.failed) {
          setLoadStatus("failed");
        }
      },
      (err: unknown) => {
        if (!mountedRef.current) return;
        const reqSessionId = activeSessionIdRef.current;
        const code = (err as { code?: string })?.code;
        if (code === "session_changed") {
          setSessionClosedCode("session_changed");
          onSessionChanged?.(err, reqSessionId);
          return;
        }
        if (code === "stale_session") {
          // VWR-B20a: a stale error for the subscribed key is only real if the active key is
          // still on that same session generation. A control step already advanced the live
          // session, so re-bootstrapping here would tear down a healthy session.
          const active = activeKeyRef.current;
          if (
            active &&
            active.playbackId === subscribedKey.playbackId &&
            active.windowId === subscribedKey.windowId &&
            active.generation > subscribedKey.generation
          ) {
            return;
          }
          void resyncViaBootstrap(reqSessionId, activeEntryIdRef.current || entryId);
          return;
        }
        setActionNotice(zhCN.viewer.eventStreamFailedNotice);
      },
    );
    return () => { unsubscribe(); };
  }, [currentKey?.playbackId, currentKey?.windowId, fetchImageForKey, onSessionChanged, resyncViaBootstrap]);

}

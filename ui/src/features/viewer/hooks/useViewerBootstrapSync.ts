import { useCallback, type MutableRefObject } from "react";
import { zhCN } from "../../../locales/zh-CN";
import type { OpenedPlayback, PlaybackPort, PlaybackSessionKey, ViewerLoadStatus } from "../state/types";

interface UseViewerBootstrapSyncOptions {
  portRef: MutableRefObject<PlaybackPort>;
  mountedRef: MutableRefObject<boolean>;
  activeSessionIdRef: MutableRefObject<string>;
  activeKeyRef: MutableRefObject<PlaybackSessionKey | null>;
  activeEntryIdRef: MutableRefObject<string>;
  openSeqRef: MutableRefObject<number>;
  staleResyncAttemptedRef: MutableRefObject<boolean>;
  closeKeyOnce: (key: PlaybackSessionKey, reqSessionId: string) => void;
  fetchImageForKey: (key: PlaybackSessionKey, reqSessionId: string, markRecovery: boolean) => Promise<void>;
  setOpened: (opened: OpenedPlayback) => void;
  setLoadStatus: (status: ViewerLoadStatus) => void;
  setActionNotice: (notice: string | null) => void;
  setSessionClosedCode: (code: string | null) => void;
  onSessionChanged?: (error: unknown, expectedSessionId: string) => void;
}

export function useViewerBootstrapSync({
  portRef,
  mountedRef,
  activeSessionIdRef,
  activeKeyRef,
  activeEntryIdRef,
  openSeqRef,
  staleResyncAttemptedRef,
  closeKeyOnce,
  fetchImageForKey,
  setOpened,
  setLoadStatus,
  setActionNotice,
  setSessionClosedCode,
  onSessionChanged,
}: UseViewerBootstrapSyncOptions) {
  const resyncViaBootstrap = useCallback(
    async (reqSessionId: string, fallbackEntryId?: string) => {
      const bootstrapFn = portRef.current.bootstrap;
      const openFn = portRef.current.open;
      if (staleResyncAttemptedRef.current || (!bootstrapFn && (!openFn || !fallbackEntryId))) {
        setSessionClosedCode("stale_session");
        onSessionChanged?.({ code: "stale_session" }, reqSessionId);
        return;
      }
      staleResyncAttemptedRef.current = true;
      const seq = ++openSeqRef.current;
      try {
        const res = bootstrapFn
          ? await bootstrapFn()
          : {
              opened: await openFn!({ entryId: fallbackEntryId!, expectedSessionId: reqSessionId }),
              expectedSessionId: reqSessionId,
            };
        const nextKey: PlaybackSessionKey = {
          playbackId: res.opened.playbackId,
          windowId: res.opened.windowId,
          generation: res.opened.generation,
        };
        if (!mountedRef.current || openSeqRef.current !== seq) {
          closeKeyOnce(nextKey, res.expectedSessionId);
          return;
        }
        activeSessionIdRef.current = res.expectedSessionId;
        activeKeyRef.current = nextKey;
        activeEntryIdRef.current =
          res.opened.entryId ||
          res.opened.film.items[res.opened.film.currentIndex]?.entryId ||
          "";
        setOpened(res.opened);
        setActionNotice(zhCN.viewer.sessionResyncNotice);
        if (res.opened.state === "failed") {
          setLoadStatus("failed");
          return;
        }
        await fetchImageForKey(nextKey, res.expectedSessionId, false);
      } catch (err) {
        if (!mountedRef.current || openSeqRef.current !== seq) return;
        const code = (err as { code?: string })?.code;
        if (code === "session_changed" || code === "stale_session") {
          setSessionClosedCode(code);
          onSessionChanged?.(err, reqSessionId);
          return;
        }
        setActionNotice(zhCN.viewer.stepFailed);
      }
    },
    [
      activeEntryIdRef,
      activeKeyRef,
      activeSessionIdRef,
      closeKeyOnce,
      fetchImageForKey,
      mountedRef,
      onSessionChanged,
      openSeqRef,
      portRef,
      setActionNotice,
      setLoadStatus,
      setOpened,
      setSessionClosedCode,
      staleResyncAttemptedRef,
    ],
  );

  const openEntry = useCallback(
    async (targetEntryId: string, reqSessionId: string) => {
      const openFn = portRef.current.open;
      if (!openFn) {
        await resyncViaBootstrap(reqSessionId);
        return;
      }
      const seq = ++openSeqRef.current;
      try {
        const nextOpened = await openFn({ entryId: targetEntryId, expectedSessionId: reqSessionId });
        const nextKey: PlaybackSessionKey = {
          playbackId: nextOpened.playbackId,
          windowId: nextOpened.windowId,
          generation: nextOpened.generation,
        };
        if (!mountedRef.current || activeSessionIdRef.current !== reqSessionId || openSeqRef.current !== seq) {
          closeKeyOnce(nextKey, reqSessionId);
          return;
        }
        staleResyncAttemptedRef.current = false;
        activeKeyRef.current = nextKey;
        activeEntryIdRef.current =
          nextOpened.entryId ||
          nextOpened.film.items[nextOpened.film.currentIndex]?.entryId ||
          "";
        setOpened(nextOpened);
        if (nextOpened.state === "failed") {
          setLoadStatus("failed");
          return;
        }
        await fetchImageForKey(nextKey, reqSessionId, false);
      } catch (err) {
        if (!mountedRef.current || activeSessionIdRef.current !== reqSessionId || openSeqRef.current !== seq) {
          return;
        }
        const code = (err as { code?: string })?.code;
        if (code === "session_changed") {
          setSessionClosedCode("session_changed");
          onSessionChanged?.(err, reqSessionId);
          return;
        }
        setLoadStatus("failed");
      }
    },
    [
      activeEntryIdRef,
      activeKeyRef,
      activeSessionIdRef,
      closeKeyOnce,
      fetchImageForKey,
      mountedRef,
      onSessionChanged,
      openSeqRef,
      portRef,
      resyncViaBootstrap,
      setLoadStatus,
      setOpened,
      setSessionClosedCode,
      staleResyncAttemptedRef,
    ],
  );

  return { resyncViaBootstrap, openEntry };
}

import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { zhCN } from "../../../locales/zh-CN";
import {
  evaluatePlaybackEvent,
  isSamePlaybackKey,
  keyToken,
} from "../state/sessionHelpers";
import { createInitialImageTransform, imageTransformReducer } from "../state/transform";
import { useViewerBootstrapSync } from "./useViewerBootstrapSync";
import type {
  OpenedPlayback,
  PlaybackEventDto,
  PlaybackImageResult,
  PlaybackPort,
  PlaybackSessionKey,
  ViewerHostAction,
} from "../state/types";

export { isSamePlaybackKey };

export interface UseViewerSessionOptions {
  port: PlaybackPort;
  entryId: string;
  sessionId: string;
  initialOpened?: OpenedPlayback;
  onClose?: () => void;
  onSessionChanged?: (error: unknown, expectedSessionId: string) => void;
}

export function useViewerSession({
  port,
  entryId,
  sessionId,
  initialOpened,
  onClose,
  onSessionChanged,
}: UseViewerSessionOptions) {
  const [opened, setOpened] = useState<OpenedPlayback | null>(null);
  const [loadStatus, setLoadStatus] = useState<"loading" | "ready" | "failed">("loading");
  const [image, setImage] = useState<PlaybackImageResult | null>(null);
  const [boundary, setBoundary] = useState<"first" | "last" | null>(null);
  const [recovered, setRecovered] = useState(false);
  const [keepLongEdge, setKeepLongEdge] = useState(false);
  const [actionNotice, setActionNotice] = useState<string | null>(null);
  const [sessionClosedCode, setSessionClosedCode] = useState<string | null>(null);
  const [transform, dispatchTransform] = useReducer(
    imageTransformReducer,
    undefined,
    createInitialImageTransform,
  );

  const activeSessionIdRef = useRef(sessionId);
  activeSessionIdRef.current = sessionId;
  const activeKeyRef = useRef<PlaybackSessionKey | null>(null);
  const loadStatusRef = useRef(loadStatus);
  loadStatusRef.current = loadStatus;
  const openSeqRef = useRef(0);
  const imageSeqRef = useRef(0);
  const stepInFlightRef = useRef(false);
  const staleResyncAttemptedRef = useRef(false);
  const currentImageUrlRef = useRef<string | null>(null);
  const fittedImageUrlRef = useRef<string | null>(null);
  const initialOpenedRef = useRef(initialOpened);
  initialOpenedRef.current = initialOpened;
  const closedKeysRef = useRef<Set<string>>(new Set());
  const mountedRef = useRef(true);
  const portRef = useRef(port);
  portRef.current = port;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const closeKeyOnce = useCallback((key: PlaybackSessionKey, reqSessionId: string) => {
    const token = keyToken(key);
    if (closedKeysRef.current.has(token)) return;
    closedKeysRef.current.add(token);
    void portRef.current
      .close({ playbackId: key.playbackId, windowId: key.windowId, generation: key.generation, expectedSessionId: reqSessionId })
      .catch(() => undefined);
  }, []);

  const revokeCurrentImage = useCallback(() => {
    const url = currentImageUrlRef.current;
    if (url) {
      currentImageUrlRef.current = null;
      portRef.current.release?.(url);
    }
  }, []);

  const fetchImageForKey = useCallback(
    async (key: PlaybackSessionKey, reqSessionId: string, markRecovery: boolean) => {
      const seq = ++imageSeqRef.current;
      setLoadStatus("loading");
      if (!markRecovery) setRecovered(false);

      try {
        const result = await portRef.current.readImage({ key, expectedSessionId: reqSessionId });
        const isCurrent = mountedRef.current && activeSessionIdRef.current === reqSessionId &&
          isSamePlaybackKey(activeKeyRef.current, key) && imageSeqRef.current === seq;
        if (!isCurrent) {
          portRef.current.release?.(result.blobUrl);
          return;
        }
        revokeCurrentImage();
        currentImageUrlRef.current = result.blobUrl;
        setImage(result);
        setLoadStatus("ready");
        if (markRecovery) setRecovered(true);
      } catch (err) {
        const isCurrent = mountedRef.current && activeSessionIdRef.current === reqSessionId &&
          isSamePlaybackKey(activeKeyRef.current, key) && imageSeqRef.current === seq;
        if (!isCurrent) return;
        const code = (err as { code?: string })?.code;
        if (code === "session_changed") {
          setSessionClosedCode("session_changed");
          onSessionChanged?.(err, reqSessionId);
          return;
        }
        setLoadStatus("failed");
        setRecovered(false);
      }
    },
    [onSessionChanged, revokeCurrentImage],
  );

  const { resyncViaBootstrap, openEntry } = useViewerBootstrapSync({
    portRef,
    mountedRef,
    activeSessionIdRef,
    activeKeyRef,
    openSeqRef,
    staleResyncAttemptedRef,
    closeKeyOnce,
    fetchImageForKey,
    setOpened,
    setLoadStatus,
    setActionNotice,
    setSessionClosedCode,
    onSessionChanged,
  });

  useEffect(() => {
    const reqSessionId = sessionId;
    stepInFlightRef.current = false;
    activeKeyRef.current = null;
    revokeCurrentImage();
    setOpened(null);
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
      setOpened(preopened);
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
      stepInFlightRef.current = false;
      const prevKey = activeKeyRef.current;
      activeKeyRef.current = null;
      if (prevKey) closeKeyOnce(prevKey, reqSessionId);
      revokeCurrentImage();
    };
  }, [entryId, sessionId, openEntry, closeKeyOnce, revokeCurrentImage]);

  const currentKey: PlaybackSessionKey | null = opened
    ? { playbackId: opened.playbackId, windowId: opened.windowId, generation: opened.generation }
    : null;

  useEffect(() => {
    if (!currentKey) return;
    const unsubscribe = portRef.current.subscribeEvents(
      currentKey,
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
          void resyncViaBootstrap(reqSessionId, opened?.entryId ?? entryId);
          return;
        }
        setActionNotice(zhCN.viewer.eventStreamFailedNotice);
      },
    );
    return () => { unsubscribe(); };
  }, [currentKey?.playbackId, currentKey?.windowId, currentKey?.generation, fetchImageForKey, onSessionChanged, resyncViaBootstrap]);

  // M8-R38: when keepLongEdge is enabled, call fitWindow once per loaded image.
  useEffect(() => {
    if (!keepLongEdge || loadStatus !== "ready" || !image || !currentKey) return;
    if (fittedImageUrlRef.current === image.blobUrl) return;
    fittedImageUrlRef.current = image.blobUrl;
    void portRef.current
      .fitWindow?.({
        key: currentKey,
        width: image.width,
        height: image.height,
        expectedSessionId: activeSessionIdRef.current,
      })
      .catch(() => undefined);
  }, [keepLongEdge, loadStatus, image, currentKey?.playbackId, currentKey?.windowId, currentKey?.generation]);

  const runSerializedControl = useCallback(
    async (action: "step_prev" | "step_next" | "select", targetEntryId?: string) => {
      const current = opened;
      const key = activeKeyRef.current;
      if (!current || !key || stepInFlightRef.current) return;

      const { currentIndex, items } = current.film;
      if (action === "step_prev" && currentIndex <= 0) { setBoundary("first"); return; }
      if (action === "step_next" && currentIndex >= items.length - 1) { setBoundary("last"); return; }
      if (action === "select" && targetEntryId === current.entryId) { setBoundary(null); return; }

      stepInFlightRef.current = true;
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
        if (!mountedRef.current || activeSessionIdRef.current !== reqSessionId || openSeqRef.current !== seq) {
          closeKeyOnce(nextKey, reqSessionId);
          return;
        }
        staleResyncAttemptedRef.current = false;
        activeKeyRef.current = nextKey;
        setOpened(nextOpened);
        dispatchTransform({ type: "reset" });
        if (nextOpened.state === "failed") {
          setActionNotice(zhCN.viewer.stepFailed);
          return;
        }
        // MU-22: image fetch runs asynchronously after stepInFlightRef is released.
        void fetchImageForKey(nextKey, reqSessionId, false);
      } catch (err) {
        stepInFlightRef.current = false;
        if (!mountedRef.current || activeSessionIdRef.current !== reqSessionId || openSeqRef.current !== seq) {
          return;
        }
        const code = (err as { code?: string })?.code;
        if (code === "session_changed") {
          setSessionClosedCode("session_changed");
          onSessionChanged?.(err, reqSessionId);
          return;
        }
        if (code === "stale_session") {
          void resyncViaBootstrap(reqSessionId, current.entryId);
          return;
        }
        setActionNotice(zhCN.viewer.stepFailed);
      }
    },
    [opened, closeKeyOnce, fetchImageForKey, onSessionChanged, resyncViaBootstrap],
  );

  const retryLoad = useCallback(() => {
    const key = activeKeyRef.current;
    if (!key) return;
    setBoundary(null);
    void fetchImageForKey(key, activeSessionIdRef.current, true);
  }, [fetchImageForKey]);

  const dismissBoundary = useCallback(() => { setBoundary(null); }, []);

  const closeViewer = useCallback(async () => {
    const key = activeKeyRef.current;
    if (key) closeKeyOnce(key, activeSessionIdRef.current);
    if (onClose) {
      onClose();
      return;
    }
    await portRef.current.closeWindow?.();
  }, [closeKeyOnce, onClose]);

  const triggerHostAction = useCallback(async (action: ViewerHostAction) => {
    const key = activeKeyRef.current;
    if (!key) return { accepted: false, route: "viewer" as const };
    const reqSessionId = activeSessionIdRef.current;
    try {
      const res = await portRef.current.requestHostAction({
        playbackId: key.playbackId,
        windowId: key.windowId,
        generation: key.generation,
        action,
        expectedSessionId: reqSessionId,
      });
      if (!mountedRef.current || activeSessionIdRef.current !== reqSessionId || !isSamePlaybackKey(activeKeyRef.current, key)) {
        return { accepted: false, route: res.route };
      }
      if (res.accepted && action === "star") {
        setOpened((prev) => (prev ? { ...prev, starred: !prev.starred } : prev));
      }
      return res;
    } catch {
      return { accepted: false, route: "viewer" as const };
    }
  }, []);

  return {
    opened,
    currentKey,
    loadStatus,
    image,
    boundary,
    recovered,
    keepLongEdge,
    actionNotice,
    setActionNotice,
    sessionClosedCode,
    transform,
    dispatchTransform,
    stepPrev: () => void runSerializedControl("step_prev"),
    stepNext: () => void runSerializedControl("step_next"),
    selectEntry: (targetEntryId: string) => void runSerializedControl("select", targetEntryId),
    retryLoad,
    dismissBoundary,
    closeViewer,
    triggerHostAction,
  };
}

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
  ViewerLoadStatus,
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

const PREFETCH_CACHE_CAP = 4;
const PREFETCH_MAX_IN_FLIGHT = 2;

export function useViewerSession({
  port,
  entryId,
  sessionId,
  initialOpened,
  onClose,
  onSessionChanged,
}: UseViewerSessionOptions) {
  const [opened, setOpened] = useState<OpenedPlayback | null>(null);
  const [loadStatus, setLoadStatus] = useState<ViewerLoadStatus>("loading");
  const [image, setImage] = useState<PlaybackImageResult | null>(null);
  const [thumbPreviewUrl, setThumbPreviewUrl] = useState<string | null>(null);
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
  const activeEntryIdRef = useRef<string>(entryId);
  activeEntryIdRef.current = opened?.entryId ?? opened?.film.items[opened.film.currentIndex]?.entryId ?? entryId;
  const loadStatusRef = useRef(loadStatus);
  loadStatusRef.current = loadStatus;
  const openSeqRef = useRef(0);
  const imageSeqRef = useRef(0);
  const prefetchEpochRef = useRef(0);
  const stepInFlightRef = useRef(false);
  const staleResyncAttemptedRef = useRef(false);
  const currentImageUrlRef = useRef<string | null>(null);
  const thumbPreviewUrlRef = useRef<string | null>(null);
  const fittedImageUrlRef = useRef<string | null>(null);
  const prefetchInFlightRef = useRef<Set<string>>(new Set());
  const prefetchCacheRef = useRef<Map<string, PlaybackImageResult>>(new Map());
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

  const revokeThumbPreview = useCallback(() => {
    const url = thumbPreviewUrlRef.current;
    if (url) {
      thumbPreviewUrlRef.current = null;
      portRef.current.release?.(url);
    }
    setThumbPreviewUrl(null);
  }, []);

  const clearPrefetchCache = useCallback(() => {
    for (const cached of prefetchCacheRef.current.values()) {
      portRef.current.release?.(cached.blobUrl);
    }
    prefetchCacheRef.current.clear();
    prefetchInFlightRef.current.clear();
  }, []);

  const fetchImageForKey = useCallback(
    async (key: PlaybackSessionKey, reqSessionId: string, markRecovery: boolean) => {
      const seq = ++imageSeqRef.current;
      const targetEntryId = activeEntryIdRef.current;
      const prefetched = targetEntryId ? prefetchCacheRef.current.get(targetEntryId) : undefined;
      if (prefetched) {
        prefetchCacheRef.current.delete(targetEntryId);
        revokeThumbPreview();
        revokeCurrentImage();
        currentImageUrlRef.current = prefetched.blobUrl;
        setImage(prefetched);
        setLoadStatus("ready");
        if (markRecovery) setRecovered(true);
        return;
      }

      setLoadStatus("loading");
      revokeThumbPreview();
      if (!markRecovery) setRecovered(false);

      if (targetEntryId && portRef.current.readThumbnail) {
        void portRef.current
          .readThumbnail({ key, entryId: targetEntryId, expectedSessionId: reqSessionId })
          .then((thumb) => {
            const isCurrent =
              mountedRef.current &&
              activeSessionIdRef.current === reqSessionId &&
              isSamePlaybackKey(activeKeyRef.current, key) &&
              imageSeqRef.current === seq &&
              loadStatusRef.current === "loading";
            if (!isCurrent) {
              portRef.current.release?.(thumb.blobUrl);
              return;
            }
            revokeThumbPreview();
            thumbPreviewUrlRef.current = thumb.blobUrl;
            setThumbPreviewUrl(thumb.blobUrl);
          })
          .catch(() => undefined);
      }

      try {
        const result = await portRef.current.readImage({ key, expectedSessionId: reqSessionId });
        const isCurrent = mountedRef.current && activeSessionIdRef.current === reqSessionId &&
          isSamePlaybackKey(activeKeyRef.current, key) && imageSeqRef.current === seq;
        if (!isCurrent) {
          portRef.current.release?.(result.blobUrl);
          return;
        }
        revokeThumbPreview();
        revokeCurrentImage();
        currentImageUrlRef.current = result.blobUrl;
        setImage(result);
        setLoadStatus("ready");
        if (markRecovery) setRecovered(true);
      } catch (err) {
        const isCurrent = mountedRef.current && activeSessionIdRef.current === reqSessionId &&
          isSamePlaybackKey(activeKeyRef.current, key) && imageSeqRef.current === seq;
        if (!isCurrent) return;
        revokeThumbPreview();
        const code = (err as { code?: string })?.code;
        if (code === "session_changed") {
          setSessionClosedCode("session_changed");
          onSessionChanged?.(err, reqSessionId);
          return;
        }
        if (code === "preview_unsupported") {
          setLoadStatus("unsupported");
          setRecovered(false);
          return;
        }
        setLoadStatus("failed");
        setRecovered(false);
      }
    },
    [onSessionChanged, revokeCurrentImage, revokeThumbPreview],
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
    activeEntryIdRef.current = entryId;
    prefetchEpochRef.current += 1;
    revokeThumbPreview();
    revokeCurrentImage();
    clearPrefetchCache();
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
      activeEntryIdRef.current = preopened.entryId || entryId;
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
      prefetchEpochRef.current += 1;
      stepInFlightRef.current = false;
      const prevKey = activeKeyRef.current;
      activeKeyRef.current = null;
      if (prevKey) closeKeyOnce(prevKey, reqSessionId);
      revokeThumbPreview();
      revokeCurrentImage();
      clearPrefetchCache();
    };
  }, [entryId, sessionId, openEntry, closeKeyOnce, revokeCurrentImage, revokeThumbPreview, clearPrefetchCache]);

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
          void resyncViaBootstrap(reqSessionId, opened?.entryId ?? entryId);
          return;
        }
        setActionNotice(zhCN.viewer.eventStreamFailedNotice);
      },
    );
    return () => { unsubscribe(); };
  }, [currentKey?.playbackId, currentKey?.windowId, currentKey?.generation, fetchImageForKey, onSessionChanged, resyncViaBootstrap]);

  // PERF-F08: ±1 adjacent full-image prefetch on idle (max 2 in flight, bounded cache, cancel on navigation).
  useEffect(() => {
    if (loadStatus !== "ready" || !currentKey || !opened || !portRef.current.prefetchImage) {
      return;
    }
    const items = opened.film.items;
    const idx = opened.film.currentIndex;
    const currentItemId = opened.entryId || items[idx]?.entryId;
    const candidates = [items[idx - 1], items[idx + 1]].filter(
      (item): item is NonNullable<typeof item> =>
        Boolean(
          item &&
            item.category === "image" &&
            item.entryId !== currentItemId &&
            !prefetchCacheRef.current.has(item.entryId) &&
            !prefetchInFlightRef.current.has(item.entryId),
        ),
    );
    if (candidates.length === 0) return;

    const epoch = ++prefetchEpochRef.current;
    const reqSessionId = activeSessionIdRef.current;
    const keySnapshot = currentKey;
    let cancelled = false;

    const runPrefetch = () => {
      if (cancelled || !mountedRef.current || prefetchEpochRef.current !== epoch) return;
      const prefetchFn = portRef.current.prefetchImage;
      if (!prefetchFn) return;
      for (const candidate of candidates) {
        if (prefetchInFlightRef.current.size >= PREFETCH_MAX_IN_FLIGHT) break;
        if (prefetchInFlightRef.current.has(candidate.entryId) || prefetchCacheRef.current.has(candidate.entryId)) {
          continue;
        }
        prefetchInFlightRef.current.add(candidate.entryId);
        void prefetchFn({
          key: keySnapshot,
          entryId: candidate.entryId,
          expectedSessionId: reqSessionId,
        })
          .then((res) => {
            prefetchInFlightRef.current.delete(candidate.entryId);
            if (cancelled || !mountedRef.current || prefetchEpochRef.current !== epoch) {
              portRef.current.release?.(res.blobUrl);
              return;
            }
            if (prefetchCacheRef.current.size >= PREFETCH_CACHE_CAP) {
              const oldestKey = prefetchCacheRef.current.keys().next().value;
              if (oldestKey !== undefined) {
                const oldest = prefetchCacheRef.current.get(oldestKey);
                prefetchCacheRef.current.delete(oldestKey);
                if (oldest) portRef.current.release?.(oldest.blobUrl);
              }
            }
            prefetchCacheRef.current.set(candidate.entryId, res);
          })
          .catch(() => {
            prefetchInFlightRef.current.delete(candidate.entryId);
          });
      }
    };

    if (typeof window !== "undefined" && typeof window.requestIdleCallback === "function") {
      const handle = window.requestIdleCallback(runPrefetch, { timeout: 500 });
      return () => {
        cancelled = true;
        prefetchEpochRef.current += 1;
        window.cancelIdleCallback(handle);
      };
    }
    const timer = window.setTimeout(runPrefetch, 80);
    return () => {
      cancelled = true;
      prefetchEpochRef.current += 1;
      window.clearTimeout(timer);
    };
  }, [
    loadStatus,
    currentKey?.playbackId,
    currentKey?.windowId,
    currentKey?.generation,
    opened?.film.currentIndex,
    opened?.film.items,
  ]);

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
        activeEntryIdRef.current = nextOpened.entryId || nextOpened.film.items[nextOpened.film.currentIndex]?.entryId || "";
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
    thumbPreviewUrl,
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

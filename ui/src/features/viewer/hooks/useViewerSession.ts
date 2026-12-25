import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { IMAGE_LRU_MAX_BYTES, ImageLruCache, imageCacheKey } from "../state/imageCache";
import {
  isSamePlaybackKey,
  keyToken,
} from "../state/sessionHelpers";
import { createInitialImageTransform, imageTransformReducer } from "../state/transform";
import { useViewerBootstrapSync } from "./useViewerBootstrapSync";
import { useViewerNavigation } from "./useViewerNavigation";
import { useViewerPrefetch } from "./useViewerPrefetch";
import { useViewerSessionLifecycle } from "./useViewerSessionLifecycle";
export { IMAGE_PREFETCH_RADIUS, PREFETCH_MAX_IN_FLIGHT } from "./viewerSessionConfig";
import type {
  OpenedPlayback,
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

const CROSS_FADE_MS = 120;

interface PrefetchInFlight {
  promise: Promise<PlaybackImageResult>;
  // PERF-R6: set when fetchImageForKey adopts this download; cleanup must not cancel it.
  adopted: boolean;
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
  const [loadStatus, setLoadStatus] = useState<ViewerLoadStatus>("loading");
  const [loadErrorCode, setLoadErrorCode] = useState<string | null>(null);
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
  const pendingStepDeltaRef = useRef(0);
  const inFlightLandingIndexRef = useRef(0);
  const staleResyncAttemptedRef = useRef(false);
  const currentImageUrlRef = useRef<string | null>(null);
  const thumbPreviewUrlRef = useRef<string | null>(null);
  const thumbFadeTimerRef = useRef<number | null>(null);
  const fittedImageUrlRef = useRef<string | null>(null);
  const openedRef = useRef(opened);
  openedRef.current = opened;
  const prefetchInFlightRef = useRef<Map<string, PrefetchInFlight>>(new Map());
  const imageCacheRef = useRef<ImageLruCache | null>(null);
  if (!imageCacheRef.current) {
    imageCacheRef.current = new ImageLruCache(IMAGE_LRU_MAX_BYTES, (blobUrl) => {
      if (blobUrl !== currentImageUrlRef.current) {
        portRef.current.release?.(blobUrl);
      }
    });
  }
  const initialOpenedRef = useRef(initialOpened);
  initialOpenedRef.current = initialOpened;
  const closedKeysRef = useRef<Set<string>>(new Set());
  const mountedRef = useRef(true);
  const portRef = useRef(port);
  portRef.current = port;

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
      if (!imageCacheRef.current?.hasBlobUrl(url)) {
        portRef.current.release?.(url);
      }
    }
  }, []);

  const revokeThumbPreview = useCallback(() => {
    if (thumbFadeTimerRef.current !== null) {
      window.clearTimeout(thumbFadeTimerRef.current);
      thumbFadeTimerRef.current = null;
    }
    const url = thumbPreviewUrlRef.current;
    if (url) {
      thumbPreviewUrlRef.current = null;
      portRef.current.release?.(url);
    }
    setThumbPreviewUrl(null);
  }, []);

  const clearPrefetchCache = useCallback(() => {
    imageCacheRef.current?.clear();
    prefetchInFlightRef.current.clear();
  }, []);

  const fetchImageForKey = useCallback(
    async (key: PlaybackSessionKey, reqSessionId: string, markRecovery: boolean) => {
      const seq = ++imageSeqRef.current;
      const targetEntryId = activeEntryIdRef.current;
      const currentItems = openedRef.current?.film.items ?? [];
      const currentItem = currentItems.find((item) => item.entryId === targetEntryId);
      // LC-57: nothing to ask the server for, the card is the whole content.
      if (currentItem?.category === "noPreview") {
        revokeThumbPreview();
        revokeCurrentImage();
        setImage(null);
        setLoadErrorCode(null);
        setRecovered(false);
        setLoadStatus("unsupported");
        return;
      }
      const cacheKey = targetEntryId ? imageCacheKey(targetEntryId, currentItem?.modifiedAt) : "";
      const cached = cacheKey ? imageCacheRef.current?.get(cacheKey) : undefined;
      if (cached) {
        setLoadErrorCode(null);
        revokeThumbPreview();
        revokeCurrentImage();
        currentImageUrlRef.current = cached.blobUrl;
        setImage(cached);
        setLoadStatus("ready");
        if (markRecovery) setRecovered(true);
        return;
      }

      setLoadStatus("loading");
      setLoadErrorCode(null);
      revokeThumbPreview();
      if (!markRecovery) setRecovered(false);

      // PERF-R6: an I1-c prefetch for this very entry is already downloading it, so adopt that
      // download instead of discarding its progress and re-issuing readImage.
      const adoptedPrefetch = cacheKey ? prefetchInFlightRef.current.get(cacheKey) : undefined;
      if (adoptedPrefetch) adoptedPrefetch.adopted = true;

      if (targetEntryId && portRef.current.readThumbnail) {
        void portRef.current
          .readThumbnail({ key, entryId: targetEntryId, expectedSessionId: reqSessionId, large: true })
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
        let result: PlaybackImageResult;
        let attempt = 0;
        let adopted = adoptedPrefetch;
        for (;;) {
          try {
            result = adopted
              ? await adopted.promise
              : await portRef.current.readImage({ key, expectedSessionId: reqSessionId });
            break;
          } catch (error) {
            const code = (error as { code?: string })?.code;
            if (!mountedRef.current || activeSessionIdRef.current !== reqSessionId ||
              !isSamePlaybackKey(activeKeyRef.current, key) || imageSeqRef.current !== seq) throw error;
            if (adopted) {
              // VWR-FS-01: the adopted prefetch may carry an older generation; fall back to
              // readImage with the current key instead of failing the preview.
              if (code === "session_changed") throw error;
              adopted = undefined;
              continue;
            }
            if (attempt >= 2 || code !== "rate_limited") throw error;
            await new Promise<void>((resolve) => window.setTimeout(resolve, [300, 900][attempt]));
            if (!mountedRef.current || activeSessionIdRef.current !== reqSessionId ||
              !isSamePlaybackKey(activeKeyRef.current, key) || imageSeqRef.current !== seq) return;
            attempt += 1;
          }
        }
        const isCurrent = mountedRef.current && activeSessionIdRef.current === reqSessionId &&
          isSamePlaybackKey(activeKeyRef.current, key) && imageSeqRef.current === seq &&
          (!targetEntryId || activeEntryIdRef.current === targetEntryId);
        if (!isCurrent) {
          if (!imageCacheRef.current?.hasBlobUrl(result.blobUrl)) {
            portRef.current.release?.(result.blobUrl);
          }
          return;
        }
        if (cacheKey) {
          imageCacheRef.current?.set(
            cacheKey,
            result,
            result.byteSize ?? currentItem?.sizeBytes ?? 0,
            cacheKey,
          );
        }
        revokeCurrentImage();
        currentImageUrlRef.current = result.blobUrl;
        setImage(result);
        setLoadStatus("ready");
        if (markRecovery) setRecovered(true);
        if (thumbPreviewUrlRef.current) {
          const reducedMotion =
            typeof window !== "undefined" &&
            typeof window.matchMedia === "function" &&
            window.matchMedia("(prefers-reduced-motion: reduce)").matches;
          if (reducedMotion) {
            revokeThumbPreview();
          } else {
            thumbFadeTimerRef.current = window.setTimeout(() => {
              thumbFadeTimerRef.current = null;
              revokeThumbPreview();
            }, CROSS_FADE_MS);
          }
        }
      } catch (err) {
        const isCurrent = mountedRef.current && activeSessionIdRef.current === reqSessionId &&
          isSamePlaybackKey(activeKeyRef.current, key) && imageSeqRef.current === seq;
        if (!isCurrent) return;
        revokeThumbPreview();
        const code = (err as { code?: string })?.code;
        setLoadErrorCode(code ?? null);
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

  const syncOpened = useCallback((next: OpenedPlayback | null) => {
    openedRef.current = next;
    setOpened(next);
  }, []);

  const { resyncViaBootstrap, openEntry } = useViewerBootstrapSync({
    portRef,
    mountedRef,
    activeSessionIdRef,
    activeKeyRef,
    activeEntryIdRef,
    openSeqRef,
    staleResyncAttemptedRef,
    closeKeyOnce,
    fetchImageForKey,
    setOpened: syncOpened,
    setLoadStatus,
    setActionNotice,
    setSessionClosedCode,
    onSessionChanged,
  });


  const currentKey: PlaybackSessionKey | null = opened
    ? { playbackId: opened.playbackId, windowId: opened.windowId, generation: opened.generation }
    : null;

  useViewerSessionLifecycle({
    entryId, sessionId, currentKey, initialOpenedRef, activeKeyRef, activeEntryIdRef, activeSessionIdRef,
    mountedRef, portRef, openSeqRef, imageSeqRef, prefetchEpochRef, stepInFlightRef, pendingStepDeltaRef,
    closeKeyOnce, revokeThumbPreview, revokeCurrentImage, clearPrefetchCache, syncOpened, fetchImageForKey,
    openEntry, resyncViaBootstrap, setOpened, setImage, setBoundary, setRecovered, setActionNotice,
    setLoadStatus, setKeepLongEdge, setSessionClosedCode, loadStatusRef, dispatchTransform, onSessionChanged,
  });
  useViewerPrefetch({ opened, openedRef, currentKey, portRef, mountedRef, activeSessionIdRef, prefetchEpochRef, prefetchInFlightRef, imageCacheRef });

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
  const runSerializedControl = useViewerNavigation({
    openedRef, activeKeyRef, activeEntryIdRef, mountedRef, activeSessionIdRef, stepInFlightRef, pendingStepDeltaRef,
    inFlightLandingIndexRef, openSeqRef, staleResyncAttemptedRef, portRef, closeKeyOnce, syncOpened,
    dispatchTransform, setBoundary, setRecovered, setActionNotice, setSessionClosedCode, onSessionChanged,
    resyncViaBootstrap, fetchImageForKey,
  });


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
    loadErrorCode,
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

import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import { zhCN } from "../../../locales/zh-CN";
import { computePrefetchIndices } from "../state/filmstripCache";
import { IMAGE_LRU_MAX_BYTES, ImageLruCache, imageCacheKey } from "../state/imageCache";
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

export const IMAGE_PREFETCH_RADIUS = 3;
export const PREFETCH_MAX_IN_FLIGHT = 3;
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
  const [currentReadPending, setCurrentReadPending] = useState(false);
  const currentReadPendingRef = useRef(false);
  const [prefetchSettled, setPrefetchSettled] = useState(0);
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
      const cacheKey = targetEntryId ? imageCacheKey(targetEntryId, currentItem?.modifiedAt) : "";
      const cached = cacheKey ? imageCacheRef.current?.get(cacheKey) : undefined;
      if (cached) {
        currentReadPendingRef.current = false;
        setCurrentReadPending(false);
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
      currentReadPendingRef.current = true;
      setCurrentReadPending(true);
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
        for (;;) {
          try {
            result = attempt === 0 && adoptedPrefetch
              ? await adoptedPrefetch.promise
              : await portRef.current.readImage({ key, expectedSessionId: reqSessionId });
            break;
          } catch (error) {
            const code = (error as { code?: string })?.code;
            if (!mountedRef.current || activeSessionIdRef.current !== reqSessionId ||
              !isSamePlaybackKey(activeKeyRef.current, key) || imageSeqRef.current !== seq ||
              attempt >= 2 || !["rate_limited", "network_failed", "transfer_source_expired"].includes(code ?? "")) throw error;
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
      } finally {
        if (imageSeqRef.current === seq) {
          currentReadPendingRef.current = false;
          setCurrentReadPending(false);
        }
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

  useEffect(() => {
    const reqSessionId = sessionId;
    stepInFlightRef.current = false;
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

  // I1-c / PERF-R7: ±3 adjacent full-image prefetch started immediately when the current image
  // request is issued (max 3 in flight, cancelled on navigation, 256 MiB LRU keyed by entryId + modifiedAt).
  // PERF-R6: in-flight prefetches are tracked per cache key so the entry being navigated to can be
  // adopted by fetchImageForKey, and the effect only re-runs on meaningful changes (array identity
  // churn from projection/event refreshes must not cancel-and-restart downloads).
  const prefetchWindowSignature = useMemo(() => {
    const items = opened?.film.items;
    if (!items) return "";
    return items.map((item) => `${item.entryId}\0${item.modifiedAt ?? ""}\0${item.category}`).join("\x01");
  }, [opened?.film.items]);

  useEffect(() => {
    const snapshot = openedRef.current;
    if (currentReadPending || !currentKey || !snapshot || snapshot.state === "failed" || !portRef.current.prefetchImage) {
      return;
    }
    const items = snapshot.film.items;
    const idx = snapshot.film.currentIndex;
    const currentItemId = snapshot.entryId || items[idx]?.entryId;
    const currentItemKey = currentItemId
      ? imageCacheKey(currentItemId, items[idx]?.modifiedAt)
      : undefined;
    const candidates = computePrefetchIndices(idx, items.length, IMAGE_PREFETCH_RADIUS)
      .map((i) => items[i])
      .filter((item): item is NonNullable<typeof item> => {
        if (!item || item.category !== "image" || item.entryId === currentItemId) return false;
        const k = imageCacheKey(item.entryId, item.modifiedAt);
        return !imageCacheRef.current?.has(k) && !prefetchInFlightRef.current.has(k);
      });
    if (candidates.length === 0) return;

    const epoch = ++prefetchEpochRef.current;
    const reqSessionId = activeSessionIdRef.current;
    const keySnapshot = currentKey;
    let cancelled = false;
    const queue = [...candidates];
    const startedKeys: string[] = [];

    const forgetRecord = (recordKey: string, record: PrefetchInFlight) => {
      if (prefetchInFlightRef.current.get(recordKey) === record) {
        prefetchInFlightRef.current.delete(recordKey);
      }
    };

    const pumpQueue = () => {
      if (cancelled || !mountedRef.current || prefetchEpochRef.current !== epoch || currentReadPendingRef.current) return;
      const prefetchFn = portRef.current.prefetchImage;
      if (!prefetchFn) return;
      while (prefetchInFlightRef.current.size < PREFETCH_MAX_IN_FLIGHT && queue.length > 0) {
        const candidate = queue.shift()!;
        const candidateKey = imageCacheKey(candidate.entryId, candidate.modifiedAt);
        if (
          prefetchInFlightRef.current.has(candidateKey) ||
          imageCacheRef.current?.has(candidateKey)
        ) {
          continue;
        }
        const promise = prefetchFn({
          key: keySnapshot,
          entryId: candidate.entryId,
          expectedSessionId: reqSessionId,
        });
        const record: PrefetchInFlight = { promise, adopted: false };
        prefetchInFlightRef.current.set(candidateKey, record);
        startedKeys.push(candidateKey);
        promise.then(
          (res) => {
            forgetRecord(candidateKey, record);
            // An adopted download is written into the cache by fetchImageForKey, which fences it.
            if (record.adopted) return;
            if (cancelled || !mountedRef.current || prefetchEpochRef.current !== epoch) {
              if (!imageCacheRef.current?.hasBlobUrl(res.blobUrl)) {
                portRef.current.release?.(res.blobUrl);
              }
              if (mountedRef.current) setPrefetchSettled((value) => value + 1);
              return;
            }
            imageCacheRef.current?.set(
              candidateKey,
              res,
              res.byteSize ?? candidate.sizeBytes ?? 0,
              currentItemKey,
            );
            pumpQueue();
          },
          () => {
            forgetRecord(candidateKey, record);
            if (record.adopted) return;
            if (cancelled && mountedRef.current) setPrefetchSettled((value) => value + 1);
            pumpQueue();
          },
        );
      }
    };

    pumpQueue();

    return () => {
      cancelled = true;
      prefetchEpochRef.current += 1;
      for (const k of startedKeys) {
        const record = prefetchInFlightRef.current.get(k);
        if (!record) continue;
        // Adopted downloads belong to the current fetch; they settle and release on their own.
        if (record.adopted) continue;
        // Keep tracking until settlement so a newer window can adopt the download
        // and the concurrency limit includes downloads already in progress.
      }
    };
  }, [
    currentKey?.playbackId,
    currentKey?.windowId,
    currentKey?.generation,
    opened?.state,
    opened?.film.currentIndex,
    prefetchWindowSignature,
    currentReadPending,
    prefetchSettled,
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
        syncOpened(nextOpened);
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

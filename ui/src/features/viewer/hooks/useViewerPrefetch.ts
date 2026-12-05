import { useEffect, useMemo, type MutableRefObject } from "react";
import { computePrefetchIndices } from "../state/filmstripCache";
import { ImageLruCache, imageCacheKey } from "../state/imageCache";
import type { OpenedPlayback, PlaybackImageResult, PlaybackPort, PlaybackSessionKey } from "../state/types";
import { IMAGE_PREFETCH_RADIUS, PREFETCH_MAX_IN_FLIGHT } from "./viewerSessionConfig";
interface PrefetchInFlight { promise: Promise<PlaybackImageResult>; adopted: boolean; }

export function useViewerPrefetch({
  opened, openedRef, currentKey, portRef, mountedRef, activeSessionIdRef, prefetchEpochRef,
  prefetchInFlightRef, imageCacheRef,
}: {
  opened: OpenedPlayback | null;
  openedRef: MutableRefObject<OpenedPlayback | null>;
  currentKey: PlaybackSessionKey | null;
  portRef: MutableRefObject<PlaybackPort>;
  mountedRef: MutableRefObject<boolean>;
  activeSessionIdRef: MutableRefObject<string>;
  prefetchEpochRef: MutableRefObject<number>;
  prefetchInFlightRef: MutableRefObject<Map<string, PrefetchInFlight>>;
  imageCacheRef: MutableRefObject<ImageLruCache | null>;
}) {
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
    if (!currentKey || !snapshot || snapshot.state === "failed" || !portRef.current.prefetchImage) {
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
      if (cancelled || !mountedRef.current || prefetchEpochRef.current !== epoch) return;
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
              return;
            }
            imageCacheRef.current?.set(
              candidateKey,
              res,
              res.byteSize ?? candidate.sizeBytes ?? 0,
              currentItemKey,
            );
            // PERF-R9-05: warm-decode prefetched images off the main thread before stepping.
            if (typeof Image !== "undefined") {
              const predecode = new Image();
              predecode.decoding = "async";
              predecode.src = res.blobUrl;
              void predecode.decode?.().catch(() => undefined);
            }
            pumpQueue();
          },
          () => {
            forgetRecord(candidateKey, record);
            if (record.adopted) return;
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
        forgetRecord(k, record);
      }
    };
  }, [
    currentKey?.playbackId,
    currentKey?.windowId,
    currentKey?.generation,
    opened?.state,
    opened?.film.currentIndex,
    prefetchWindowSignature,
  ]);

}

import { useEffect, useMemo, useRef, type MutableRefObject } from "react";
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

  // VWR-B20c: a prefetch started by an earlier effect run can settle after a rapid step bumped
  // the effect epoch; the newest run still owns the queue, so route the wake-up through a ref.
  const pumpQueueRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    const snapshot = openedRef.current;
    if (!currentKey || !snapshot || snapshot.state === "failed" || !portRef.current.prefetchImage) {
      return;
    }
    const items = snapshot.film.items;
    const idx = snapshot.film.currentIndex;
    const currentItemId = snapshot.entryId || items[idx]?.entryId;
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

    // VWR-B20c: an in-flight download stays useful while its entry is inside the current
    // ±IMAGE_PREFETCH_RADIUS window; keep its record so a step cannot re-issue a duplicate.
    const isWithinPrefetchWindow = (cacheKey: string): boolean => {
      const current = openedRef.current;
      if (!current) return false;
      const { items: currentItems, currentIndex: currentIdx } = current.film;
      return computePrefetchIndices(currentIdx, currentItems.length, IMAGE_PREFETCH_RADIUS)
        .some((i) => {
          const item = currentItems[i];
          return Boolean(item) && imageCacheKey(item!.entryId, item!.modifiedAt) === cacheKey;
        });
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
            // VWR-B20c: a rapid step moves the effect epoch while the session is unchanged.
            // Keep the bytes whenever the entry is still in the live film; only unmount or a
            // session change invalidates a result that has not been adopted.
            const current = openedRef.current;
            const stillInFilm = Boolean(
              current?.film.items.some(
                (item) => imageCacheKey(item.entryId, item.modifiedAt) === candidateKey,
              ),
            );
            // A result fetched for a position the viewer has since navigated away from is stale
            // (the old effect's queue no longer fits); keep it only when the current index is
            // still the one this run prefetched around.
            const indexUnchanged = Boolean(
              current && current.film.currentIndex === snapshot.film.currentIndex,
            );
            if (
              mountedRef.current &&
              activeSessionIdRef.current === reqSessionId &&
              stillInFilm &&
              indexUnchanged
            ) {
              const currentItemId =
                current!.entryId || current!.film.items[current!.film.currentIndex]?.entryId;
              const protectedKey = currentItemId
                ? imageCacheKey(
                    currentItemId,
                    current!.film.items[current!.film.currentIndex]?.modifiedAt,
                  )
                : undefined;
              imageCacheRef.current?.set(
                candidateKey,
                res,
                res.byteSize ?? candidate.sizeBytes ?? 0,
                protectedKey,
              );
              // PERF-R9-05: warm-decode prefetched images off the main thread before stepping.
              if (typeof Image !== "undefined") {
                const predecode = new Image();
                predecode.decoding = "async";
                predecode.src = res.blobUrl;
                void predecode.decode?.().catch(() => undefined);
              }
            } else if (!imageCacheRef.current?.hasBlobUrl(res.blobUrl)) {
              portRef.current.release?.(res.blobUrl);
            }
            pumpQueueRef.current?.();
          },
          () => {
            forgetRecord(candidateKey, record);
            if (record.adopted) return;
            pumpQueueRef.current?.();
          },
        );
      }
    };

    pumpQueueRef.current = pumpQueue;
    pumpQueue();

    return () => {
      cancelled = true;
      prefetchEpochRef.current += 1;
      for (const k of startedKeys) {
        const record = prefetchInFlightRef.current.get(k);
        if (!record) continue;
        // Adopted downloads belong to the current fetch; they settle and release on their own.
        if (record.adopted) continue;
        // VWR-B20c: preserve downloads that are still relevant to the current window.
        if (isWithinPrefetchWindow(k)) continue;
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

import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { WorkCover } from "../../../../domain/collectionWorks";
import { thumbnailUrlCache } from "../../../../components/thumbnailUrlCache";

export interface WorkCoverPorts {
  drivePort: {
    requestThumbnailHandles?: (input: {
      expectedSessionId: string;
      entries: { entryId: string; modifiedAt?: string | null }[];
      size?: "large";
    }) => Promise<{ entryId: string; url: string }[]>;
  };
  worksPort?: {
    workCoverImage?: (input: {
      expectedSessionId: string;
      entryId: string;
      modifiedAt?: string | null;
    }) => Promise<{ url: string } | undefined>;
  };
}

type CoverMode = "original" | "large" | "grid" | "failed";

/** COL-3g-3: original → SIZE_LARGE → grid, never up. */
const STEP_DOWN: Record<Exclude<CoverMode, "failed">, CoverMode> = {
  original: "large",
  large: "grid",
  grid: "failed",
};

const renditionSize = (mode: CoverMode): string | undefined =>
  mode === "large" ? "large" : mode === "original" ? "original" : undefined;

/**
 * COL-3g: the work-page hero shows the cover image's original bytes (image
 * covers) or the SIZE_LARGE rendition (video-frame covers). One request per
 * opened work page, results committed to the size-keyed URL cache, and the
 * request result is dropped when the page is left.
 */
export function useWorkCover(sessionId: string, cover: WorkCover | null | undefined, ports: WorkCoverPorts) {
  useSyncExternalStore(thumbnailUrlCache.subscribe, thumbnailUrlCache.getVersion, thumbnailUrlCache.getVersion);
  const portsRef = useRef(ports);
  portsRef.current = ports;
  const entryId = cover?.entryId;
  const modifiedAt = cover?.modifiedAt ?? null;
  const videoFrame = cover?.source === "videoFrame";
  const [fallback, setFallback] = useState<CoverMode | null>(null);
  // COL-3g-R1: a failed sharp-layer load is treated as a stale handle: drop
  // the cache entry and refetch once before stepping down large → grid.
  const [retry, setRetry] = useState(0);
  const refetched = useRef(new Set<CoverMode>());
  useEffect(() => {
    setFallback(null);
    setRetry(0);
    refetched.current = new Set();
  }, [entryId, modifiedAt, videoFrame]);
  const mode: CoverMode = fallback ?? (entryId ? (videoFrame ? "large" : "original") : "failed");

  useEffect(() => {
    if (!sessionId || !entryId || mode === "failed") return;
    const rendition = renditionSize(mode);
    if (thumbnailUrlCache.hasUrl(sessionId, entryId, modifiedAt, rendition)) return;
    let cancelled = false;
    const port = portsRef.current;
    const request = mode === "original"
      ? port.worksPort?.workCoverImage?.({ expectedSessionId: sessionId, entryId, modifiedAt }).then((result) => result?.url)
      : port.drivePort.requestThumbnailHandles?.({
          expectedSessionId: sessionId,
          entries: [{ entryId, modifiedAt }],
          ...(mode === "large" ? { size: "large" as const } : {}),
        }).then((handles) => handles.find((handle) => handle.entryId === entryId && handle.url)?.url);
    void request?.then((url) => {
      if (cancelled) return;
      if (url) thumbnailUrlCache.setUrl(sessionId, entryId, modifiedAt, url, rendition);
      else setFallback(STEP_DOWN[mode]);
    }).catch(() => {
      if (!cancelled) setFallback(STEP_DOWN[mode]);
    });
    return () => { cancelled = true; };
  }, [sessionId, entryId, modifiedAt, mode, retry]);

  const url = entryId && mode !== "failed"
    ? thumbnailUrlCache.getUrl(sessionId, entryId, modifiedAt, renditionSize(mode))
    : undefined;

  /** COL-3g-3/R1: stale or undecodable sharp images step down original → large → grid, never up. */
  const onError = useCallback(() => {
    if (!entryId || mode === "failed") return;
    thumbnailUrlCache.dropUrl(sessionId, entryId, renditionSize(mode));
    if (!refetched.current.has(mode)) {
      refetched.current.add(mode);
      setRetry((attempt) => attempt + 1);
      return;
    }
    setFallback(STEP_DOWN[mode]);
  }, [entryId, mode, sessionId]);

  return { url, onError };
}

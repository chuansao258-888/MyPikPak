import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import {
  computeFilmstripWindow,
  computePrefetchIndices,
  FILMSTRIP_BUFFER,
  FilmstripThumbnailCache,
  PREFETCH_RADIUS,
  THUMB_CACHE_MAX_BYTES,
  THUMB_CACHE_MAX_ITEMS,
} from "../state/filmstripCache";
import type { FilmItem, PlaybackPort, PlaybackSessionKey } from "../state/types";

export interface FilmstripProps {
  items: FilmItem[];
  currentIndex: number;
  sessionId: string;
  sessionKey: PlaybackSessionKey | null;
  port: PlaybackPort;
  portrait?: boolean;
  collapsed: boolean;
  onToggleCollapse: () => void;
  onSelectEntry?: (entryId: string) => void;
}

export function computeGroupSize(trackWidth: number, portrait: boolean): number {
  const maxGroup = portrait ? 4 : 10;
  if (trackWidth <= 0) return maxGroup;
  const thumbWidth = portrait ? 96 : 92;
  const gap = 6;
  const fitting = Math.max(1, Math.floor((trackWidth + gap) / (thumbWidth + gap)));
  return Math.min(maxGroup, fitting);
}

export const Filmstrip = memo(function Filmstrip({
  items,
  currentIndex,
  sessionId,
  sessionKey,
  port,
  portrait = false,
  collapsed,
  onToggleCollapse,
  onSelectEntry,
}: FilmstripProps) {
  const [trackWidth, setTrackWidth] = useState(0);
  const trackRef = useRef<HTMLDivElement>(null);
  const groupSize = computeGroupSize(trackWidth, portrait);
  const [groupIndex, setGroupIndex] = useState(() =>
    Math.floor(Math.max(0, currentIndex) / groupSize),
  );
  const [thumbUrls, setThumbUrls] = useState<Record<string, string>>({});

  useLayoutEffect(() => {
    const el = trackRef.current;
    if (!el || collapsed) return;
    const measure = () => {
      const w = el.getBoundingClientRect().width;
      if (w > 0) setTrackWidth((prev) => (prev === w ? prev : w));
    };
    measure();
    if (typeof ResizeObserver !== "undefined") {
      const ro = new ResizeObserver(measure);
      ro.observe(el);
      return () => ro.disconnect();
    }
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, [collapsed]);

  const portRef = useRef(port);
  portRef.current = port;
  const activeContextRef = useRef({
    sessionId,
    playbackId: sessionKey?.playbackId ?? "",
    windowId: sessionKey?.windowId ?? "",
    generation: sessionKey?.generation ?? -1,
    currentEntryId: items[currentIndex]?.entryId ?? "",
  });
  activeContextRef.current = {
    sessionId,
    playbackId: sessionKey?.playbackId ?? "",
    windowId: sessionKey?.windowId ?? "",
    generation: sessionKey?.generation ?? -1,
    currentEntryId: items[currentIndex]?.entryId ?? "",
  };

  const cacheRef = useRef<FilmstripThumbnailCache | null>(null);
  if (!cacheRef.current) {
    cacheRef.current = new FilmstripThumbnailCache(
      THUMB_CACHE_MAX_ITEMS,
      THUMB_CACHE_MAX_BYTES,
      (evictedUrl, evictedEntryId) => {
        portRef.current.release?.(evictedUrl);
        setThumbUrls((prev) => {
          if (!(evictedEntryId in prev) || prev[evictedEntryId] !== evictedUrl) {
            return prev;
          }
          const next = { ...prev };
          delete next[evictedEntryId];
          return next;
        });
      },
    );
  }
  const inFlightRef = useRef<Map<string, number>>(new Map());
  const nextReqIdRef = useRef(0);

  useEffect(() => {
    const nextGroup = Math.floor(Math.max(0, currentIndex) / groupSize);
    setGroupIndex(nextGroup);
  }, [currentIndex, groupSize]);

  useEffect(() => {
    const cache = cacheRef.current;
    const inFlight = inFlightRef.current;
    return () => {
      inFlight.clear();
      cache?.clear();
      setThumbUrls({});
    };
  }, [sessionId]);

  const totalGroups = Math.max(1, Math.ceil(items.length / groupSize));
  const clampedGroup = Math.min(groupIndex, totalGroups - 1);
  const visibleStart = clampedGroup * groupSize;
  const visibleEnd = Math.min(items.length - 1, visibleStart + groupSize - 1);

  const windowRange = useMemo(
    () => computeFilmstripWindow(items.length, clampedGroup, groupSize, FILMSTRIP_BUFFER),
    [items.length, clampedGroup, groupSize],
  );

  const windowedItems = useMemo(() => {
    if (windowRange.end < windowRange.start) return [];
    const slice: { item: FilmItem; index: number }[] = [];
    for (let i = windowRange.start; i <= windowRange.end; i += 1) {
      const item = items[i];
      if (item) slice.push({ item, index: i });
    }
    return slice;
  }, [items, windowRange.start, windowRange.end]);

  useEffect(() => {
    if (collapsed || !sessionKey || items.length === 0) return;

    const cache = cacheRef.current!;
    const reqSessionId = sessionId;
    const reqKey = sessionKey;
    const protectedIds = new Set<string>();
    const currentItem = items[currentIndex];
    if (currentItem) protectedIds.add(currentItem.entryId);

    const indicesToLoad = new Set<number>();
    for (let i = windowRange.start; i <= windowRange.end; i += 1) {
      indicesToLoad.add(i);
    }
    for (const idx of computePrefetchIndices(currentIndex, items.length, PREFETCH_RADIUS)) {
      indicesToLoad.add(idx);
    }

    let cancelled = false;
    const runTokens: { entryId: string; reqId: number }[] = [];

    for (const idx of indicesToLoad) {
      const target = items[idx];
      if (!target) continue;
      if (cache.has(target.entryId)) {
        const cached = cache.get(target.entryId);
        if (cached) {
          setThumbUrls((prev) =>
            prev[target.entryId] === cached.blobUrl
              ? prev
              : { ...prev, [target.entryId]: cached.blobUrl },
          );
        }
        continue;
      }
      if (inFlightRef.current.has(target.entryId)) continue;
      const reqId = ++nextReqIdRef.current;
      inFlightRef.current.set(target.entryId, reqId);
      runTokens.push({ entryId: target.entryId, reqId });

      void portRef.current
        .readThumbnail({
          key: reqKey,
          entryId: target.entryId,
          expectedSessionId: reqSessionId,
        })
        .then((res) => {
          if (inFlightRef.current.get(target.entryId) === reqId) {
            inFlightRef.current.delete(target.entryId);
          }
          const ctx = activeContextRef.current;
          const matchesContext =
            !cancelled &&
            ctx.sessionId === reqSessionId &&
            ctx.playbackId === reqKey.playbackId &&
            ctx.windowId === reqKey.windowId &&
            ctx.generation === reqKey.generation;
          if (!matchesContext) {
            portRef.current.release?.(res.blobUrl);
            return;
          }
          cache.set(target.entryId, res.blobUrl, res.byteSize, protectedIds);
          setThumbUrls((prev) => ({ ...prev, [target.entryId]: res.blobUrl }));
        })
        .catch(() => {
          if (inFlightRef.current.get(target.entryId) === reqId) {
            inFlightRef.current.delete(target.entryId);
          }
        });
    }

    return () => {
      cancelled = true;
      // MU-21: clear only this cancelled run's in-flight markers so a subsequent run can refetch.
      for (const { entryId, reqId } of runTokens) {
        if (inFlightRef.current.get(entryId) === reqId) {
          inFlightRef.current.delete(entryId);
        }
      }
    };
  }, [
    collapsed,
    currentIndex,
    items,
    sessionId,
    sessionKey?.playbackId,
    sessionKey?.windowId,
    sessionKey?.generation,
    windowRange.start,
    windowRange.end,
  ]);

  const pageText = zhCN.viewer.pageLabel(
    items.length > 0 ? currentIndex + 1 : 0,
    items.length,
  );

  return (
    <section
      aria-label={zhCN.viewer.filmstripLabel}
      className={`mp-viewer-filmstrip${collapsed ? " mp-viewer-filmstrip--collapsed" : ""}`}
    >
      <div className="mp-viewer-filmstrip-header">
        <span className="mp-viewer-filmstrip-page">{pageText}</span>
        <button
          type="button"
          className="mp-viewer-filmstrip-toggle"
          aria-label={collapsed ? zhCN.viewer.expandFilmstrip : zhCN.viewer.collapseFilmstrip}
          aria-expanded={!collapsed}
          onClick={onToggleCollapse}
        >
          <Icon name={collapsed ? "chevron-up" : "chevron-down"} size={16} />
        </button>
      </div>

      {!collapsed ? (
        <div className="mp-viewer-filmstrip-track-row">
          <button
            type="button"
            className="mp-viewer-filmstrip-group-btn"
            aria-label={zhCN.viewer.prevGroup}
            disabled={clampedGroup <= 0}
            onClick={() => setGroupIndex((g) => Math.max(0, g - 1))}
          >
            <Icon name="chevron-left" size={18} />
          </button>

          <div ref={trackRef} className="mp-viewer-filmstrip-items" role="list">
            {windowedItems
              .filter(({ index }) => index >= visibleStart && index <= visibleEnd)
              .map(({ item, index }) => {
                const thumbUrl = thumbUrls[item.entryId];
                const isActive = index === currentIndex;
                return (
                  <button
                    key={item.entryId}
                    type="button"
                    role="listitem"
                    aria-label={item.name}
                    aria-current={isActive ? "true" : undefined}
                    className={`mp-viewer-thumb-btn${isActive ? " mp-viewer-thumb-btn--active" : ""}`}
                    onClick={() => onSelectEntry?.(item.entryId)}
                  >
                    {thumbUrl ? (
                      <img src={thumbUrl} alt={item.name} className="mp-viewer-thumb-img" />
                    ) : (
                      <span className="mp-viewer-thumb-placeholder" aria-hidden="true">
                        <Icon name="image" size={18} />
                      </span>
                    )}
                  </button>
                );
              })}
          </div>

          <button
            type="button"
            className="mp-viewer-filmstrip-group-btn"
            aria-label={zhCN.viewer.nextGroup}
            disabled={clampedGroup >= totalGroups - 1}
            onClick={() => setGroupIndex((g) => Math.min(totalGroups - 1, g + 1))}
          >
            <Icon name="chevron-right" size={18} />
          </button>
        </div>
      ) : null}
    </section>
  );
});

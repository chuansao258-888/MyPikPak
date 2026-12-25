import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { ActionButton, Icon, IconButton } from "../../../components";
import { Thumb } from "../../../components/Thumb";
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
  hideHeader?: boolean;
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

const mountedThumbnailCaches = new Set<FilmstripThumbnailCache>();

// VWR-B16: narrow read-only accessor to the live filmstrip thumbnail caches.
// The caches keep ownership of the blob URLs; callers must not release them.
export function peekThumbnail(entryId: string): string | null {
  for (const cache of mountedThumbnailCaches) {
    const hit = cache.peek(entryId);
    if (hit) return hit.blobUrl;
  }
  return null;
}

export const Filmstrip = memo(function Filmstrip({
  items,
  currentIndex,
  sessionId,
  sessionKey,
  port,
  portrait = false,
  collapsed,
  hideHeader = false,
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
    const cache = cacheRef.current!;
    mountedThumbnailCaches.add(cache);
    return () => {
      mountedThumbnailCaches.delete(cache);
    };
  }, []);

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
      if (!target || target.category === "noPreview") continue;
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
      // VWR-B20c: issue with the newest active generation and accept results that arrive after
      // a step advanced the live session generation (ctx.generation >= request generation).
      const issueContext = activeContextRef.current;
      const reqKey: PlaybackSessionKey = {
        playbackId: issueContext.playbackId,
        windowId: issueContext.windowId,
        generation: issueContext.generation,
      };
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
            ctx.generation >= reqKey.generation;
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
    windowRange.start,
    windowRange.end,
  ]);

  // UI-R58-B2: horizontal navigation of the thumbnail strip (wheel, pointer drag, current-into-view).
  const dragRef = useRef<{ pointerId: number; startX: number; startLeft: number; moved: boolean } | null>(null);
  const didDragRef = useRef(false);

  // Keep the current thumbnail centred when the selection or the loaded window changes.
  useLayoutEffect(() => {
    if (collapsed) return;
    const track = trackRef.current;
    if (!track) return;
    const active = track.querySelector<HTMLElement>('[data-film-current="true"]');
    if (!active) return;
    const trackBox = track.getBoundingClientRect();
    const activeBox = active.getBoundingClientRect();
    if (activeBox.width <= 0 || trackBox.width <= 0) return;
    const max = track.scrollWidth - track.clientWidth;
    const raw = track.scrollLeft + (activeBox.left - trackBox.left) - (trackBox.width - activeBox.width) / 2;
    track.scrollLeft = Math.max(0, Math.min(max, raw));
  }, [collapsed, currentIndex, windowRange.start, windowRange.end]);

  // Vertical wheel scrolls the strip horizontally; leave a small buffer item count untouched when it
  // already fits (no overflow → no scroll → no preventDefault, so the page can scroll normally).
  useEffect(() => {
    const track = trackRef.current;
    if (!track || collapsed) return;
    const onWheel = (event: WheelEvent) => {
      if (event.deltaX !== 0) return;
      const max = track.scrollWidth - track.clientWidth;
      if (max <= 0) return;
      const next = Math.max(0, Math.min(max, track.scrollLeft + event.deltaY));
      if (next === track.scrollLeft) return;
      event.preventDefault();
      track.scrollLeft = next;
    };
    track.addEventListener("wheel", onWheel, { passive: false });
    return () => track.removeEventListener("wheel", onWheel);
  }, [collapsed, windowRange.start, windowRange.end]);

  const handleTrackPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    const track = trackRef.current;
    if (!track) return;
    didDragRef.current = false;
    dragRef.current = { pointerId: event.pointerId, startX: event.clientX, startLeft: track.scrollLeft, moved: false };
  };

  const handleTrackPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    const track = trackRef.current;
    if (!drag || !track || event.pointerId !== drag.pointerId) return;
    const dx = event.clientX - drag.startX;
    if (!drag.moved) {
      if (Math.abs(dx) <= 4) return; // 4 px threshold so a click still selects
      drag.moved = true;
      didDragRef.current = true;
      track.setPointerCapture?.(drag.pointerId);
    }
    const max = track.scrollWidth - track.clientWidth;
    track.scrollLeft = Math.max(0, Math.min(max, drag.startLeft - dx));
  };

  const endTrackDrag = (event: PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag || event.pointerId !== drag.pointerId) return;
    if (drag.moved) trackRef.current?.releasePointerCapture?.(drag.pointerId);
    dragRef.current = null;
  };

  const handleThumbClick = (entryId: string) => {
    if (didDragRef.current) {
      didDragRef.current = false;
      return;
    }
    onSelectEntry?.(entryId);
  };

  const pageText = zhCN.viewer.pageLabel(
    items.length > 0 ? currentIndex + 1 : 0,
    items.length,
  );

  const showGroupNav = totalGroups > 1;
  const canPrevGroup = clampedGroup > 0;
  const canNextGroup = clampedGroup < totalGroups - 1;

  const trackRow = !collapsed ? (
    <div className="mp-viewer-filmstrip-track-row">
      {showGroupNav ? (
        <ActionButton intent="row"
          className="mp-viewer-filmstrip-group-btn"
          aria-label={zhCN.viewer.prevGroup}
          disabled={!canPrevGroup}
          onClick={() => setGroupIndex(clampedGroup - 1)}
        >
          <Icon name="chevron-left" size={18} />
        </ActionButton>
      ) : null}
      <div
        ref={trackRef}
        className="mp-viewer-filmstrip-items"
        role="list"
        onPointerDown={handleTrackPointerDown}
        onPointerMove={handleTrackPointerMove}
        onPointerUp={endTrackDrag}
        onPointerCancel={endTrackDrag}
      >
        {windowedItems.map(({ item, index }) => {
          const thumbUrl = thumbUrls[item.entryId];
          const isActive = index === currentIndex;
          return (
            <ActionButton intent="row"
              key={item.entryId}
              role="listitem"
              aria-label={item.name}
              aria-current={isActive ? "true" : undefined}
              data-film-current={isActive ? "true" : undefined}
              className={`mp-viewer-thumb-btn${isActive ? " mp-viewer-thumb-btn--active" : ""}`}
              onClick={() => handleThumbClick(item.entryId)}
            >
              {thumbUrl ? (
                <Thumb src={thumbUrl} alt={item.name} className="mp-viewer-thumb-img" fade={false} loading="eager" />
              ) : (
                <span className="mp-viewer-thumb-placeholder" aria-hidden="true">
                  <Icon name="image" size={18} />
                </span>
              )}
            </ActionButton>
          );
        })}
      </div>
      {showGroupNav ? (
        <ActionButton intent="row"
          className="mp-viewer-filmstrip-group-btn"
          aria-label={zhCN.viewer.nextGroup}
          disabled={!canNextGroup}
          onClick={() => setGroupIndex(clampedGroup + 1)}
        >
          <Icon name="chevron-right" size={18} />
        </ActionButton>
      ) : null}
    </div>
  ) : null;

  if (hideHeader) return trackRow;

  return (
    <section
      aria-label={zhCN.viewer.filmstripLabel}
      className={`mp-viewer-filmstrip${collapsed ? " mp-viewer-filmstrip--collapsed" : ""}`}
    >
      <div className="mp-viewer-filmstrip-header">
        <span className="mp-viewer-filmstrip-page">{pageText}</span>
        <IconButton appearance="overlay" label={collapsed ? zhCN.viewer.expandFilmstrip : zhCN.viewer.collapseFilmstrip}
          className="mp-viewer-filmstrip-toggle"
          aria-expanded={!collapsed}
          onClick={onToggleCollapse}
        >
          <Icon name={collapsed ? "chevron-up" : "chevron-down"} size={16} />
        </IconButton>
      </div>

      {trackRow}
    </section>
  );
});

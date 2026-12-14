import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { DriveEntry, WorkSummary } from "./types";
import { useVirtualRows } from "../useVirtualRows";
import { useBlankClickClear } from "../useBlankClickClear";
import { PosterCard } from "./PosterCard";

interface Props {
  entries: DriveEntry[];
  summaries: Record<string, WorkSummary>;
  thumbnailUrls: ReadonlyMap<string, string>;
  selectedIds: string[];
  cardDetails?: Record<string, { displayCode?: string | null; displayTitle?: string; displayMeta?: string; subtitleBadge?: ReactNode }>;
  /** Scroller selector for row virtualization (defaults to the collections stage). */
  scrollSelector?: string;
  onVisible: (start: number, end: number, visibleStart: number, visibleEnd: number) => void;
  onOpen: (entry: DriveEntry) => void;
  onPlay: (entry: DriveEntry) => void;
  onSelect: (id: string, modifiers: { additive: boolean; range: boolean }) => void;
  onClearSelection?: () => void;
  onContext: (entry: DriveEntry, anchor: HTMLElement, x: number, y: number) => void;
}

export function PosterWall({ entries, summaries, thumbnailUrls, selectedIds, cardDetails = {}, scrollSelector = ".mp-cinema-stage", onVisible, onOpen, onPlay, onSelect, onClearSelection, onContext }: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const handleClearKey = useBlankClickClear(containerRef, onClearSelection);
  const listRef = useRef<HTMLDivElement>(null);
  const [rowHeight, setRowHeight] = useState(240);
  const { startIndex, endIndex, visibleStartIndex, visibleEndIndex, spacerStyle } = useVirtualRows({
    itemCount: entries.length, viewMode: "grid", containerRef, listBodyRef: listRef,
    rowHeight, scrollSelector, overscanViewport: true,
  });
  // Pages pass inline handlers; keeping the latest one in a ref stops every
  // parent re-render from re-dispatching the visible batch at the thumbnail
  // layer (the reveal white screen ran away on that feedback path).
  const onVisibleRef = useRef(onVisible);
  onVisibleRef.current = onVisible;
  useEffect(() => {
    if (endIndex >= startIndex) onVisibleRef.current(startIndex, endIndex, visibleStartIndex, visibleEndIndex);
    // New data must republish even when the virtual window indices are unchanged.
  }, [startIndex, endIndex, visibleStartIndex, visibleEndIndex, entries, summaries]);
  useLayoutEffect(() => {
    const card = listRef.current?.querySelector<HTMLElement>(".mp-work-poster-card");
    if (!card) return;
    const measure = () => {
      const height = card.getBoundingClientRect().height;
      if (height > 0) setRowHeight(height);
    };
    if (typeof ResizeObserver === "undefined") {
      measure();
      return;
    }
    // H0-L29: the observer's first callback does the measuring; a scrolled row
    // never pays for a synchronous getBoundingClientRect.
    const observer = new ResizeObserver(measure);
    observer.observe(card);
    return () => observer.disconnect();
  }, [entries, startIndex]);

  return <div className="mp-work-poster-scroll" ref={containerRef}>
    <div className="mp-work-poster-wall" role="listbox" aria-label="文件与文件夹列表" ref={listRef} style={spacerStyle} onKeyDown={handleClearKey}>
      {entries.slice(startIndex, endIndex + 1).map((entry) => {
        const summary = summaries[entry.id];
        const coverId = summary?.cover?.entryId ?? entry.id;
        return <PosterCard key={entry.id} entry={entry} summary={summary} thumbnailUrl={thumbnailUrls.get(coverId)} {...cardDetails[entry.id]}
          selected={selectedIds.includes(entry.id)} onOpen={() => onOpen(entry)} onPlay={() => onPlay(entry)}
          onSelect={(additive, range) => onSelect(entry.id, { additive, range })} onContext={(anchor, x, y) => onContext(entry, anchor, x, y)} />;
      })}
    </div>
  </div>;
}

import { useEffect, useRef, useState, type ReactNode } from "react";
import type { DriveEntry, WorkSummary } from "./types";
import { useVirtualRows } from "../useVirtualRows";
import { useRowPitch } from "../useRowPitch";
import { useBlankClickClear } from "../useBlankClickClear";
import { PosterCard } from "./PosterCard";
import { planAnchorRestore, anchorRowScrollTop, readPosterColumns, readRowGap, type PosterRestoreAnchor } from "./restoreAnchor";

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
  /** R4: paging hook the wall may pull until the restored anchor is loaded. */
  onLoadMore?: () => void;
  /** R4: the returning entry's anchor (see useWorkRoute captureAnchor). */
  restoreAnchor?: PosterRestoreAnchor | null;
}

export function PosterWall({ entries, summaries, thumbnailUrls, selectedIds, cardDetails = {}, scrollSelector = ".mp-cinema-stage", onVisible, onOpen, onPlay, onSelect, onClearSelection, onContext, onLoadMore, restoreAnchor }: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const handleClearKey = useBlankClickClear(containerRef, onClearSelection);
  const listRef = useRef<HTMLDivElement>(null);
  const rowHeight = useRowPitch({ listRef, cardSelector: ".mp-work-poster-card", initial: 240 });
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

  // R4: restore the returning entry's row + offset. The first page paints
  // first; the wall then asks for more pages (max ten) until the anchor
  // exists, and otherwise reports in-page that the work left the list.
  const anchorKey = restoreAnchor?.folderId ? `${restoreAnchor.folderId}:${restoreAnchor.offsetPx}` : "";
  const restoreRef = useRef<{ key: string; pages: number; done: boolean; applied: number | null } | null>(null);
  const onLoadMoreRef = useRef(onLoadMore);
  onLoadMoreRef.current = onLoadMore;
  const canLoadMore = Boolean(onLoadMore);
  const [anchorMissing, setAnchorMissing] = useState(false);
  useEffect(() => {
    if (!restoreAnchor?.folderId) return;
    const scrollEl = containerRef.current?.closest<HTMLElement>(scrollSelector) ?? null;
    let state = restoreRef.current;
    if (state?.key !== anchorKey) {
      state = { key: anchorKey, pages: 0, done: false, applied: null };
      restoreRef.current = state;
      setAnchorMissing(false);
    }
    if (state.done) {
      // A later data change (e.g. the wall reloading after a facet reset) can
      // move the anchor's row. Re-apply only while the user has not scrolled
      // away from our own target, and never page for a settled anchor.
      if (state.applied === null || !scrollEl || Math.abs(scrollEl.scrollTop - state.applied) > 2) return;
      const settledList = listRef.current;
      const settledIndex = entries.findIndex((entry) => entry.id === restoreAnchor.folderId);
      if (settledIndex < 0) return;
      const settledTop = anchorRowScrollTop(
        settledIndex,
        readPosterColumns(settledList),
        rowHeight,
        readRowGap(settledList),
        restoreAnchor.offsetPx,
        settledList?.offsetTop ?? 0,
      );
      if (Math.abs(settledTop - state.applied) > 2) {
        state.applied = settledTop;
        scrollEl.scrollTop = settledTop;
      }
      return;
    }
    const list = listRef.current;
    const plan = planAnchorRestore({
      anchor: restoreAnchor,
      entries,
      pagesAttempted: state.pages,
      canLoadMore,
      columns: readPosterColumns(list),
      rowHeight,
      rowGap: readRowGap(list),
      listOffset: list?.offsetTop ?? 0,
    });
    if (plan.action === "idle" || plan.action === "wait") return;
    if (plan.action === "load") {
      state.pages = plan.pages;
      onLoadMoreRef.current?.();
      return;
    }
    state.done = true;
    state.applied = plan.scrollTop;
    setAnchorMissing(plan.action === "missing");
    if (scrollEl) scrollEl.scrollTop = plan.scrollTop;
  }, [anchorKey, restoreAnchor, canLoadMore, entries, rowHeight, scrollSelector]);

  return <div className="mp-work-poster-scroll" ref={containerRef}>
    {anchorMissing && <p className="mp-work-anchor-missing" role="status">原位置的作品已不在当前列表</p>}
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

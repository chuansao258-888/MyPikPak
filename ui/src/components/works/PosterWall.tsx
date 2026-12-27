import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { DriveEntry, PosterWallLabels, WorkSummary } from "./types";
import { useVirtualRows } from "../useVirtualRows";
import { useRowPitch } from "../useRowPitch";
import { useBlankClickClear } from "../useBlankClickClear";
import { handleListShortcut } from "../listShortcuts";
import { gridColumns, moveGridFocus } from "../gridNavigation";
import { PosterCard } from "./PosterCard";
import { planAnchorRestore, anchorRowScrollTop, readListOffset, readPosterColumns, readRowGap, type PosterRestoreAnchor } from "./restoreAnchor";

interface Props {
  labels: PosterWallLabels;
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
  onSelectAll?: () => void;
  onClearSelection?: () => void;
  onContext: (entry: DriveEntry, anchor: HTMLElement, x: number, y: number) => void;
  /** True while the caller's first page (or a follow-up page) is in flight. */
  loading?: boolean;
  /** R4: paging hook the wall may pull until the restored anchor is loaded. */
  onLoadMore?: () => void;
  /** R4: the returning entry's anchor (captured by useWorkRoute on the card). */
  restoreAnchor?: PosterRestoreAnchor | null;
}

export function PosterWall({ labels, entries, summaries, thumbnailUrls, selectedIds, cardDetails = {}, scrollSelector = ".mp-collections-scroll", onVisible, onOpen, onPlay, onSelect, onSelectAll, onClearSelection, onContext, loading = false, onLoadMore, restoreAnchor }: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const handleClearKey = useBlankClickClear(containerRef, onClearSelection, selectedIds.length > 0);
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

  // R17/CONS-R14: one roving tab stop per wall; arrows move it, Space toggles
  // the card's selection, Enter opens (PosterCard) and Esc clears (list level).
  const [focusId, setFocusId] = useState<string | null>(null);
  const renderedIds = entries.slice(startIndex, endIndex + 1).map((entry) => entry.id);
  const activeId = focusId && renderedIds.includes(focusId) ? focusId : renderedIds[0] ?? null;
  const focusCard = (id: string) => {
    const list = listRef.current;
    if (!list) return;
    Array.from(list.querySelectorAll<HTMLElement>("[data-work-id]")).find((node) => node.dataset.workId === id)?.focus({ preventScroll: true });
  };
  const handleWallKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (handleListShortcut(event, { onSelectAll })) return;
    handleClearKey(event);
    if (event.defaultPrevented || event.altKey || !/^Arrow(Left|Right|Up|Down)$/.test(event.key)) return;
    const card = event.target instanceof HTMLElement ? event.target.closest<HTMLElement>(".mp-work-poster-card") : null;
    if (!card) return;
    event.preventDefault();
    const next = moveGridFocus(renderedIds, card.dataset.workId ?? null, event.key, gridColumns(listRef.current));
    if (next === null) return;
    setFocusId(next);
    focusCard(next);
  };

  // R4: restore the returning entry's row + offset. The first page paints
  // first; the wall then asks for more pages (max ten) until the anchor
  // exists, and otherwise reports in-page that the work left the list.
  const anchorKey = restoreAnchor?.folderId ? `${restoreAnchor.folderId}:${restoreAnchor.offsetPx}` : "";
  const restoreRef = useRef<{
    key: string;
    pages: number;
    done: boolean;
    applied: number | null;
    userScrolled: boolean;
    focusPending: boolean;
  } | null>(null);
  const onLoadMoreRef = useRef(onLoadMore);
  onLoadMoreRef.current = onLoadMore;
  const canLoadMore = Boolean(onLoadMore);
  const [anchorMissing, setAnchorMissing] = useState(false);
  const programmaticRef = useRef<{ top: number; at: number } | null>(null);

  // LUB-CR-7: any wheel/scrollbar move before the anchor settles stops paging
  // and the pending card focus (our own programmatic scroll is ignored).
  useEffect(() => {
    if (!restoreAnchor?.folderId) return;
    const scrollEl = containerRef.current?.closest<HTMLElement>(scrollSelector);
    if (!scrollEl) return;
    const onScroll = () => {
      const target = programmaticRef.current;
      if (target && performance.now() - target.at < 200 && Math.abs(scrollEl.scrollTop - target.top) <= 4) return;
      const state = restoreRef.current;
      if (state && state.key === anchorKey && !state.done) state.userScrolled = true;
    };
    scrollEl.addEventListener("scroll", onScroll, { passive: true });
    return () => scrollEl.removeEventListener("scroll", onScroll);
  }, [anchorKey, restoreAnchor?.folderId, scrollSelector]);

  const scrollTo = (scrollEl: HTMLElement, top: number) => {
    programmaticRef.current = { top, at: performance.now() };
    scrollEl.scrollTop = top;
    programmaticRef.current = { top: scrollEl.scrollTop, at: performance.now() };
  };

  // F2: before the browser paints, or the rows would stand at another place for a frame.
  useLayoutEffect(() => {
    if (!restoreAnchor?.folderId) return;
    const scrollEl = containerRef.current?.closest<HTMLElement>(scrollSelector) ?? null;
    let state = restoreRef.current;
    if (state?.key !== anchorKey) {
      state = { key: anchorKey, pages: 0, done: false, applied: null, userScrolled: false, focusPending: true };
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
        readListOffset(scrollEl, settledList),
      );
      if (Math.abs(settledTop - state.applied) > 2) {
        state.applied = settledTop;
        scrollTo(scrollEl, settledTop);
        state.applied = scrollEl.scrollTop;
      }
      return;
    }
    const list = listRef.current;
    const plan = planAnchorRestore({
      anchor: restoreAnchor,
      entries,
      loaded: entries.length > 0 || !loading,
      loading,
      userScrolled: state.userScrolled,
      pagesAttempted: state.pages,
      canLoadMore,
      columns: readPosterColumns(list),
      rowHeight,
      rowGap: readRowGap(list),
      listOffset: readListOffset(scrollEl, list),
    });
    if (plan.action === "idle" || plan.action === "wait") {
      if (plan.action === "idle") {
        state.done = true;
        state.focusPending = false;
      }
      return;
    }
    if (plan.action === "load") {
      state.pages = plan.pages;
      onLoadMoreRef.current?.();
      return;
    }
    state.done = true;
    setAnchorMissing(plan.action === "missing");
    if (scrollEl) {
      scrollTo(scrollEl, plan.scrollTop);
      state.applied = scrollEl.scrollTop;
    } else {
      state.applied = plan.scrollTop;
    }
    if (plan.action !== "scroll" || !state.focusPending) {
      state.focusPending = false;
      return;
    }
    // LUB-CR-1: focus the restored card looked up by data-work-id AFTER the
    // remount/render; the virtual window may need a frame to include its row.
    state.focusPending = false;
    const targetId = restoreAnchor.folderId;
    const restored = state;
    let frames = 0;
    const tick = () => {
      if (restoreRef.current !== restored || restored.userScrolled) return;
      const node = listRef.current
        ? Array.from(listRef.current.querySelectorAll<HTMLElement>("[data-work-id]")).find((card) => card.dataset.workId === targetId)
        : undefined;
      if (!node) {
        if (frames++ < 60) requestAnimationFrame(tick);
        return;
      }
      node.focus({ preventScroll: true });
    };
    requestAnimationFrame(tick);
  }, [anchorKey, restoreAnchor, canLoadMore, entries, loading, rowHeight, scrollSelector]);

  return <div className="mp-work-poster-scroll" ref={containerRef}>
    {anchorMissing && <p className="mp-work-anchor-missing" role="status">{labels.anchorMissing}</p>}
    <div className="mp-work-poster-wall" role="listbox" aria-label={labels.listAria} ref={listRef} style={spacerStyle} onKeyDown={handleWallKeyDown}>
      {entries.slice(startIndex, endIndex + 1).map((entry) => {
        const summary = summaries[entry.id];
        const coverId = summary?.cover?.entryId ?? entry.id;
        return <PosterCard key={entry.id} labels={labels} entry={entry} summary={summary} thumbnailUrl={thumbnailUrls.get(coverId)} {...cardDetails[entry.id]}
          selected={selectedIds.includes(entry.id)} tabStop={activeId === entry.id} onOpen={() => onOpen(entry)} onPlay={() => onPlay(entry)}
          onSelect={(additive, range) => onSelect(entry.id, { additive, range })} onContext={(anchor, x, y) => onContext(entry, anchor, x, y)} />;
      })}
    </div>
  </div>;
}

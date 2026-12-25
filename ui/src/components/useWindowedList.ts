import { useCallback, useLayoutEffect, useState, type CSSProperties } from "react";

export interface WindowedExtraItem {
  /** Index of the row with an inline expanded block directly below it (-1 if none). */
  index: number;
  /** Measured height in px of that block, retained while scrolled out of view. */
  height: number;
}

const OVERSCAN = 5;

export function rowOffsetInWindowedList(
  index: number,
  rowHeight: number,
  extraIndex: number,
  extraHeight: number,
): number {
  return index * rowHeight + (extraIndex >= 0 && extraHeight > 0 && index > extraIndex ? extraHeight : 0);
}

export function windowedSliceForBounds(
  top: number,
  height: number,
  count: number,
  rowHeight: number,
  extraIndex: number,
  extraHeight: number,
): { start: number; end: number; paddingTop: number; paddingBottom: number } {
  if (count <= 60) {
    return { start: 0, end: count, paddingTop: 0, paddingBottom: 0 };
  }
  const hasExtra = extraIndex >= 0 && extraIndex < count && extraHeight > 0;
  const panelTop = hasExtra ? (extraIndex + 1) * rowHeight : 0;
  const panelBottom = panelTop + (hasExtra ? extraHeight : 0);

  const startIndexAt = (y: number): number => {
    if (!hasExtra || y < panelTop) return Math.floor(y / rowHeight);
    if (y < panelBottom) return extraIndex;
    return extraIndex + 1 + Math.floor((y - panelBottom) / rowHeight);
  };
  const endIndexAt = (y: number): number => {
    if (!hasExtra || y <= panelTop) return Math.ceil(y / rowHeight);
    if (y <= panelBottom) return extraIndex + 1;
    return extraIndex + 1 + Math.ceil((y - panelBottom) / rowHeight);
  };

  const start = Math.min(count - 1, Math.max(0, startIndexAt(top) - OVERSCAN));
  const end = Math.min(count, Math.max(start + 1, endIndexAt(top + height) + OVERSCAN));
  const paddingTop = start * rowHeight + (hasExtra && extraIndex < start ? extraHeight : 0);
  const paddingBottom = (count - end) * rowHeight + (hasExtra && extraIndex >= end ? extraHeight : 0);
  return { start, end, paddingTop, paddingBottom };
}

/** Window a fixed-height list inside the workspace's scrolling surface, optionally accounting for one expanded inline block. */
export function useWindowedList(count: number, rowHeight: number, extra?: WindowedExtraItem) {
  const [list, setList] = useState<HTMLDivElement | null>(null);
  const [bounds, setBounds] = useState({ top: 0, height: 800 });
  const ref = useCallback((element: HTMLDivElement | null) => setList(element), []);
  const active = count > 60;
  const extraIndex = extra && extra.index >= 0 && extra.index < count && extra.height > 0 ? extra.index : -1;
  const extraHeight = extraIndex >= 0 ? extra!.height : 0;

  useLayoutEffect(() => {
    const scroll = list?.closest<HTMLElement>(".mp-content-scroll");
    if (!list || !scroll || !active) return;
    const update = () => {
      const scrollRect = scroll.getBoundingClientRect();
      const listRect = list.getBoundingClientRect();
      const nextTop = Math.max(0, scrollRect.top - listRect.top);
      const nextHeight = scroll.clientHeight || 800;
      setBounds((prev) => {
        const prevSlice = windowedSliceForBounds(prev.top, prev.height, count, rowHeight, extraIndex, extraHeight);
        const nextSlice = windowedSliceForBounds(nextTop, nextHeight, count, rowHeight, extraIndex, extraHeight);
        return prevSlice.start === nextSlice.start && prevSlice.end === nextSlice.end
          ? prev
          : { top: nextTop, height: nextHeight };
      });
    };
    update();
    // FE-PERF-03: coalesce raw scroll/resize notifications into one frame.
    let frame: number | null = null;
    // Leading edge answers the first event; the rest of the burst coalesces.
    const schedule = () => {
      if (frame !== null) return;
      update();
      frame = requestAnimationFrame(() => {
        frame = null;
        update();
      });
    };
    scroll.addEventListener("scroll", schedule, { passive: true });
    window.addEventListener("resize", schedule);
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(schedule);
    observer?.observe(scroll);
    return () => {
      if (frame !== null) cancelAnimationFrame(frame);
      scroll.removeEventListener("scroll", schedule);
      window.removeEventListener("resize", schedule);
      observer?.disconnect();
    };
  }, [active, count, extraHeight, extraIndex, list, rowHeight]);

  const slice = windowedSliceForBounds(bounds.top, bounds.height, count, rowHeight, extraIndex, extraHeight);
  const style: CSSProperties | undefined = count <= 60 ? undefined : {
    paddingTop: slice.paddingTop,
    paddingBottom: slice.paddingBottom,
  };
  const scrollToIndex = (index: number) => {
    const scroll = list?.closest<HTMLElement>(".mp-content-scroll");
    if (!list || !scroll) return;
    const offset = rowOffsetInWindowedList(index, rowHeight, extraIndex, extraHeight);
    const top = list.getBoundingClientRect().top - scroll.getBoundingClientRect().top + scroll.scrollTop + offset;
    scroll.scrollTop = top;
    scroll.dispatchEvent(new Event("scroll"));
  };
  return { ref, start: slice.start, end: slice.end, style, scrollToIndex };
}

import { useCallback, useLayoutEffect, useState, type CSSProperties } from "react";

/** Window a fixed-height list inside the workspace's scrolling surface. */
export function useWindowedList(count: number, rowHeight: number) {
  const [list, setList] = useState<HTMLDivElement | null>(null);
  const [bounds, setBounds] = useState({ top: 0, height: 800 });
  const ref = useCallback((element: HTMLDivElement | null) => setList(element), []);
  const active = count > 60;
  useLayoutEffect(() => {
    const scroll = list?.closest<HTMLElement>(".mp-content-scroll");
    if (!list || !scroll || !active) return;
    const update = () => {
      const scrollRect = scroll.getBoundingClientRect();
      const listRect = list.getBoundingClientRect();
      const nextTop = Math.max(0, scrollRect.top - listRect.top);
      const nextHeight = scroll.clientHeight || 800;
      setBounds((prev) => {
        const prevStart = Math.max(0, Math.floor(prev.top / rowHeight) - 5);
        const nextStart = Math.max(0, Math.floor(nextTop / rowHeight) - 5);
        const prevEnd = Math.ceil((prev.top + prev.height) / rowHeight) + 5;
        const nextEnd = Math.ceil((nextTop + nextHeight) / rowHeight) + 5;
        return prevStart === nextStart && prevEnd === nextEnd
          ? prev
          : { top: nextTop, height: nextHeight };
      });
    };
    update();
    scroll.addEventListener("scroll", update, { passive: true });
    window.addEventListener("resize", update);
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(update);
    observer?.observe(scroll);
    return () => { scroll.removeEventListener("scroll", update); window.removeEventListener("resize", update); observer?.disconnect(); };
  }, [active, list, rowHeight]);
  const start = count <= 60 ? 0 : Math.min(count - 1, Math.max(0, Math.floor(bounds.top / rowHeight) - 5));
  const end = count <= 60 ? count : Math.min(count, Math.max(start + 1, Math.ceil((bounds.top + bounds.height) / rowHeight) + 5));
  const style: CSSProperties | undefined = count <= 60 ? undefined : {
    paddingTop: start * rowHeight, paddingBottom: (count - end) * rowHeight,
  };
  const scrollToIndex = (index: number) => {
    const scroll = list?.closest<HTMLElement>(".mp-content-scroll");
    if (!list || !scroll) return;
    const top = list.getBoundingClientRect().top - scroll.getBoundingClientRect().top + scroll.scrollTop + index * rowHeight;
    scroll.scrollTop = top;
    scroll.dispatchEvent(new Event("scroll"));
  };
  return { ref, start, end, style, scrollToIndex };
}

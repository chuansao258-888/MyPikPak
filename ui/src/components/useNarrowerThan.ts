import { useLayoutEffect, useState, type RefObject } from "react";

/** Whether an element is narrower than `limit` px, known before paint; false while it cannot be measured. */
// reuse-ignore: PinnedHeader watches whether its row is on screen; this answers how wide a page is.
export function useNarrowerThan(ref: RefObject<HTMLElement | null>, limit: number): boolean {
  const [narrow, setNarrow] = useState(false);
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    const measure = () => {
      const width = element.getBoundingClientRect().width;
      setNarrow(width > 0 && width < limit);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [ref, limit]);
  return narrow;
}

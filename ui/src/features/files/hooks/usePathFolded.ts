import { useLayoutEffect, useRef, useState } from "react";
import type { BreadcrumbItem } from "../../../components";

function naturalWidth(list: HTMLElement): number {
  list.classList.add("mp-crumb-measure");
  const width = Math.ceil(list.getBoundingClientRect().width);
  list.classList.remove("mp-crumb-measure");
  return width;
}

/**
 * UI-58: true when the whole path is wider than its row. A new path is rendered whole and measured
 * before it is painted; after that only the width of the row can change the answer.
 */
// reuse-ignore: measures the text width of the path; PinnedHeader only reports the height of its slot
export function usePathFolded(segments: readonly BreadcrumbItem[]) {
  const row = useRef<HTMLElement>(null);
  const list = useRef<HTMLOListElement>(null);
  const path = segments.map((segment) => segment.name).join("/");
  const [foldedPath, setFoldedPath] = useState<string | null>(null);

  useLayoutEffect(() => {
    const rowNode = row.current;
    const listNode = list.current;
    if (!rowNode || !listNode) return;
    let needed: number | null = null;
    const measure = () => {
      const room = rowNode.clientWidth;
      // A page that is kept alive behind another one has no width, so it says nothing yet.
      if (room > 0) needed ??= naturalWidth(listNode);
      setFoldedPath(needed !== null && room > 0 && needed > room ? path : null);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(rowNode);
    return () => observer.disconnect();
  }, [path]);

  // Two crumbs are the whole path or its last two: nothing is left to fold away.
  return { row, list, folded: foldedPath === path && segments.length > 2 };
}

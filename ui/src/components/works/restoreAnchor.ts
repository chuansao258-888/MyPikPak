/** LUR2-R4: restoring the wall from a navigation entry's anchor. The entry
 *  stores the clicked card's id and its viewport offset, not a raw scrollTop;
 *  after the first page paints we keep paging (bounded) until the anchor item
 *  exists, then compute its row from the measured row pitch. */

export interface PosterRestoreAnchor {
  folderId: string | null;
  entityId?: number | null;
  offsetPx: number;
}

/** R4: never chase a deleted work through more than ten pages. */
export const RESTORE_MAX_PAGES = 10;

export function anchorRowScrollTop(
  index: number,
  columns: number,
  rowHeight: number,
  rowGap: number,
  offsetPx: number,
  listOffset = 0,
): number {
  const row = Math.floor(index / Math.max(1, columns));
  return Math.max(0, row * (rowHeight + rowGap) + listOffset - offsetPx);
}

export type RestorePlan =
  | { action: "idle" }
  | { action: "wait" }
  | { action: "load"; pages: number }
  | { action: "scroll"; scrollTop: number }
  | { action: "missing"; scrollTop: 0 };

export function planAnchorRestore(input: {
  anchor: PosterRestoreAnchor | null | undefined;
  entries: readonly { id: string }[];
  /** Pages requested so far for this anchor. */
  pagesAttempted: number;
  canLoadMore: boolean;
  columns: number;
  rowHeight: number;
  rowGap: number;
  listOffset?: number;
}): RestorePlan {
  const { anchor, entries, pagesAttempted, canLoadMore, columns, rowHeight, rowGap, listOffset = 0 } = input;
  if (!anchor?.folderId) return { action: "idle" };
  const index = entries.findIndex((entry) => entry.id === anchor.folderId);
  if (index >= 0) {
    return { action: "scroll", scrollTop: anchorRowScrollTop(index, columns, rowHeight, rowGap, anchor.offsetPx, listOffset) };
  }
  // The first page has not painted yet: restore waits for real data.
  if (entries.length === 0) return { action: "wait" };
  if (canLoadMore && pagesAttempted < RESTORE_MAX_PAGES) return { action: "load", pages: pagesAttempted + 1 };
  return { action: "missing", scrollTop: 0 };
}

/** Column count of the rendered wall grid (falls back to one column). */
export function readPosterColumns(list: HTMLElement | null): number {
  if (!list || typeof window === "undefined") return 1;
  const template = window.getComputedStyle(list).gridTemplateColumns;
  if (template && template !== "none") {
    const count = template.trim().split(/\s+/).filter(Boolean).length;
    if (count > 0) return count;
  }
  const cards = Array.from(list.children) as HTMLElement[];
  if (cards.length > 1) {
    const top = cards[0]!.offsetTop;
    let count = 1;
    while (count < cards.length && cards[count]!.offsetTop === top) count += 1;
    if (count > 1) return count;
  }
  return 1;
}

export function readRowGap(list: HTMLElement | null, fallback = 24): number {
  if (!list || typeof window === "undefined") return fallback;
  const gap = Number.parseFloat(window.getComputedStyle(list).rowGap);
  return Number.isFinite(gap) && gap >= 0 ? gap : fallback;
}

/** R17: roving focus for the entity card grids. Columns come from the
 *  rendered grid template, falling back to first-row membership. */
export function gridColumns(el: HTMLElement | null): number {
  if (!el || typeof window === "undefined") return 1;
  const template = window.getComputedStyle(el).gridTemplateColumns;
  if (template && template !== "none") {
    const count = template.trim().split(/\s+/).filter(Boolean).length;
    if (count > 0) return count;
  }
  const cards = Array.from(el.children) as HTMLElement[];
  if (cards.length > 1) {
    const top = cards[0]!.offsetTop;
    let count = 1;
    while (count < cards.length && cards[count]!.offsetTop === top) count += 1;
    if (count > 1) return count;
  }
  return 1;
}

export function moveGridFocus(
  ids: readonly string[],
  current: string | null,
  key: string,
  columns: number,
): string | null {
  if (ids.length === 0) return null;
  const index = current === null ? -1 : ids.indexOf(current);
  if (index < 0) return ids[0] ?? null;
  const step = key === "ArrowLeft" ? -1 : key === "ArrowRight" ? 1 : key === "ArrowUp" ? -columns : columns;
  const next = Math.min(ids.length - 1, Math.max(0, index + step));
  return ids[next] ?? ids[index] ?? null;
}

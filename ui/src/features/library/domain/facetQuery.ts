import type { LibraryFacetFilter, LibraryWork } from "../../../domain/library";

export function hasActiveLibraryFilter(filter: LibraryFacetFilter): boolean {
  return (
    filter.state !== null ||
    filter.actorIds.length > 0 ||
    filter.tagIds.length > 0 ||
    filter.seriesId !== null ||
    filter.studioId !== null ||
    filter.labelId !== null
  );
}

export function filterLibraryWorks(works: LibraryWork[], filter: LibraryFacetFilter): LibraryWork[] {
  if (!filter.state) {
    return works;
  }
  if (filter.state === "unscraped") {
    return works.filter((work) => work.state === "unscraped" || work.state === "noCode");
  }
  return works.filter((work) => work.state === filter.state);
}

/** CONS-R1/R2 poster selection: plain click selects only this; Ctrl toggles;
 *  Shift ranges in display order; empty list clears. */
export function applyPosterSelection(
  selected: string[],
  id: string,
  modifiers: { additive: boolean; range: boolean },
  displayOrder: string[],
): string[] {
  if (modifiers.range && selected.length) {
    const anchor = displayOrder.indexOf(selected[selected.length - 1] ?? "");
    const target = displayOrder.indexOf(id);
    return displayOrder.slice(Math.min(anchor, target), Math.max(anchor, target) + 1);
  }
  if (modifiers.additive) {
    return selected.includes(id) ? selected.filter((item) => item !== id) : [...selected, id];
  }
  return [id];
}

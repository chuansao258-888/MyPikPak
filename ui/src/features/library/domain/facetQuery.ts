import type { LibraryFacetFilter, LibraryWork } from "../../../domain/library";

export function hasActiveLibraryFilter(filter: LibraryFacetFilter): boolean {
  return (
    filter.query.trim() !== "" ||
    filter.state !== null ||
    filter.subtitle !== null ||
    filter.actorIds.length > 0 ||
    filter.tagIds.length > 0 ||
    filter.directorIds.length > 0 ||
    filter.seriesId !== null ||
    filter.studioId !== null ||
    filter.labelId !== null
  );
}

export function filterLibraryWorks(works: LibraryWork[], filter: LibraryFacetFilter): LibraryWork[] {
  let values = works;
  if (filter.subtitle !== null) {
    values = values.filter((work) => work.hasSubtitle === filter.subtitle);
  }
  if (!filter.state) {
    return values;
  }
  if (filter.state === "unscraped") {
    return values.filter((work) => work.state === "unscraped");
  }
  return values.filter((work) => work.state === filter.state);
}

/** CONS-R1/R2 poster selection: plain click selects only this; Ctrl toggles;
 *  Shift ranges in display order; empty list clears. R18: the range is taken
 *  from the container that holds BOTH the anchor and the target; when it does
 *  not (the shelf's resume-ordered subset vs the wall's full order) the shift
 *  click falls back to a plain single select instead of clearing. */
export function applyPosterSelection(
  selected: string[],
  id: string,
  modifiers: { additive: boolean; range: boolean },
  displayOrder: string[],
  anchorId: string | null = null,
): string[] {
  if (modifiers.range && selected.length) {
    const anchor = anchorId === null ? -1 : displayOrder.indexOf(anchorId);
    const target = displayOrder.indexOf(id);
    if (anchor >= 0 && target >= 0) {
      return displayOrder.slice(Math.min(anchor, target), Math.max(anchor, target) + 1);
    }
    return [id];
  }
  if (modifiers.additive) {
    return selected.includes(id) ? selected.filter((item) => item !== id) : [...selected, id];
  }
  return [id];
}

import type { LibraryFacetFilter, LibraryWork } from "../../../domain/library";
export function hasActiveLibraryFilter(filter: LibraryFacetFilter): boolean {
  return filter.state !== null || filter.actorIds.length > 0 || filter.tagIds.length > 0 || filter.seriesId !== null || filter.studioId !== null || filter.labelId !== null;
}
export function filterLibraryWorks(works: LibraryWork[], filter: LibraryFacetFilter): LibraryWork[] {
  if (!filter.state) return works;
  return works.filter((work) => filter.state === "unscraped" ? work.state === "unscraped" || work.state === "noCode" : work.state === filter.state);
}

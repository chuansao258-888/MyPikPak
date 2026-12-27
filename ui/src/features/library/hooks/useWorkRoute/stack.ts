import type { LibraryEntity, LibraryFacetFilter, LibrarySort } from "../../../../domain/library";
import { applyEntityToFilter, entityInFilter, entitySegment } from "../../../../domain/library";
import type { LibrarySegment } from "../useLibraryPrefs";

/** LUR2-8/R13: one in-memory navigation stack for the wall, segment listings,
 *  entity pages and work pages. 片单 is not part of it (R2); the browser history
 *  is never touched (R1). */
export type LibraryNavKind = "wall" | "segment" | "entity" | "work";

export interface LibraryScrollAnchor {
  folderId: string | null;
  offsetPx: number;
}

export interface LibraryNavEntry {
  kind: LibraryNavKind;
  segment: LibrarySegment;
  entityRef: LibraryEntity | null;
  workId: string | null;
  filter: LibraryFacetFilter;
  sort: LibrarySort;
  entityQuery: string;
  scrollAnchor: LibraryScrollAnchor | null;
}

export const EMPTY_LIBRARY_FILTER: LibraryFacetFilter = {
  query: "",
  actorIds: [],
  tagIds: [],
  directorIds: [],
  seriesId: null,
  studioId: null,
  labelId: null,
  state: null,
  subtitle: null,
};

/** R13: depth cap — the oldest entry is dropped past this. */
export const LIBRARY_STACK_LIMIT = 50;

export function rootEntry(segment: LibrarySegment, sort: LibrarySort): LibraryNavEntry {
  return {
    kind: segment === "works" || segment === "collections" ? "wall" : "segment",
    segment,
    entityRef: null,
    workId: null,
    filter: EMPTY_LIBRARY_FILTER,
    sort,
    entityQuery: "",
    scrollAnchor: null,
  };
}

export function entityEntry(entity: LibraryEntity, segment: LibrarySegment, sort: LibrarySort): LibraryNavEntry {
  return {
    kind: "entity",
    segment,
    entityRef: entity,
    workId: null,
    filter: applyEntityToFilter(EMPTY_LIBRARY_FILTER, entity.kind, entity.entityId),
    sort,
    entityQuery: "",
    scrollAnchor: null,
  };
}

export function workEntryFor(source: LibraryNavEntry, workId: string): LibraryNavEntry {
  return {
    kind: "work",
    segment: source.segment,
    entityRef: source.entityRef,
    workId,
    filter: source.filter,
    sort: source.sort,
    entityQuery: source.entityQuery,
    scrollAnchor: null,
  };
}

export function sameFilter(left: LibraryFacetFilter, right: LibraryFacetFilter): boolean {
  return left.query === right.query
    && left.actorIds.join(",") === right.actorIds.join(",")
    && left.tagIds.join(",") === right.tagIds.join(",")
    && left.directorIds.join(",") === right.directorIds.join(",")
    && left.seriesId === right.seriesId
    && left.studioId === right.studioId
    && left.labelId === right.labelId
    && left.state === right.state
    && left.subtitle === right.subtitle;
}

function samePlace(left: LibraryNavEntry, right: LibraryNavEntry): boolean {
  return left.kind === right.kind
    && left.segment === right.segment
    && left.entityRef?.entityId === right.entityRef?.entityId
    && left.entityRef?.kind === right.entityRef?.kind
    && left.workId === right.workId
    && sameFilter(left.filter, right.filter)
    && left.sort === right.sort
    && left.entityQuery === right.entityQuery;
}

/** R13: consecutive identical entries are deduped and the stack is capped. */
export function pushEntry(stack: readonly LibraryNavEntry[], entry: LibraryNavEntry): LibraryNavEntry[] {
  const top = stack.at(-1);
  if (top && samePlace(top, entry)) return [...stack.slice(0, -1), entry];
  const next = [...stack, entry];
  return next.length > LIBRARY_STACK_LIMIT ? next.slice(next.length - LIBRARY_STACK_LIMIT) : next;
}

export function replaceTop(stack: readonly LibraryNavEntry[], entry: LibraryNavEntry): LibraryNavEntry[] {
  return [...stack.slice(0, -1), entry];
}

export interface FacetResult {
  entry: LibraryNavEntry;
  /** R8: the facet removed the entity condition, so the top becomes 作品墙 + filter. */
  demoted: boolean;
}

export function applyFacetToTop(top: LibraryNavEntry, filter: LibraryFacetFilter): FacetResult {
  if (top.kind === "entity" && top.entityRef && !entityInFilter(filter, top.entityRef)) {
    return {
      entry: {
        kind: "wall",
        segment: "works",
        entityRef: null,
        workId: null,
        filter,
        sort: top.sort,
        entityQuery: "",
        scrollAnchor: null,
      },
      demoted: true,
    };
  }
  // F3: the new list starts at the top, not at the work opened last.
  return { entry: { ...top, filter, scrollAnchor: null }, demoted: false };
}

/** NAV-CR-1: only a fully loaded wall (no next page, every row present) can
 *  prove a work gone; a paginated first page cannot. */
export function staleWorkEntry(entry: LibraryNavEntry, works: readonly { folderId: string }[], loading: boolean, worksComplete: boolean, filter: LibraryFacetFilter): boolean {
  if (entry.kind !== "work") return false;
  if (loading || !worksComplete || !sameFilter(entry.filter, filter)) return false;
  return !works.some((work) => work.folderId === entry.workId);
}

/** NAV-CR-1: staleness is decided only from a complete, enumerable listing.
 *  发行商(影库收录为 studios) and 导演 have no enumerable page of their own, so
 *  they can never be proven absent. */
export function staleEntityEntry(entry: LibraryNavEntry, entities: readonly LibraryEntity[], entitiesLoaded: boolean, entitiesComplete: boolean, segment: LibrarySegment): boolean {
  if (entry.kind !== "entity" || !entry.entityRef) return false;
  const { kind, entityId } = entry.entityRef;
  if (kind === "label" || kind === "director") return false;
  const segmentKind = entitySegment(kind);
  if (!segmentKind || segmentKind !== segment) return false;
  if (!entitiesLoaded || !entitiesComplete) return false;
  return !entities.some((item) => item.entityId === entityId && item.kind === kind);
}

/** NAV-CR-7: value equality for reconciling an entry ref with the loaded list. */
export function sameEntity(left: LibraryEntity, right: LibraryEntity): boolean {
  return left.entityId === right.entityId
    && left.kind === right.kind
    && left.name === right.name
    && left.count === right.count
    && left.avatarEntryId === right.avatarEntryId
    && (left.photoAt ?? null) === (right.photoAt ?? null)
    && left.recentFolderIds.join("\u0000") === right.recentFolderIds.join("\u0000");
}

export function lastIndex(stack: readonly LibraryNavEntry[], predicate: (entry: LibraryNavEntry) => boolean, before = stack.length): number {
  for (let index = Math.min(before, stack.length) - 1; index >= 0; index -= 1) {
    const entry = stack[index];
    if (entry && predicate(entry)) return index;
  }
  return -1;
}

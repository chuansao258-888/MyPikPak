import { useCallback, useEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from "react";
import type { LibraryEntity, LibraryEntityKind, LibraryEntityRef, LibraryFacetFilter, LibrarySort, LibraryWork } from "../../../../domain/library";
import { entitySegment } from "../../../../domain/library";
import type { LibrarySegment } from "../useLibraryPrefs";
import type { LibraryNavEntry, LibraryNavKind, LibraryScrollAnchor } from "./stack";
import {
  EMPTY_LIBRARY_FILTER,
  applyFacetToTop,
  entityEntry,
  lastIndex,
  pushEntry,
  replaceTop,
  rootEntry,
  sameEntity,
  staleEntityEntry,
  staleWorkEntry,
  workEntryFor,
} from "./stack";
import { libraryTrail, type LibraryTrailCrumb, type LibraryTrailTarget } from "./trail";
import { zhCN } from "../../../../locales/zh-CN";
import { usePageEscapeFallback } from "../../../../components/useBlankClickClear";

const PANEL_SELECTOR = ".mp-library-panel";
const COLLECTIONS_SELECTOR = ".mp-library-collections:not([inert]) .mp-collections-content";
const OPEN_LAYER_SELECTOR = '[role="menu"], [role="dialog"], .mp-scrape-panel';

interface Options {
  /** R1: Alt+← / Esc only fire while the 影库 page is the active one. */
  active: boolean;
  segment: LibrarySegment;
  setSegment: (segment: LibrarySegment) => void;
  sort: LibrarySort;
  setSort: (sort: LibrarySort) => void;
  filter: LibraryFacetFilter;
  setFilter: Dispatch<SetStateAction<LibraryFacetFilter>>;
  entityQuery: string;
  setEntityQuery: Dispatch<SetStateAction<string>>;
  setSelectedIds: Dispatch<SetStateAction<string[]>>;
  works: LibraryWork[];
  loading: boolean;
  /** NAV-CR-1: no next page and every row present. */
  worksComplete: boolean;
  knownEntities: LibraryEntity[];
  entitiesLoaded: boolean;
  /** NAV-CR-1: no next page and every row present. */
  entitiesComplete: boolean;
  scrapeOpen: boolean;
  cancelScrape: () => void;
  segmentLabel: (segment: LibrarySegment) => string;
  workLabel: (folderId: string) => string;
}

/** LUR2-8/R1/R3/R13: the in-memory 影库 navigation stack. Every entry (double
 *  click, metadata link, crumb) pushes; 返回 pops and restores that entry's
 *  filter, sort, search and scroll anchor. The browser history is not used. */
export function useWorkRoute(options: Options) {
  const [stack, setStack] = useState<LibraryNavEntry[]>(() => [rootEntry(options.segment, options.sort)]);
  const stackRef = useRef(stack);
  stackRef.current = stack;
  const [notice, setNotice] = useState("");

  const focusTitle = useCallback((kind: LibraryNavKind = "wall") => {
    const selector = kind === "work" ? ".mp-work-heading h1"
      : kind === "entity" ? ".mp-lib-entity-header h1"
      : PANEL_SELECTOR;
    const focusAtRoute = document.activeElement;
    requestAnimationFrame(() => {
      // Focus moved before this frame (e.g. the work menu opened): leave it there (same rule as e95ec2d5).
      const now = document.activeElement;
      if (now !== focusAtRoute && now && now !== document.body) return;
      // UI-82: a wall takes the focus on its scroller, so that the scroll keys move it. 片单 has one of its own.
      const node = (selector === PANEL_SELECTOR ? document.querySelector<HTMLElement>(COLLECTIONS_SELECTOR) : null) ?? document.querySelector<HTMLElement>(selector);
      if (node) { node.tabIndex = -1; node.focus({ preventScroll: true }); }
    });
  }, []);

  const commit = useCallback((next: LibraryNavEntry[]) => {
    stackRef.current = next;
    setStack(next);
    return next;
  }, []);

  const applyEntry = useCallback((entry: LibraryNavEntry) => {
    options.setSegment(entry.segment);
    options.setFilter(entry.filter);
    options.setSort(entry.sort);
    options.setEntityQuery(entry.entityQuery);
    options.setSelectedIds([]);
  }, [options.setEntityQuery, options.setFilter, options.setSegment, options.setSelectedIds, options.setSort]);

  /** R4: capture the clicked card's row + pixel offset, not a raw scrollTop. */
  const captureAnchor = useCallback((folderId: string): LibraryScrollAnchor | null => {
    const panel = document.querySelector<HTMLElement>(PANEL_SELECTOR);
    const card = panel?.querySelector<HTMLElement>(`.mp-work-poster-wall .mp-work-poster-card[data-work-id="${CSS.escape(folderId)}"]`)
      ?? panel?.querySelector<HTMLElement>(`.mp-work-poster-card[data-work-id="${CSS.escape(folderId)}"]`)
      ?? null;
    if (!panel || !card) return null;
    return {
      folderId,
      offsetPx: card.getBoundingClientRect().top - panel.getBoundingClientRect().top,
    };
  }, []);

  const openWork = useCallback((id: string) => {
    const anchor = captureAnchor(id);
    const top = stackRef.current.at(-1);
    if (!top || top.kind === "work") return;
    const anchored = { ...top, scrollAnchor: anchor ?? top.scrollAnchor };
    commit(pushEntry([...stackRef.current.slice(0, -1), anchored], workEntryFor(anchored, id)));
    options.setSelectedIds([]);
    setNotice("");
    focusTitle("work");
  }, [captureAnchor, commit, focusTitle, options.setSelectedIds]);

  const openEntity = useCallback((entity: LibraryEntity) => {
    const top = stackRef.current.at(-1);
    if (!top) return;
    const segmentKind = entitySegment(entity.kind);
    const segment = segmentKind ?? top.segment;
    const entry = entityEntry(entity, segment, top.sort);
    options.setSegment(segment);
    options.setFilter(entry.filter);
    options.setEntityQuery("");
    options.setSelectedIds([]);
    commit(pushEntry(stackRef.current, entry));
    setNotice("");
    focusTitle("entity");
  }, [commit, focusTitle, options.setEntityQuery, options.setFilter, options.setSelectedIds, options.setSegment]);

  const openEntityRef = useCallback((kind: LibraryEntityKind, ref: LibraryEntityRef) => {
    const known = options.knownEntities.find((item) => item.entityId === ref.entityId && item.kind === kind);
    openEntity(known ?? {
      entityId: ref.entityId,
      kind,
      name: ref.name,
      count: 0,
      avatarEntryId: ref.avatarEntryId,
      photoAt: ref.photoAt ?? null,
      recentFolderIds: [],
    });
  }, [openEntity, options.knownEntities]);

  const openTag = useCallback((tag: { entityId: number; name: string; avatarEntryId?: string | null }) => {
    openEntityRef("tag", { entityId: tag.entityId, name: tag.name, avatarEntryId: tag.avatarEntryId ?? null });
  }, [openEntityRef]);

  const isStale = useCallback((entry: LibraryNavEntry) =>
    staleWorkEntry(entry, options.works, options.loading, options.worksComplete, options.filter)
    || staleEntityEntry(entry, options.knownEntities, options.entitiesLoaded, options.entitiesComplete, options.segment),
  [options.entitiesComplete, options.entitiesLoaded, options.filter, options.knownEntities, options.loading, options.segment, options.works, options.worksComplete]);

  const goBack = useCallback(() => {
    const current = stackRef.current;
    if (current.length <= 1) return;
    let index = current.length - 1;
    let skipped = 0;
    while (index > 0 && isStale(current[index - 1]!)) {
      index -= 1;
      skipped += 1;
    }
    const next = current.slice(0, index);
    const target = next.at(-1);
    if (!target) return;
    commit(next);
    applyEntry(target);
    setNotice(skipped > 0 ? zhCN.library.ui.staleEntrySkipped : "");
    // LUB-CR-1: a wall/entity return restores its card in place; PosterWall owns
    // that focus (looked up by data-work-id after the remount), so the hook must
    // not pull focus to the page heading.
    if (!target.scrollAnchor?.folderId) focusTitle(target.kind);
  }, [applyEntry, commit, focusTitle, isStale]);

  const truncateTo = useCallback((index: number) => {
    const current = stackRef.current;
    const target = current[index];
    if (!target || index >= current.length - 1) return;
    commit(current.slice(0, index + 1));
    applyEntry(target);
    setNotice("");
    if (!target.scrollAnchor?.folderId) focusTitle(target.kind);
  }, [applyEntry, commit, focusTitle]);

  const changeSegment = useCallback((segment: LibrarySegment) => {
    if (options.scrapeOpen) options.cancelScrape();
    options.setSegment(segment);
    options.setFilter(EMPTY_LIBRARY_FILTER);
    options.setEntityQuery("");
    options.setSelectedIds([]);
    commit([rootEntry(segment, options.sort)]);
    setNotice("");
    focusTitle("wall");
  }, [commit, focusTitle, options.cancelScrape, options.scrapeOpen, options.setEntityQuery, options.setFilter, options.setSelectedIds, options.setSegment, options.sort]);

  /** R8/R13: a facet change replaces the top entry (entity kept while it stays in the filter). */
  const setFacetFilter = useCallback((next: LibraryFacetFilter) => {
    options.setFilter(next);
    options.setSelectedIds([]);
    setNotice("");
    const current = stackRef.current;
    const top = current.at(-1);
    if (!top) return;
    const { entry, demoted } = applyFacetToTop(top, next);
    if (demoted) {
      options.setSegment("works");
      options.setEntityQuery("");
    }
    commit(replaceTop(current, entry));
  }, [commit, options.setEntityQuery, options.setFilter, options.setSelectedIds, options.setSegment]);

  const changeSort = useCallback((sort: LibrarySort) => {
    // V12: like a new filter, a new order replaces the rows; a selection would go and come back with them.
    if (sort !== options.sort) options.setSelectedIds([]);
    options.setSort(sort);
    setNotice("");
    const current = stackRef.current;
    const top = current.at(-1);
    if (!top) return;
    // F3: a new order starts at the top; the work opened last is not a place to go back to.
    commit(replaceTop(current, { ...top, sort, scrollAnchor: null }));
  }, [commit, options.setSelectedIds, options.setSort, options.sort]);

  const changeEntityQuery = useCallback((entityQuery: string) => {
    options.setEntityQuery(entityQuery);
    setNotice("");
    const current = stackRef.current;
    const top = current.at(-1);
    if (!top) return;
    commit(replaceTop(current, { ...top, entityQuery }));
  }, [commit, options.setEntityQuery]);

  const onTrail = useCallback((target: LibraryTrailTarget) => {
    if (target.kind === "truncate") {
      truncateTo(target.index);
      return;
    }
    if (target.kind === "segment") {
      changeSegment(target.segment);
      return;
    }
    if (target.kind === "entity") {
      openEntity(target.entity);
      return;
    }
    const wall = lastIndex(stackRef.current, (entry) => entry.kind === "wall");
    if (wall >= 0) truncateTo(wall);
    else changeSegment("works");
  }, [changeSegment, openEntity, truncateTo]);

  const handleBackShortcut = (event: KeyboardEvent) => {
    if (stackRef.current.length <= 1) return;
    const target = event.target;
    if (target instanceof HTMLElement && target.closest('input, textarea, select, [contenteditable="true"], [role="menu"], [role="dialog"]')) return;
    if (document.querySelector(OPEN_LAYER_SELECTOR)) return;
    event.preventDefault();
    goBack();
  };
  usePageEscapeFallback(handleBackShortcut, options.active);

  // NAV-CR-7: an entity opened from metadata arrives as a bare ref; once the
  // segment listing knows it, the entry takes the loaded name/count/avatar.
  useEffect(() => {
    const current = stackRef.current;
    const top = current.at(-1);
    const ref = top?.kind === "entity" ? top.entityRef : null;
    if (!top || !ref) return;
    const known = options.knownEntities.find((item) => item.entityId === ref.entityId && item.kind === ref.kind);
    if (!known || sameEntity(known, ref)) return;
    commit([...current.slice(0, -1), { ...top, entityRef: known }]);
  }, [commit, options.knownEntities]);

  const top = stack.at(-1) ?? rootEntry("works", options.sort);
  const selectedWork = top.kind === "work" ? top.workId : null;
  const entity = top.kind === "entity" ? top.entityRef : null;
  // NAV-CR-7: an unknown entity has no count yet; the header omits the row
  // rather than claiming 0 部作品.
  const entityCount = useMemo(() => {
    if (!entity) return null;
    const known = options.knownEntities.find((item) => item.entityId === entity.entityId && item.kind === entity.kind);
    return known ? known.count : null;
  }, [entity, options.knownEntities]);
  const labels = useMemo(() => ({
    segment: options.segmentLabel,
    director: zhCN.library.metadata.facts.director,
    work: options.workLabel,
    root: zhCN.library.title,
  }), [options.segmentLabel, options.workLabel]);
  const trail = useMemo(() => libraryTrail(stack, labels), [stack, labels]);

  return {
    stack,
    selectedWork,
    entity,
    entityCount,
    trail: trail as LibraryTrailCrumb[],
    restoreAnchor: top.scrollAnchor,
    notice,
    openWork,
    openEntity,
    openEntityRef,
    openTag,
    goBack,
    /** Alt+← and Backspace come from the page panel (KBD-4); Esc and the mouse thumb stay here. */
    canGoBack: stack.length > 1,
    changeSegment,
    setFacetFilter,
    changeSort,
    changeEntityQuery,
    onTrail,
    truncateTo,
    focusTitle,
  };
}

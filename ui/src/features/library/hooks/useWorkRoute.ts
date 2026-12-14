import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";
import type { LibraryEntity, LibraryEntityKind, LibraryEntityRef, LibraryFacetFilter, LibrarySort, LibraryWork } from "../../../domain/library";
import { applyEntityToFilter, backTarget, removeEntityFromFilter } from "../../../domain/library";
import type { LibrarySegment } from "./useLibraryPrefs";

const EMPTY_FILTER: LibraryFacetFilter = { actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null, subtitle: null };
interface Options {
  filter: LibraryFacetFilter;
  setFilter: Dispatch<SetStateAction<LibraryFacetFilter>>;
  setSelectedIds: Dispatch<SetStateAction<string[]>>;
  setEntityQuery: Dispatch<SetStateAction<string>>;
  setSegment: (segment: LibrarySegment) => void;
  setSort: (sort: LibrarySort) => void;
  works: LibraryWork[];
  loading: boolean;
  knownEntities: LibraryEntity[];
  scrapeOpen: boolean;
  cancelScrape: () => void;
}

/** LIB-B17 route state and transitions for the wall, entity detail, and work detail. */
export function useWorkRoute(options: Options) {
  const [selectedWork, setSelectedWork] = useState<string | null>(null);
  const [entity, setEntity] = useState<LibraryEntity | null>(null);
  const wallScroll = useRef({ top: 0, card: null as HTMLElement | null });
  const focusTitle = useCallback(() => {
    requestAnimationFrame(() => {
      const node = document.querySelector<HTMLElement>(".mp-page-title, .mp-lib-entity-header h1, .mp-work-heading h1");
      if (node) { node.tabIndex = -1; node.focus({ preventScroll: true }); }
    });
  }, []);
  const openWork = useCallback((id: string) => {
    wallScroll.current.top = document.querySelector<HTMLElement>(".mp-library-panel")?.scrollTop ?? 0;
    wallScroll.current.card = document.querySelector<HTMLElement>(`.mp-work-poster-card[data-work-id="${CSS.escape(id)}"]`);
    options.setSelectedIds([]);
    setSelectedWork(id);
  }, [options.setSelectedIds]);
  const closeWork = useCallback(() => {
    setSelectedWork(null);
    requestAnimationFrame(() => {
      const panel = document.querySelector<HTMLElement>(".mp-library-panel");
      if (panel) panel.scrollTop = wallScroll.current.top;
      wallScroll.current.card?.focus({ preventScroll: true });
    });
  }, []);
  const exitEntity = useCallback(() => {
    if (!entity) return;
    options.setFilter(removeEntityFromFilter(options.filter, entity.kind));
    setEntity(null);
    options.setSelectedIds([]);
    focusTitle();
  }, [entity, focusTitle, options.filter, options.setFilter, options.setSelectedIds]);
  const goBack = useCallback(() => {
    const target = backTarget({ work: selectedWork, entity });
    if (target === "work") closeWork();
    else if (target === "entity") exitEntity();
  }, [closeWork, entity, exitEntity, selectedWork]);
  const openEntity = useCallback((value: LibraryEntity) => {
    options.setSelectedIds([]);
    setSelectedWork(null);
    options.setEntityQuery("");
    options.setSegment(value.kind === "actor" ? "actors" : value.kind === "series" ? "series" : value.kind === "studio" || value.kind === "label" ? "studios" : "tags");
    setEntity(value);
    options.setFilter(applyEntityToFilter(EMPTY_FILTER, value.kind, value.entityId));
    focusTitle();
  }, [focusTitle, options.setEntityQuery, options.setFilter, options.setSelectedIds, options.setSegment]);
  const openEntityRef = useCallback((kind: LibraryEntityKind, ref: LibraryEntityRef) => {
    const found = options.knownEntities.find((item) => item.entityId === ref.entityId);
    openEntity(found ?? { entityId: ref.entityId, kind, name: ref.name, count: 0, avatarEntryId: ref.avatarEntryId, recentFolderIds: [] });
  }, [openEntity, options.knownEntities]);
  const openTag = useCallback((tag: { entityId: number; name: string }) => {
    setSelectedWork(null); options.setSelectedIds([]); setEntity(null); options.setSegment("works");
    options.setFilter(applyEntityToFilter(EMPTY_FILTER, "tag", tag.entityId)); focusTitle();
  }, [focusTitle, options.setFilter, options.setSelectedIds, options.setSegment]);
  const openFilteredWorks = useCallback((sort: LibrarySort) => {
    setSelectedWork(null); options.setSelectedIds([]); setEntity(null); options.setSegment("works"); options.setSort(sort); options.setFilter(EMPTY_FILTER); focusTitle();
  }, [focusTitle, options.setFilter, options.setSelectedIds, options.setSegment, options.setSort]);
  const changeSegment = useCallback((segment: LibrarySegment) => {
    if (options.scrapeOpen) options.cancelScrape();
    options.setSegment(segment); setSelectedWork(null); options.setSelectedIds([]); setEntity(null); options.setEntityQuery(""); options.setFilter(EMPTY_FILTER); focusTitle();
  }, [focusTitle, options.cancelScrape, options.scrapeOpen, options.setEntityQuery, options.setFilter, options.setSelectedIds, options.setSegment]);
  useEffect(() => {
    if (selectedWork && !options.works.some((work) => work.folderId === selectedWork) && !options.loading) setSelectedWork(null);
  }, [options.loading, options.works, selectedWork]);
  useEffect(() => {
    if (!selectedWork && !entity) return;
    const onKeyDown = (event: KeyboardEvent) => { if (event.altKey && event.key === "ArrowLeft") { event.preventDefault(); goBack(); } };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("popstate", goBack);
    return () => { window.removeEventListener("keydown", onKeyDown); window.removeEventListener("popstate", goBack); };
  }, [entity, goBack, selectedWork]);
  return { selectedWork, setSelectedWork, entity, setEntity, openWork, closeWork, exitEntity, goBack, openEntity, openEntityRef, openTag, openFilteredWorks, changeSegment, focusTitle };
}

import { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from "react";
import { Icon, InlineNotice, KeepAliveActiveContext, StickyPageHeader, useCompactViewport } from "../../components";
import { ScrapeJobContext, useScrapeJobActions, useScrapeJobState } from "./scrapeJob";
import { WithScrapeJob } from "./components/WithScrapeJob";
import { ScrapePanel } from "./components/ScrapePanel";
import { ScrapeOptionsDialog, type ScrapeOptionsChoice } from "./components/ScrapeOptionsDialog";
import { LibraryImportAction } from "./components/LibraryImportAction";
import type { DriveEntry } from "../../domain/drive";
import type { PlaybackOrder } from "../../domain/playback";
import { useThumbnails, type ThumbnailPort } from "../../components/useThumbnails";
import { PosterWall } from "../../components/works/PosterWall";
import { useWorkSummaries } from "../../components/works/useWorkSummaries";
import type { ImportBrowserOptions } from "../../components/import/useImportBrowser";
import type {
  LibraryEntity,
  LibraryEntitySort,
  LibraryFacetFilter,
  LibraryFacetValue,
  LibraryImportSnapshot,
  LibraryImportState,
  LibraryPort,
  LibraryWork,
} from "../../domain/library";
import { libraryWorkEntry, libraryWorkLabel } from "./domain/workLabel";
import type { CollectionWorksPort, WorkSummary } from "../../domain/collectionWorks";
import { zhCN } from "../../locales/zh-CN";
import { useLibraryPrefs, type LibrarySegment } from "./hooks/useLibraryPrefs";
import { useLibraryWorks } from "./hooks/useLibraryWorks";
import { useWallRows } from "./hooks/useWallRows";
import { useFacets } from "./hooks/useFacets";
import { useEntities } from "./hooks/useEntities";
import { buildCardDetails } from "./domain/cardDetails";
import { libraryImportTotals } from "./state/importTotals";
import { useLibraryRoots } from "./hooks/useLibraryRoots";
import { useLibraryChanged } from "./hooks/useLibraryChanged";
import { EMPTY_LIBRARY_FILTER, useWorkRoute } from "./hooks/useWorkRoute";
import { LibraryImportStatus } from "./components/LibraryImportStatus";
import { LibraryHeader } from "./components/LibraryHeader";
import { FacetBar } from "./components/FacetBar";
import { shelfSections } from "./components/Shelf";
import { LibraryWorkRoute } from "./components/LibraryWorkRoute";
import { LibraryEmpty } from "./components/LibraryEmpty";
import { EntitySegment } from "./components/EntitySegment";
import { EntityHeader } from "./components/EntityHeader";
import { LibraryTrail } from "./components/LibraryTrail";
import { MetadataSection } from "./components/MetadataSection";
import { SubtitleBadge, isSubtitleFile } from "./components/SubtitleBadge";
import type { BatchTagWork } from "./components/TagDialogs";
import { LibraryWall } from "./components/LibraryWall";
import { LibraryWorksRoot } from "./components/LibraryWorksRoot";
import { LibraryDialogs, type LibraryDialogsHandle } from "./components/LibraryDialogs";
import { LibraryMenus } from "./components/LibraryMenus";
import { useLibraryTabScroll } from "./hooks/useLibraryTabScroll";
import { useLibraryPageMenu } from "./hooks/useLibraryPageMenu";
import { useLibrarySelection } from "./hooks/useLibrarySelection";
import { useLibraryCounts } from "./hooks/useLibraryCounts";
import { NO_OPENED_ROWS } from "./hooks/useOpenedRows";
import { useOpenedWork } from "./hooks/useOpenedWork";
import { useLibraryThumbTargets } from "./hooks/useLibraryThumbTargets";
import { useActorPhotoRun } from "./hooks/useActorPhotoRun";
import { useActorPhotos, type ActorPhotoTarget } from "./hooks/useActorPhotos";
import { withSessionPhotos } from "./domain/actorPhoto";
import { useSessionPhotos } from "./hooks/useSessionPhotos";
import { useLibraryRootActions } from "./hooks/useLibraryRootActions";
import { useOrganize } from "./organize/useOrganize";
import { OrganizeFlow } from "./organize/OrganizeFlow";
import { OrganizeProgress } from "./organize/OrganizeProgress";
import { OrganizeResultNotice } from "./organize/OrganizeResultNotice";
import { OrganizeRunPanel } from "./organize/OrganizeRunPanel";
import "./library.css";
import "./library-entities.css";

interface Props {
  libraryPort: LibraryPort;
  worksPort?: CollectionWorksPort;
  drivePort: Pick<ImportBrowserOptions, "listDirectory"> & ThumbnailPort & {
    subscribeChanges?(input: { expectedSessionId: string }, onEvent: (event: { parents: (string | null)[] }) => void): () => void;
  };
  sessionId: string;
  accountKey: string;
  onOpenMedia?: (entry: { id: string; name: string; category: string }, autoResume?: boolean, order?: PlaybackOrder) => void;
  resolveFolder?: (id: string) => Promise<{ name: string; path: string }>;
  /** R2: 片单 keeps its own trail; the callback adds the leading 影库 crumb. */
  collectionsContent: (active: boolean, onLibraryRoot: () => void) => ReactNode;
  onPublishFeedback: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void;
  importFolders: (folderIds: string[]) => Promise<void>;
  importStatus: LibraryImportSnapshot;
  onImportStateChange: (state: LibraryImportState) => void;
  /** R-LIB6: portal targets and the 影库-is-active flag for the import control. */
  toolbarActionsHost?: HTMLDivElement | null;
  compactToolbar?: HTMLDivElement | null;
  active?: boolean;
  /** R-LIB2: the work page reuses the collection callbacks (reveal / download / add). */
  onRevealWorkFolder?: (folderId: string) => void;
  onRevealEntry?: (entry: DriveEntry) => void;
  onDownloadWork?: (entries: DriveEntry[]) => void;
  onAddWorkToCollection?: (folderId: string) => void;
}


const NO_ACTORS: LibraryEntity[] = [];
const UNKNOWN_COUNTS = { all: null, unscraped: null, failed: null, subtitled: null };

const SEGMENT_LABEL: Record<LibrarySegment, string> = {
  works: zhCN.library.segments.works,
  actors: zhCN.library.segments.actors,
  series: zhCN.library.segments.series,
  studios: zhCN.library.segments.studios,
  tags: zhCN.library.segments.tags,
  collections: zhCN.library.segments.collections,
};

export function LibraryPage(props: Props) {
  return <LibrarySession key={props.sessionId} {...props} />;
}

function LibrarySession({
  libraryPort,
  worksPort,
  drivePort,
  sessionId,
  accountKey,
  onOpenMedia,
  resolveFolder,
  collectionsContent,
  onPublishFeedback,
  importFolders,
  importStatus: importSnapshot,
  onImportStateChange,
  toolbarActionsHost = null,
  compactToolbar = null,
  active = true,
  onRevealWorkFolder,
  onRevealEntry,
  onDownloadWork,
  onAddWorkToCollection,
}: Props) {
  const prefs = useLibraryPrefs(accountKey);
  const isCompactViewport = useCompactViewport();
  const compact = isCompactViewport && Boolean(compactToolbar);
  const [filter, setFilter] = useState<LibraryFacetFilter>(EMPTY_LIBRARY_FILTER);
  const [menuAnchor, setMenuAnchor] = useState<HTMLButtonElement | null>(null);
  const [pageError, setPageError] = useState("");
  const { roots, setRoots, reload: reloadRoots } = useLibraryRoots(libraryPort, sessionId, accountKey, setPageError);
  const [entitySort, setEntitySort] = useState<LibraryEntitySort>("count");
  const [entityQuery, setEntityQuery] = useState("");
  const [facetSearch, setFacetSearch] = useState<{ kind: string | null; query: string }>({ kind: null, query: "" });
  const onPickerSearch = useCallback((kind: string | null, query: string) => setFacetSearch({ kind, query }), []);
  const [progressOpen, setProgressOpen] = useState(false);
  const dialogsRef = useRef<LibraryDialogsHandle>(null);
  const mountSyncRequested = useRef(false);
  /** H0-L22: the discovery notice only fires when its numbers actually change. */
  const discoveredSignature = useRef<string | null>(null);

  const activeFilter = useMemo(() => filter, [filter]);
  const model = useLibraryWorks(libraryPort, sessionId, accountKey, activeFilter, prefs.sort);
  // V10: its lists name works of any filter, also while the rows of a new one are read.
  const { bindLibrary } = useContext(ScrapeJobContext);
  const job = useScrapeJobActions();
  // D1: one selector for each value, so that an event of a look-up or a write does not render the wall.
  const jobOpen = useScrapeJobState((state) => state.open);
  const jobBusy = useScrapeJobState((state) => state.busy || !state.ready);
  const jobError = useScrapeJobState((state) => state.error);
  const jobWithSubtitles = useScrapeJobState((state) => state.withSubtitles);
  const jobAutoWrite = useScrapeJobState((state) => state.autoWrite);
  const unfinishedWrites = useScrapeJobState((state) => state.unfinished.length);
  /** LC-146 R1: pending batch scrape request awaiting options confirmation. */
  const unscrapedCountRef = useRef(0);
  const [pendingScrape, setPendingScrape] = useState<{ works?: LibraryWork[]; count: number } | null>(null);
  /** SCT-7: the page 刮削 shows the works; 影库 only says that the look-up began. */
  const lookUpMany = (works?: LibraryWork[]) => {
    setPendingScrape({ works, count: works ? works.length : unscrapedCountRef.current });
  };
  const confirmScrapeOptions = (choice: ScrapeOptionsChoice) => {
    const request = pendingScrape;
    setPendingScrape(null);
    if (!request) return;
    job.setWithSubtitles(choice.withSubtitles);
    job.setAutoWrite(choice.auto);
    void job.startPreview(request.works, choice);
    onPublishFeedback(
      request.works ? zhCN.library.scrape.lookupStarted(request.works.length) : zhCN.library.scrape.lookupAllStarted,
      "check",
      { label: zhCN.library.scrape.view, onClick: () => void job.openResults() },
    );
  };
  const organize = useOrganize(libraryPort, sessionId, { listDirectory: drivePort.listDirectory, resolveFolder });
  const onProgressOpenChange = useCallback((next: boolean) => {
    setProgressOpen(next);
    organize.setPopoverOpen(next);
  }, [organize.setPopoverOpen]);
  const { facets, reload: reloadFacets } = useFacets(libraryPort, sessionId, activeFilter, facetSearch);
  const actorModel = useEntities(libraryPort, sessionId, "actor", entitySort, prefs.segment === "actors");
  const sessionPhotos = useSessionPhotos();
  const actorItems = useMemo(() => withSessionPhotos(actorModel.items, sessionPhotos.photos), [actorModel.items, sessionPhotos.photos]);
  const actors = { ...actorModel, items: actorItems };
  const [visibleActors, setVisibleActors] = useState<LibraryEntity[]>([]);
  const actorPhotoRun = useActorPhotoRun({
    port: libraryPort,
    sessionId,
    missingPhotos: actors.missingPhotos,
    onChanged: sessionPhotos.add,
    onMissingChange: actors.setMissingPhotos,
    inView: active && prefs.segment === "actors",
    onPublishFeedback,
  });
  const series = useEntities(libraryPort, sessionId, "series", entitySort, prefs.segment === "series");
  const studios = useEntities(libraryPort, sessionId, "studio", entitySort, prefs.segment === "studios");
  const tags = useEntities(libraryPort, sessionId, "tag", entitySort, prefs.segment === "tags");
  const segmentModel = prefs.segment === "actors" ? actors
    : prefs.segment === "series" ? series
    : prefs.segment === "studios" ? studios
    : tags;
  useEffect(() => { segmentModel.setQuery(entityQuery); }, [entityQuery, segmentModel.setQuery]);
  const selection = useLibrarySelection({ works: model.works, jobOpen });
  /** V1: the rows of works that were opened; the list may have lost them since. */
  const [openedRows, setOpenedRows] = useState(NO_OPENED_ROWS);
  const route = useWorkRoute({
    active,
    segment: prefs.segment, setSegment: prefs.setSegment,
    sort: prefs.sort, setSort: prefs.setSort,
    filter, setFilter, entityQuery, setEntityQuery, setSelectedIds: selection.setSelectedIds,
    works: model.works, loading: model.loading,
    worksComplete: model.loaded && model.nextCursor === null && model.works.length >= model.total,
    knownEntities: [...actors.items, ...series.items, ...studios.items, ...tags.items],
    entitiesLoaded: segmentModel.loaded && !segmentModel.loading,
    entitiesComplete: segmentModel.nextCursor === null && segmentModel.items.length >= segmentModel.total,
    scrapeOpen: jobOpen, cancelScrape: job.closePanel,
    segmentLabel: (value) => SEGMENT_LABEL[value],
    workLabel: (folderId) => {
      const work = model.knownWorks.find((item) => item.folderId === folderId);
      return libraryWorkLabel(work ?? openedRows.get(folderId));
    },
  });
  const { selectedWork, entityCount, trail, notice, openWork, goBack, openEntity, openEntityRef, openTag, changeSegment, setFacetFilter, changeSort, changeEntityQuery, onTrail, restoreAnchor } = route;
  const entity = useMemo(() => route.entity && withSessionPhotos([route.entity], sessionPhotos.photos)[0]!, [route.entity, sessionPhotos.photos]);
  const entityKey = entity ? `${entity.kind}:${entity.entityId}` : null;
  const wallOpen = !selectedWork && (entity !== null || prefs.segment === "works");
  const wallRows = useWallRows(model, wallOpen, filter.query !== model.rowsFilter.query);
  const tabScroll = useLibraryTabScroll({
    accountKey,
    segment: prefs.segment,
    selectedWork,
    entityKey,
    rowsHeld: wallOpen && !model.loaded && model.works.length === 0,
    anchored: restoreAnchor !== null,
    changeSegment,
    openWork,
    openEntity,
    openEntityRef,
    openTag,
    // V11: after a failed page the line with 重试 is the way on.
    loadMore: () => segmentModel.appendError ? undefined : segmentModel.loadNext(),
  });

  const tagOptions: LibraryFacetValue[] = useMemo(
    () => tags.items.map((tag) => ({ entityId: tag.entityId, name: tag.name, count: tag.count, avatarEntryId: tag.avatarEntryId })),
    [tags.items],
  );

  const refreshTagSurfaces = useCallback(() => {
    void tags.reload();
    reloadFacets();
  }, [reloadFacets, tags.reload]);

  const selectedWorks: BatchTagWork[] = useMemo(
    () => model.works
      .filter((work) => selection.selectedIds.includes(work.folderId))
      .map((work) => ({ folderId: work.folderId, name: libraryWorkEntry(work).name })),
    [model.works, selection.selectedIds],
  );

  const scrapeGroups = [[{
    id: "scrape",
    label: zhCN.library.scrape.start,
    icon: <Icon name="sparkle" />,
    onSelect: () => {
      selection.closeContext();
      selection.setSelectedIds([]);
      if (selection.selected.length === 1) void job.startPreview(selection.selected);
      else lookUpMany(selection.selected);
    },
    disabled: jobBusy,
  }]];
  const actionGroups = [
    scrapeGroups[0]!,
    [{
      id: "edit-tags",
      label: zhCN.library.entities.editTags,
      icon: <Icon name="pencil" />,
      onSelect: () => {
        const anchor = selection.context?.anchor ?? null;
        selection.closeContext();
        dialogsRef.current?.openBatchTag(anchor);
      },
      disabled: jobBusy,
    }],
    [{
      id: "find-subtitle",
      label: zhCN.library.scrape.findSubtitle,
      icon: <Icon name="captions" />,
      onSelect: () => {
        const folderIds = selection.selected.map((work) => work.folderId);
        selection.closeContext();
        selection.setSelectedIds([]);
        void job.findSubtitle(folderIds);
      },
      disabled: jobBusy,
    }],
  ];

  const reloadAll = useCallback(() => {
    void Promise.all([reloadRoots(), model.reload(), job.refreshOps(), actors.reload(true), series.reload(true), studios.reload(true), tags.reload(true), reloadFacets()]);
  }, [actors.reload, job.refreshOps, model.reload, reloadFacets, reloadRoots, series.reload, studios.reload, tags.reload]);
  const onLibraryChanged = useCallback((event: import("../../domain/library").LibraryChanged, imported: boolean) => {
    reloadAll();
    if (event.outcome === "ok" && imported) {
      void libraryImportTotals(libraryPort, sessionId, prefs.sort).then(({ works, unscraped }) => {
        const signature = `${works}:${unscraped}`;
        if (discoveredSignature.current === signature) return;
        discoveredSignature.current = signature;
        onPublishFeedback(zhCN.library.discoveredWorks(works, unscraped), "check");
      }).catch(() => undefined);
    }
  }, [libraryPort, onPublishFeedback, prefs.sort, reloadAll, sessionId]);
  const importStatus = useLibraryChanged(importSnapshot, onLibraryChanged);

  const { counts: stateCounts, countsKnown: stateCountsKnown, setCounts, refreshCounts } = useLibraryCounts({
    libraryPort,
    sessionId,
    activeFilter,
    revision: importStatus.revision,
  });
  unscrapedCountRef.current = stateCounts.unscraped;

  const opened = useOpenedWork({
    libraryPort,
    sessionId,
    selectedWork,
    job,
    worksPort,
    subscribeChanges: drivePort.subscribeChanges,
    works: model.knownWorks,
    reads: model.reads,
    setWorks: model.setWorks,
    openedRows,
    setOpenedRows,
    setPageError,
    refreshSummary: (folderId) => summaryModel.refreshAffected([folderId]),
  });
  useLayoutEffect(() => bindLibrary({
    reload: model.reload,
    works: model.knownWorks,
    refreshWork: opened.refreshFiles,
  }), [bindLibrary, model.knownWorks, model.reload, opened.refreshFiles]);

  const workMetadata = useMemo(
    () => opened.detail && { ...opened.detail, actors: withSessionPhotos(opened.detail.actors, sessionPhotos.photos) },
    [opened.detail, sessionPhotos.photos],
  );

  const visibleActorRows = useMemo(
    () => prefs.segment === "actors" && !entity && !selectedWork ? visibleActors : NO_ACTORS,
    [entity, prefs.segment, selectedWork, visibleActors],
  );
  const photoActors = useMemo(() => {
    const targets: ActorPhotoTarget[] = [];
    // U10: the grid under an actor page or a work keeps its addresses, so that 返回 shows the photos at once.
    if (prefs.segment === "actors") targets.push(...withSessionPhotos(visibleActors, sessionPhotos.photos));
    if (entity?.kind === "actor") targets.push(entity);
    if (workMetadata) for (const actor of workMetadata.actors) targets.push(actor);
    return targets;
  }, [entity, prefs.segment, sessionPhotos.photos, visibleActors, workMetadata]);
  const actorPhotos = useActorPhotos({ port: libraryPort, sessionId, actors: photoActors, shownIn: `${prefs.segment}:${entityKey}:${selectedWork}` });
  const entries = useMemo(() => wallRows.rows.map(libraryWorkEntry), [wallRows.rows]);
  // V12: what can be selected are the rows of the current filter, never the held ones.
  const wallOrder = useMemo(() => model.works.map((work) => work.folderId), [model.works]);
  const selectOnWall = useMemo(() => selection.selectFrom(wallOrder), [selection.selectFrom, wallOrder]);
  const summaryModel = useWorkSummaries(worksPort, sessionId, entries);
  const summaries = summaryModel.summaries as Record<string, WorkSummary>;
  const refreshSummaries = useRef(summaryModel.refreshAffected);
  refreshSummaries.current = summaryModel.refreshAffected;
  // LC-80: a folder that changed, by a write of the scraper or anywhere else, may have a new cover.
  useEffect(() => drivePort.subscribeChanges?.({ expectedSessionId: sessionId }, (event) => {
    refreshSummaries.current(event.parents.filter((id): id is string => id !== null));
  }), [drivePort, sessionId]);
  const subtitleNames = (opened.collectionDetail?.others ?? [])
    .filter((entry) => isSubtitleFile(entry.name))
    .map((entry) => entry.name);
  const subtitleCount = Math.max(opened.openedWork?.subtitleCount ?? 0, subtitleNames.length);
  const thumbs = useThumbnails({ sessionId, drivePort, upgrade: true });

  useEffect(() => {
    if (mountSyncRequested.current) return;
    mountSyncRequested.current = true;
    void libraryPort.syncNow({ expectedSessionId: sessionId }).catch(() => undefined);
  }, [libraryPort, sessionId]);

  const rootActions = useLibraryRootActions({
    libraryPort,
    sessionId,
    importFolders,
    resolveFolder,
    roots,
    setRoots,
    reloadRoots,
    works: model.works,
    setWorks: model.setWorks,
    reloadWorks: model.reload,
    removeWorkCounts: (removed) => {
      const { total } = model;
      model.setTotal(Math.max(0, total - removed.length));
      setCounts({
        all: Math.max(0, stateCounts.all - removed.length),
        unscraped: Math.max(0, stateCounts.unscraped - removed.filter((work) => work.state === "unscraped").length),
        failed: Math.max(0, stateCounts.failed - removed.filter((work) => work.state === "failed").length),
        subtitled: Math.max(0, stateCounts.subtitled - removed.filter((work) => work.hasSubtitle).length),
      });
      return () => {
        model.setTotal(total);
        setCounts(stateCounts);
      };
    },
    refreshCounts,
    reloadEntities: () => [actors.reload(), series.reload(), studios.reload(), tags.reload()],
    reloadFacets,
    setPageError,
  });

  useEffect(() => { if (!organize.progressVisible) setProgressOpen(false); }, [organize.progressVisible]);

  const segmentItems = segmentModel.items;
  const thumbTargets = useLibraryThumbTargets({
    segment: prefs.segment,
    segmentItems,
    visibleActors: visibleActorRows,
    photoUrls: actorPhotos.photoUrls,
    entries,
    summaries,
    entity,
    selectedWork,
    thumbnailUrls: thumbs.thumbnailUrls,
    workDetail: workMetadata,
    modelOnVisible: model.onVisible,
    summaryOnVisible: summaryModel.onVisible,
    summaryOnVisibleIds: summaryModel.onVisibleIds,
    onVisibleEntriesChange: thumbs.onVisibleEntriesChange,
  });

  // H0-L11: the header meta is the segment's own count; H0-L12: entity pages
  // leave it to the name row instead of printing the same number twice.
  const headerMeta = useMemo(() => {
    if (entity) return undefined;
    if (prefs.segment === "works") return roots.length > 0 && model.countsKnown ? zhCN.library.ui.worksCount(model.total) : undefined;
    if (!segmentModel.loaded) return undefined;
    if (prefs.segment === "actors") return zhCN.library.ui.segmentCounts.actors(actors.total);
    if (prefs.segment === "series") return zhCN.library.ui.segmentCounts.series(series.total);
    if (prefs.segment === "studios") return zhCN.library.ui.segmentCounts.studios(studios.total);
    if (prefs.segment === "tags") return zhCN.library.ui.segmentCounts.tags(tags.total);
    return undefined;
  }, [actors.total, entity, model.countsKnown, model.total, prefs.segment, roots.length, segmentModel.loaded, series.total, studios.total, tags.total]);

  // H0-L29: one memoised pass per data change instead of an O(n²) rebuild on
  // every render (thumbnail publishes re-render the page through the store).
  const cardDetails = useMemo(() => {
    const details = buildCardDetails(wallRows.rows, summaries);
    for (const work of wallRows.rows) {
      if (work.hasSubtitle) {
        details[work.folderId] = { ...details[work.folderId], subtitleBadge: <SubtitleBadge /> };
      }
    }
    return details;
  }, [wallRows.rows, summaries]);
  // LUR2-12: the shelves are only 继续观看 now; the old 最近加入 row repeated
  // the wall's own newest-first order and is gone.
  const shelves = shelfSections(wallRows.rows, summaries);
  const workCounts: Record<string, number> = {};
  for (const work of model.works) {
    workCounts[work.rootId] = (workCounts[work.rootId] ?? 0) + 1;
  }
  const openedWork = opened.openedWork;
  const openedFolder = openedWork ? libraryWorkEntry(openedWork) : null;

  const wall = <PosterWall
    labels={zhCN.shell.works.posterWall}
    entries={entries}
    summaries={summaries}
    thumbnailUrls={thumbs.thumbnailUrls}
    cardDetails={cardDetails}
    scrollSelector=".mp-library-panel"
    selectedIds={selection.selected.map((work) => work.folderId)}
    onVisible={thumbTargets.publishVisible}
    onOpen={(entry) => tabScroll.openWorkWithSave(entry.id)}
    onPlay={(entry) => tabScroll.openWorkWithSave(entry.id)}
    onSelect={selectOnWall}
    onSelectAll={() => selection.setSelectedIds(wallOrder)}
    onClearSelection={selection.clearSelection}
    onContext={selection.openCardContext}
    {...(restoreAnchor && !wallRows.held ? { restoreAnchor } : {})}
    loading={model.loading}
    onLoadMore={model.nextCursor ? () => void model.loadNext() : undefined}
  />;

  const { all, ...chipCounts } = stateCountsKnown ? stateCounts : UNKNOWN_COUNTS;
  const facetBar = <FacetBar
    filter={filter}
    facets={facets}
    onChange={(value) => { tabScroll.resetQueryScroll(); setFacetFilter(value); }}
    sort={prefs.sort}
    onSort={(value) => { if (value !== prefs.sort) tabScroll.resetQueryScroll(); changeSort(value); }}
    total={model.placeTotal ?? all}
    {...chipCounts}
    onPickerSearch={onPickerSearch}
  />;
  const worksRoot = <LibraryWorksRoot
    filter={wallRows.held ? model.rowsFilter : filter}
    shelves={shelves}
    summaries={summaries}
    thumbnailUrls={thumbs.thumbnailUrls}
    cardDetails={cardDetails}
    selectedWorks={selection.selected}
    onOpen={tabScroll.openWorkWithSave}
    selectFrom={selection.selectFrom}
    onContext={selection.openCardContext}
    selectionOpen={selection.selected.length > 0 && !jobOpen}
    actionGroups={actionGroups}
    wall={wall}
  />;

  // V2: 重试 also reads the numbers of the chips, which have most likely failed with the rows.
  const retryWorks = () => { void model.reload(); refreshCounts(); };
  // One wall for the works page and the entity pages, so that its posters stay mounted from one to the other.
  const wallPage = <>
    {entity && <EntityHeader entity={entity} count={model.placeTotal ?? entityCount} thumbnailUrls={thumbs.thumbnailUrls} photoUrls={actorPhotos.photoUrls}
      onPhotoError={actorPhotos.dropPhotoUrl} />}
    {entity && facetBar}
    <LibraryWall list={model} wallRows={wallRows} onRetry={retryWorks} query={filter.query} onClearQuery={() => setFacetFilter({ ...filter, query: "" })}>{worksRoot}</LibraryWall>
  </>;

  const entitySegment = <EntitySegment
    segment={prefs.segment === "series" || prefs.segment === "studios" || prefs.segment === "tags" ? prefs.segment : "actors"}
    items={segmentItems}
    total={segmentModel.total}
    query={entityQuery}
    sort={entitySort}
    onQuery={(value) => { tabScroll.resetQueryScroll(); changeEntityQuery(value); segmentModel.setQuery(value); }}
    onSort={(value) => { if (value !== entitySort) tabScroll.resetQueryScroll(); setEntitySort(value); }}
    loading={segmentModel.loading}
    loaded={segmentModel.loaded}
    error={segmentModel.error}
    onRetry={() => void segmentModel.reload()}
    appendError={segmentModel.appendError}
    onLoadMore={() => void segmentModel.loadNext()}
    thumbnailUrls={thumbs.thumbnailUrls}
    photoUrls={actorPhotos.photoUrls}
    onPhotoError={actorPhotos.dropPhotoUrl}
    missingPhotos={actors.missingPhotos}
    actorPhotoRun={actorPhotoRun}
    onVisibleActors={setVisibleActors}
    coverFor={thumbTargets.coverFor}
    onOpen={tabScroll.openEntityWithSave}
    onOpenTag={tabScroll.openTagWithSave}
    onRenameTag={(tag, anchor) => dialogsRef.current?.openRenameTag(tag, anchor)}
    onDeleteTag={(tag, anchor) => dialogsRef.current?.openDeleteTag(tag, anchor)}
  />;

  // LC-49: the landing is an empty state only after a successful works answer with no rows.
  const empty = roots.length === 0 && model.works.length === 0 && model.loaded && !model.error
    ? <div className="mp-library-landing"><LibraryEmpty onImport={() => rootActions.setDialogOpen(true)} /></div>
    : null;
  // H0-L04: the works filter row lives directly under the title row, above the
  // shelves, and both rows stay in place while the wall scrolls.
  const showFacet = empty === null && !selectedWork && !entity && prefs.segment === "works";

  // NAV-CR-2: the mouse back thumb (button 3) pops the 影库 stack only while the
  // page is active and the pointer is not in a layer it must not disturb; the
  // default is always suppressed so Chromium never runs its own history-back.
  const blockMouseBack = (event: ReactMouseEvent<HTMLElement>) => {
    if (event.button === 3) event.preventDefault();
  };
  const onMouseBack = (event: ReactMouseEvent<HTMLElement>) => {
    if (event.button !== 3 || !active) return;
    event.preventDefault();
    const target = event.target instanceof HTMLElement ? event.target : null;
    if (target?.closest('input, textarea, select, [contenteditable], [role="menu"], [role="dialog"], .mp-scrape-panel, .mp-scrape-dock')) return;
    goBack();
  };

  const onWorksRoot = prefs.segment === "works" && !selectedWork && !entity;
  const scrapeAll = !jobBusy && onWorksRoot && stateCounts.unscraped > 0 && !jobOpen ? () => lookUpMany() : undefined;
  const pageMenu = useLibraryPageMenu({
    page: tabScroll.panelRef,
    active: active && prefs.segment !== "collections",
    onRefresh: () => { reloadAll(); void libraryPort.syncNow({ expectedSessionId: sessionId }).catch(() => undefined); },
    wall: onWorksRoot || entity ? { ids: wallOrder, selectedIds: selection.selected.map((work) => work.folderId), onSelectIds: selection.setSelectedIds } : null,
    scrapeAll: onWorksRoot ? { run: scrapeAll } : null,
    onImport: () => rootActions.setDialogOpen(true),
    onManage: () => rootActions.setManageOpen(true),
    onBack: route.canGoBack ? goBack : undefined,
  });

  return (
    <main
      className="mp-library-page mp-content-panel"
      onMouseDown={blockMouseBack}
      onAuxClick={blockMouseBack}
      onMouseUp={onMouseBack}
    >
      <LibraryImportAction host={toolbarActionsHost} active={active && !compact && prefs.segment !== "collections"}
        onImport={() => rootActions.setDialogOpen(true)} />
      <StickyPageHeader className="mp-library-sticky">
        <div className="mp-library-sticky-inner">
        <LibraryHeader
          selectionCount={selection.selected.length}
          selectionLabel={zhCN.library.scrape.selected(selection.selected.length)}
          onClearSelection={() => selection.setSelectedIds([])}
          progress={(headerCompact) => <OrganizeProgress compact={headerCompact} open={progressOpen} onOpenChange={onProgressOpenChange}
            visible={organize.progressVisible}
            label={organize.progressLabel}
            failed={organize.progressFailed}
            panelLabel={zhCN.library.organize.panel}
            section={<OrganizeRunPanel model={organize} />} />}
          onScrapeAll={scrapeAll}
          meta={selectedWork || entity ? null : headerMeta}
          segment={prefs.segment}
          onSegment={tabScroll.changeTab}
          onManage={(anchor) => setMenuAnchor(menuAnchor ? null : anchor)}
          manageExpanded={Boolean(menuAnchor)}
        />
        {prefs.segment !== "collections" && (selectedWork || entity)
          ? <div className="mp-work-route-bar"><LibraryTrail crumbs={trail} onSelect={onTrail} onBack={route.canGoBack ? goBack : undefined} /></div>
          : showFacet && facetBar}
        </div>
      </StickyPageHeader>
      <LibraryMenus
        menuAnchor={menuAnchor}
        onCloseMenu={() => setMenuAnchor(null)}
        compactImport={compact && prefs.segment !== "collections"}
        unfinishedWrites={unfinishedWrites}
        onImport={() => { setMenuAnchor(null); rootActions.setDialogOpen(true); }}
        onViewUnfinished={() => { setMenuAnchor(null); void job.openResults(); }}
        onManage={() => { setMenuAnchor(null); rootActions.setManageOpen(true); }}
        onOrganize={() => { setMenuAnchor(null); organize.openOrganize(); }}
        organizeActions={organize.menuActions.map((action) => ({ ...action, onClick: () => { setMenuAnchor(null); action.onClick(); } }))}
        context={selection.context}
        selectedCount={selection.selected.length}
        onCloseContext={selection.closeContext}
        actionGroups={actionGroups}
      />
      {pageMenu}
      {/* UI-76: the header stands above the scroller, so nothing passes under it. */}
      <div ref={tabScroll.panelRef} className="mp-library-panel" role="region" aria-label={zhCN.library.title} tabIndex={-1} data-focus-sink data-testid="library-content-panel" onScroll={tabScroll.onScroll}>
      {!jobOpen && jobError && <InlineNotice tone="error" message={jobError} />}
      {notice && <InlineNotice tone="info" message={notice} />}
      {pageError && <InlineNotice tone="error" message={pageError} />}
      {organize.error && <InlineNotice tone="error" message={organize.error} />}
      <OrganizeResultNotice model={organize} />
      <KeepAliveActiveContext.Provider value={active && prefs.segment !== "collections"}>
      <div
        className="mp-library-content"
        style={{ display: prefs.segment === "collections" ? "none" : "flex" }}
        aria-hidden={prefs.segment === "collections" || undefined}
      >
        <LibraryImportStatus state={importStatus.state} onRetry={() => {
          onImportStateChange("indexing");
          void libraryPort.syncNow({ expectedSessionId: sessionId }).catch(() => onImportStateChange("failed"));
        }} />
        {empty ?? (selectedWork
          ? (openedWork && openedFolder
            ? <WithScrapeJob key={openedWork.folderId}>{(shown) => <LibraryWorkRoute
              job={shown}
              metadataSection={workMetadata
                ? <MetadataSection
                  detail={workMetadata}
                  displayTitle={openedFolder.name}
                  subtitleCount={subtitleCount}
                  subtitleNames={subtitleNames}
                  subtitleStatus={shown.subtitleStates[openedWork.folderId]?.state}
                  subtitleErrorCode={shown.subtitleStates[openedWork.folderId]?.error ?? null}
                  onRetrySubtitle={() => void job.findSubtitle([openedWork.folderId])}
                  thumbnailUrls={thumbs.thumbnailUrls}
                  photoUrls={actorPhotos.photoUrls}
                  onPhotoError={actorPhotos.dropPhotoUrl}
                  tagOptions={tagOptions}
                  port={libraryPort}
                  sessionId={sessionId}
                  onOpenEntity={tabScroll.openEntityRefWithSave}
                  onOpenTag={tabScroll.openTagWithSave}
                  onChanged={(saved) => { refreshTagSurfaces(); opened.tagsSaved(openedWork.folderId, saved); }}
                />
                : opened.detailError ? <InlineNotice tone="error" message={opened.detailError} /> : null}
              saveCode={opened.saveCode}
              work={openedWork}
              folder={openedFolder}
              detail={opened.openedDetail}
              summary={summaries[selectedWork]}
              thumbnails={thumbs.thumbnailUrls}
              onVisibleThumbnails={thumbTargets.onVisibleThumbnails}
              onPlay={(video, autoResume) => onOpenMedia?.(video, autoResume, "parts")}
              onRevealWorkFolder={onRevealWorkFolder}
              onRevealEntry={onRevealEntry}
              onDownloadWork={onDownloadWork}
              onAddWorkToCollection={onAddWorkToCollection}
              onOpenStill={(entry) => onOpenMedia?.(entry)}
              onSetCover={opened.onSetCover}
            />}</WithScrapeJob>
            : <LibraryWall list={model} wallRows={wallRows} onRetry={retryWorks}>{null}</LibraryWall>)
          : wallOpen ? wallPage : entitySegment)}
      </div>
      </KeepAliveActiveContext.Provider>
      <KeepAliveActiveContext.Provider value={active && prefs.segment === "collections"}>
      <div
        className="mp-library-collections"
        style={{ display: prefs.segment === "collections" ? "flex" : "none" }}
        aria-hidden={prefs.segment !== "collections" || undefined}
        inert={prefs.segment !== "collections"}
      >
        {collectionsContent(prefs.segment === "collections", () => changeSegment("works"))}
      </div>
      </KeepAliveActiveContext.Provider>
      </div>
      {jobOpen && <WithScrapeJob>{(shown) => shown.single && <ScrapePanel job={shown} folderId={shown.single} area={tabScroll.panelRef} />}</WithScrapeJob>}
      <LibraryDialogs
        ref={dialogsRef}
        sessionId={sessionId}
        accountKey={accountKey}
        listDirectory={drivePort.listDirectory}
        libraryPort={libraryPort}
        rootsDialogOpen={rootActions.dialogOpen}
        onCloseRootsDialog={() => rootActions.setDialogOpen(false)}
        onConfirmRootsDialog={(ids) => void rootActions.importRoots(ids)}
        manageOpen={rootActions.manageOpen}
        roots={roots}
        rootLocations={rootActions.rootLocations}
        workCounts={workCounts}
        onCloseManage={() => rootActions.setManageOpen(false)}
        onRemoveRoot={(root) => void rootActions.removeRoot(root)}
        onImportFromManage={() => rootActions.setDialogOpen(true)}
        onRenameTagSaved={(savedName, entityId) => {
          if (savedName !== undefined && entityId !== undefined) tags.confirmRenameLocal(entityId, savedName);
          void refreshTagSurfaces(); void model.reload();
        }}
        onDeleteTagSaved={() => { void refreshTagSurfaces(); void model.reload(); }}
        onOptimisticRenameTag={tags.renameLocal}
        onRollbackRenameTag={tags.rollbackRenameLocal}
        onOptimisticDeleteTag={tags.removeLocal}
        onRollbackDeleteTag={tags.restoreLocal}
        knownTags={tags.items}
        onPublishFeedback={onPublishFeedback}
        batchWorks={selectedWorks}
        tagOptions={tagOptions}
        onBatchSaved={() => { onPublishFeedback(zhCN.library.metadata.batchSaved, "check"); refreshTagSurfaces(); }}
      />
      <OrganizeFlow model={organize} sessionId={sessionId} accountKey={accountKey} listDirectory={drivePort.listDirectory} />
      {pendingScrape ? (
        <ScrapeOptionsDialog
          count={pendingScrape.count}
          defaultSubtitles={jobWithSubtitles}
          defaultAuto={jobAutoWrite}
          onClose={() => setPendingScrape(null)}
          onConfirm={confirmScrapeOptions}
        />
      ) : null}
    </main>
  );
}

import { useCallback, useEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from "react";
import { Icon, InlineNotice, LoadingState, SelectionActionBar, SelectionSummary, StickyPageHeader, useCompactViewport } from "../../components";
import { useScrapeJob } from "./hooks/useScrapeJob";
import { ScrapePanel } from "./components/ScrapePanel";
import { ScrapeProgress } from "./components/ScrapeProgress";
import { LibraryImportAction } from "./components/LibraryImportAction";
import type { DriveEntry } from "../../domain/drive";
import { useThumbnails, type ThumbnailPort } from "../../components/useThumbnails";
import { PosterWall } from "../../components/works/PosterWall";
import { useWorkSummaries } from "../../components/works/useWorkSummaries";
import type { ImportBrowserOptions } from "../../components/import/useImportBrowser";
import type {
  LibraryEntitySort,
  LibraryFacetFilter,
  LibraryFacetValue,
  LibraryImportSnapshot,
  LibraryImportState,
  LibraryPort,
} from "../../domain/library";
import { libraryWorkEntry, libraryWorkLabel } from "./domain/workLabel";
import type { CollectionWorksPort, WorkSummary } from "../../domain/collectionWorks";
import { zhCN } from "../../locales/zh-CN";
import { useLibraryPrefs, type LibrarySegment } from "./hooks/useLibraryPrefs";
import { useLibraryWorks } from "./hooks/useLibraryWorks";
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
import { MetadataSection } from "./components/MetadataSection";
import { SubtitleBadge, isSubtitleFile } from "./components/SubtitleBadge";
import type { BatchTagWork } from "./components/TagDialogs";
import { LibraryWorksRoot } from "./components/LibraryWorksRoot";
import { LibraryDialogs, type LibraryDialogsHandle } from "./components/LibraryDialogs";
import { LibraryMenus } from "./components/LibraryMenus";
import { useLibraryTabScroll } from "./hooks/useLibraryTabScroll";
import { useLibrarySelection } from "./hooks/useLibrarySelection";
import { useLibraryCounts } from "./hooks/useLibraryCounts";
import { useOpenedWork } from "./hooks/useOpenedWork";
import { useLibraryThumbTargets } from "./hooks/useLibraryThumbTargets";
import { useLibraryRootActions } from "./hooks/useLibraryRootActions";
import "./library.css";
import "./library-entities.css";

interface Props {
  libraryPort: LibraryPort;
  worksPort?: CollectionWorksPort;
  drivePort: Pick<ImportBrowserOptions, "listDirectory"> & ThumbnailPort;
  sessionId: string;
  accountKey: string;
  onOpenMedia?: (entry: { id: string; name: string; category: string }, autoResume?: boolean) => void;
  resolveFolder?: (id: string) => Promise<{ name: string; path: string }>;
  /** R2: 片单 keeps its own trail; the callback adds the leading 影库 crumb. */
  collectionsContent: (active: boolean, onLibraryRoot: () => void) => ReactNode;
  onPublishFeedback: (message: string, icon?: "check" | "alert") => void;
  importFolders: (folderIds: string[]) => Promise<void>;
  importStatus: LibraryImportSnapshot;
  onImportStateChange: (state: LibraryImportState) => void;
  /** R-LIB6: portal targets and the 影库-is-active flag for the import control. */
  toolbarActionsHost?: HTMLDivElement | null;
  compactToolbar?: HTMLDivElement | null;
  active?: boolean;
  /** R-LIB2: the work page reuses the collection callbacks (reveal / download / add). */
  onRevealWorkFolder?: (folderId: string) => void;
  onDownloadWork?: (entries: DriveEntry[]) => void;
  onAddWorkToCollection?: (folderId: string) => void;
}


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
  const job = useScrapeJob(libraryPort, sessionId, model.reload, model.works, {
    checked: prefs.scrapeSubtitles,
    set: prefs.setScrapeSubtitles,
  });
  const { facets, reload: reloadFacets } = useFacets(libraryPort, sessionId, activeFilter, facetSearch);
  const actors = useEntities(libraryPort, sessionId, "actor", entitySort, prefs.segment === "actors");
  const series = useEntities(libraryPort, sessionId, "series", entitySort, prefs.segment === "series");
  const studios = useEntities(libraryPort, sessionId, "studio", entitySort, prefs.segment === "studios");
  const tags = useEntities(libraryPort, sessionId, "tag", entitySort, prefs.segment === "tags");
  const segmentModel = prefs.segment === "actors" ? actors
    : prefs.segment === "series" ? series
    : prefs.segment === "studios" ? studios
    : tags;
  useEffect(() => { segmentModel.setQuery(entityQuery); }, [entityQuery, segmentModel.setQuery]);
  const selection = useLibrarySelection({ works: model.works, jobOpen: job.open });
  const route = useWorkRoute({
    active,
    segment: prefs.segment, setSegment: prefs.setSegment,
    sort: prefs.sort, setSort: prefs.setSort,
    filter, setFilter, entityQuery, setEntityQuery, setSelectedIds: selection.setSelectedIds,
    works: model.works, loading: model.loading,
    worksComplete: model.nextCursor === null && model.works.length >= model.total,
    knownEntities: [...actors.items, ...series.items, ...studios.items, ...tags.items],
    entitiesLoaded: !segmentModel.loading,
    entitiesComplete: segmentModel.nextCursor === null && segmentModel.items.length >= segmentModel.total,
    scrapeOpen: job.open, cancelScrape: job.cancelPreview,
    segmentLabel: (value) => SEGMENT_LABEL[value],
    workLabel: (folderId) => {
      const work = model.works.find((item) => item.folderId === folderId);
      return libraryWorkLabel(work);
    },
  });
  const { selectedWork, entity, entityCount, trail, notice, openWork, goBack, openEntity, openEntityRef, openTag, changeSegment, setFacetFilter, changeSort, changeEntityQuery, onTrail, restoreAnchor } = route;
  const entityKey = entity ? `${entity.kind}:${entity.entityId}` : null;
  const tabScroll = useLibraryTabScroll({
    accountKey,
    segment: prefs.segment,
    selectedWork,
    entityKey,
    changeSegment,
    openWork,
    openEntity,
    openEntityRef,
    openTag,
    loadMore: segmentModel.loadNext,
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
    icon: <Icon name="search" />,
    onSelect: () => {
      selection.closeContext();
      selection.setSelectedIds([]);
      void job.startPreview(selection.selected);
    },
    disabled: job.busy,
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
      disabled: job.busy,
    }],
    [{
      id: "find-subtitle",
      label: zhCN.library.scrape.findSubtitle,
      icon: <Icon name="search" />,
      onSelect: () => {
        const folderIds = selection.selected.map((work) => work.folderId);
        selection.closeContext();
        selection.setSelectedIds([]);
        void job.findSubtitle(folderIds);
      },
      disabled: job.busy,
    }],
  ];

  const onLibraryChanged = useCallback((event: import("../../domain/library").LibraryChanged, imported: boolean) => {
    void Promise.all([reloadRoots(), model.reload(), job.refreshOps(), actors.reload(true), series.reload(true), studios.reload(true), tags.reload(true), reloadFacets()]);
    if (event.outcome === "ok" && imported) {
      void libraryImportTotals(libraryPort, sessionId, prefs.sort).then(({ works, unscraped }) => {
        const signature = `${works}:${unscraped}`;
        if (discoveredSignature.current === signature) return;
        discoveredSignature.current = signature;
        onPublishFeedback(zhCN.library.discoveredWorks(works, unscraped), "check");
      }).catch(() => undefined);
    }
  }, [actors.reload, job.refreshOps, libraryPort, model.reload, onPublishFeedback, prefs.sort, reloadFacets, reloadRoots, series.reload, sessionId, studios.reload, tags.reload]);
  const importStatus = useLibraryChanged(importSnapshot, onLibraryChanged);

  const { counts: stateCounts, setCounts, refreshCounts } = useLibraryCounts({
    libraryPort,
    sessionId,
    activeFilter,
    revision: importStatus.revision,
  });

  const opened = useOpenedWork({
    libraryPort,
    sessionId,
    selectedWork,
    job,
    worksPort,
    works: model.works,
    setWorks: model.setWorks,
    setPageError,
    refreshSummary: (folderId) => summaryModel.refreshAffected([folderId]),
  });

  const entries = useMemo(() => model.works.map(libraryWorkEntry), [model.works]);
  const wallOrder = useMemo(() => entries.map((entry) => entry.id), [entries]);
  const selectOnWall = useMemo(() => selection.selectFrom(wallOrder), [selection.selectFrom, wallOrder]);
  const summaryModel = useWorkSummaries(worksPort, sessionId, entries);
  const summaries = summaryModel.summaries as Record<string, WorkSummary>;
  const subtitleNames = (opened.collectionDetail?.others ?? [])
    .filter((entry) => isSubtitleFile(entry.name))
    .map((entry) => entry.name);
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

  useEffect(() => { if (!job.progressVisible) setProgressOpen(false); }, [job.progressVisible]);

  const segmentItems = segmentModel.items;
  const thumbTargets = useLibraryThumbTargets({
    segment: prefs.segment,
    segmentItems,
    actorItems: actors.items,
    entries,
    summaries,
    entity,
    selectedWork,
    thumbnailUrls: thumbs.thumbnailUrls,
    workDetail: opened.detail,
    modelOnVisible: model.onVisible,
    summaryOnVisible: summaryModel.onVisible,
    summaryOnVisibleIds: summaryModel.onVisibleIds,
    onVisibleEntriesChange: thumbs.onVisibleEntriesChange,
  });

  // H0-L11: the header meta is the segment's own count; H0-L12: entity pages
  // leave it to the name row instead of printing the same number twice.
  const headerMeta = useMemo(() => {
    if (entity) return undefined;
    if (prefs.segment === "works") return roots.length > 0 ? zhCN.library.ui.worksCount(model.total) : undefined;
    if (prefs.segment === "actors") return zhCN.library.ui.segmentCounts.actors(actors.total);
    if (prefs.segment === "series") return zhCN.library.ui.segmentCounts.series(series.total);
    if (prefs.segment === "studios") return zhCN.library.ui.segmentCounts.studios(studios.total);
    if (prefs.segment === "tags") return zhCN.library.ui.segmentCounts.tags(tags.total);
    return undefined;
  }, [actors.total, entity, model.total, prefs.segment, roots.length, series.total, studios.total, tags.total]);

  // H0-L29: one memoised pass per data change instead of an O(n²) rebuild on
  // every render (thumbnail publishes re-render the page through the store).
  const cardDetails = useMemo(() => {
    const details = buildCardDetails(model.works, summaries);
    for (const work of model.works) {
      if (work.hasSubtitle) {
        details[work.folderId] = { ...details[work.folderId], subtitleBadge: <SubtitleBadge /> };
      }
    }
    return details;
  }, [model.works, summaries]);
  // LUR2-12: the shelves are only 继续观看 now; the old 最近加入 row repeated
  // the wall's own newest-first order and is gone.
  const shelves = shelfSections(model.works, summaries);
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
    onClearSelection={selection.clearSelection}
    onContext={selection.openCardContext}
    {...(restoreAnchor ? { restoreAnchor } : {})}
    loading={model.loading}
    onLoadMore={model.nextCursor ? () => void model.loadNext() : undefined}
  />;

  const facetBar = <FacetBar
    filter={filter}
    facets={facets}
    onChange={(value) => { tabScroll.resetQueryScroll(); setFacetFilter(value); }}
    sort={prefs.sort}
    onSort={(value) => { if (value !== prefs.sort) tabScroll.resetQueryScroll(); changeSort(value); }}
    total={model.total}
    {...stateCounts}
    onPickerSearch={onPickerSearch}
  />;
  const worksRoot = <LibraryWorksRoot
    filter={filter}
    shelves={shelves}
    summaries={summaries}
    thumbnailUrls={thumbs.thumbnailUrls}
    cardDetails={cardDetails}
    selectedWorks={selection.selected}
    onOpen={tabScroll.openWorkWithSave}
    selectFrom={selection.selectFrom}
    onContext={selection.openCardContext}
    selectionOpen={selection.selected.length > 0 && !job.open}
    actionGroups={actionGroups}
    wall={wall}
  />;

  const entityPage = entity && <>
    <EntityHeader entity={entity} count={entityCount} thumbnailUrls={thumbs.thumbnailUrls} trail={trail} onTrail={onTrail} />
    {facetBar}
    <SelectionActionBar open={selection.selected.length > 0 && !job.open} groups={actionGroups} />
    {wall}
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
    error={segmentModel.error}
    thumbnailUrls={thumbs.thumbnailUrls}
    coverFor={thumbTargets.coverFor}
    onOpen={tabScroll.openEntityWithSave}
    onOpenTag={tabScroll.openTagWithSave}
    onRenameTag={(tag, anchor) => dialogsRef.current?.openRenameTag(tag, anchor)}
    onDeleteTag={(tag, anchor) => dialogsRef.current?.openDeleteTag(tag, anchor)}
  />;

  const empty = roots.length === 0 && model.works.length === 0
    ? <div className="mp-library-landing"><LibraryEmpty onImport={() => rootActions.setDialogOpen(true)} /></div>
    : null;
  // H0-L04: the works filter row lives directly under the title row, above the
  // shelves, and both rows stay pinned while the wall scrolls.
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

  return (
    <main
      ref={tabScroll.panelRef}
      className="mp-library-page mp-content-panel mp-library-panel"
      data-testid="library-content-panel"
      onMouseDown={blockMouseBack}
      onAuxClick={blockMouseBack}
      onMouseUp={onMouseBack}
      onScroll={tabScroll.onScroll}
    >
      {job.open && <ScrapePanel job={job} />}
      <LibraryImportAction host={toolbarActionsHost} active={active && !compact && prefs.segment !== "collections"}
        onImport={() => rootActions.setDialogOpen(true)} />
      <StickyPageHeader className="mp-library-sticky">
        <div className="mp-library-sticky-inner">
        <LibraryHeader
          selection={<SelectionSummary count={selection.selected.length} text={zhCN.library.scrape.selected(selection.selected.length)}
            clearLabel={zhCN.bubble.clearSelection} onClear={() => selection.setSelectedIds([])} />}
          selectionCount={selection.selected.length}
          selectionLabel={zhCN.library.scrape.selected(selection.selected.length)}
          progress={(headerCompact) => <ScrapeProgress compact={headerCompact} job={job} disabled={job.busy} open={progressOpen} onOpenChange={setProgressOpen} />}
          onScrapeAll={!job.busy && prefs.segment === "works" && !selectedWork && !entity && stateCounts.unscraped > 0 && !job.open
            ? () => void job.startPreview() : undefined}
          meta={headerMeta}
          segment={prefs.segment}
          onSegment={tabScroll.changeTab}
          onManage={(anchor) => setMenuAnchor(menuAnchor ? null : anchor)}
          manageExpanded={Boolean(menuAnchor)}
        />
        {showFacet && facetBar}
        </div>
      </StickyPageHeader>
      <LibraryMenus
        menuAnchor={menuAnchor}
        onCloseMenu={() => setMenuAnchor(null)}
        compactImport={compact && prefs.segment !== "collections"}
        opsCount={job.ops.length}
        jobOpen={job.open}
        onImport={() => { setMenuAnchor(null); rootActions.setDialogOpen(true); }}
        onViewProgress={() => { setMenuAnchor(null); setProgressOpen(true); }}
        onManage={() => { setMenuAnchor(null); rootActions.setManageOpen(true); }}
        context={selection.context}
        selectedCount={selection.selected.length}
        onCloseContext={selection.closeContext}
        actionGroups={actionGroups}
      />
      {!job.open && job.error && <InlineNotice tone="error" message={job.error} />}
      {notice && <InlineNotice tone="info" message={notice} />}
      {pageError && <InlineNotice tone="error" message={pageError} />}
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
            ? <LibraryWorkRoute
              key={openedWork.folderId}
              job={job}
              trail={trail}
              onTrail={onTrail}
              metadataSection={opened.detail
                ? <MetadataSection
                  detail={opened.detail}
                  subtitleCount={openedWork.subtitleCount}
                  subtitleNames={subtitleNames}
                  subtitleStatus={job.subtitleStates[openedWork.folderId]}
                  onRetrySubtitle={() => void job.findSubtitle([openedWork.folderId])}
                  thumbnailUrls={thumbs.thumbnailUrls}
                  tagOptions={tagOptions}
                  port={libraryPort}
                  sessionId={sessionId}
                  onOpenEntity={tabScroll.openEntityRefWithSave}
                  onOpenTag={tabScroll.openTagWithSave}
                  onChanged={refreshTagSurfaces}
                />
                : opened.detailError ? <InlineNotice tone="error" message={opened.detailError} /> : null}
              saveCode={opened.saveCode}
              work={openedWork}
              folder={openedFolder}
              detail={opened.openedDetail}
              summary={summaries[selectedWork]}
              thumbnails={thumbs.thumbnailUrls}
              onVisibleThumbnails={thumbTargets.onVisibleThumbnails}
              onPlay={(video, autoResume) => onOpenMedia?.(video, autoResume)}
              onRevealWorkFolder={onRevealWorkFolder}
              onDownloadWork={onDownloadWork}
              onAddWorkToCollection={onAddWorkToCollection}
              onOpenStill={(entry) => onOpenMedia?.(entry)}
              onSetCover={opened.onSetCover}
            />
            : null)
          : entity
            ? entityPage
            : prefs.segment === "works"
              ? worksRoot
              : entitySegment)}
        {model.loading && prefs.segment === "works" && !selectedWork && !entity && (
          <LoadingState variant="spinner" label={zhCN.library.updating} delayMs={0} className="mp-library-loading" />
        )}
      </div>
      <div
        className="mp-library-collections"
        style={{ display: prefs.segment === "collections" ? "flex" : "none" }}
        aria-hidden={prefs.segment !== "collections" || undefined}
        inert={prefs.segment !== "collections"}
      >
        {collectionsContent(prefs.segment === "collections", () => changeSegment("works"))}
      </div>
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
        onRenameTagSaved={() => { void refreshTagSurfaces(); void model.reload(); }}
        onDeleteTagSaved={() => { void refreshTagSurfaces(); void model.reload(); }}
        batchWorks={selectedWorks}
        tagOptions={tagOptions}
        onBatchSaved={() => { onPublishFeedback(zhCN.library.metadata.batchSaved, "check"); refreshTagSurfaces(); }}
      />
    </main>
  );
}

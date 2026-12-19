import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from "react";
import { Icon, LoadingState, SelectionSummary, SelectionActionBar, SelectionActionMenuItems, StickyPageHeader, useCompactViewport } from "../../components";
import { useScrapeJob } from "./hooks/useScrapeJob";
import { ScrapePanel } from "./components/ScrapePanel";
import { ScrapeProgress } from "./components/ScrapeProgress";
import { LibraryImportAction } from "./components/LibraryImportAction";
import type { DriveEntry } from "../../domain/drive";
import { DriveMenu } from "../../components/DriveMenu";
import { useThumbnails, type ThumbnailPort } from "../../components/useThumbnails";
import { driveEntryToListItem as driveEntryToListItemBase } from "../../components/works/driveEntryToListItem";
import { PosterWall } from "../../components/works/PosterWall";
import { useWorkSummaries } from "../../components/works/useWorkSummaries";
import { useWorkDetail } from "../../components/works/useWorkDetail";
import type { ImportBrowserOptions } from "../../components/import/useImportBrowser";
import type {
  LibraryEntity,
  LibraryEntitySort,
  LibraryFacetFilter,
  LibraryFacetValue,
  LibraryImportSnapshot,
  LibraryImportState,
  LibraryPort,
  LibraryRoot,
  LibraryWorkDetail,
} from "../../domain/library";
import { libraryWorkEntry } from "../../domain/library";
import type { CollectionWorksPort, WorkSummary } from "../../domain/collectionWorks";
import { zhCN } from "../../locales/zh-CN";
import { useLibraryPrefs, type LibrarySegment } from "./hooks/useLibraryPrefs";
import { useLibraryWorks } from "./hooks/useLibraryWorks";
import { useFacets } from "./hooks/useFacets";
import { useEntities } from "./hooks/useEntities";
import { applyPosterSelection, hasActiveLibraryFilter } from "./domain/facetQuery";
import { buildCardDetails } from "./domain/cardDetails";
import { libraryImportTotals } from "./state/importTotals";
import { useLibraryRoots } from "./hooks/useLibraryRoots";
import { useLibraryChanged } from "./hooks/useLibraryChanged";
import { EMPTY_LIBRARY_FILTER, useWorkRoute } from "./hooks/useWorkRoute";
import { LibraryImportStatus } from "./components/LibraryImportStatus";
import { LibraryHeader } from "./components/LibraryHeader";
import { FacetBar } from "./components/FacetBar";
import { Shelf, shelfSections } from "./components/Shelf";
import { LibraryRootsDialog } from "./components/LibraryRootsDialog";
import { LibraryManageDialog } from "./components/LibraryManageDialog";
import { LibraryWorkRoute } from "./components/LibraryWorkRoute";
import { LibraryEmpty } from "./components/LibraryEmpty";
import { EntitySegment } from "./components/EntitySegment";
import { EntityHeader } from "./components/EntityHeader";
import { MetadataSection } from "./components/MetadataSection";
import { SubtitleBadge, isSubtitleFile } from "./components/SubtitleBadge";
import { BatchTagDialog, TagDeleteDialog, TagRenameDialog, type BatchTagWork } from "./components/TagDialogs";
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

const DRIVE_ITEM_LABELS = { unknown: zhCN.unknownMeta, folder: zhCN.folderKindLabel } as const;
const driveEntryToListItem = (entry: Parameters<typeof driveEntryToListItemBase>[0]) => driveEntryToListItemBase(entry, DRIVE_ITEM_LABELS);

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
  // FB-08: per-account, per-tab scroll memory (wall list only; work/entity pages
  // keep it untouched).
  const panelRef = useRef<HTMLElement>(null);
  const scrollByTab = useRef<Map<string, number>>(new Map());
  const tabKey = `${accountKey}:${prefs.segment}`;
  const isCompactViewport = useCompactViewport();
  const compact = isCompactViewport && Boolean(compactToolbar);
  const [filter, setFilter] = useState<LibraryFacetFilter>(EMPTY_LIBRARY_FILTER);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [manageOpen, setManageOpen] = useState(false);
  const [menuAnchor, setMenuAnchor] = useState<HTMLButtonElement | null>(null);
  const [pageError, setPageError] = useState("");
  const { roots, setRoots, reload: reloadRoots } = useLibraryRoots(libraryPort, sessionId, accountKey, setPageError);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [stateCounts, setStateCounts] = useState({ unscraped: 0, failed: 0, subtitled: 0 });
  const [rootLocations, setRootLocations] = useState<Record<string, { name: string; path: string }>>({});
  const [entitySort, setEntitySort] = useState<LibraryEntitySort>("count");
  const [entityQuery, setEntityQuery] = useState("");
  const [facetSearch, setFacetSearch] = useState<{ kind: string | null; query: string }>({ kind: null, query: "" });
  const onPickerSearch = useCallback((kind: string | null, query: string) => setFacetSearch({ kind, query }), []);
  const [detail, setDetail] = useState<LibraryWorkDetail | null>(null);
  const [detailError, setDetailError] = useState("");
  const [renameTag, setRenameTag] = useState<{ tag: LibraryEntity; anchor: HTMLElement | null } | null>(null);
  const [deleteTag, setDeleteTag] = useState<{ tag: LibraryEntity; anchor: HTMLElement | null } | null>(null);
  const [batchOpen, setBatchOpen] = useState(false);
  const [batchAnchor, setBatchAnchor] = useState<HTMLElement | null>(null);
  const [progressOpen, setProgressOpen] = useState(false);
  const [coverOverride, setCoverOverride] = useState<{ folderId: string; entryId: string | null; modifiedAt: string | null } | null>(null);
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
  const route = useWorkRoute({
    active,
    segment: prefs.segment, setSegment: prefs.setSegment,
    sort: prefs.sort, setSort: prefs.setSort,
    filter, setFilter, entityQuery, setEntityQuery, setSelectedIds,
    works: model.works, loading: model.loading,
    worksComplete: model.nextCursor === null && model.works.length >= model.total,
    knownEntities: [...actors.items, ...series.items, ...studios.items, ...tags.items],
    entitiesLoaded: !segmentModel.loading,
    entitiesComplete: segmentModel.nextCursor === null && segmentModel.items.length >= segmentModel.total,
    scrapeOpen: job.open, cancelScrape: job.cancelPreview,
    segmentLabel: (value) => SEGMENT_LABEL[value],
    workLabel: (folderId) => {
      const work = model.works.find((item) => item.folderId === folderId);
      return work ? libraryWorkEntry(work).name : folderId;
    },
  });
  const { selectedWork, entity, entityCount, trail, notice, openWork, goBack, openEntity, openEntityRef, openTag, changeSegment, setFacetFilter, changeSort, changeEntityQuery, onTrail, restoreAnchor } = route;
  const entityKey = entity ? `${entity.kind}:${entity.entityId}` : null;
  const saveTabScroll = useCallback(() => {
    const panel = panelRef.current;
    if (!panel || selectedWork || entityKey) return;
    scrollByTab.current.set(tabKey, panel.scrollTop);
  }, [entityKey, selectedWork, tabKey]);
  useLayoutEffect(() => {
    const panel = panelRef.current;
    if (!panel || selectedWork || entityKey) return;
    panel.scrollTop = scrollByTab.current.get(tabKey) ?? 0;
  }, [entityKey, selectedWork, tabKey]);
  const changeTab = useCallback((segment: typeof prefs.segment) => {
    saveTabScroll();
    changeSegment(segment);
  }, [changeSegment, saveTabScroll]);
  const openWorkWithSave = useCallback((folderId: string) => {
    saveTabScroll();
    openWork(folderId);
  }, [openWork, saveTabScroll]);
  const openEntityWithSave = useCallback((value: LibraryEntity) => {
    saveTabScroll();
    openEntity(value);
  }, [openEntity, saveTabScroll]);
  const openEntityRefWithSave = useCallback((kind: Parameters<typeof openEntityRef>[0], ref: Parameters<typeof openEntityRef>[1]) => {
    saveTabScroll();
    openEntityRef(kind, ref);
  }, [openEntityRef, saveTabScroll]);
  const openTagWithSave = useCallback((tag: Parameters<typeof openTag>[0]) => {
    saveTabScroll();
    openTag(tag);
  }, [openTag, saveTabScroll]);
  const [context, setContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  const selected = model.works.filter((work) => selectedIds.includes(work.folderId));
  // R18: the range anchor is an id, not "the last selected card", so a shelf
  // click after a wall click can fall back to a plain select instead of slicing
  // the shelf's resume order from a wall anchor it does not contain.
  const selectionAnchorRef = useRef<string | null>(null);
  const selectedIdsRef = useRef(selectedIds);
  selectedIdsRef.current = selectedIds;
  useEffect(() => {
    if (selectedIds.length === 0) selectionAnchorRef.current = null;
  }, [selectedIds.length]);
  const selectFrom = useCallback((order: readonly string[]) => (id: string, modifiers: { additive: boolean; range: boolean }) => {
    const anchor = selectionAnchorRef.current;
    setSelectedIds(applyPosterSelection(selectedIdsRef.current, id, modifiers, order as string[], anchor));
    if (!modifiers.range || anchor === null || !order.includes(anchor)) selectionAnchorRef.current = id;
  }, []);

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
      .filter((work) => selectedIds.includes(work.folderId))
      .map((work) => ({ folderId: work.folderId, name: libraryWorkEntry(work).name })),
    [model.works, selectedIds],
  );

  function scrapeSelection() {
    setContext(null);
    setSelectedIds([]);
    void job.startPreview(selected);
  }
  const scrapeGroups = [[{
    id: "scrape",
    label: zhCN.library.scrape.start,
    icon: <Icon name="search" />,
    onSelect: scrapeSelection,
    disabled: job.busy,
  }]];
  const actionGroups = [
    scrapeGroups[0]!,
    [{
      id: "edit-tags",
      label: zhCN.library.entities.editTags,
      icon: <Icon name="pencil" />,
      onSelect: () => {
        setBatchAnchor(context?.anchor ?? null);
        setContext(null);
        setBatchOpen(true);
      },
      disabled: job.busy,
    }],
    [{
      id: "find-subtitle",
      label: zhCN.library.scrape.findSubtitle,
      icon: <Icon name="search" />,
      onSelect: () => {
        const folderIds = selected.map((work) => work.folderId);
        setContext(null);
        setSelectedIds([]);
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

  useEffect(() => {
    let live = true;
    const readTotal = (filter: LibraryFacetFilter) =>
      libraryPort
        .worksPage({
          expectedSessionId: sessionId,
          filter,
          sort: "added",
          limit: 1,
        })
        .then((page) => page.total ?? 0);
    void Promise.all([
      readTotal({ ...activeFilter, state: "unscraped" }),
      readTotal({ ...activeFilter, state: "failed" }),
      readTotal({ ...activeFilter, subtitle: true }),
    ])
      .then(([unscraped, failed, subtitled]) => {
        if (live) {
          setStateCounts({ unscraped, failed, subtitled });
        }
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [
    activeFilter.actorIds,
    activeFilter.tagIds,
    activeFilter.directorIds,
    activeFilter.seriesId,
    activeFilter.studioId,
    activeFilter.labelId,
    libraryPort,
    sessionId,
    importStatus.revision,
  ]);

  useEffect(() => {
    if (!selectedWork) {
      setDetail(null);
      setDetailError("");
      return;
    }
    let live = true;
    setDetailError("");
    void libraryPort.workDetail({ expectedSessionId: sessionId, folderId: selectedWork })
      .then((value) => { if (live) setDetail(value); })
      .catch(() => { if (live) setDetailError(zhCN.library.entities.loadFailed); });
    // SCRX R14: load the subtitle job state for the work page's subtitle row.
    void job.refreshSubtitleStatus([selectedWork]);
    return () => { live = false; };
  }, [libraryPort, selectedWork, sessionId]);

  const entries = useMemo(() => model.works.map(libraryWorkEntry), [model.works]);
  const wallOrder = useMemo(() => entries.map((entry) => entry.id), [entries]);
  const selectOnWall = useMemo(() => selectFrom(wallOrder), [selectFrom, wallOrder]);
  const summaryModel = useWorkSummaries(worksPort, sessionId, entries);
  const summaries = summaryModel.summaries as Record<string, WorkSummary>;
  const collectionWorkDetail = useWorkDetail(worksPort, sessionId, selectedWork);
  const subtitleNames = (collectionWorkDetail.detail?.others ?? [])
    .filter((entry) => isSubtitleFile(entry.name))
    .map((entry) => entry.name);
  const thumbs = useThumbnails({ sessionId, drivePort, upgrade: true });

  const publishVisible = useCallback(
    (start: number, end: number) => {
      model.onVisible(start, end);
      summaryModel.onVisible(start, end);
      const visible = entries.slice(start, end + 1).map((entry) => {
        const cover = summaries[entry.id]?.cover;
        if (!cover) {
          return driveEntryToListItem(entry);
        }
        return driveEntryToListItem({
          ...entry,
          id: cover.entryId,
          kind: "file",
          category: cover.source === "videoFrame" ? "video" : "image",
          modifiedAt: cover.modifiedAt,
        });
      });
      const headerAvatar = entity?.avatarEntryId ? [driveEntryToListItem({
        id: entity.avatarEntryId,
        name: entity.name,
        kind: "file",
        category: "image",
        sizeBytes: null,
        modifiedAt: null,
        starred: false,
      })] : [];
      thumbs.onVisibleEntriesChange([...visible, ...headerAvatar]);
    },
    [entries, summaries, summaryModel.onVisible, thumbs.onVisibleEntriesChange, entity, model.onVisible],
  );

  useEffect(() => {
    if (mountSyncRequested.current) return;
    mountSyncRequested.current = true;
    void libraryPort.syncNow({ expectedSessionId: sessionId }).catch(() => undefined);
  }, [libraryPort, sessionId]);

  useEffect(() => {
    let active = true;
    if (!resolveFolder) {
      return;
    }
    void Promise.all(
      roots.map(async (root) => [root.rootId, await resolveFolder(root.rootId)] as const),
    )
      .then((locations) => {
        if (active) {
          setRootLocations(Object.fromEntries(locations));
        }
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [resolveFolder, roots]);

  const importRoots = async (ids: string[]) => {
    setPageError("");
    setDialogOpen(false);
    await importFolders(ids);
  };

  const removeRoot = async (root: LibraryRoot) => {
    const oldRoots = roots;
    const oldWorks = model.works;
    setRoots(roots.filter((item) => item.rootId !== root.rootId));
    model.setWorks(oldWorks.filter((work) => work.rootId !== root.rootId));
    setManageOpen(false);
    try {
      await libraryPort.rootRemove({ expectedSessionId: sessionId, rootId: root.rootId });
      await reloadRoots();
      await model.reload();
      await Promise.all([actors.reload(), series.reload(), studios.reload(), tags.reload()]);
      reloadFacets();
    } catch {
      setRoots(oldRoots);
      model.setWorks(oldWorks);
      setPageError(zhCN.library.removeFailed);
    }
  };

  // H0-L29: one memoised pass per data change instead of an O(n²) rebuild on
  // every render (thumbnail publishes re-render the page through the store).
  const cardDetails = useMemo(() => {
    const details = buildCardDetails(model.works, entries, summaries);
    for (const work of model.works) {
      if (work.hasSubtitle) {
        details[work.folderId] = { ...details[work.folderId], subtitleBadge: <SubtitleBadge /> };
      }
    }
    return details;
  }, [model.works, entries, summaries]);
  // LUR2-12: the shelves are only 继续观看 now; the old 最近加入 row repeated
  // the wall's own newest-first order and is gone.
  const shelves = shelfSections(model.works, summaries);
  const workCounts: Record<string, number> = {};
  for (const work of model.works) {
    workCounts[work.rootId] = (workCounts[work.rootId] ?? 0) + 1;
  }
  const openedWork = selectedWork
    ? model.works.find((item) => item.folderId === selectedWork)
    : undefined;
  const openedFolder = openedWork ? libraryWorkEntry(openedWork) : null;
  // H0-L32: 设为封面 shows the chosen still immediately; a failure rolls back.
  const openedDetail = useMemo(() => {
    const base = collectionWorkDetail.detail;
    if (!base || coverOverride?.folderId !== base.folderId) return base;
    return {
      ...base,
      cover: coverOverride.entryId
        ? { entryId: coverOverride.entryId, modifiedAt: coverOverride.modifiedAt, source: "manual" as const }
        : null,
    };
  }, [collectionWorkDetail.detail, coverOverride]);

  useEffect(() => { setCoverOverride(null); }, [selectedWork]);
  useEffect(() => { if (!job.progressVisible) setProgressOpen(false); }, [job.progressVisible]);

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

  const segmentItems = segmentModel.items;
  const coverFor = (folderId: string) => {
    const cover = summaries[folderId]?.cover;
    return cover ? thumbs.thumbnailUrls.get(cover.entryId) : thumbs.thumbnailUrls.get(folderId);
  };
  const recentFolderIds = prefs.segment === "series" || prefs.segment === "studios"
    ? [...new Set(segmentItems.flatMap((item) => item.recentFolderIds))]
    : [];
  const recentKey = recentFolderIds.join("\u0000");

  useEffect(() => {
    if (recentFolderIds.length > 0) {
      summaryModel.onVisibleIds(recentFolderIds);
    }
  }, [recentKey]);

  useEffect(() => {
    if (selectedWork) {
      return;
    }
    const visibleEntries = recentFolderIds.flatMap((folderId) => {
      const cover = summaries[folderId]?.cover;
      if (!cover) {
        return [];
      }
      return [driveEntryToListItem({
        id: cover.entryId,
        name: folderId,
        kind: "file" as const,
        category: cover.source === "videoFrame" ? "video" as const : "image" as const,
        sizeBytes: null,
        modifiedAt: cover.modifiedAt,
        starred: false,
      })];
    });
    const avatars = prefs.segment === "actors"
      ? actors.items.flatMap((item) => item.avatarEntryId ? [driveEntryToListItem({
        id: item.avatarEntryId,
        name: item.name,
        kind: "file" as const,
        category: "image" as const,
        sizeBytes: null,
        modifiedAt: null,
        starred: false,
      })] : [])
      : [];
    if (visibleEntries.length + avatars.length > 0) {
      thumbs.onVisibleEntriesChange([...visibleEntries, ...avatars]);
    }
  }, [prefs.segment, recentKey, summaries, actors.items, selectedWork]);

  const openCardContext = (entry: DriveEntry, anchor: HTMLElement, x: number, y: number) => {
    if (job.open) return;
    if (!selectedIds.includes(entry.id)) {
      setSelectedIds([entry.id]);
      selectionAnchorRef.current = entry.id;
    }
    setContext({ anchor, x, y });
  };

  const wall = <PosterWall
    labels={zhCN.shell.works.posterWall}
    entries={entries}
    summaries={summaries}
    thumbnailUrls={thumbs.thumbnailUrls}
    cardDetails={cardDetails}
    scrollSelector=".mp-library-panel"
    selectedIds={selected.map((work) => work.folderId)}
    onVisible={publishVisible}
    onOpen={(entry) => openWorkWithSave(entry.id)}
    onPlay={(entry) => openWorkWithSave(entry.id)}
    onSelect={selectOnWall}
    onClearSelection={() => { selectionAnchorRef.current = null; setSelectedIds([]); }}
    onContext={openCardContext}
    {...(restoreAnchor ? { restoreAnchor } : {})}
    loading={model.loading}
    onLoadMore={model.nextCursor ? () => void model.loadNext() : undefined}
  />;

  const facetBar = <FacetBar
    filter={filter}
    facets={facets}
    onChange={setFacetFilter}
    sort={prefs.sort}
    onSort={changeSort}
    total={model.total}
    {...stateCounts}
    onPickerSearch={onPickerSearch}
  />;
  const worksRoot = <>
    {!hasActiveLibraryFilter(filter) && shelves.length > 0 && (
      <div className="mp-library-shelves">
        {shelves.map((section) => <Shelf
          key={section.key}
          title={section.title}
          works={section.works}
          summaries={summaries}
          thumbnailUrls={thumbs.thumbnailUrls}
          cardDetails={cardDetails}
          selectedIds={selected.map((work) => work.folderId)}
          onOpen={openWorkWithSave}
          onSelect={selectFrom(section.works.map((work) => work.folderId))}
          onContext={openCardContext}
        />)}
      </div>
    )}
    <SelectionActionBar open={selected.length > 0 && !job.open} groups={actionGroups} />
    {wall}
  </>;

  const entityPage = entity && <>
    <EntityHeader entity={entity} count={entityCount} thumbnailUrls={thumbs.thumbnailUrls} trail={trail} onTrail={onTrail} />
    {facetBar}
    <SelectionActionBar open={selected.length > 0 && !job.open} groups={actionGroups} />
    {wall}
  </>;

  const entitySegment = <EntitySegment
    segment={prefs.segment === "series" || prefs.segment === "studios" || prefs.segment === "tags" ? prefs.segment : "actors"}
    items={segmentItems}
    total={segmentModel.total}
    query={entityQuery}
    sort={entitySort}
    onQuery={(value) => { changeEntityQuery(value); segmentModel.setQuery(value); }}
    onSort={setEntitySort}
    loading={segmentModel.loading}
    error={segmentModel.error}
    thumbnailUrls={thumbs.thumbnailUrls}
    coverFor={coverFor}
    onOpen={openEntityWithSave}
    onOpenTag={openTagWithSave}
    onRenameTag={(tag, anchor) => setRenameTag({ tag, anchor })}
    onDeleteTag={(tag, anchor) => setDeleteTag({ tag, anchor })}
  />;

  const empty = roots.length === 0 && model.works.length === 0
    ? <div className="mp-library-landing"><LibraryEmpty onImport={() => setDialogOpen(true)} /></div>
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
      ref={panelRef}
      className="mp-library-page mp-content-panel mp-library-panel"
      data-testid="library-content-panel"
      onMouseDown={blockMouseBack}
      onAuxClick={blockMouseBack}
      onMouseUp={onMouseBack}
      onScroll={(event) => {
        event.currentTarget.dataset.scrolled = String(event.currentTarget.scrollTop > 2);
        if (!selectedWork && !entityKey) scrollByTab.current.set(tabKey, event.currentTarget.scrollTop);
        if (prefs.segment !== "works" && prefs.segment !== "collections" &&
            event.currentTarget.scrollHeight - event.currentTarget.scrollTop - event.currentTarget.clientHeight < event.currentTarget.clientHeight * 2) {
          void segmentModel.loadNext();
        }
      }}
    >
      {job.open && <ScrapePanel job={job} />}
      <LibraryImportAction host={toolbarActionsHost} active={active && !compact && prefs.segment !== "collections"}
        onImport={() => setDialogOpen(true)} />
      <StickyPageHeader className="mp-library-sticky">
        <div className="mp-library-sticky-inner">
        <LibraryHeader
          selection={<SelectionSummary count={selected.length} text={zhCN.library.scrape.selected(selected.length)}
            clearLabel={zhCN.bubble.clearSelection} onClear={() => setSelectedIds([])} />}
          selectionCount={selected.length}
          selectionLabel={zhCN.library.scrape.selected(selected.length)}
          progress={<ScrapeProgress job={job} disabled={job.busy} open={progressOpen} onOpenChange={setProgressOpen} />}
          onScrapeAll={!job.busy && prefs.segment === "works" && !selectedWork && !entity && stateCounts.unscraped > 0 && !job.open
            ? () => void job.startPreview() : undefined}
          meta={headerMeta}
          segment={prefs.segment}
          onSegment={changeTab}
          onManage={(anchor) => setMenuAnchor(menuAnchor ? null : anchor)}
          manageExpanded={Boolean(menuAnchor)}
        />
        {showFacet && facetBar}
        </div>
      </StickyPageHeader>
      {menuAnchor && (
        <DriveMenu
          className="mp-library-root-menu"
          label={zhCN.library.libraryOperations}
          anchor={menuAnchor}
          placement="bottom-end"
          offset={4}
          onClose={() => setMenuAnchor(null)}
        >
          {/* R-LIB6: a compact window keeps 导入… in the header's ··· menu. */}
          {compact && prefs.segment !== "collections" && <button type="button" role="menuitem" onClick={() => {
            setMenuAnchor(null);
            setDialogOpen(true);
          }}>{zhCN.library.import}</button>}
          {job.ops.length > 0 && !job.open && <button type="button" role="menuitem" onClick={() => {
            setMenuAnchor(null);
            setProgressOpen(true);
          }}>{zhCN.library.scrape.viewIncompleteWrites(job.ops.length)}</button>}
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              setMenuAnchor(null);
              setManageOpen(true);
            }}
          >
            {zhCN.library.manageRoots}
          </button>
        </DriveMenu>
      )}
      {context && selected.length > 0 && <DriveMenu className="mp-context-menu"
        label={zhCN.library.scrape.start} anchor={context.anchor} point={{ x: context.x, y: context.y }}
        onClose={() => setContext(null)}>
        <SelectionActionMenuItems groups={actionGroups} />
      </DriveMenu>}
      {!job.open && job.error && <p role="alert" className="mp-library-error">{job.error}</p>}
      {notice && <p className="mp-library-notice" role="status">{notice}</p>}
      {pageError && (
        <p className="mp-library-error" role="alert">
          {pageError}
        </p>
      )}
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
              metadataSection={detail
                ? <MetadataSection
                  detail={detail}
                  subtitleCount={openedWork.subtitleCount}
                  subtitleNames={subtitleNames}
                  subtitleStatus={job.subtitleStates[openedWork.folderId]}
                  onRetrySubtitle={() => void job.findSubtitle([openedWork.folderId])}
                  thumbnailUrls={thumbs.thumbnailUrls}
                  tagOptions={tagOptions}
                  port={libraryPort}
                  sessionId={sessionId}
                  onOpenEntity={openEntityRefWithSave}
                  onOpenTag={openTagWithSave}
                  onChanged={refreshTagSurfaces}
                />
                : detailError ? <p className="mp-library-error" role="alert">{detailError}</p> : null}
              saveCode={async (code) => {
                setPageError("");
                const previous = detail;
                model.setWorks((list) => list.map((work) => work.folderId === selectedWork ? { ...work, manualCode: code } : work));
                setDetail((current) => current ? { ...current, manualCode: code } : current);
                try {
                  await libraryPort.setManualCode({ expectedSessionId: sessionId, folderId: selectedWork, code });
                } catch {
                  model.setWorks((list) => list.map((work) => work.folderId === selectedWork ? openedWork : work));
                  setDetail(previous);
                  setPageError(zhCN.library.scrape.saveFailed);
                }
              }}
              work={openedWork}
              folder={openedFolder}
              detail={openedDetail}
              summary={summaries[selectedWork]}
              thumbnails={thumbs.thumbnailUrls}
              onVisibleThumbnails={(visible) => {
                const avatars = (detail?.actors ?? []).flatMap((actor) => actor.avatarEntryId ? [driveEntryToListItem({
                  id: actor.avatarEntryId,
                  name: actor.name,
                  kind: "file" as const,
                  category: "image" as const,
                  sizeBytes: null,
                  modifiedAt: null,
                  starred: false,
                })] : []);
                thumbs.onVisibleEntriesChange([...visible.map(driveEntryToListItem), ...avatars]);
              }}
              onPlay={(video, autoResume) => onOpenMedia?.(video, autoResume)}
              onRevealWorkFolder={onRevealWorkFolder}
              onDownloadWork={onDownloadWork}
              onAddWorkToCollection={onAddWorkToCollection}
              onOpenStill={(entry) => onOpenMedia?.(entry)}
              onSetCover={(imageEntryId) => {
                if (!worksPort) {
                  return;
                }
                // H0-L32/UX-01: the cover changes in the same frame; a failed
                // write restores the previous cover and reports in the page.
                const previous = coverOverride;
                setPageError("");
                const still = collectionWorkDetail.detail?.stills.find((entry) => entry.id === imageEntryId);
                setCoverOverride({ folderId: selectedWork, entryId: imageEntryId, modifiedAt: still?.modifiedAt ?? null });
                void worksPort
                  .setWorkCover({ expectedSessionId: sessionId, folderId: selectedWork, imageEntryId })
                  .then(() => {
                    collectionWorkDetail.refresh();
                    summaryModel.refreshAffected([selectedWork]);
                  })
                  .catch(() => {
                    setCoverOverride(previous);
                    setPageError(zhCN.library.metadata.coverFailed);
                  });
              }}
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
      <LibraryRootsDialog
        open={dialogOpen}
        sessionId={sessionId}
        accountKey={accountKey}
        listDirectory={drivePort.listDirectory}
        libraryPort={libraryPort}
        onClose={() => setDialogOpen(false)}
        onConfirm={(ids) => void importRoots(ids)}
      />
      <LibraryManageDialog
        open={manageOpen}
        roots={roots}
        locations={rootLocations}
        workCounts={workCounts}
        onClose={() => setManageOpen(false)}
        onRemove={(root) => void removeRoot(root)}
        onImport={() => setDialogOpen(true)}
      />
      <TagRenameDialog
        open={Boolean(renameTag)}
        tag={renameTag?.tag ?? null}
        port={libraryPort}
        sessionId={sessionId}
        originElement={renameTag?.anchor ?? null}
        onClose={() => setRenameTag(null)}
        onSaved={() => { setRenameTag(null); void refreshTagSurfaces(); void model.reload(); }}
      />
      <TagDeleteDialog
        open={Boolean(deleteTag)}
        tag={deleteTag?.tag ?? null}
        port={libraryPort}
        sessionId={sessionId}
        originElement={deleteTag?.anchor ?? null}
        onClose={() => setDeleteTag(null)}
        onSaved={() => { setDeleteTag(null); void refreshTagSurfaces(); void model.reload(); }}
      />
      <BatchTagDialog
        open={batchOpen}
        works={selectedWorks}
        port={libraryPort}
        sessionId={sessionId}
        tagOptions={tagOptions}
        originElement={batchAnchor}
        onClose={() => setBatchOpen(false)}
        onSaved={() => { onPublishFeedback(zhCN.library.metadata.batchSaved, "check"); refreshTagSurfaces(); }}
      />
    </main>
  );
}

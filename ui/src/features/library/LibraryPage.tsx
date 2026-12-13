import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Icon, SelectionSummary, SelectionActionBar, SelectionActionMenuItems } from "../../components";
import { useScrapeJob } from "./hooks/useScrapeJob";
import { ScrapePanel } from "./components/ScrapePanel";
import { DriveMenu } from "../../components/DriveMenu";
import { useThumbnails, type ThumbnailPort } from "../../components/useThumbnails";
import { driveEntryToListItem } from "../../components/works/driveEntryToListItem";
import { PosterWall } from "../../components/works/PosterWall";
import { useWorkSummaries } from "../../components/works/useWorkSummaries";
import { useWorkDetail } from "../../components/works/useWorkDetail";
import type { ImportBrowserOptions } from "../../components/import/useImportBrowser";
import type {
  LibraryEntity,
  LibraryEntityKind,
  LibraryEntityRef,
  LibraryEntitySort,
  LibraryFacetFilter,
  LibraryFacetValue,
  LibraryPort,
  LibraryRoot,
  LibrarySort,
  LibraryWorkDetail,
  LibraryWorkState,
} from "../../domain/library";
import { applyEntityToFilter, backTarget, libraryWorkEntry, removeEntityFromFilter } from "../../domain/library";
import type { CollectionWorksPort, WorkSummary } from "../../domain/collectionWorks";
import { zhCN } from "../../locales/zh-CN";
import { useLibraryPrefs, type LibrarySegment } from "./hooks/useLibraryPrefs";
import { useLibraryWorks } from "./hooks/useLibraryWorks";
import { useFacets } from "./hooks/useFacets";
import { useEntities } from "./hooks/useEntities";
import { applyPosterSelection, hasActiveLibraryFilter } from "./domain/facetQuery";
import { buildCardDetails } from "./domain/cardDetails";
import { rootsSnapshot } from "./domain/snapshot";
import { LibraryHeader } from "./components/LibraryHeader";
import { FacetBar } from "./components/FacetBar";
import { Shelf } from "./components/Shelf";
import { LibraryRootsDialog } from "./components/LibraryRootsDialog";
import { LibraryManageDialog } from "./components/LibraryManageDialog";
import { LibraryWorkRoute } from "./components/LibraryWorkRoute";
import { LibraryEmpty } from "./components/LibraryEmpty";
import { ActorGrid } from "./components/ActorGrid";
import { EntityCardGrid } from "./components/EntityCardGrid";
import { EntityHeader } from "./components/EntityHeader";
import { TagList } from "./components/TagList";
import { MetadataSection } from "./components/MetadataSection";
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
  collectionsContent: (active: boolean) => ReactNode;
  onPublishFeedback: (message: string, icon?: "check" | "alert") => void;
}

const EMPTY_FILTER: LibraryFacetFilter = {
  actorIds: [],
  tagIds: [],
  directorIds: [],
  seriesId: null,
  studioId: null,
  labelId: null,
  state: null,
};

const SHELF_LIMIT = 12;

const SEGMENT_LABEL: Record<LibrarySegment, string> = {
  works: zhCN.library.segments.works,
  actors: zhCN.library.segments.actors,
  series: zhCN.library.segments.series,
  studios: zhCN.library.segments.studios,
  tags: zhCN.library.segments.tags,
  collections: zhCN.library.segments.collections,
};

function segmentForKind(kind: LibraryEntityKind): LibrarySegment {
  switch (kind) {
    case "actor": return "actors";
    case "series": return "series";
    case "studio":
    case "label": return "studios";
    case "tag": return "tags";
    default: return "works";
  }
}

function entityInFilter(filter: LibraryFacetFilter, entity: LibraryEntity): boolean {
  switch (entity.kind) {
    case "actor": return filter.actorIds.includes(entity.entityId);
    case "tag": return filter.tagIds.includes(entity.entityId);
    case "director": return filter.directorIds.includes(entity.entityId);
    case "series": return filter.seriesId === entity.entityId;
    case "studio": return filter.studioId === entity.entityId;
    case "label": return filter.labelId === entity.entityId;
    default: return false;
  }
}

function optimisticRoots(current: LibraryRoot[], folderIds: string[]): LibraryRoot[] {
  const known = new Set(current.map((root) => root.rootId));
  const added = folderIds
    .filter((rootId) => !known.has(rootId))
    .map((rootId) => ({ rootId, contentKind: "jav" as const, addedAtMs: Date.now() }));
  return [...current, ...added];
}

function focusTitle() {
  requestAnimationFrame(() => {
    const node = document.querySelector<HTMLElement>(".mp-lib-entity-header h1, .mp-work-heading h1, .mp-library-title-row h1");
    if (node) {
      node.tabIndex = -1;
      node.focus({ preventScroll: true });
    }
  });
}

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
}: Props) {
  const prefs = useLibraryPrefs(accountKey);
  const [filter, setFilter] = useState(EMPTY_FILTER);
  const [roots, setRoots] = useState<LibraryRoot[]>(() => rootsSnapshot.read(accountKey));
  const [dialogOpen, setDialogOpen] = useState(false);
  const [manageOpen, setManageOpen] = useState(false);
  const [menuAnchor, setMenuAnchor] = useState<HTMLButtonElement | null>(null);
  const [pageError, setPageError] = useState("");
  const [selectedWork, setSelectedWork] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [stateCounts, setStateCounts] = useState({ unscraped: 0, failed: 0 });
  const [rootLocations, setRootLocations] = useState<Record<string, { name: string; path: string }>>({});
  const [entity, setEntity] = useState<LibraryEntity | null>(null);
  const [entitySort, setEntitySort] = useState<LibraryEntitySort>("count");
  const [entityQuery, setEntityQuery] = useState("");
  const [detail, setDetail] = useState<LibraryWorkDetail | null>(null);
  const [detailError, setDetailError] = useState("");
  const [renameTag, setRenameTag] = useState<{ tag: LibraryEntity; anchor: HTMLElement | null } | null>(null);
  const [deleteTag, setDeleteTag] = useState<{ tag: LibraryEntity; anchor: HTMLElement | null } | null>(null);
  const [batchOpen, setBatchOpen] = useState(false);
  const [batchAnchor, setBatchAnchor] = useState<HTMLElement | null>(null);
  const wallScroll = useRef({ top: 0, card: null as HTMLElement | null });

  const activeFilter = useMemo(() => filter, [filter]);
  const model = useLibraryWorks(libraryPort, sessionId, accountKey, activeFilter, prefs.sort);
  const job = useScrapeJob(libraryPort, sessionId, model.reload, model.works);
  const { facets, reload: reloadFacets } = useFacets(libraryPort, sessionId, activeFilter);
  const actors = useEntities(libraryPort, sessionId, "actor", entitySort);
  const series = useEntities(libraryPort, sessionId, "series", entitySort);
  const studios = useEntities(libraryPort, sessionId, "studio", entitySort);
  const tags = useEntities(libraryPort, sessionId, "tag", entitySort);
  const [context, setContext] = useState<{ anchor: HTMLElement; left: number; top: number } | null>(null);
  const selected = model.works.filter((work) => selectedIds.includes(work.folderId));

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
  ];

  useEffect(() => {
    let live = true;
    const readCount = (state: LibraryWorkState) =>
      libraryPort
        .worksPage({
          expectedSessionId: sessionId,
          filter: { ...activeFilter, state: state === "noCode" ? "unscraped" : (state as "unscraped" | "failed") },
          sort: "added",
          limit: 1,
        })
        .then((page) => page.total);
    void Promise.all([readCount("unscraped"), readCount("failed")])
      .then(([unscraped, failed]) => {
        if (live) {
          setStateCounts({ unscraped, failed });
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
    model.works,
    sessionId,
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
    return () => { live = false; };
  }, [libraryPort, selectedWork, sessionId]);

  useEffect(() => {
    if (entity && !entityInFilter(filter, entity)) {
      setEntity(null);
    }
  }, [entity, filter]);

  const entries = useMemo(() => model.works.map(libraryWorkEntry), [model.works]);
  const summaryModel = useWorkSummaries(worksPort, sessionId, entries);
  const summaries = summaryModel.summaries as Record<string, WorkSummary>;
  const collectionWorkDetail = useWorkDetail(worksPort, sessionId, selectedWork);
  const thumbs = useThumbnails({ sessionId, drivePort, upgrade: true });

  const publishVisible = useCallback(
    (start: number, end: number) => {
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
    [entries, summaries, summaryModel.onVisible, thumbs.onVisibleEntriesChange, entity],
  );

  const reloadRoots = useCallback(async () => {
    const next = await libraryPort.rootsList({ expectedSessionId: sessionId });
    setRoots(next);
    rootsSnapshot.write(accountKey, next);
  }, [accountKey, libraryPort, sessionId]);

  useEffect(() => {
    void reloadRoots().catch(() => undefined);
    let live = true;
    void libraryPort.syncNow({ expectedSessionId: sessionId }).then(([, added]) => {
      if (live && added) {
        void Promise.all([model.reload(), actors.reload(), series.reload(), studios.reload(), tags.reload(), reloadFacets()]);
      }
    }).catch(() => undefined);
    return () => { live = false; };
  }, [reloadRoots, libraryPort, sessionId]);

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

  useEffect(() => {
    const refresh = () => {
      void reloadRoots().catch(() => undefined);
    };
    const optimistic = (event: Event) => {
      const folderIds = (event as CustomEvent<{ folderIds: string[] }>).detail?.folderIds ?? [];
      setRoots((current) => {
        const next = optimisticRoots(current, folderIds);
        rootsSnapshot.write(accountKey, next);
        return next;
      });
    };
    const failed = (event: Event) => {
      const message = (event as CustomEvent<{ message?: string }>).detail?.message;
      if (message) {
        setPageError(message);
      }
    };
    window.addEventListener("mypikpak:library-roots-changed", refresh);
    window.addEventListener("mypikpak:library-roots-optimistic", optimistic);
    window.addEventListener("mypikpak:library-import-failed", failed);
    return () => {
      window.removeEventListener("mypikpak:library-roots-changed", refresh);
      window.removeEventListener("mypikpak:library-roots-optimistic", optimistic);
      window.removeEventListener("mypikpak:library-import-failed", failed);
    };
  }, [accountKey, reloadRoots]);

  const importRoots = async (ids: string[]) => {
    const previous = roots;
    setRoots(optimisticRoots(roots, ids));
    setPageError("");
    setDialogOpen(false);
    try {
      const result = await libraryPort.rootsImport({
        expectedSessionId: sessionId,
        folderIds: ids,
        contentKind: "jav",
      });
      try {
        await libraryPort.syncNow({ expectedSessionId: sessionId });
      } catch {
        /* the observer also refreshes after import */
      }
      await Promise.all([reloadRoots(), model.reload(), job.refreshOps(), actors.reload(), series.reload(), studios.reload(), tags.reload(), reloadFacets()]);
      onPublishFeedback(zhCN.library.importedRoots(result.added), "check");
      const discovered = await libraryPort.worksPage({
        expectedSessionId: sessionId,
        filter: EMPTY_FILTER,
        sort: "added",
        limit: 96,
      });
      const unscraped = discovered.works.filter(
        (work) => work.state === "unscraped" || work.state === "noCode",
      ).length;
      onPublishFeedback(zhCN.library.discoveredWorks(discovered.total, unscraped), "check");
    } catch {
      setRoots(previous);
      setPageError(zhCN.library.importFailed);
      onPublishFeedback(zhCN.library.importFailed, "alert");
    }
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

  const openWork = (id: string) => {
    wallScroll.current.top =
      document.querySelector<HTMLElement>(".mp-library-panel")?.scrollTop ?? 0;
    wallScroll.current.card = document.querySelector<HTMLElement>(
      `.mp-work-poster-card[data-work-id="${CSS.escape(id)}"]`,
    );
    setSelectedIds([]);
    setSelectedWork(id);
  };

  const closeWork = () => {
    setSelectedWork(null);
    requestAnimationFrame(() => {
      const panel = document.querySelector<HTMLElement>(".mp-library-panel");
      if (panel) {
        panel.scrollTop = wallScroll.current.top;
      }
      wallScroll.current.card?.focus({ preventScroll: true });
    });
  };

  const exitEntity = () => {
    if (!entity) return;
    setFilter(removeEntityFromFilter(filter, entity.kind));
    setEntity(null);
    setSelectedIds([]);
    focusTitle();
  };

  const goBack = () => {
    const target = backTarget({ work: selectedWork, entity });
    if (target === "work") {
      closeWork();
    } else if (target === "entity") {
      exitEntity();
    }
  };

  useEffect(() => {
    if (!selectedWork && !entity) {
      return;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.altKey && event.key === "ArrowLeft") {
        event.preventDefault();
        goBack();
      }
    };
    const onPopState = () => goBack();
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("popstate", onPopState);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("popstate", onPopState);
    };
  });

  const openEntity = (value: LibraryEntity) => {
    setSelectedIds([]);
    setSelectedWork(null);
    setEntityQuery("");
    prefs.setSegment(segmentForKind(value.kind));
    setEntity(value);
    setFilter(applyEntityToFilter(EMPTY_FILTER, value.kind, value.entityId));
    focusTitle();
  };

  const openEntityRef = (kind: LibraryEntityKind, ref: LibraryEntityRef) => {
    const known = kind === "actor" ? actors.items
      : kind === "series" ? series.items
      : kind === "studio" ? studios.items
      : kind === "tag" ? tags.items
      : [];
    const found = known.find((item) => item.entityId === ref.entityId);
    openEntity(found ?? {
      entityId: ref.entityId,
      kind,
      name: ref.name,
      count: 0,
      avatarEntryId: ref.avatarEntryId,
      recentFolderIds: [],
    });
  };

  const openTag = (tag: { entityId: number; name: string }) => {
    setSelectedWork(null);
    setSelectedIds([]);
    setEntity(null);
    prefs.setSegment("works");
    setFilter(applyEntityToFilter(EMPTY_FILTER, "tag", tag.entityId));
    focusTitle();
  };

  const openFilteredWorks = (sort: LibrarySort) => {
    setSelectedWork(null);
    setSelectedIds([]);
    setEntity(null);
    prefs.setSegment("works");
    prefs.setSort(sort);
    setFilter(EMPTY_FILTER);
    focusTitle();
  };

  const changeSegment = (segment: LibrarySegment) => {
    if (job.open) job.cancelPreview();
    prefs.setSegment(segment);
    setSelectedWork(null);
    setSelectedIds([]);
    setEntity(null);
    setEntityQuery("");
    setFilter(EMPTY_FILTER);
    focusTitle();
  };

  const cardDetails = buildCardDetails(model.works, entries, summaries);
  const recentWorks = model.works.slice(0, SHELF_LIMIT);
  const continueWorks = model.works
    .filter((work) => Boolean(summaries[work.folderId]?.resume))
    .sort((a, b) => b.discoveredAtMs - a.discoveredAtMs)
    .slice(0, SHELF_LIMIT);
  const workCounts: Record<string, number> = {};
  for (const work of model.works) {
    workCounts[work.rootId] = (workCounts[work.rootId] ?? 0) + 1;
  }
  const openedWork = selectedWork
    ? model.works.find((item) => item.folderId === selectedWork)
    : undefined;
  useEffect(() => {
    if (selectedWork && !openedWork && !model.loading) setSelectedWork(null);
  }, [selectedWork, openedWork, model.loading]);
  const openedFolder = openedWork ? libraryWorkEntry(openedWork) : null;

  const segmentModel = prefs.segment === "actors" ? actors
    : prefs.segment === "series" ? series
    : prefs.segment === "studios" ? studios
    : tags;
  const query = entityQuery.trim().normalize("NFKC").toLocaleLowerCase();
  const segmentItems = segmentModel.items.filter((item) => !query || item.name.normalize("NFKC").toLocaleLowerCase().includes(query));
  const segmentSearch = prefs.segment === "actors" ? zhCN.library.entities.search.actor
    : prefs.segment === "series" ? zhCN.library.entities.search.series
    : prefs.segment === "studios" ? zhCN.library.entities.search.studio
    : zhCN.library.entities.search.tag;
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

  const wall = <PosterWall
    entries={entries}
    summaries={summaries}
    thumbnailUrls={thumbs.thumbnailUrls}
    cardDetails={cardDetails}
    scrollSelector=".mp-library-panel"
    selectedIds={selected.map((work) => work.folderId)}
    onVisible={publishVisible}
    onOpen={(entry) => openWork(entry.id)}
    onPlay={(entry) => openWork(entry.id)}
    onSelect={(id, modifiers) =>
      setSelectedIds((ids) =>
        applyPosterSelection(ids, id, modifiers, entries.map((entry) => entry.id)),
      )
    }
    onClearSelection={() => setSelectedIds([])}
    onContext={(entry, anchor, x, y) => {
      if (job.open) return;
      if (!selectedIds.includes(entry.id)) setSelectedIds([entry.id]);
      setContext({ anchor, left: Math.min(x, window.innerWidth - 230), top: Math.min(y, window.innerHeight - 64) });
    }}
  />;

  const facetBar = <FacetBar
    filter={filter}
    facets={facets}
    onChange={(value) => {
      setSelectedIds([]);
      setFilter(value);
    }}
    sort={prefs.sort}
    onSort={prefs.setSort}
    total={model.total}
    {...stateCounts}
  />;

  const worksRoot = <>
    {!hasActiveLibraryFilter(filter) && (
      <div className="mp-library-shelves">
        <Shelf
          title="继续观看"
          works={continueWorks}
          summaries={summaries}
          thumbnailUrls={thumbs.thumbnailUrls}
          cardDetails={cardDetails}
          onOpen={openWork}
        />
        <Shelf
          title="最近加入"
          works={recentWorks}
          summaries={summaries}
          thumbnailUrls={thumbs.thumbnailUrls}
          cardDetails={cardDetails}
          onOpen={openWork}
        />
      </div>
    )}
    {facetBar}
    <SelectionActionBar open={selected.length > 0 && !job.open} groups={actionGroups} />
    {wall}
  </>;

  const entityPage = entity && <>
    <EntityHeader entity={entity} thumbnailUrls={thumbs.thumbnailUrls} onBack={exitEntity} />
    {facetBar}
    <SelectionActionBar open={selected.length > 0 && !job.open} groups={actionGroups} />
    {wall}
  </>;

  const entitySegment = <>
    <div className="mp-library-entity-tools">
      <input className="mp-lib-search" value={entityQuery} aria-label={segmentSearch}
        placeholder={segmentSearch} onChange={(event) => setEntityQuery(event.target.value)} />
      <span className="mp-library-entity-total">{zhCN.library.entities.resultTotal(segmentModel.total)}</span>
      <button type="button" className="mp-library-sort-pill"
        onClick={() => setEntitySort(entitySort === "count" ? "name" : "count")}>
        {entitySort === "count" ? zhCN.library.entities.sortByCount : zhCN.library.entities.sortByName} ▾
      </button>
    </div>
    {segmentModel.error && <p className="mp-library-error" role="alert">{segmentModel.error}</p>}
    {segmentItems.length === 0
      ? <p className="mp-lib-entities-empty">{zhCN.library.entities.empty}</p>
      : prefs.segment === "tags"
        ? <TagList items={segmentItems}
          onOpen={(tag) => openTag(tag)}
          onRename={(tag, anchor) => setRenameTag({ tag, anchor })}
          onDelete={(tag, anchor) => setDeleteTag({ tag, anchor })} />
        : prefs.segment === "actors"
          ? <ActorGrid items={segmentItems} thumbnailUrls={thumbs.thumbnailUrls} onOpen={openEntity} />
          : <EntityCardGrid items={segmentItems} coverFor={coverFor} onOpen={openEntity} />}
  </>;

  const empty = roots.length === 0 && model.works.length === 0
    ? <div className="mp-library-empty"><LibraryEmpty onImport={() => setDialogOpen(true)} /></div>
    : null;

  return (
    <main
      className="mp-library-page mp-content-panel mp-library-panel"
      data-testid="library-content-panel"
      onScroll={(event) => {
        event.currentTarget.dataset.scrolled = String(event.currentTarget.scrollTop > 2);
      }}
    >
      {job.open && <ScrapePanel job={job} />}
      <LibraryHeader
        selection={<SelectionSummary count={selected.length} text={zhCN.library.scrape.selected(selected.length)}
          clearLabel={zhCN.bubble.clearSelection} onClear={() => setSelectedIds([])} />}
        onScrapeAll={!job.busy && prefs.segment === "works" && !selectedWork && !entity && stateCounts.unscraped > 0 && !job.open
          ? () => void job.startPreview() : undefined}
        total={model.total}
        hasRoots={roots.length > 0}
        segment={prefs.segment}
        onSegment={changeSegment}
        onImport={() => setDialogOpen(true)}
        onManage={(anchor) => setMenuAnchor(menuAnchor ? null : anchor)}
        manageExpanded={Boolean(menuAnchor)}
      />
      {menuAnchor && (
        <DriveMenu
          className="mp-library-root-menu"
          label="影库操作"
          anchor={menuAnchor}
          position={{
            left: Math.max(0, menuAnchor.getBoundingClientRect().right - 220),
            top: menuAnchor.getBoundingClientRect().bottom + 4,
          }}
          onClose={() => setMenuAnchor(null)}
        >
          {job.ops.length > 0 && !job.open && <button type="button" role="menuitem" onClick={() => {
            setMenuAnchor(null);
            void job.startPreview([]);
          }}>{zhCN.library.scrape.incomplete}</button>}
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
        label={zhCN.library.scrape.start} anchor={context.anchor} position={context}
        onClose={() => setContext(null)}>
        <SelectionActionMenuItems groups={actionGroups} />
      </DriveMenu>}
      {!job.open && job.error && <p role="alert" className="mp-library-error">{job.error}</p>}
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
        {empty ?? (selectedWork
          ? (openedWork && openedFolder
            ? <LibraryWorkRoute
              key={openedWork.folderId}
              job={job}
              middleLabel={entity?.name ?? SEGMENT_LABEL[prefs.segment]}
              metadataSection={detail
                ? <MetadataSection
                  detail={detail}
                  thumbnailUrls={thumbs.thumbnailUrls}
                  tagOptions={tagOptions}
                  port={libraryPort}
                  sessionId={sessionId}
                  onOpenEntity={openEntityRef}
                  onOpenTag={openTag}
                  onOpenWorks={openFilteredWorks}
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
              detail={collectionWorkDetail.detail}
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
              onBack={goBack}
              onPlay={(video, autoResume) => onOpenMedia?.(video, autoResume)}
              onSetCover={(imageEntryId) => {
                if (!worksPort) {
                  return;
                }
                void worksPort
                  .setWorkCover({ expectedSessionId: sessionId, folderId: selectedWork, imageEntryId })
                  .then(() => collectionWorkDetail.refresh());
              }}
            />
            : null)
          : entity
            ? entityPage
            : prefs.segment === "works"
              ? worksRoot
              : entitySegment)}
        {model.loading && prefs.segment === "works" && !selectedWork && !entity && (
          <span className="mp-library-loading" role="status">
            正在更新影库…
          </span>
        )}
      </div>
      <div
        className="mp-library-collections"
        style={{ display: prefs.segment === "collections" ? "flex" : "none" }}
        aria-hidden={prefs.segment !== "collections" || undefined}
        inert={prefs.segment !== "collections"}
      >
        {collectionsContent(prefs.segment === "collections")}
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
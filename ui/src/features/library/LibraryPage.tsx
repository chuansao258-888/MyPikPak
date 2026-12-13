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
  LibraryFacetFilter,
  LibraryPort,
  LibraryRoot,
  LibraryWorkState,
} from "../../domain/library";
import { libraryWorkEntry } from "../../domain/library";
import type { CollectionWorksPort, WorkSummary } from "../../domain/collectionWorks";
import { zhCN } from "../../locales/zh-CN";
import { useLibraryPrefs } from "./hooks/useLibraryPrefs";
import { useLibraryWorks } from "./hooks/useLibraryWorks";
import { useFacets } from "./hooks/useFacets";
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
import "./library.css";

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
  seriesId: null,
  studioId: null,
  labelId: null,
  state: null,
};

const SHELF_LIMIT = 12;

function optimisticRoots(current: LibraryRoot[], folderIds: string[]): LibraryRoot[] {
  const known = new Set(current.map((root) => root.rootId));
  const added = folderIds
    .filter((rootId) => !known.has(rootId))
    .map((rootId) => ({ rootId, contentKind: "jav" as const, addedAtMs: Date.now() }));
  return [...current, ...added];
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
  const wallScroll = useRef({ top: 0, card: null as HTMLElement | null });

  const activeFilter = useMemo(() => filter, [filter]);
  const model = useLibraryWorks(libraryPort, sessionId, accountKey, activeFilter, prefs.sort);
  const job = useScrapeJob(libraryPort, sessionId, model.reload, model.works);
  const [context, setContext] = useState<{ anchor: HTMLElement; left: number; top: number } | null>(null);
  const selected = model.works.filter((work) => selectedIds.includes(work.folderId));
  function scrapeSelection() {
    setContext(null);
    setSelectedIds([]);
    void job.startPreview(selected);
  }
  const scrapeActions = [[{
    id: "scrape",
    label: zhCN.library.scrape.start,
    icon: <Icon name="search" />,
    onSelect: scrapeSelection,
    disabled: job.busy,
  }]];
  useFacets(libraryPort, sessionId, activeFilter);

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
    activeFilter.seriesId,
    activeFilter.studioId,
    activeFilter.labelId,
    libraryPort,
    model.works,
    sessionId,
  ]);

  const entries = useMemo(() => model.works.map(libraryWorkEntry), [model.works]);
  const summaryModel = useWorkSummaries(worksPort, sessionId, entries);
  const summaries = summaryModel.summaries as Record<string, WorkSummary>;
  const workDetail = useWorkDetail(worksPort, sessionId, selectedWork);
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
      thumbs.onVisibleEntriesChange(visible);
    },
    [entries, summaries, summaryModel.onVisible, thumbs.onVisibleEntriesChange],
  );

  const reloadRoots = useCallback(async () => {
    const next = await libraryPort.rootsList({ expectedSessionId: sessionId });
    setRoots(next);
    rootsSnapshot.write(accountKey, next);
  }, [accountKey, libraryPort, sessionId]);

  useEffect(() => {
    void reloadRoots().catch(() => undefined);
    // Revalidate after the snapshot paints. Only discovery changes need a second page read.
    let live = true;
    void libraryPort.syncNow({ expectedSessionId: sessionId }).then(([, added]) => {
      if (live && added) return model.reload();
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
      await Promise.all([reloadRoots(), model.reload(), job.refreshOps()]);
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

  const returnToWall = () => {
    setSelectedWork(null);
    requestAnimationFrame(() => {
      const panel = document.querySelector<HTMLElement>(".mp-library-panel");
      if (panel) {
        panel.scrollTop = wallScroll.current.top;
      }
      wallScroll.current.card?.focus({ preventScroll: true });
    });
  };

  useEffect(() => {
    if (!selectedWork) {
      return;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.altKey && event.key === "ArrowLeft") {
        event.preventDefault();
        returnToWall();
      }
    };
    const onPopState = () => returnToWall();
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("popstate", onPopState);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("popstate", onPopState);
    };
  }, [selectedWork]);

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
        onScrapeAll={!job.busy && prefs.segment === "works" && !selectedWork && stateCounts.unscraped > 0 && !job.open
          ? () => void job.startPreview() : undefined}
        total={model.total}
        hasRoots={roots.length > 0}
        segment={prefs.segment}
        onSegment={(segment) => {
          if (job.open) job.cancelPreview();
          prefs.setSegment(segment);
          setSelectedWork(null);
          setSelectedIds([]);
        }}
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
        <SelectionActionMenuItems groups={scrapeActions} />
      </DriveMenu>}
      {!job.open && job.error && <p role="alert" className="mp-library-error">{job.error}</p>}
      {pageError && (
        <p className="mp-library-error" role="alert">
          {pageError}
        </p>
      )}
      <div
        className="mp-library-content"
        style={{ display: prefs.segment === "works" ? "flex" : "none" }}
        aria-hidden={prefs.segment !== "works" || undefined}
      >
        {roots.length === 0 && model.works.length === 0 ? (
          <div className="mp-library-empty">
            <LibraryEmpty onImport={() => setDialogOpen(true)} />
          </div>
        ) : (
          <>
            {!selectedWork && (
              <>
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
                <FacetBar
                  filter={filter}
                  onChange={(value) => {
                    setSelectedIds([]);
                    setFilter(value);
                  }}
                  sort={prefs.sort}
                  onSort={prefs.setSort}
                  total={model.total}
                  {...stateCounts}
                />
                <SelectionActionBar open={selected.length > 0 && !job.open} groups={scrapeActions} />
                <PosterWall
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
                />
              </>
            )}
            {openedWork && openedFolder && selectedWork && (
              <LibraryWorkRoute
                key={openedWork.folderId}
                job={job}
                saveCode={async (code) => {
                  setPageError("");
                  model.setWorks((list) => list.map((work) => work.folderId === selectedWork ? { ...work, manualCode: code } : work));
                  try {
                    await libraryPort.setManualCode({ expectedSessionId: sessionId, folderId: selectedWork, code });
                  } catch {
                    model.setWorks((list) => list.map((work) => work.folderId === selectedWork ? openedWork : work));
                    setPageError(zhCN.library.scrape.saveFailed);
                  }
                }}
                work={openedWork}
                folder={openedFolder}
                detail={workDetail.detail}
                summary={summaries[selectedWork]}
                thumbnails={thumbs.thumbnailUrls}
                onVisibleThumbnails={(visible) =>
                  thumbs.onVisibleEntriesChange(visible.map(driveEntryToListItem))
                }
                onBack={returnToWall}
                onPlay={(video, autoResume) => onOpenMedia?.(video, autoResume)}
                onSetCover={(imageEntryId) => {
                  if (!worksPort) {
                    return;
                  }
                  void worksPort
                    .setWorkCover({ expectedSessionId: sessionId, folderId: selectedWork, imageEntryId })
                    .then(() => workDetail.refresh());
                }}
              />
            )}
            {model.loading && (
              <span className="mp-library-loading" role="status">
                正在更新影库…
              </span>
            )}
          </>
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
    </main>
  );
}

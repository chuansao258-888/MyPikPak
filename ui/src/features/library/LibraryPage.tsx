import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { Button, Icon, Dialog } from "../../components";
import { DriveMenu } from "../../components/DriveMenu";
import { useThumbnails, type ThumbnailPort } from "../../components/useThumbnails";
import { driveEntryToListItem } from "../../components/works/driveEntryToListItem";
import { PosterWall } from "../../components/works/PosterWall";
import { WorkPage } from "../../components/works/WorkPage";
import { useWorkSummaries } from "../../components/works/useWorkSummaries";
import { useWorkDetail } from "../../components/works/useWorkDetail";
import type { ImportBrowserOptions } from "../../components/import/useImportBrowser";
import type { LibraryFacetFilter, LibraryPort, LibraryRoot, LibraryWorkState } from "../../domain/library";
import { libraryWorkEntry } from "../../domain/library";
import { useLibraryPrefs } from "./hooks/useLibraryPrefs";
import { useLibraryWorks } from "./hooks/useLibraryWorks";
import { useFacets } from "./hooks/useFacets";
import { hasActiveLibraryFilter } from "./domain/facetQuery";
import { LibrarySegments } from "./components/LibrarySegments";
import { FacetBar } from "./components/FacetBar";
import { Shelf } from "./components/Shelf";
import { LibraryRootsDialog } from "./components/LibraryRootsDialog";
import { LibraryEmpty } from "./components/LibraryEmpty";
import type { CollectionWorksPort, WorkSummary } from "../../domain/collectionWorks";
import "./library.css";

interface Props {
  libraryPort: LibraryPort; worksPort?: CollectionWorksPort; drivePort: Pick<ImportBrowserOptions, "listDirectory"> & ThumbnailPort; sessionId: string; accountKey: string;
  onOpenMedia?: (entry: { id: string; name: string; category: string }, autoResume?: boolean) => void;
  resolveFolder?: (id: string) => Promise<{ name: string; path: string }>;
  collectionsContent: (active: boolean) => ReactNode; onPublishFeedback: (message: string, icon?: "check" | "alert") => void;
}
const EMPTY_FILTER: LibraryFacetFilter = { actorIds: [], tagIds: [], seriesId: null, studioId: null, labelId: null, state: null };

export function LibraryPage({ libraryPort, worksPort, drivePort, sessionId, accountKey, onOpenMedia, resolveFolder, collectionsContent, onPublishFeedback }: Props) {
  const prefs = useLibraryPrefs(accountKey);
  const [filter, setFilter] = useState(EMPTY_FILTER);
  const [roots, setRoots] = useState<LibraryRoot[]>(() => { try { return JSON.parse(localStorage.getItem(`mypikpak:library:roots:${accountKey}`) ?? "[]") as LibraryRoot[]; } catch { return []; } });
  const [dialogOpen, setDialogOpen] = useState(false);
  const [manageOpen, setManageOpen] = useState(false);
  const [menuAnchor, setMenuAnchor] = useState<HTMLButtonElement | null>(null);
  const [pageError, setPageError] = useState("");
  const [selectedWork, setSelectedWork] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [stateCounts, setStateCounts] = useState({ unscraped: 0, failed: 0 });
  const [rootLocations, setRootLocations] = useState<Record<string, { name: string; path: string }>>({});
  const activeFilter = useMemo(() => filter, [filter]);
  const model = useLibraryWorks(libraryPort, sessionId, accountKey, activeFilter, prefs.sort);
  useFacets(libraryPort, sessionId, activeFilter);
  useEffect(() => {
    let live = true;
    const readCount = async (state: LibraryWorkState) => libraryPort.worksPage({ expectedSessionId: sessionId, filter: { ...activeFilter, state: state === "noCode" ? "unscraped" : state as "unscraped" | "failed" }, sort: "added", limit: 1 }).then((page) => page.total);
    void Promise.all([readCount("unscraped"), readCount("failed")]).then(([unscraped, failed]) => { if (live) setStateCounts({ unscraped, failed }); }).catch(() => undefined);
    return () => { live = false; };
  }, [activeFilter.actorIds, activeFilter.tagIds, activeFilter.seriesId, activeFilter.studioId, activeFilter.labelId, libraryPort, model.works.length, sessionId]);
  const entries = useMemo(() => model.works.map(libraryWorkEntry), [model.works]);
  const summaryModel = useWorkSummaries(worksPort, sessionId, entries);
  const summaries = summaryModel.summaries as Record<string, WorkSummary>;
  const workDetail = useWorkDetail(worksPort, sessionId, selectedWork);
  const thumbs = useThumbnails({ sessionId, drivePort, upgrade: true });
  const publishVisible = useCallback((start: number, end: number) => {
    summaryModel.onVisible(start, end);
    const visible = entries.slice(start, end + 1).map((entry) => {
      const cover = summaries[entry.id]?.cover;
      return cover ? driveEntryToListItem({ ...entry, id: cover.entryId, kind: "file", category: cover.source === "videoFrame" ? "video" : "image", modifiedAt: cover.modifiedAt }) : driveEntryToListItem(entry);
    });
    thumbs.onVisibleEntriesChange(visible);
  }, [entries, summaries, summaryModel.onVisible, thumbs.onVisibleEntriesChange]);
  const reloadRoots = useCallback(async () => {
    const next = await libraryPort.rootsList({ expectedSessionId: sessionId });
    setRoots(next); try { localStorage.setItem(`mypikpak:library:roots:${accountKey}`, JSON.stringify(next)); } catch { /* best effort snapshot */ }
  }, [accountKey, libraryPort, sessionId]);
  useEffect(() => { void reloadRoots().catch(() => undefined); }, [reloadRoots]);
  useEffect(() => {
    let active = true;
    if (!resolveFolder) return;
    void Promise.all(roots.map(async (root) => [root.rootId, await resolveFolder(root.rootId)] as const))
      .then((locations) => { if (active) setRootLocations(Object.fromEntries(locations)); })
      .catch(() => undefined);
    return () => { active = false; };
  }, [resolveFolder, roots]);
  useEffect(() => {
    const refresh = () => { void reloadRoots().catch(() => undefined); };
    const optimistic = (event: Event) => {
      const folderIds = (event as CustomEvent<{ folderIds: string[] }>).detail?.folderIds ?? [];
      setRoots((current) => {
        const next = [...current, ...folderIds.filter((id) => !current.some((root) => root.rootId === id)).map((rootId) => ({ rootId, contentKind: "jav" as const, addedAtMs: Date.now() }))];
        try { localStorage.setItem(`mypikpak:library:roots:${accountKey}`, JSON.stringify(next)); } catch { /* best effort snapshot */ }
        return next;
      });
    };
    window.addEventListener("mypikpak:library-roots-changed", refresh);
    window.addEventListener("mypikpak:library-roots-optimistic", optimistic);
    return () => { window.removeEventListener("mypikpak:library-roots-changed", refresh); window.removeEventListener("mypikpak:library-roots-optimistic", optimistic); };
  }, [accountKey, reloadRoots]);

  const importRoots = async (ids: string[]) => {
    const previous = roots;
    const optimistic = [...roots, ...ids.filter((id) => !roots.some((root) => root.rootId === id)).map((rootId) => ({ rootId, contentKind: "jav" as const, addedAtMs: Date.now() }))];
    setRoots(optimistic); setPageError(""); setDialogOpen(false);
    try {
      const result = await libraryPort.rootsImport({ expectedSessionId: sessionId, folderIds: ids, contentKind: "jav" });
      try { await libraryPort.syncNow({ expectedSessionId: sessionId }); } catch { /* observer also refreshes after import */ }
      await Promise.all([reloadRoots(), model.reload()]);
      onPublishFeedback(`已导入 ${result.added} 个文件夹`, "check");
      const discovered = await libraryPort.worksPage({ expectedSessionId: sessionId, filter: EMPTY_FILTER, sort: "added", limit: 96 });
      onPublishFeedback(`发现 ${discovered.total} 部作品，${discovered.works.filter((work) => work.state === "unscraped" || work.state === "noCode").length} 部未刮削`, "check");
    } catch {
      setRoots(previous); setPageError("导入影库文件夹失败，请重试"); onPublishFeedback("导入影库文件夹失败，请重试", "alert");
    }
  };
  const removeRoot = async (root: LibraryRoot) => {
    const oldRoots = roots; const oldWorks = model.works;
    setRoots(roots.filter((item) => item.rootId !== root.rootId)); model.setWorks(oldWorks.filter((work) => work.rootId !== root.rootId)); setManageOpen(false);
    try { await libraryPort.rootRemove({ expectedSessionId: sessionId, rootId: root.rootId }); await reloadRoots(); await model.reload(); }
    catch { setRoots(oldRoots); model.setWorks(oldWorks); setPageError("移除影库文件夹失败，已恢复原状态"); }
  };
  const wallScroll = useMemo(() => ({ top: 0, card: null as HTMLElement | null }), []);
  const openWork = (id: string) => {
    const card = document.querySelector<HTMLElement>(`.mp-work-poster-card[data-work-id="${CSS.escape(id)}"]`);
    wallScroll.top = document.querySelector<HTMLElement>(".mp-library-panel")?.scrollTop ?? 0;
    wallScroll.card = card;
    setSelectedIds([]);
    setSelectedWork(id);
  };
  const returnToWall = () => {
    setSelectedWork(null);
    requestAnimationFrame(() => {
      const panel = document.querySelector<HTMLElement>(".mp-library-panel");
      if (panel) panel.scrollTop = wallScroll.top;
      wallScroll.card?.focus({ preventScroll: true });
    });
  };
  useEffect(() => {
    if (!selectedWork) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.altKey && event.key === "ArrowLeft") { event.preventDefault(); returnToWall(); }
    };
    const onPopState = () => returnToWall();
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("popstate", onPopState);
    return () => { window.removeEventListener("keydown", onKeyDown); window.removeEventListener("popstate", onPopState); };
  }, [selectedWork]);
  const noRoots = roots.length === 0;
  const recentWorks = model.works.slice(0, 12);
  const continueWorks = model.works.filter((work) => Boolean(summaries[work.folderId]?.resume)).sort((a, b) => b.discoveredAtMs - a.discoveredAtMs).slice(0, 12);
  const cardDetails = Object.fromEntries(model.works.map((work) => [work.folderId, {
    displayCode: work.manualCode ?? work.code,
    displayTitle: work.title ?? entries.find((entry) => entry.id === work.folderId)?.name ?? work.folderId,
    displayMeta: `${work.manualCode ?? work.code ? "" : "无番号"}${work.manualCode ?? work.code ? "" : summaries[work.folderId]?.videoCount ? " · " : ""}${summaries[work.folderId]?.videoCount ? `${summaries[work.folderId]!.videoCount} 个视频${summaries[work.folderId]!.subtitleCount ? `，${summaries[work.folderId]!.subtitleCount} 个字幕` : ""}` : ""}`,
  }]));
  return <main className="mp-library-page mp-collections-content mp-cinema-stage mp-library-panel" data-testid="library-content-panel" onScroll={(event) => event.currentTarget.dataset.scrolled = String(event.currentTarget.scrollTop > 2)}>
    <header className="mp-library-header mp-cinema-header">
      <div className="mp-library-title-row"><h1>影库</h1>{roots.length > 0 && <span className="mp-cinema-meta">{model.total.toLocaleString()} 部作品</span>}</div>
      <div className="mp-library-header-tools">
        <Button variant="secondary" onClick={() => setDialogOpen(true)}><Icon name="plus" size={16} />导入…</Button>
        <button type="button" className="mp-icon-button" aria-label="管理影库文件夹" aria-haspopup="menu" aria-expanded={Boolean(menuAnchor)} onClick={(event) => setMenuAnchor(menuAnchor ? null : event.currentTarget)}><Icon name="ellipsis" /></button>
        <LibrarySegments value={prefs.segment} onChange={(segment) => { prefs.setSegment(segment); setSelectedWork(null); setSelectedIds([]); }} />
      </div>
    </header>
    {menuAnchor && <DriveMenu className="mp-library-root-menu" label="影库操作" anchor={menuAnchor} position={{ left: Math.max(0, menuAnchor.getBoundingClientRect().right - 220), top: menuAnchor.getBoundingClientRect().bottom + 4 }} onClose={() => setMenuAnchor(null)}>
      <button type="button" role="menuitem" onClick={() => { setMenuAnchor(null); setManageOpen(true); }}>管理影库文件夹</button>
    </DriveMenu>}
    {pageError && <p className="mp-library-error" role="alert">{pageError}</p>}
    <div className="mp-library-content" style={{ display: prefs.segment === "works" ? "flex" : "none" }} aria-hidden={prefs.segment !== "works" || undefined}>
      {noRoots && !model.works.length ? <div className="mp-library-empty"><LibraryEmpty onImport={() => setDialogOpen(true)} /></div> : <>
        {!selectedWork && <>
          {!hasActiveLibraryFilter(filter) && <div className="mp-library-shelves"><Shelf title="继续观看" works={continueWorks} summaries={summaries} thumbnailUrls={thumbs.thumbnailUrls} cardDetails={cardDetails} onOpen={openWork} /><Shelf title="最近加入" works={recentWorks} summaries={summaries} thumbnailUrls={thumbs.thumbnailUrls} cardDetails={cardDetails} onOpen={openWork} /></div>}
          <FacetBar filter={filter} onChange={setFilter} sort={prefs.sort} onSort={prefs.setSort} total={model.total} {...stateCounts} />
          <PosterWall entries={entries} summaries={summaries} thumbnailUrls={thumbs.thumbnailUrls} cardDetails={cardDetails} selectedIds={selectedIds} onVisible={publishVisible} onOpen={(entry) => openWork(entry.id)} onPlay={(entry) => openWork(entry.id)} onSelect={(id, modifiers) => setSelectedIds((ids) => {
            if (modifiers.range && ids.length) { const anchor = entries.findIndex((entry) => entry.id === ids[ids.length - 1]); const target = entries.findIndex((entry) => entry.id === id); return entries.slice(Math.min(anchor, target), Math.max(anchor, target) + 1).map((entry) => entry.id); }
            if (modifiers.additive) return ids.includes(id) ? ids.filter((item) => item !== id) : [...ids, id];
            return [id];
          })} onClearSelection={() => setSelectedIds([])} onContext={() => undefined} />
        </>}
        {selectedWork && (() => { const work = model.works.find((item) => item.folderId === selectedWork); const workId = selectedWork; const folder = work ? libraryWorkEntry(work) : null; return folder && work ? <><div className="mp-work-route-bar"><button type="button" className="mp-cinema-back" aria-label="返回作品列表" onClick={returnToWall}>‹</button><nav aria-label="面包屑"><span><button type="button" onClick={returnToWall}>影库</button></span><span aria-hidden="true"> / </span><span><button type="button" onClick={returnToWall}>作品</button></span><span aria-hidden="true"> / </span><span><button aria-current="page">{work.title ?? work.manualCode ?? work.code ?? folder.name}</button></span></nav></div><WorkPage folder={folder} detail={workDetail.detail} summary={summaries[workId]} thumbnails={thumbs.thumbnailUrls} onVisibleThumbnails={(visible) => thumbs.onVisibleEntriesChange(visible.map(driveEntryToListItem))} onPlay={(id, autoResume) => { const video = workDetail.detail?.videos.find((item) => item.entry.id === id)?.entry; if (video) onOpenMedia?.(video, autoResume); }} onReveal={() => undefined} onDownload={() => undefined} onAdd={() => undefined} onOpenStill={() => undefined} onSetCover={(imageEntryId) => { if (worksPort) void worksPort.setWorkCover({ expectedSessionId: sessionId, folderId: workId, imageEntryId }).then(() => workDetail.refresh()); }} onRemove={() => undefined} onAlsoIn={() => undefined} /></> : null; })()}
        {model.loading && <span className="mp-library-loading" role="status">正在更新影库…</span>}
      </>}
    </div>
    <div className="mp-library-collections" style={{ display: prefs.segment === "collections" ? "flex" : "none" }} aria-hidden={prefs.segment !== "collections" || undefined} inert={prefs.segment !== "collections"}>{collectionsContent(prefs.segment === "collections")}</div>
    <LibraryRootsDialog open={dialogOpen} sessionId={sessionId} accountKey={accountKey} listDirectory={drivePort.listDirectory} libraryPort={libraryPort} onClose={() => setDialogOpen(false)} onConfirm={(ids) => void importRoots(ids)} />
    <Dialog open={manageOpen} labelledBy="library-roots-title" onClose={() => setManageOpen(false)}><header className="mp-dialog-header"><h2 id="library-roots-title">管理影库文件夹</h2></header>{roots.length ? roots.map((root) => <div key={root.rootId} className="mp-library-root-row"><div><strong>{rootLocations[root.rootId]?.name ?? root.rootId}</strong><small>{rootLocations[root.rootId]?.path ?? "正在读取本地索引…"}</small><small>番号 · {model.works.filter((work) => work.rootId === root.rootId).length} 部作品</small></div><button type="button" title="只从影库移除，云盘文件保持不变" onClick={() => void removeRoot(root)}>移除</button></div>) : <div className="mp-library-roots-empty"><p>还没有影库文件夹</p><Button variant="primary" onClick={() => { setManageOpen(false); setDialogOpen(true); }}>导入…</Button></div>}</Dialog>
  </main>;
}

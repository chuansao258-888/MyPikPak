import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { Button, Icon, PageHeader, Select } from "../../components";
import { useThumbnails, type ThumbnailPort } from "../../components/useThumbnails";
import { driveEntryToListItem } from "../../components/works/driveEntryToListItem";
import { PosterWall } from "../../components/works/PosterWall";
import type { ImportBrowserOptions } from "../../components/import/useImportBrowser";
import type { LibraryFacetFilter, LibraryPort, LibraryRoot } from "../../domain/library";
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
import type { WorkSummary } from "../../domain/collectionWorks";
import "./library.css";

interface Props {
  libraryPort: LibraryPort; drivePort: Pick<ImportBrowserOptions, "listDirectory"> & ThumbnailPort; sessionId: string; accountKey: string;
  collectionsContent: (active: boolean) => ReactNode; onPublishFeedback: (message: string, icon?: "check" | "alert") => void;
}
const EMPTY_FILTER: LibraryFacetFilter = { actorIds: [], seriesId: null, studioId: null, labelIds: [], state: null };

export function LibraryPage({ libraryPort, drivePort, sessionId, accountKey, collectionsContent, onPublishFeedback }: Props) {
  const prefs = useLibraryPrefs(accountKey);
  const [filter, setFilter] = useState(EMPTY_FILTER);
  const [roots, setRoots] = useState<LibraryRoot[]>(() => { try { return JSON.parse(localStorage.getItem(`mypikpak:library:roots:${accountKey}`) ?? "[]") as LibraryRoot[]; } catch { return []; } });
  const [dialogOpen, setDialogOpen] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const [pageError, setPageError] = useState("");
  const [selectedWork, setSelectedWork] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const activeFilter = useMemo(() => filter, [filter]);
  const model = useLibraryWorks(libraryPort, sessionId, accountKey, activeFilter, prefs.sort);
  useFacets(libraryPort, sessionId, activeFilter);
  const entries = useMemo(() => model.works.map(libraryWorkEntry), [model.works]);
  const summaries = useMemo(() => Object.fromEntries(model.works.map((work): [string, WorkSummary] => [work.folderId, { folderId: work.folderId, coverage: "complete", isWork: true, videoCount: 1, imageCount: 0, subtitleCount: 0, countsTruncated: false, cover: null, firstVideoId: null, resume: null }])), [model.works]);
  const thumbs = useThumbnails({ sessionId, drivePort, upgrade: true });
  const publishVisible = useCallback((start: number, end: number) => {
    const visible = entries.slice(start, end + 1).map(driveEntryToListItem);
    thumbs.onVisibleEntriesChange(visible);
  }, [entries, thumbs.onVisibleEntriesChange]);
  const reloadRoots = useCallback(async () => {
    const next = await libraryPort.rootsList({ expectedSessionId: sessionId });
    setRoots(next); try { localStorage.setItem(`mypikpak:library:roots:${accountKey}`, JSON.stringify(next)); } catch { /* best effort snapshot */ }
  }, [accountKey, libraryPort, sessionId]);
  useEffect(() => { void reloadRoots().catch(() => undefined); }, [reloadRoots]);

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
    setRoots(roots.filter((item) => item.rootId !== root.rootId)); model.setWorks(oldWorks.filter((work) => work.rootId !== root.rootId)); setMenuOpen(false);
    try { await libraryPort.rootRemove({ expectedSessionId: sessionId, rootId: root.rootId }); await reloadRoots(); await model.reload(); }
    catch { setRoots(oldRoots); model.setWorks(oldWorks); setPageError("移除影库文件夹失败，已恢复原状态"); }
  };
  const openWork = (id: string) => setSelectedWork(id);
  const noRoots = roots.length === 0;
  const shelves = model.works.slice(0, 12);
  return <main className="mp-library-page">
    <PageHeader title="影库" meta={`${model.total} 部作品`} tools={<>
      <Button variant="secondary" onClick={() => setDialogOpen(true)}><Icon name="plus" size={16} />导入…</Button>
      <button type="button" className="mp-icon-button" aria-label="管理影库文件夹" aria-expanded={menuOpen} onClick={() => setMenuOpen((value) => !value)}><Icon name="ellipsis" /></button>
    </>}>
      <LibrarySegments value={prefs.segment} onChange={(segment) => { prefs.setSegment(segment); setSelectedWork(null); setSelectedIds([]); }} />
    </PageHeader>
    {menuOpen && <div className="mp-library-root-menu" role="menu" aria-label="管理影库文件夹">{roots.map((root) => <div key={root.rootId} role="menuitem"><span>{root.rootId}</span><button type="button" onClick={() => void removeRoot(root)}>移除</button></div>)}</div>}
    {pageError && <p className="mp-library-error" role="alert">{pageError}</p>}
    <div className="mp-library-content" style={{ display: prefs.segment === "works" ? "flex" : "none" }} aria-hidden={prefs.segment !== "works" || undefined}>
      {noRoots && !model.works.length ? <div className="mp-library-empty"><LibraryEmpty onImport={() => setDialogOpen(true)} /></div> : <>
        {!selectedWork && <>
          {!hasActiveLibraryFilter(filter) && <div className="mp-library-shelves"><Shelf title="继续观看" works={[]} summaries={summaries} onOpen={openWork} /><Shelf title="最近加入" works={shelves} summaries={summaries} onOpen={openWork} /></div>}
          <FacetBar filter={filter} onChange={setFilter} />
          <div className="mp-library-sort"><label htmlFor="library-sort">排序</label><Select id="library-sort" value={prefs.sort} onChange={(value) => prefs.setSort(value as typeof prefs.sort)}><option value="added">加入时间</option><option value="releaseDate">发行日期</option><option value="code">番号</option><option value="title">标题</option></Select></div>
          <PosterWall entries={entries} summaries={summaries} thumbnailUrls={thumbs.thumbnailUrls} selectedIds={selectedIds} onVisible={publishVisible} onOpen={(entry) => openWork(entry.id)} onPlay={(entry) => openWork(entry.id)} onSelect={(id, additive) => setSelectedIds((ids) => additive ? [...new Set([...ids, id])] : ids.includes(id) ? ids.filter((item) => item !== id) : [id])} onClearSelection={() => setSelectedIds([])} onContext={() => undefined} />
        </>}
        {selectedWork && <section className="mp-library-work-placeholder"><Button variant="secondary" onClick={() => setSelectedWork(null)}>返回作品</Button><h2>{model.works.find((work) => work.folderId === selectedWork)?.code ?? "作品"}</h2><p>元数据将在影库后续阶段提供。</p></section>}
        {model.loading && <span className="mp-library-loading" role="status">正在更新影库…</span>}
      </>}
    </div>
    <div className="mp-library-collections" style={{ display: prefs.segment === "collections" ? "flex" : "none" }} aria-hidden={prefs.segment !== "collections" || undefined} inert={prefs.segment !== "collections"}>{collectionsContent(prefs.segment === "collections")}</div>
    <LibraryRootsDialog open={dialogOpen} sessionId={sessionId} accountKey={accountKey} listDirectory={drivePort.listDirectory} libraryPort={libraryPort} onClose={() => setDialogOpen(false)} onConfirm={(ids) => void importRoots(ids)} />
  </main>;
}

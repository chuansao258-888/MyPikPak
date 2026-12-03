import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Dialog, EmptyState, FileList, Icon, InlineNotice, PageHeader, type CollectionEntry, type CollectionViewMode } from "../../components";
import type { CollectionsPort } from "../../domain/collections";
import type { DriveEntry } from "../../domain/drive";
import { formatByteSize } from "../../domain/format";
import { zhCN } from "../../locales/zh-CN";
import { useCollections } from "./hooks/useCollections";
import { CollectionTree } from "./components/CollectionTree";
import { CollectionPickerDialog } from "./components/CollectionPickerDialog";
import "./collections.css";

interface CollectionDrivePort {
  requestThumbnailHandles?: (input: { expectedSessionId: string; entries: { entryId: string; modifiedAt?: string | null }[] }) => Promise<{ entryId: string; url: string }[]>;
}

interface CollectionTrashPort {
  moveToTrash?: (input: { expectedSessionId: string; entryIds: string[]; requestId: string }) => Promise<{ outcome: string }[]>;
  list?: (...args: never[]) => unknown;
}

function toCollectionEntry(entry: DriveEntry): CollectionEntry {
  const unknown = "未知";
  return {
    id: entry.id,
    name: entry.name,
    kind: entry.kind,
    category: entry.category,
    sizeLabel: entry.kind === "folder" ? zhCN.folderKindLabel : formatByteSize(entry.sizeBytes, entry.kind, unknown),
    modifiedLabel: entry.modifiedAt ? entry.modifiedAt.slice(0, 10) : unknown,
    modifiedAt: entry.modifiedAt,
    starred: entry.starred,
  };
}

interface Props {
  port: CollectionsPort; sessionId: string; drivePort: CollectionDrivePort; trashPort?: CollectionTrashPort;
  onOpenMedia?: (entry: DriveEntry) => void;
  onDownload?: (entries: DriveEntry[]) => void;
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onPublishFeedback: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void;
}

export function CollectionsPage({ port, sessionId, drivePort, trashPort, onOpenMedia, onDownload, onShare, onPublishFeedback }: Props) {
  const collections = useCollections(port, sessionId);
  const [selected, setSelected] = useState<string[]>([]);
  const [view, setView] = useState<CollectionViewMode>("list");
  const [picker, setPicker] = useState<string[] | null>(null);
  const [confirm, setConfirm] = useState(false);
  const [error, setError] = useState("");
  const [context, setContext] = useState<{ x: number; y: number } | null>(null);
  const [thumbnailUrls, setThumbnailUrls] = useState<Map<string, string>>(() => new Map());
  const requestedThumbs = useRef<Set<string>>(new Set());
  useEffect(() => { requestedThumbs.current.clear(); setThumbnailUrls(new Map()); }, [sessionId]);
  const onVisibleEntriesChange = useCallback((visible: readonly CollectionEntry[]) => {
    if (!drivePort.requestThumbnailHandles) return;
    const toFetch = visible
      .filter((item) => item.kind === "file" && (item.category === "image" || item.category === "video") && !requestedThumbs.current.has(item.id))
      .map((item) => ({ entryId: item.id, modifiedAt: item.modifiedAt ?? null }));
    if (!toFetch.length) return;
    for (const req of toFetch) requestedThumbs.current.add(req.entryId);
    void drivePort.requestThumbnailHandles({ expectedSessionId: sessionId, entries: toFetch }).then((handles) => {
      if (!handles.length) return;
      setThumbnailUrls((prev) => {
        const next = new Map(prev);
        for (const h of handles) if (h.url) next.set(h.entryId, h.url);
        return next;
      });
    }).catch(() => undefined);
  }, [drivePort, sessionId]);
  const entries = collections.items.flatMap((item) => item.entry ? [item.entry] : []);
  const chosen = entries.filter((entry) => selected.includes(entry.id));
  const missing = collections.items.filter((item) => !item.entry);
  const remove = async () => {
    if (!collections.activeId || !selected.length) return;
    try {
      const undo = await collections.removeItems(collections.activeId, selected);
      setSelected([]);
      onPublishFeedback("已移出合集", "check", { label: "撤销", onClick: () => { void undo().catch(() => setError("撤销失败")); } });
    } catch { setError("移出失败，请重试"); }
  };
  const trash = async () => {
    if (!trashPort?.moveToTrash) return;
    try {
      const result = await trashPort.moveToTrash({ expectedSessionId: sessionId, entryIds: selected, requestId: crypto.randomUUID() });
      if (result.some((item) => item.outcome !== "succeeded")) setError("部分文件未能移入回收站");
      setConfirm(false); setSelected([]); await Promise.all([collections.refreshItems(), collections.refreshTree()]);
    } catch { setError("移入回收站失败，请重试"); }
  };
  return <div className="mp-collections mp-page" onKeyDown={(event) => {
    if (event.key === "Delete" && selected.length && !["INPUT", "TEXTAREA"].includes((event.target as HTMLElement).tagName)) { event.preventDefault(); void remove(); }
  }}>
    <CollectionTree tree={collections.tree} activeId={collections.activeId} expanded={collections.expanded}
      onSelect={(id) => { collections.setActiveId(id); setSelected([]); }} onExpanded={collections.setExpanded}
      onCreate={collections.create} onRename={collections.rename} onDelete={collections.deleteCollection} />
    <section className="mp-collections-content">
      <PageHeader title={collections.tree.find((node) => node.collectionId === collections.activeId)?.name ?? "合集"}
        meta={collections.activeId ? `${entries.length} 个项目 · 本地合集` : "本地多级合集，不修改云盘目录结构"}
        controls={<div className="mp-view-toggle mp-lit">
          <button type="button" className="mp-view-toggle-btn" aria-label="网格视图" aria-pressed={view === "grid"} onClick={() => setView("grid")}><Icon name="grid" size={16} /></button>
          <button type="button" className="mp-view-toggle-btn" aria-label="列表视图" aria-pressed={view === "list"} onClick={() => setView("list")}><Icon name="list" size={16} /></button>
        </div>} />
      {selected.length > 0 && <div className="mp-collections-actions mp-glass-panel">
        <span>已选 {selected.length} 项</span>
        <Button variant="secondary" size="sm" onClick={() => void remove()}><Icon name="minus-circle" size={16} />移出合集</Button>
        <Button variant="secondary" size="sm" onClick={() => setPicker(selected)}><Icon name="folder" size={16} />加入合集…</Button>
        {onDownload && <Button variant="secondary" size="sm" onClick={() => onDownload(chosen)}><Icon name="download" size={16} />下载</Button>}
        {onShare && <Button variant="secondary" size="sm" onClick={(event) => onShare(chosen, event.currentTarget)}><Icon name="share" size={16} />分享</Button>}
        {trashPort?.moveToTrash && <Button variant="secondary" size="sm" className="mp-btn--danger-tint" onClick={() => setConfirm(true)}><Icon name="trash" size={16} />删除云盘原文件</Button>}
      </div>}
      {error || collections.error ? <InlineNotice tone="error" message={error || "无法加载合集"} /> : null}
      {missing.length > 0 && <InlineNotice tone="warning" message={`云盘中已不存在：${missing.map((item) => item.entryId).join("、")}`}
        action={<Button variant="secondary" size="sm" onClick={() => { if (collections.activeId) void collections.removeItems(collections.activeId, missing.map((item) => item.entryId)).catch(() => setError("清理失败")); }}>清理失效项</Button>} />}
      {collections.tree.length === 0 ? <EmptyState icon="folder" title="还没有本地合集" description="在左侧新建合集，或在文件右键菜单中选择「加入合集」开始整理。" />
        : collections.activeId && entries.length === 0 && missing.length === 0 ? <EmptyState icon="folder-open" title="这个合集还是空的" description="在全部文件或搜索结果中右键任意文件，选择「加入合集」即可归类到这里。" /> :
      <FileList items={entries.map((entry) => toCollectionEntry(entry))} selectedIds={selected} viewMode={view}
        labels={{ collectionAriaLabel: zhCN.files.collectionAriaLabel, colName: zhCN.files.colName, colSize: zhCN.files.colSize, colModified: zhCN.files.colModified, folderKindLabel: zhCN.folderKindLabel, starredLabel: zhCN.files.starredLabel }}
        onSelect={(id, modifiers) => setSelected((old) => modifiers.additive ? old.includes(id) ? old.filter((value) => value !== id) : [...old, id] : [id])}
        onClearSelection={() => setSelected([])} onOpen={(entry) => { const found = entries.find((item) => item.id === entry.id); if (found) onOpenMedia?.(found); }}
        thumbnailUrls={thumbnailUrls} onVisibleEntriesChange={onVisibleEntriesChange}
        onContext={(entry, _anchor, x, y) => { if (!selected.includes(entry.id)) setSelected([entry.id]); setContext({ x, y }); }} />}
    </section>
    {context && <div className="mp-context-menu mp-glass" role="menu" aria-label="条目操作" style={{ position: "fixed", left: context.x, top: context.y, zIndex: 40 }} onMouseLeave={() => setContext(null)}>
      <button type="button" role="menuitem" onClick={() => { setContext(null); void remove(); }}><Icon name="minus-circle" size={16} />移出合集</button>
      <button type="button" role="menuitem" onClick={() => { setContext(null); setPicker(selected); }}><Icon name="folder" size={16} />加入合集…</button>
      {trashPort?.moveToTrash && <button type="button" role="menuitem" className="mp-menu-danger" onClick={() => { setContext(null); setConfirm(true); }}><Icon name="trash" size={16} />删除云盘原文件</button>}
    </div>}
    {picker && <CollectionPickerDialog port={port} sessionId={sessionId} entryIds={picker} onClose={() => setPicker(null)} onSaved={() => { void collections.refreshItems(); void collections.refreshTree(); }} />}
    <Dialog open={confirm} labelledBy="collection-trash-title" onClose={() => setConfirm(false)}>
      <header className="mp-dialog-header"><h2 id="collection-trash-title">将云盘原文件移入回收站并从所有合集移除？</h2></header>
      <footer className="mp-dialog-footer"><Button variant="secondary" onClick={() => setConfirm(false)}>取消</Button><Button variant="primary" onClick={() => void trash()}>移入回收站</Button></footer>
    </Dialog>
  </div>;
}

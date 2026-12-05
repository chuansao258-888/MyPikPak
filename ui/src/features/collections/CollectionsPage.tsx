import { useEffect, useRef, useState } from "react";
import { Button, Dialog, EmptyState, FileList, Icon, InlineNotice, PageHeader, SelectionActionBar, type SelectionAction, type CollectionEntry, type CollectionViewMode } from "../../components";
import type { CollectionDeletePreview, CollectionsPort, DeletedCollectionSnapshot } from "../../domain/collections";
import type { DriveEntry } from "../../domain/drive";
import type { BatchRenameOpenRequest } from "../../domain/batchRename";
import { DriveMenu } from "../../components/DriveMenu";
import { formatByteSize } from "../../domain/format";
import { zhCN } from "../../locales/zh-CN";
import { useCollections } from "./hooks/useCollections";
import { useThumbnails } from "../../components/useThumbnails";
import { CollectionTree } from "./components/CollectionTree";
import { CollectionPickerDialog } from "./components/CollectionPickerDialog";
import { CollectionDeleteDialog } from "./components/CollectionDeleteDialog";
import { CollectionOverview } from "./components/CollectionOverview";
import "./collections.css";

interface CollectionDrivePort {
  getEntry?: (input: { entryId: string; expectedSessionId: string }) => Promise<DriveEntry>;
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
  accountLabel?: string;
  onOpenMedia?: (entry: DriveEntry) => void;
  onOpenEntry?: (entry: DriveEntry) => void;
  onRevealEntry?: (entry: DriveEntry) => void;
  onDownload?: (entries: DriveEntry[]) => void;
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onPublishFeedback: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }, onDone?: () => void) => void;
  onNavigateFiles?: () => void;
  /** BRN-01/BRN-08: App-owned batch rename entry; the collection refreshes once after the batch. */
  onBatchRename?: (request: BatchRenameOpenRequest) => void;
}

export function CollectionsPage({ port, sessionId, drivePort, trashPort, accountLabel, onOpenMedia, onOpenEntry, onRevealEntry, onDownload, onShare, onPublishFeedback, onNavigateFiles = () => {}, onBatchRename }: Props) {
  const collections = useCollections(port, sessionId, accountLabel);
  const [selected, setSelected] = useState<string[]>([]);
  const [view, setView] = useState<CollectionViewMode>("list");
  const [picker, setPicker] = useState<string[] | null>(null);
  const [confirm, setConfirm] = useState(false);
  const [error, setError] = useState("");
  const [context, setContext] = useState<{ x: number; y: number; anchor: HTMLElement } | null>(null);
  const [batchNames, setBatchNames] = useState<Record<string, string>>({});
  const [createRootRequest, setCreateRootRequest] = useState(0);
  const [deletePrompt, setDeletePrompt] = useState<{ node: { collectionId: string; name: string }; preview: CollectionDeletePreview; resolve: () => void; reject: (error: Error) => void } | null>(null);
  const undoSnapshot = useRef<DeletedCollectionSnapshot | null>(null);
  useEffect(() => { setSelected([]); setContext(null); setPicker(null); setConfirm(false); setError(""); setDeletePrompt(null); setBatchNames({}); }, [collections.activeId, sessionId, accountLabel]);
  useEffect(() => { undoSnapshot.current = null; }, [sessionId, accountLabel]);
  const publishDeleteUndo = (snapshot: DeletedCollectionSnapshot) => {
    undoSnapshot.current = snapshot;
    onPublishFeedback("已删除合集", "check", { label: "撤销", onClick: () => {
      const current = undoSnapshot.current; undoSnapshot.current = null; if (!current) return;
      void port.restore({ expectedSessionId: sessionId, snapshot: current }).then(() => collections.refreshTree()).catch((error: unknown) => {
        const code = (error as { code?: string })?.code;
        onPublishFeedback(code?.includes("invalid_input") ? "无法撤销：上级合集已被删除" : "撤销失败，请重试", "alert");
      });
    } }, () => { if (undoSnapshot.current === snapshot) undoSnapshot.current = null; });
  };
  const deleteCollection = (collectionId: string) => new Promise<void>((resolve, reject) => {
    const node = collections.tree.find((item) => item.collectionId === collectionId);
    if (!node) { reject(new Error("missing collection")); return; }
    void port.deletePreview({ expectedSessionId: sessionId, collectionId }).then(async (preview) => {
      if (preview.descendants === 0 && preview.distinctItems === 0) {
        const snapshot = await port.delete({ expectedSessionId: sessionId, collectionId });
        const activeDeleted = collections.activeId && [snapshot.root, ...snapshot.descendants].some((item) => item.id === collections.activeId);
        if (activeDeleted) { collections.setActiveId(null); setSelected([]); }
        await collections.refreshTree(); publishDeleteUndo(snapshot); resolve(); return;
      }
      setDeletePrompt({ node, preview, resolve, reject });
    }).catch((error: unknown) => { setError("删除失败，请重试"); reject(error instanceof Error ? error : new Error("delete failed")); });
  });
  const confirmCollectionDelete = async () => {
    const pending = deletePrompt; if (!pending) return;
    try {
      const snapshot = await port.delete({ expectedSessionId: sessionId, collectionId: pending.node.collectionId });
      const activeDeleted = collections.activeId && [snapshot.root, ...snapshot.descendants].some((item) => item.id === collections.activeId);
      if (activeDeleted) { collections.setActiveId(null); setSelected([]); }
      await collections.refreshTree(); publishDeleteUndo(snapshot); setDeletePrompt(null); pending.resolve();
    } catch { setError("删除失败，请重试"); setDeletePrompt(null); pending.reject(new Error("delete failed")); }
  };
  // THC-B11: collections share the session thumbnail cache with Files/search.
  const { thumbnailUrls, onVisibleEntriesChange, onThumbnailError } = useThumbnails({ sessionId, drivePort });
  const [resolved, setResolved] = useState<Record<string, DriveEntry | "missing">>({});
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let cancelled = false;
    setResolved({});
    const ids = collections.items.filter((item) => !item.entry).map((item) => item.entryId);
    const lookup = async () => {
      if (!drivePort.getEntry) return;
      for (let i = 0; i < ids.length && !cancelled; i += 8) {
        await Promise.all(ids.slice(i, i + 8).map(async (id) => {
          try {
            const entry = await drivePort.getEntry!({ expectedSessionId: sessionId, entryId: id });
            if (!cancelled) setResolved((old) => ({ ...old, [id]: entry }));
          } catch (error) {
            const code = (error as { code?: string })?.code;
            if (!cancelled && (code === "drive_not_found" || code === "not_found")) setResolved((old) => ({ ...old, [id]: "missing" }));
          }
        }));
      }
    };
    void lookup();
    return () => { cancelled = true; };
  }, [collections.items, collections.activeId, sessionId, drivePort, retry]);
  const entries = collections.items.flatMap((item) => {
    const entry = item.entry ?? resolved[item.entryId];
    if (!entry || entry === "missing") return [];
    return [batchNames[entry.id] ? { ...entry, name: batchNames[entry.id]! } : entry];
  });
  const chosen = entries.filter((entry) => selected.includes(entry.id));
  const missing = collections.items.filter((item) => !item.entry && resolved[item.entryId] === "missing");
  const unknown = collections.items.filter((item) => !item.entry && !resolved[item.entryId]);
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
  const actions: SelectionAction[] = [
    { id: "remove", icon: <Icon name="minus-circle" />, label: "移出合集", onSelect: () => void remove() },
    { id: "collections", icon: <Icon name="folder" />, label: "加入合集…", onSelect: () => setPicker(selected) },
  ];
  if (onDownload) actions.push({ id: "download", icon: <Icon name="download" />, label: "下载", onSelect: () => onDownload(chosen) });
  if (onShare) actions.push({ id: "share", icon: <Icon name="share" />, label: "分享", onSelect: () => onShare(chosen, document.activeElement as HTMLElement) });
  if (trashPort?.moveToTrash) actions.push({ id: "trash", icon: <Icon name="trash" />, label: "删除云盘原文件", tone: "danger", onSelect: () => setConfirm(true) });
  const openBatchRename = onBatchRename && drivePort.getEntry && chosen.length >= 2
    ? () => onBatchRename({
        entries: chosen.map((entry) => ({ id: entry.id, name: entry.name, kind: entry.kind })),
        onRenamed: (entryId, newName) => setBatchNames((prev) => ({ ...prev, [entryId]: newName })),
        onFinished: () => { void collections.refreshItems().finally(() => setBatchNames({})); },
      })
    : undefined;
  if (openBatchRename) actions.push({ id: "batch-rename", icon: <Icon name="pencil" />, label: zhCN.files.batchRename, onSelect: openBatchRename });
  return <div className="mp-collections mp-page" onKeyDown={(event) => {
    if (event.key === "Delete" && selected.length && !["INPUT", "TEXTAREA"].includes((event.target as HTMLElement).tagName)) { event.preventDefault(); void remove(); }
  }}>
    <CollectionTree tree={collections.tree} activeId={collections.activeId} expanded={collections.expanded} createRootRequest={createRootRequest}
      onSelect={(id) => { collections.setActiveId(id); setSelected([]); }} onExpanded={collections.setExpanded}
      onCreate={collections.create} onRename={collections.rename} onDelete={deleteCollection} />
    <section className="mp-collections-content">
      <PageHeader title={collections.tree.find((node) => node.collectionId === collections.activeId)?.name ?? "合集"}
        meta={collections.activeId ? `${entries.length} 个项目 · 本地合集` : "本地多级合集，不修改云盘目录结构"}
        controls={<div className="mp-view-toggle mp-lit">
          <button type="button" className="mp-view-toggle-btn" aria-label="网格视图" aria-pressed={view === "grid"} onClick={() => setView("grid")}><Icon name="grid" size={16} /></button>
          <button type="button" className="mp-view-toggle-btn" aria-label="列表视图" aria-pressed={view === "list"} onClick={() => setView("list")}><Icon name="list" size={16} /></button>
        </div>} />
      <SelectionActionBar open={selected.length > 0} groups={[actions]} />
      {error || collections.error ? <InlineNotice tone="error" message={error || "无法加载合集"} /> : null}
      {missing.length > 0 && <InlineNotice tone="warning" message={`${missing.length} 个项目在云盘中已不存在`}
        action={<Button variant="secondary" size="sm" onClick={() => { if (collections.activeId) void collections.removeItems(collections.activeId, missing.map((item) => item.entryId)).catch(() => setError("清理失败")); }}>清理失效项</Button>} />}
      {unknown.map((item) => <div className="mp-collection-unknown" key={item.entryId}>项目名称未知，暂时无法确认是否存在 <Button size="sm" onClick={() => setRetry((n) => n + 1)}>重试</Button></div>)}
      {collections.tree.length === 0 ? <div className="mp-collection-empty-content"><Icon name="folder" size={32} /><h2>还没有本地合集</h2><p>创建合集，开始整理你的项目。</p><Button variant="primary" onClick={() => setCreateRootRequest((value) => value + 1)}>新建合集</Button><Button variant="secondary" onClick={onNavigateFiles}>去全部文件挑选</Button></div>
        : !collections.activeId ? <CollectionOverview roots={collections.tree.filter((node) => node.parentId === null)} onOpen={collections.setActiveId} />
        : entries.length === 0 && missing.length === 0 && unknown.length === 0 ? <EmptyState icon="folder-open" title="这个合集还是空的" description="在全部文件或搜索结果中右键任意文件，选择「加入合集」即可归类到这里。" /> :
      <FileList items={entries.map((entry) => toCollectionEntry(entry))} selectedIds={selected} viewMode={view}
        labels={{ collectionAriaLabel: zhCN.files.collectionAriaLabel, colName: zhCN.files.colName, colSize: zhCN.files.colSize, colModified: zhCN.files.colModified, folderKindLabel: zhCN.folderKindLabel, starredLabel: zhCN.files.starredLabel }}
        onSelect={(id, modifiers) => setSelected((old) => modifiers.additive ? old.includes(id) ? old.filter((value) => value !== id) : [...old, id] : [id])}
        onClearSelection={() => setSelected([])} onOpen={(entry) => { const found = entries.find((item) => item.id === entry.id); if (!found) return; if (onOpenEntry) onOpenEntry(found); else onOpenMedia?.(found); }}
        thumbnailUrls={thumbnailUrls} onVisibleEntriesChange={onVisibleEntriesChange}
        onThumbnailError={onThumbnailError}
        onContext={(entry, anchor, x, y) => { if (!selected.includes(entry.id)) setSelected([entry.id]); setContext({ x, y, anchor }); }} />}
    </section>
    {context && <DriveMenu className="mp-context-menu" label="条目操作" anchor={context.anchor} position={{ left: Math.max(0, Math.min(context.x, window.innerWidth - 223)), top: Math.max(0, Math.min(context.y, window.innerHeight - 258)) }} onClose={(restore) => { if (restore) context.anchor.focus({ preventScroll: true }); setContext(null); }}>
      {chosen.length === 1 && (onOpenEntry || onOpenMedia) && <button type="button" role="menuitem" onClick={() => { setContext(null); if (onOpenEntry) onOpenEntry(chosen[0]!); else onOpenMedia?.(chosen[0]!); }}><Icon name="folder-open" size={16} />打开</button>}
      {onDownload && <button type="button" role="menuitem" onClick={() => { context.anchor.focus({ preventScroll: true }); setContext(null); onDownload(chosen); }}><Icon name="download" size={16} />下载</button>}
      {onShare && <button type="button" role="menuitem" onClick={() => { setContext(null); onShare(chosen, context.anchor); }}><Icon name="share" size={16} />分享</button>}
      {chosen.length === 1 && onRevealEntry && <button type="button" role="menuitem" onClick={() => { setContext(null); onRevealEntry(chosen[0]!); }}><Icon name="folder" size={16} />打开所在文件夹</button>}
      {openBatchRename && <button type="button" role="menuitem" onClick={() => { setContext(null); openBatchRename(); }}><Icon name="pencil" size={16} />{zhCN.files.batchRename}</button>}
      <button type="button" role="menuitem" onClick={() => { setContext(null); void remove(); }}><Icon name="minus-circle" size={16} />移出合集</button>
      <button type="button" role="menuitem" onClick={() => { setContext(null); setPicker(selected); }}><Icon name="folder" size={16} />加入合集…</button>
      {trashPort?.moveToTrash && <button type="button" role="menuitem" className="mp-menu-danger" onClick={() => { setContext(null); setConfirm(true); }}><Icon name="trash" size={16} />删除云盘原文件</button>}
    </DriveMenu>}
    {picker && <CollectionPickerDialog port={port} sessionId={sessionId} entryIds={picker} onClose={() => setPicker(null)} onSaved={() => { void collections.refreshItems(); void collections.refreshTree(); }} />}
    {deletePrompt && <CollectionDeleteDialog name={deletePrompt.node.name} preview={deletePrompt.preview} onCancel={() => { deletePrompt.reject(new Error("cancelled")); setDeletePrompt(null); }} onConfirm={() => void confirmCollectionDelete()} />}
    <Dialog open={confirm} labelledBy="collection-trash-title" onClose={() => setConfirm(false)}>
      <header className="mp-dialog-header"><h2 id="collection-trash-title">将云盘原文件移入回收站并从所有合集移除？</h2></header>
      <div className="mp-dialog-body">将 {selected.length} 个项目移入回收站，并从所有合集中移除。</div>
      <footer className="mp-dialog-footer"><Button variant="secondary" onClick={() => setConfirm(false)}>取消</Button><Button variant="secondary" className="mp-btn--danger-tint" onClick={() => void trash()}>移入回收站</Button></footer>
    </Dialog>
  </div>;
}

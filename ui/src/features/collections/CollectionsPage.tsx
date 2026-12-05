import { useEffect, useMemo, useRef, useState } from "react";
import { Button, EmptyState, FileList, Icon, InlineNotice, SelectionActionBar, type SelectionAction } from "../../components";
import type { CollectionDeletePreview, CollectionsPort, DeletedCollectionSnapshot } from "../../domain/collections";
import type { DriveEntry } from "../../domain/drive";
import type { BatchRenameOpenRequest } from "../../domain/batchRename";
import { zhCN } from "../../locales/zh-CN";
import { useCollections } from "./hooks/useCollections";
import { useThumbnails } from "../../components/useThumbnails";
import { CollectionTree } from "./components/CollectionTree";
import { CollectionPickerDialog } from "./components/CollectionPickerDialog";
import { CollectionDeleteDialog } from "./components/CollectionDeleteDialog";
import { CollectionEntryMenu, type CollectionContextMenu } from "./components/CollectionEntryMenu";
import { CollectionTrashDialog } from "./components/CollectionTrashDialog";
import { CollectionOverview } from "./components/CollectionOverview";
import { CollectionPageHeader } from "./components/CollectionPageHeader";
import { useTreeDrag } from "./hooks/useTreeDrag";
import { useCollectionPreferences } from "./hooks/useCollectionPreferences";
import { useCollectionSidebar } from "./hooks/useCollectionSidebar";
import { useChildCollectionPreviews } from "./hooks/useChildCollectionPreviews";
import { addedAtLabel, filterCollectionEntries, sortCollectionEntries, toCollectionEntry } from "./collectionItems";
import { collectionPreferenceKey } from "./collectionPreferences";
import "./collections.css";

interface CollectionDrivePort {
  getEntry?: (input: { entryId: string; expectedSessionId: string }) => Promise<DriveEntry>;
  requestThumbnailHandles?: (input: { expectedSessionId: string; entries: { entryId: string; modifiedAt?: string | null }[] }) => Promise<{ entryId: string; url: string }[]>;
}

interface CollectionTrashPort {
  moveToTrash?: (input: { expectedSessionId: string; entryIds: string[]; requestId: string }) => Promise<{ outcome: string }[]>;
  list?: (...args: never[]) => unknown;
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
  const childPreviews = useChildCollectionPreviews(port, drivePort, sessionId, collections.tree.filter((node) => node.parentId === collections.activeId));
  const [selected, setSelected] = useState<string[]>([]);
  const preferenceKey = collectionPreferenceKey(accountLabel, sessionId);
  const sidebar = useCollectionSidebar(accountLabel ?? sessionId);
  const { preferences, updatePreferences } = useCollectionPreferences(preferenceKey);
  const view = preferences.view; const [filter, setFilter] = useState(""); const [includeDescendants, setIncludeDescendants] = useState(false);
  const treeDrag = useTreeDrag();
  const [picker, setPicker] = useState<string[] | null>(null); const [confirm, setConfirm] = useState(false); const [error, setError] = useState("");
  const [context, setContext] = useState<CollectionContextMenu | null>(null); const [batchNames, setBatchNames] = useState<Record<string, string>>({}); const [createRootRequest, setCreateRootRequest] = useState(0);
  const [highlightedEntryIds, setHighlightedEntryIds] = useState<string[]>([]); const highlightTimer = useRef<number | null>(null);
  useEffect(() => () => { if (highlightTimer.current !== null) window.clearTimeout(highlightTimer.current); }, []);
  const flashEntries = (entryIds: string[]) => {
    if (entryIds.length === 0) return;
    setHighlightedEntryIds(entryIds);
    if (highlightTimer.current !== null) window.clearTimeout(highlightTimer.current);
    highlightTimer.current = window.setTimeout(() => setHighlightedEntryIds([]), 600);
  };
  const [countPulseId, setCountPulseId] = useState<string | null>(null); const countPulseTimer = useRef<number | null>(null);
  const [deletePrompt, setDeletePrompt] = useState<{ node: { collectionId: string; name: string }; preview: CollectionDeletePreview; resolve: () => void; reject: (error: Error) => void } | null>(null); const undoSnapshot = useRef<DeletedCollectionSnapshot | null>(null);
  useEffect(() => { undoSnapshot.current = null; }, [sessionId, accountLabel]);
  useEffect(() => {
    setFilter("");
    const key = `mypikpak.collections.include-descendants:${encodeURIComponent(accountLabel ?? sessionId)}:${collections.activeId ?? ""}`;
    try { setIncludeDescendants(localStorage.getItem(key) === "true"); } catch { setIncludeDescendants(false); }
  }, [accountLabel, sessionId, collections.activeId]);
  useEffect(() => { if (collections.activeId) void collections.refreshItems(includeDescendants); }, [includeDescendants, collections.activeId, collections.refreshItems]);
  useEffect(() => { setSelected([]); setContext(null); setPicker(null); setConfirm(false); setError(""); setDeletePrompt(null); setBatchNames({}); }, [collections.activeId, sessionId, accountLabel]);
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
  const addedAt = new Map(collections.items.map((item) => [item.entryId, item.addedAtMs]));
  const entries = collections.items.flatMap((item) => {
    const entry = item.entry ?? resolved[item.entryId];
    if (!entry || entry === "missing") return [];
    return [batchNames[entry.id] ? { ...entry, name: batchNames[entry.id]! } : entry];
  });
  const visibleEntries = useMemo(() => sortCollectionEntries(filterCollectionEntries(entries, filter), preferences.sortField, preferences.sortDirection, addedAt), [entries, filter, preferences.sortField, preferences.sortDirection, collections.items]);
  const chosen = visibleEntries.filter((entry) => selected.includes(entry.id));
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
  ];
  const frequentActions: SelectionAction[] = [];
  if (onDownload) frequentActions.push({ id: "download", icon: <Icon name="download" />, label: "下载", presentation: "text", onSelect: () => onDownload(chosen) });
  frequentActions.push({ id: "collections", icon: <Icon name="collection" />, label: "加入合集…", presentation: "text", onSelect: () => setPicker(selected) });
  if (onShare) actions.push({ id: "share", icon: <Icon name="share" />, label: "分享", onSelect: () => onShare(chosen, document.activeElement as HTMLElement) });
  if (trashPort?.moveToTrash) actions.push({ id: "trash", icon: <Icon name="trash" />, label: "删除云盘原文件", tone: "danger", onSelect: () => setConfirm(true) });
  const openBatchRename = onBatchRename && drivePort.getEntry && chosen.length >= 2
    ? () => onBatchRename({
        entries: chosen.map((entry) => ({ id: entry.id, name: entry.name, kind: entry.kind })),
        onRenamed: (entryId, newName) => {
          setBatchNames((prev) => ({ ...prev, [entryId]: newName }));
          flashEntries([entryId]);
        },
        onFinished: () => { void collections.refreshItems().finally(() => setBatchNames({})); },
      })
    : undefined;
  if (openBatchRename) actions.push({ id: "batch-rename", icon: <Icon name="pencil" />, label: zhCN.files.batchRename, onSelect: openBatchRename });
  const startResize = (event: React.PointerEvent<HTMLDivElement>) => {
    event.preventDefault(); event.currentTarget.setPointerCapture(event.pointerId);
    let previousX = event.clientX;
    const move = (moveEvent: PointerEvent) => { sidebar.resize(moveEvent.clientX - previousX); previousX = moveEvent.clientX; };
    const end = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", end); };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", end, { once: true });
  };
  return <div className="mp-collections mp-page" onKeyDown={(event) => {
    if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === "b") { event.preventDefault(); sidebar.toggle(); }
    if (event.key === "Escape" && sidebar.isNarrow && sidebar.drawerOpen) { event.preventDefault(); sidebar.close(true); }
    if (event.key === "Delete" && selected.length && !["INPUT", "TEXTAREA"].includes((event.target as HTMLElement).tagName)) { event.preventDefault(); void remove(); }
  }}>
    {sidebar.isNarrow && sidebar.drawerOpen && <button type="button" aria-label="关闭合集树" className="mp-collection-drawer-scrim" onClick={() => sidebar.close(true)} />}
    {!sidebar.collapsed && <CollectionTree tree={collections.tree} activeId={collections.activeId} expanded={collections.expanded} createRootRequest={createRootRequest} width={sidebar.width} onCollapse={sidebar.toggle} countPulseId={countPulseId}
      onSelect={(id) => { collections.setActiveId(id); setSelected([]); if (sidebar.isNarrow) sidebar.close(true); }} onExpanded={collections.setExpanded}
      onCreate={collections.create} onRename={collections.rename} onDelete={deleteCollection} onMove={async (id, parentId, beforeId) => { await collections.move(id, parentId, beforeId); collections.setActiveId(id); }}
      onMembershipDrop={async (entryIds, targetId, move) => { await port.setMemberships({ expectedSessionId: sessionId, entryIds, addCollectionIds: [targetId], removeCollectionIds: move && collections.activeId ? [collections.activeId] : [] }); await Promise.all([collections.refreshTree(), collections.refreshItems()]); setCountPulseId(targetId); if (countPulseTimer.current !== null) window.clearTimeout(countPulseTimer.current); countPulseTimer.current = window.setTimeout(() => setCountPulseId(null), 600); onPublishFeedback(`已加入 ${collections.tree.find((node) => node.collectionId === targetId)?.name ?? "合集"} 等 ${entryIds.length} 个合集`); }} />
    }
    {!sidebar.collapsed && !sidebar.isNarrow && <div role="separator" tabIndex={0} aria-label="调整合集树宽度" aria-orientation="vertical" aria-valuemin={200} aria-valuemax={400} aria-valuenow={sidebar.width} className="mp-collection-resize-hit" style={{ left: sidebar.width + 12 }} onPointerDown={startResize} onDoubleClick={sidebar.resetWidth} onKeyDown={(event) => { if (event.key === "ArrowLeft") { event.preventDefault(); sidebar.resize(-16); } else if (event.key === "ArrowRight") { event.preventDefault(); sidebar.resize(16); } else if (event.key === "Home") { event.preventDefault(); sidebar.resize(200 - sidebar.width); } else if (event.key === "End") { event.preventDefault(); sidebar.resize(400 - sidebar.width); } }} />}
    <section className="mp-collections-content">
      <CollectionPageHeader tree={collections.tree} activeId={collections.activeId} view={view} visibleCount={visibleEntries.length}
        filter={filter} sortField={preferences.sortField} sortDirection={preferences.sortDirection} includeDescendants={includeDescendants}
        onView={(next) => updatePreferences((old) => ({ ...old, view: next }))} onFilter={setFilter}
        onSort={(sortField, sortDirection) => updatePreferences((old) => ({ ...old, sortField, sortDirection }))}
        onIncludeDescendants={(value) => { setIncludeDescendants(value); const key = `mypikpak.collections.include-descendants:${encodeURIComponent(accountLabel ?? sessionId)}:${collections.activeId}`; try { localStorage.setItem(key, String(value)); } catch { /* Remembering is best-effort. */ } }}
        onSelect={(id) => { collections.setActiveId(id); setSelected([]); }} treeCollapsed={sidebar.collapsed} onShowTree={sidebar.open} childPreviews={childPreviews} />
      <SelectionActionBar open={selected.length > 0} groups={[actions, frequentActions]} selectedCount={selected.length}
        selectedCountText={zhCN.files.selectionCountText} clearSelectionLabel={zhCN.bubble.clearSelection}
        onClearSelection={() => setSelected([])} />
      {error || collections.error ? <InlineNotice tone="error" message={error || "无法加载合集"} /> : null}
      {missing.length > 0 && <InlineNotice tone="warning" message={`${missing.length} 个项目在云盘中已不存在`}
        action={<Button variant="secondary" size="sm" onClick={() => { if (collections.activeId) void collections.removeItems(collections.activeId, missing.map((item) => item.entryId)).catch(() => setError("清理失败")); }}>清理失效项</Button>} />}
      {unknown.map((item) => <div className="mp-collection-unknown" key={item.entryId}>项目名称未知，暂时无法确认是否存在 <Button size="sm" onClick={() => setRetry((n) => n + 1)}>重试</Button></div>)}
      {collections.tree.length === 0 ? <div className="mp-collection-empty-content"><Icon name="collection" size={32} /><h2>还没有本地合集</h2><p>创建合集，开始整理你的项目。</p><Button variant="primary" onClick={() => setCreateRootRequest((value) => value + 1)}>新建合集</Button><Button variant="secondary" onClick={onNavigateFiles}>去全部文件挑选</Button></div>
        : !collections.activeId ? <CollectionOverview roots={collections.tree.filter((node) => node.parentId === null)} allNodes={collections.tree} previews={childPreviews} onOpen={collections.setActiveId} />
        : visibleEntries.length === 0 && missing.length === 0 && unknown.length === 0 ? <EmptyState icon="folder-open" title={filter ? "没有匹配的项目" : "这个合集还是空的"} description={filter ? "试试其他名称。" : "在全部文件或搜索结果中右键任意文件，选择「加入合集」即可归类到这里。"} /> :
      <FileList items={visibleEntries.map((entry) => ({ ...toCollectionEntry(entry), addedAtLabel: addedAtLabel(addedAt.get(entry.id)), changeHighlighted: highlightedEntryIds.includes(entry.id) }))} selectedIds={selected} viewMode={view}
        labels={{ collectionAriaLabel: zhCN.files.collectionAriaLabel, colName: zhCN.files.colName, colSize: zhCN.files.colSize, colModified: zhCN.files.colModified, colAddedAt: "加入时间", folderKindLabel: zhCN.folderKindLabel, starredLabel: zhCN.files.starredLabel }}
        onSelect={(id, modifiers) => setSelected((old) => modifiers.additive ? old.includes(id) ? old.filter((value) => value !== id) : [...old, id] : [id])}
        onClearSelection={() => setSelected([])} onOpen={(entry) => { const found = entries.find((item) => item.id === entry.id); if (!found) return; if (onOpenEntry) onOpenEntry(found); else onOpenMedia?.(found); }}
        thumbnailUrls={thumbnailUrls} onVisibleEntriesChange={onVisibleEntriesChange}
        onItemDragStart={(event, entryId) => treeDrag.start(event, { kind: "entries", entryIds: selected.includes(entryId) ? selected : [entryId] })}
        onThumbnailError={onThumbnailError}
        onContext={(entry, anchor, x, y) => { if (!selected.includes(entry.id)) setSelected([entry.id]); setContext({ x, y, anchor }); }} />}
    </section>
    {context && <CollectionEntryMenu menu={context} chosen={chosen} onOpen={onOpenEntry ?? onOpenMedia} onDownload={onDownload} onShare={onShare} onReveal={onRevealEntry} onBatchRename={openBatchRename}
      onRemove={() => void remove()} onAdd={() => setPicker(selected)} onTrash={trashPort?.moveToTrash ? () => setConfirm(true) : undefined}
      onClose={(restore) => { if (restore) context.anchor.focus({ preventScroll: true }); setContext(null); }} />}
    {picker && <CollectionPickerDialog port={port} sessionId={sessionId} accountKey={accountLabel ?? sessionId} entryIds={picker} onClose={() => setPicker(null)} onSaved={(changedIds) => {
      void collections.refreshItems(); void collections.refreshTree();
      flashEntries(changedIds);
    }} />}
    {deletePrompt && <CollectionDeleteDialog name={deletePrompt.node.name} preview={deletePrompt.preview} onCancel={() => { deletePrompt.reject(new Error("cancelled")); setDeletePrompt(null); }} onConfirm={() => void confirmCollectionDelete()} />}
    <CollectionTrashDialog open={confirm} count={selected.length} onClose={() => setConfirm(false)} onConfirm={() => void trash()} />
  </div>;
}

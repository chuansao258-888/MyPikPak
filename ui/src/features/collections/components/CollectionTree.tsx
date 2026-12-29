import { useEffect, useState } from "react";
import { HeaderActionButton, Icon, IconButton, Input, MenuItem } from "../../../components";
import { DriveMenu } from "../../../components/DriveMenu";
import { InlineNotice } from "../../../components/InlineNotice";
import type { CollectionNode } from "../../../domain/collections";
import { useTreeDrag } from "../hooks/useTreeDrag";
import { CollectionMoveDialog } from "./CollectionMoveDialog";
import { CollectionTreeRow } from "./CollectionTreeRow";
import { collectionsCopy } from "../../../locales/zh-CN/collections";

interface Props {
  hostedInLibrary?: boolean;
  tree: CollectionNode[]; activeId: string | null; expanded: string[]; createRootRequest: number;
  width?: number; onCollapse?: () => void; countPulseId?: string | null;
  onSelect: (id: string) => void; onExpanded: (ids: string[]) => void;
  onCreate: (name: string, parentId: string | null) => Promise<CollectionNode>;
  onRename: (id: string, name: string) => Promise<unknown>; onDelete: (id: string) => Promise<unknown>;
  onMove: (id: string, parentId: string | null, beforeId: string | null) => Promise<void>;
  onError?: (message: string) => void;
  onMembershipDrop: (entryIds: string[], targetId: string, move: boolean) => Promise<void>;
}
type Editing = { id: string | null; parentId: string | null; name: string; initialName: string };
type Menu = { node: CollectionNode; anchor: HTMLElement; x: number; y: number };

export function CollectionTree({ hostedInLibrary = false, tree, activeId, expanded, createRootRequest, width = 256, onCollapse, countPulseId, onSelect, onExpanded, onCreate, onRename, onDelete, onMove, onError, onMembershipDrop }: Props) {
  const t = collectionsCopy(hostedInLibrary);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [editError, setEditError] = useState("");
  const [menu, setMenu] = useState<Menu | null>(null);
  const [moving, setMoving] = useState<string | null>(null);
  const [focusedId, setFocusedId] = useState<string | null>(null);
  const drag = useTreeDrag();
  useEffect(() => { if (createRootRequest > 0) beginEdit({ id: null, parentId: null, name: "", initialName: "" }); }, [createRootRequest]);
  const rowFor = (id: string) => document.querySelector<HTMLElement>(`.mp-collection-tree-item[data-collection-id="${CSS.escape(id)}"]`);
  const focusAfterFrame = (id: string | null) => requestAnimationFrame(() => { const target = id ? rowFor(id) : document.querySelector<HTMLElement>(".mp-collections-sidebar-head button"); target?.scrollIntoView?.({ block: "nearest" }); target?.focus(); });
  const moveAndFocus = async (id: string, parentId: string | null, beforeId: string | null) => { await onMove(id, parentId, beforeId); if (parentId && !expanded.includes(parentId)) onExpanded([...expanded, parentId]); setFocusedId(id); focusAfterFrame(id); };
  const beginEdit = (value: Editing) => { setEditError(""); setMenu(null); setEditing(value); };
  const cancelEdit = () => { const focusId = editing?.id ?? editing?.parentId ?? null; setEditing(null); setEditError(""); focusAfterFrame(focusId); };
  const saveEdit = async () => {
    if (!editing) return;
    const value = editing.name.trim();
    if (!value || value === editing.initialName) { cancelEdit(); return; }
    try { if (editing.id) await onRename(editing.id, value); else await onCreate(value, editing.parentId); setEditing(null); setEditError(""); }
    catch { setEditError(t.saveCollectionFailedRetry); requestAnimationFrame(() => document.querySelector<HTMLInputElement>(".mp-collection-inline-form input")?.focus()); }
  };
  const openMenu = (node: CollectionNode, anchor: HTMLElement, x?: number, y?: number) => setMenu({ node, anchor, x: x ?? anchor.getBoundingClientRect().left, y: y ?? anchor.getBoundingClientRect().bottom });
  const visibleNodes = () => {
    const out: CollectionNode[] = [];
    const visit = (parent: string | null) => tree.filter((node) => node.parentId === parent).forEach((node) => { out.push(node); if (expanded.includes(node.collectionId)) visit(node.collectionId); });
    visit(null); return out;
  };
  const visible = visibleNodes();
  const tabStopId = focusedId && visible.some((item) => item.collectionId === focusedId)
    ? focusedId : activeId && visible.some((item) => item.collectionId === activeId) ? activeId : visible[0]?.collectionId;
  const focusNode = (id: string) => rowFor(id)?.focus();
  const deleteAndFocus = async (node: CollectionNode) => {
    const siblings = tree.filter((item) => item.parentId === node.parentId);
    const index = siblings.findIndex((item) => item.collectionId === node.collectionId);
    const target = siblings[index + 1]?.collectionId ?? siblings[index - 1]?.collectionId ?? node.parentId;
    setMenu(null);
    try { await onDelete(node.collectionId); focusAfterFrame(target); } catch { /* The page owns the delete error notice. */ }
  };
  const handleKey = (node: CollectionNode, hasChildren: boolean, open: boolean, event: React.KeyboardEvent<HTMLDivElement>) => {
    if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey) return;
    const keys = visibleNodes(); const index = keys.findIndex((item) => item.collectionId === node.collectionId);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") { event.preventDefault(); const next = keys[index + (event.key === "ArrowDown" ? 1 : -1)]; if (next) focusNode(next.collectionId); }
    else if (event.key === "Home" || event.key === "End") { event.preventDefault(); const next = event.key === "Home" ? keys[0] : keys.at(-1); if (next) focusNode(next.collectionId); }
    else if (event.key === "ArrowRight") { if (hasChildren && !open) { event.preventDefault(); onExpanded([...expanded, node.collectionId]); } else if (hasChildren && open) { event.preventDefault(); const first = tree.find((item) => item.parentId === node.collectionId); if (first) focusNode(first.collectionId); } }
    else if (event.key === "ArrowLeft") { if (hasChildren && open) { event.preventDefault(); onExpanded(expanded.filter((id) => id !== node.collectionId)); } else if (node.parentId) { event.preventDefault(); focusNode(node.parentId); } }
    else if (event.key === "Enter" || event.key === " ") { event.preventDefault(); onSelect(node.collectionId); }
    else if (event.key === "F2") { event.preventDefault(); beginEdit({ id: node.collectionId, parentId: node.parentId, name: node.name, initialName: node.name }); }
    else if (event.key === "Delete") { event.preventDefault(); void deleteAndFocus(node); }
    else if (event.shiftKey && event.key === "F10") { event.preventDefault(); openMenu(node, event.currentTarget); }
  };
  const editInput = () => <form className="mp-collection-inline-form" onSubmit={(event) => { event.preventDefault(); void saveEdit(); }}>
    <Input autoFocus aria-label={editing?.id ? t.collectionRenameAria : t.collectionCreateAria} value={editing?.name ?? ""} onChange={(event) => { setEditing((old) => old && ({ ...old, name: event.target.value })); setEditError(""); }}
      onBlur={() => void saveEdit()} onKeyDown={(event) => {
        if (event.key !== "Escape" && event.key !== "Enter") return;
        // The page behind reads these keys too: Esc would also close the drawer and clear the selection.
        event.preventDefault();
        event.stopPropagation();
        if (event.key === "Escape") cancelEdit();
        else void saveEdit();
      }} />
    {editError && <InlineNotice size="sm" className="mp-collection-edit-error" tone="error" message={editError} />}
  </form>;
  // UI-38: one arrow column for the whole tree, so the rows of one level share one indent and a
  // child never stands left of its parent; a flat tree still has none (UI-26).
  const reserveDisclosure = tree.some((node) => node.parentId !== null && tree.some((parent) => parent.collectionId === node.parentId));
  const render = (parentId: string | null, depth: number): React.ReactNode => {
    const siblings = tree.filter((node) => node.parentId === parentId);
    const rows = siblings.map((node) => {
      const children = tree.some((child) => child.parentId === node.collectionId); const open = expanded.includes(node.collectionId); const isEditing = editing?.id === node.collectionId;
      const nextSibling = tree.filter((item) => item.parentId === node.parentId).slice(tree.filter((item) => item.parentId === node.parentId).findIndex((item) => item.collectionId === node.collectionId) + 1)[0]?.collectionId ?? null;
      const drop = (event: React.DragEvent<HTMLButtonElement>) => {
        const result = drag.drop(event); if (!result) return;
        if (result.payload.kind === "entries") { void onMembershipDrop(result.payload.entryIds, node.collectionId, result.shift); return; }
        if (result.payload.collectionId === node.collectionId) return;
        const target = drag.target?.id === node.collectionId ? drag.target : null;
        const newParent = target?.mode === "child" ? node.collectionId : node.parentId;
        const anchor = target?.mode === "after" ? nextSibling : target?.mode === "child" ? null : node.collectionId;
        void moveAndFocus(result.payload.collectionId, newParent, anchor);
      };
      return <CollectionTreeRow key={node.collectionId} node={node} depth={depth} active={activeId === node.collectionId} countPulse={countPulseId === node.collectionId} tabIndex={tabStopId === node.collectionId ? 0 : -1} onFocus={() => setFocusedId(node.collectionId)}
        hasChildren={children} reserveDisclosure={reserveDisclosure} expanded={open} editing={isEditing} menuOpen={menu?.node.collectionId === node.collectionId} editInput={isEditing ? editInput() : undefined}
        onSelect={() => onSelect(node.collectionId)} onToggle={() => onExpanded(open ? expanded.filter((id) => id !== node.collectionId) : [...expanded, node.collectionId])}
        onMenu={(anchor) => openMenu(node, anchor)} onContextMenu={(event) => { event.preventDefault(); openMenu(node, event.currentTarget, event.clientX, event.clientY); }}
        onKeyDown={(event) => handleKey(node, children, open, event)} onDragStart={(event) => drag.start(event, { kind: "node", collectionId: node.collectionId })}
        onDragOver={(event) => drag.over(event, node.collectionId)} onDrop={drop} dropMode={drag.target?.id === node.collectionId ? drag.target.mode : undefined}>
        {open && <div role="group" className="mp-collection-tree-group">{render(node.collectionId, depth + 1)}</div>}
      </CollectionTreeRow>;
    });
    const creatingHere = editing?.id === null && editing.parentId === parentId && parentId !== null;
    return <>{rows}{creatingHere && <div className="mp-collection-inline-child" style={{ paddingLeft: 6 + (depth + 1) * 16 }}>{editInput()}</div>}</>;
  };
  const treeTitle = hostedInLibrary ? t.myLists : t.myCollections;
  return <section id="mp-collection-tree-panel" aria-label={hostedInLibrary ? t.listTree : t.collectionTree} className="mp-collections-sidebar mp-glass-panel" style={{ width }}>
    <div className="mp-collections-sidebar-head"><span>{treeTitle}</span><span className="mp-collections-sidebar-head-actions"><HeaderActionButton className="mp-collection-new" onClick={() => beginEdit({ id: null, parentId: null, name: "", initialName: "" })}><Icon name="plus" size={14} />{hostedInLibrary ? t.newList : t.newCollection}</HeaderActionButton>{onCollapse && <IconButton size="sm" label={hostedInLibrary ? t.collapseListTree : t.collapseCollectionTree} shortcut="Ctrl+Shift+B" className="mp-collection-collapse-button" aria-expanded="true" aria-controls="mp-collection-tree-panel" onClick={onCollapse}><Icon name="sidebar" size={16} /></IconButton>}</span></div>
    <div role="tree" aria-label={hostedInLibrary ? t.listTree : t.collectionTree} onDragLeave={(event) => { if (!event.currentTarget.contains(event.relatedTarget as Node)) drag.clear(); }}>
      {tree.length ? render(null, 0) : null}
      {editing && editing.id === null && editing.parentId === null && <div className="mp-collection-inline-new">{editInput()}</div>}
    </div>
    {menu && <DriveMenu className="mp-context-menu" label={t.treeMenuLabel} anchor={menu.anchor} point={{ x: menu.x, y: menu.y }} onClose={() => { setMenu(null); menu.anchor.focus({ preventScroll: true }); }}>
      <MenuItem onClick={() => { const node = menu.node; if (!expanded.includes(node.collectionId)) onExpanded([...expanded, node.collectionId]); beginEdit({ id: null, parentId: node.collectionId, name: "", initialName: "" }); }}><Icon name="plus" size={16} />{t.newSubCollection}</MenuItem>
      <MenuItem onClick={() => { const node = menu.node; beginEdit({ id: node.collectionId, parentId: node.parentId, name: node.name, initialName: node.name }); }}>{t.rename}</MenuItem>
      <MenuItem onClick={() => { setMoving(menu.node.collectionId); setMenu(null); }}>{t.moveTitle}</MenuItem>
      <MenuItem className="mp-menu-danger" onClick={() => void deleteAndFocus(menu.node)}>{t.deleteCollection}</MenuItem>
    </DriveMenu>}
    {moving && <CollectionMoveDialog hostedInLibrary={hostedInLibrary} tree={tree} movingId={moving} onClose={() => setMoving(null)} onMove={(parentId, beforeId) => moveAndFocus(moving, parentId, beforeId)} onError={onError} />}
  </section>;
}

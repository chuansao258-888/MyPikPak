import { useEffect, useState } from "react";
import { Button, Icon } from "../../../components";
import { DriveMenu } from "../../../components/DriveMenu";
import type { CollectionNode } from "../../../domain/collections";
import { CollectionTreeRow } from "./CollectionTreeRow";

interface Props {
  tree: CollectionNode[];
  activeId: string | null;
  expanded: string[];
  createRootRequest: number;
  onSelect: (id: string) => void;
  onExpanded: (ids: string[]) => void;
  onCreate: (name: string, parentId: string | null) => Promise<CollectionNode>;
  onRename: (id: string, name: string) => Promise<unknown>;
  onDelete: (id: string) => Promise<unknown>;
}
type Editing = { id: string | null; parentId: string | null; name: string; initialName: string };
type Menu = { node: CollectionNode; anchor: HTMLElement; x: number; y: number };

export function CollectionTree({ tree, activeId, expanded, createRootRequest, onSelect, onExpanded, onCreate, onRename, onDelete }: Props) {
  const [editing, setEditing] = useState<Editing | null>(null);
  const [editError, setEditError] = useState("");
  const [menu, setMenu] = useState<Menu | null>(null);
  useEffect(() => { if (createRootRequest > 0) beginEdit({ id: null, parentId: null, name: "", initialName: "" }); }, [createRootRequest]);
  const rowFor = (id: string) => document.querySelector<HTMLElement>(`.mp-collection-tree-row[data-collection-id="${CSS.escape(id)}"]`);
  const focusAfterFrame = (id: string | null) => requestAnimationFrame(() => (id ? rowFor(id)?.querySelector<HTMLElement>(".mp-collection-tree-name") : document.querySelector<HTMLElement>(".mp-collections-sidebar-head button"))?.focus());
  const beginEdit = (value: Editing) => { setEditError(""); setMenu(null); setEditing(value); };
  const cancelEdit = () => {
    const focusId = editing?.id ?? editing?.parentId ?? null;
    setEditing(null); setEditError("");
    focusAfterFrame(focusId);
  };
  const saveEdit = async () => {
    if (!editing) return;
    const value = editing.name.trim();
    if (!value || value === editing.initialName) { cancelEdit(); return; }
    try {
      if (editing.id) await onRename(editing.id, value);
      else await onCreate(value, editing.parentId);
      setEditing(null); setEditError("");
    } catch {
      setEditError("无法保存合集，请重试");
      requestAnimationFrame(() => document.querySelector<HTMLInputElement>(".mp-collection-inline-form input")?.focus());
    }
  };
  const openMenu = (node: CollectionNode, anchor: HTMLElement, x?: number, y?: number) => setMenu({ node, anchor, x: x ?? anchor.getBoundingClientRect().left, y: y ?? anchor.getBoundingClientRect().bottom });
  const deleteAndFocus = async (node: CollectionNode) => {
    const siblings = tree.filter((item) => item.parentId === node.parentId);
    const index = siblings.findIndex((item) => item.collectionId === node.collectionId);
    const target = siblings[index + 1]?.collectionId ?? siblings[index - 1]?.collectionId ?? node.parentId;
    setMenu(null);
    try { await onDelete(node.collectionId); focusAfterFrame(target); } catch { /* The page owns the delete error notice. */ }
  };
  const editInput = () => <form className="mp-collection-inline-form" onSubmit={(event) => { event.preventDefault(); void saveEdit(); }}>
    <input autoFocus aria-label={editing?.id ? "合集新名称" : "合集名称"} value={editing?.name ?? ""} onChange={(event) => { setEditing((old) => old && ({ ...old, name: event.target.value })); setEditError(""); }}
      onBlur={() => void saveEdit()} onKeyDown={(event) => { event.stopPropagation(); if (event.key === "Escape") { event.preventDefault(); cancelEdit(); } else if (event.key === "Enter") { event.preventDefault(); void saveEdit(); } }} />
    {editError && <span className="mp-collection-edit-error" role="alert">{editError}</span>}
  </form>;
  const render = (parentId: string | null, depth: number): React.ReactNode => {
    const rows = tree.filter((node) => node.parentId === parentId).map((node) => {
    const children = tree.some((child) => child.parentId === node.collectionId);
    const open = expanded.includes(node.collectionId);
    const isEditing = editing?.id === node.collectionId;
    return <div key={node.collectionId}>
      <CollectionTreeRow node={node} depth={depth} active={activeId === node.collectionId} tabIndex={activeId === node.collectionId || (!activeId && tree[0]?.collectionId === node.collectionId) ? 0 : -1}
        hasChildren={children} expanded={open} editing={isEditing} menuOpen={menu?.node.collectionId === node.collectionId} editInput={isEditing ? editInput() : undefined}
        onSelect={() => onSelect(node.collectionId)} onToggle={() => onExpanded(open ? expanded.filter((id) => id !== node.collectionId) : [...expanded, node.collectionId])}
        onMenu={(anchor) => openMenu(node, anchor)}
        onContextMenu={(event) => { event.preventDefault(); openMenu(node, event.currentTarget, event.clientX, event.clientY); }}
        onKeyDown={(event) => { if (event.shiftKey && event.key === "F10") { event.preventDefault(); openMenu(node, event.currentTarget); } if (event.key === "F2") { event.preventDefault(); beginEdit({ id: node.collectionId, parentId, name: node.name, initialName: node.name }); } if (event.key === "Delete") { event.preventDefault(); void deleteAndFocus(node); } }} />
      {open && render(node.collectionId, depth + 1)}
    </div>;
    });
    const creatingHere = editing?.id === null && editing.parentId === parentId && parentId !== null;
    return <>{rows}{creatingHere && <div className="mp-collection-inline-child" style={{ paddingLeft: 6 + (depth + 1) * 16 }}>{editInput()}</div>}</>;
  };
  return <section aria-label="合集树" className="mp-collections-sidebar mp-glass-panel">
    <div className="mp-collections-sidebar-head"><span>我的合集</span><Button variant="secondary" size="sm" onClick={() => beginEdit({ id: null, parentId: null, name: "", initialName: "" })}><Icon name="plus" size={14} /><span>新建合集</span></Button></div>
    {render(null, 0)}
    {editing && editing.id === null && editing.parentId === null && <div className="mp-collection-inline-new">{editInput()}</div>}
    {menu && <DriveMenu className="mp-context-menu" label="合集操作" anchor={menu.anchor} position={{ left: Math.max(0, Math.min(menu.x, window.innerWidth - 223)), top: Math.max(0, Math.min(menu.y, window.innerHeight - 180)) }} onClose={() => { setMenu(null); menu.anchor.focus({ preventScroll: true }); }}>
      <button type="button" role="menuitem" onClick={() => { const node = menu.node; if (!expanded.includes(node.collectionId)) onExpanded([...expanded, node.collectionId]); beginEdit({ id: null, parentId: node.collectionId, name: "", initialName: "" }); }}><Icon name="plus" size={16} />新建子合集</button>
      <button type="button" role="menuitem" onClick={() => beginEdit({ id: menu.node.collectionId, parentId: menu.node.parentId, name: menu.node.name, initialName: menu.node.name })}><Icon name="pencil" size={16} />重命名</button>
      <button type="button" role="menuitem" className="mp-menu-danger" onClick={() => void deleteAndFocus(menu.node)}><Icon name="trash" size={16} />删除合集</button>
    </DriveMenu>}
  </section>;
}

import { useState } from "react";
import type { CollectionNode } from "../../../domain/collections";

interface Props {
  tree: CollectionNode[];
  activeId: string | null;
  expanded: string[];
  onSelect: (id: string) => void;
  onExpanded: (ids: string[]) => void;
  onCreate: (name: string, parentId: string | null) => Promise<unknown>;
  onRename: (id: string, name: string) => Promise<unknown>;
  onDelete: (id: string) => Promise<unknown>;
}

export function CollectionTree({ tree, activeId, expanded, onSelect, onExpanded, onCreate, onRename, onDelete }: Props) {
  const [editing, setEditing] = useState<{ id: string | null; parentId: string | null; name: string } | null>(null);
  const [error, setError] = useState("");
  const save = async () => {
    if (!editing?.name.trim()) return;
    try {
      if (editing.id) await onRename(editing.id, editing.name.trim());
      else await onCreate(editing.name.trim(), editing.parentId);
      setEditing(null); setError("");
    } catch { setError("无法保存合集，请重试"); }
  };
  const render = (parentId: string | null, depth: number): React.ReactNode => tree.filter((node) => node.parentId === parentId).map((node) => {
    const children = tree.some((child) => child.parentId === node.collectionId);
    const open = expanded.includes(node.collectionId);
    return <div key={node.collectionId}>
      <div className="mp-collection-tree-row" style={{ paddingLeft: depth * 16 }}>
        {children ? <button type="button" aria-label={`${open ? "折叠" : "展开"}${node.name}`} aria-expanded={open} onClick={() => onExpanded(open ? expanded.filter((id) => id !== node.collectionId) : [...expanded, node.collectionId])}>{open ? "▾" : "▸"}</button> : <span className="mp-collection-disclosure-spacer" />}
        <button type="button" className="mp-collection-tree-name" aria-current={activeId === node.collectionId ? "true" : undefined} onClick={() => onSelect(node.collectionId)}>{node.name}</button>
        <span className="mp-collection-count">{node.itemCount}</span>
        <button type="button" aria-label={`在${node.name}中新建子合集`} onClick={() => { setEditing({ id: null, parentId: node.collectionId, name: "" }); if (!open) onExpanded([...expanded, node.collectionId]); }}>＋</button>
        <button type="button" aria-label={`重命名${node.name}`} onClick={() => setEditing({ id: node.collectionId, parentId, name: node.name })}>✎</button>
        <button type="button" aria-label={`删除合集${node.name}`} onClick={() => void onDelete(node.collectionId).catch(() => setError("删除失败，请重试"))}>×</button>
      </div>
      {open && render(node.collectionId, depth + 1)}
    </div>;
  });
  return <section aria-label="合集树">
    <button type="button" onClick={() => setEditing({ id: null, parentId: null, name: "" })}>新建合集</button>
    {render(null, 0)}
    {editing && <form onSubmit={(event) => { event.preventDefault(); void save(); }}>
      <input autoFocus aria-label={editing.id ? "合集新名称" : "合集名称"} value={editing.name} onChange={(event) => setEditing({ ...editing, name: event.target.value })} />
      <button type="submit">保存</button><button type="button" onClick={() => setEditing(null)}>取消</button>
    </form>}
    {error && <p role="alert">{error}</p>}
  </section>;
}

import { useState } from "react";
import { Button, Icon, InlineNotice } from "../../../components";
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
      <div className="mp-collection-tree-row" data-active={activeId === node.collectionId} style={{ paddingLeft: 6 + depth * 16 }}>
        {children ? <button type="button" className="mp-collection-icon-btn mp-collection-disclosure" aria-label={`${open ? "折叠" : "展开"}${node.name}`} aria-expanded={open} onClick={() => onExpanded(open ? expanded.filter((id) => id !== node.collectionId) : [...expanded, node.collectionId])}><Icon name={open ? "chevron-down" : "chevron-right"} size={14} /></button> : <span className="mp-collection-disclosure-spacer" />}
        <button type="button" className="mp-collection-tree-name" aria-current={activeId === node.collectionId ? "true" : undefined} onClick={() => onSelect(node.collectionId)}><Icon name="folder" size={15} /><span>{node.name}</span></button>
        <span className="mp-collection-count">{node.itemCount}</span>
        <div className="mp-collection-row-actions"><button type="button" className="mp-collection-icon-btn" aria-label={`在${node.name}中新建子合集`} onClick={() => { setEditing({ id: null, parentId: node.collectionId, name: "" }); if (!open) onExpanded([...expanded, node.collectionId]); }}><Icon name="plus" size={14} /></button>
        <button type="button" className="mp-collection-icon-btn" aria-label={`重命名${node.name}`} onClick={() => setEditing({ id: node.collectionId, parentId, name: node.name })}><Icon name="pencil" size={14} /></button>
        <button type="button" className="mp-collection-icon-btn" aria-label={`删除合集${node.name}`} onClick={() => void onDelete(node.collectionId).catch(() => setError("删除失败，请重试"))}><Icon name="trash" size={14} /></button></div>
      </div>
      {open && render(node.collectionId, depth + 1)}
    </div>;
  });
  return <section aria-label="合集树" className="mp-collections-sidebar mp-glass-panel">
    <div className="mp-collections-sidebar-head"><span>我的合集</span><Button variant="secondary" size="sm" onClick={() => setEditing({ id: null, parentId: null, name: "" })}><Icon name="plus" size={14} /><span>新建合集</span></Button></div>
    {tree.length === 0 && !editing && <div className="mp-collection-tree-empty"><span>还没有合集</span><span>点击右上角新建合集</span></div>}
    {render(null, 0)}
    {editing && <form className="mp-collection-inline-form" onSubmit={(event) => { event.preventDefault(); void save(); }}>
      <input autoFocus aria-label={editing.id ? "合集新名称" : "合集名称"} value={editing.name} onChange={(event) => setEditing({ ...editing, name: event.target.value })} />
      <Button type="submit" variant="primary" size="sm">保存</Button><Button type="button" variant="ghost" size="sm" onClick={() => setEditing(null)}>取消</Button>
    </form>}
    {error && <InlineNotice tone="error" message={error} />}
  </section>;
}

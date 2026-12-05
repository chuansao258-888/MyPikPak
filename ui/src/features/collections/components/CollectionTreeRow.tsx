import type { ReactNode } from "react";
import { Icon } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";

interface Props {
  node: CollectionNode; depth: number; active: boolean; editing?: boolean; expanded?: boolean; hasChildren?: boolean;
  menuOpen?: boolean; tabIndex?: number; dropMode?: "before" | "child" | "after";
  onSelect?: () => void; onToggle?: () => void; onMenu?: (anchor: HTMLElement) => void;
  onContextMenu?: (event: React.MouseEvent<HTMLDivElement>) => void; onKeyDown?: (event: React.KeyboardEvent<HTMLDivElement>) => void;
  onDragStart?: (event: React.DragEvent<HTMLButtonElement>) => void; onDragOver?: (event: React.DragEvent<HTMLButtonElement>) => void;
  onDrop?: (event: React.DragEvent<HTMLButtonElement>) => void; onFocus?: () => void; editInput?: ReactNode; children?: ReactNode;
}

export function CollectionTreeRow({ node, depth, active, editing, expanded, hasChildren, menuOpen, tabIndex = -1, dropMode, onSelect, onToggle, onMenu, onContextMenu, onKeyDown, onDragStart, onDragOver, onDrop, onFocus, editInput, children }: Props) {
  return <div role="treeitem" aria-label={node.name} aria-level={depth + 1} aria-selected={active} aria-expanded={hasChildren ? expanded : undefined} tabIndex={tabIndex}
    className="mp-collection-tree-item" data-collection-id={node.collectionId} onFocus={onFocus} onContextMenu={onContextMenu} onKeyDown={onKeyDown}>
    <div className="mp-collection-tree-row" data-active={active} style={{ paddingLeft: 6 + depth * 16 }}>
      {hasChildren ? <button type="button" tabIndex={-1} className="mp-collection-icon-btn mp-collection-disclosure" aria-label={`${expanded ? "折叠" : "展开"}${node.name}`} onClick={onToggle}><Icon name={expanded ? "chevron-down" : "chevron-right"} size={14} /></button> : <span className="mp-collection-disclosure-spacer" />}
      {editing ? editInput : <button type="button" tabIndex={-1} className="mp-collection-tree-name" title={`${node.directItemCount} 个直接项目`} data-drop-mode={dropMode} draggable onDragStart={onDragStart} onDragOver={onDragOver} onDrop={onDrop} onClick={onSelect}><Icon name="folder" size={15} /><span>{node.name}</span></button>}
      {!editing && <div className="mp-collection-count-slot"><span className="mp-collection-count" title={`${node.directItemCount} 个直接项目`}>{node.itemCount}</span><button type="button" tabIndex={-1} className="mp-collection-menu-trigger" aria-label={`${node.name} 操作`} aria-haspopup="menu" aria-expanded={menuOpen} onClick={(event) => onMenu?.(event.currentTarget)}>…</button></div>}
    </div>
    {children}
  </div>;
}

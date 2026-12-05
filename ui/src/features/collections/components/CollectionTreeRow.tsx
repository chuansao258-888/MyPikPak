import type { ReactNode } from "react";
import { Icon } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";

interface Props {
  node: CollectionNode;
  depth: number;
  active: boolean;
  editing?: boolean;
  expanded?: boolean;
  hasChildren?: boolean;
  menuOpen?: boolean;
  tabIndex?: number;
  onSelect?: () => void;
  onToggle?: () => void;
  onMenu?: (anchor: HTMLElement) => void;
  onContextMenu?: (event: React.MouseEvent<HTMLDivElement>) => void;
  onKeyDown?: (event: React.KeyboardEvent<HTMLDivElement>) => void;
  editInput?: ReactNode;
}

export function CollectionTreeRow({ node, depth, active, editing, expanded, hasChildren, menuOpen, tabIndex = -1, onSelect, onToggle, onMenu, onContextMenu, onKeyDown, editInput }: Props) {
  return <div className="mp-collection-tree-row" data-active={active} data-collection-id={node.collectionId} style={{ paddingLeft: 6 + depth * 16 }} onContextMenu={onContextMenu} onKeyDown={onKeyDown}>
    {hasChildren ? <button type="button" className="mp-collection-icon-btn mp-collection-disclosure" aria-label={`${expanded ? "折叠" : "展开"}${node.name}`} aria-expanded={expanded} onClick={onToggle}><Icon name={expanded ? "chevron-down" : "chevron-right"} size={14} /></button> : <span className="mp-collection-disclosure-spacer" />}
    {editing ? editInput : <button type="button" className="mp-collection-tree-name" aria-current={active ? "true" : undefined} tabIndex={tabIndex} onClick={onSelect}><Icon name="folder" size={15} /><span>{node.name}</span></button>}
    {!editing && <div className="mp-collection-count-slot"><span className="mp-collection-count">{node.itemCount}</span><button type="button" className="mp-collection-menu-trigger" aria-label={`${node.name} 操作`} aria-haspopup="menu" aria-expanded={menuOpen} onClick={(event) => onMenu?.(event.currentTarget)}>…</button></div>}
  </div>;
}

import type { CSSProperties, ReactNode } from "react";
import { Button, Icon, IconButton } from "../../../components";
import { isTextField } from "../../../components/page";
import type { CollectionNode } from "../../../domain/collections";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.collections;


interface Props {
  node: CollectionNode; depth: number; active: boolean; editing?: boolean; expanded?: boolean; hasChildren?: boolean;
  /** UI-26/UI-38: reserve the disclosure column when any row of the tree can be expanded. */
  reserveDisclosure?: boolean;
  countPulse?: boolean;
  menuOpen?: boolean; tabIndex?: number; dropMode?: "before" | "child" | "after";
  onSelect?: () => void; onToggle?: () => void; onMenu?: (anchor: HTMLElement) => void;
  onContextMenu?: (event: React.MouseEvent<HTMLDivElement>) => void; onKeyDown?: (event: React.KeyboardEvent<HTMLDivElement>) => void;
  onDragStart?: (event: React.DragEvent<HTMLButtonElement>) => void; onDragOver?: (event: React.DragEvent<HTMLButtonElement>) => void;
  onDrop?: (event: React.DragEvent<HTMLButtonElement>) => void; onFocus?: () => void; editInput?: ReactNode; children?: ReactNode;
}

export function CollectionTreeRow({ node, depth, active, editing, expanded, hasChildren, reserveDisclosure, countPulse, menuOpen, tabIndex = -1, dropMode, onSelect, onToggle, onMenu, onContextMenu, onKeyDown, onDragStart, onDragOver, onDrop, onFocus, editInput, children }: Props) {
  const indent = Math.min(depth, 3) * 12;
  const isOwnTarget = (target: EventTarget | null, currentTarget: HTMLDivElement) =>
    !(target instanceof Element) || target === currentTarget || target.closest('[role="treeitem"]') === currentTarget;
  return <div role="treeitem" aria-label={node.name} aria-level={depth + 1} aria-selected={active} aria-expanded={hasChildren ? expanded : undefined} tabIndex={tabIndex}
    className="mp-collection-tree-item" data-collection-id={node.collectionId} data-depth={depth}
    onFocus={(event) => {
      if (!isOwnTarget(event.target, event.currentTarget)) return;
      event.stopPropagation();
      onFocus?.();
    }}
    onContextMenu={(event) => {
      if (!isOwnTarget(event.target, event.currentTarget)) return;
      event.stopPropagation();
      onContextMenu?.(event);
    }}
    onKeyDown={(event) => {
      if (!isOwnTarget(event.target, event.currentTarget) || isTextField(event.target)) return;
      onKeyDown?.(event);
      // Review B5: only a key the row has handled stays here; the others belong to the page and the app.
      if (event.defaultPrevented) event.stopPropagation();
    }}>
    <div className="mp-collection-tree-row" data-active={active} data-drop-mode={dropMode} style={{ "--tree-indent-px": `${indent}px` } as CSSProperties}>
      {hasChildren ? <IconButton size="sm" tabIndex={-1} className="mp-collection-disclosure" label={expanded ? t.collapseNode(node.name) : t.expandNode(node.name)} onClick={onToggle}><Icon name={expanded ? "chevron-down" : "chevron-right"} size={14} /></IconButton> : reserveDisclosure ? <span className="mp-collection-disclosure-spacer" /> : null}
      {editing ? editInput : <Button variant="bare" size="sm" tabIndex={-1} className="mp-collection-tree-name" title={node.name} draggable onDragStart={onDragStart} onDragOver={onDragOver} onDrop={onDrop} onClick={onSelect}><Icon name="collection" size={15} /><span className="mp-text-truncate" title={node.name}>{node.name}</span></Button>}
      {!editing && <div className="mp-collection-count-slot">{node.itemCount > 0 && <span className="mp-collection-count" data-pulse={countPulse || undefined} title={t.directItems(node.directItemCount)}>{node.itemCount}</span>}<IconButton size="sm" tabIndex={-1} className="mp-collection-menu-trigger" label={t.nodeMenu(node.name)} aria-haspopup="menu" aria-expanded={menuOpen} onClick={(event) => onMenu?.(event.currentTarget)}><Icon name="ellipsis" size={16} /></IconButton></div>}
    </div>
    {children}
  </div>;
}

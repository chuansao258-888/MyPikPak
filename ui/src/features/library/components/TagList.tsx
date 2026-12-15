import { useState } from "react";
import { DriveMenu } from "../../../components/DriveMenu";
import type { LibraryEntity } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

interface Props {
  items: LibraryEntity[];
  onOpen: (entity: LibraryEntity) => void;
  onRename: (entity: LibraryEntity, anchor: HTMLElement) => void;
  onDelete: (entity: LibraryEntity, anchor: HTMLElement) => void;
}

/** CONS-R14/R10/R17: a tag row selects on single click, opens the tag page on
 *  double-click or Enter, and right-click selects it before the menu. One
 *  roving tab stop; arrows move it, Space toggles, Esc clears. */
export function TagList({ items, onOpen, onRename, onDelete }: Props) {
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [focusId, setFocusId] = useState<number | null>(null);
  const [menu, setMenu] = useState<{ entity: LibraryEntity; anchor: HTMLElement; left: number; top: number } | null>(null);
  const text = zhCN.library.entities;
  const ids = items.map((tag) => String(tag.entityId));
  const activeId = focusId !== null && ids.includes(String(focusId)) ? focusId : items[0]?.entityId ?? null;
  const focusRow = (entityId: number) => {
    document.querySelector<HTMLElement>(`.mp-lib-tag-list [data-entity-id="${entityId}"]`)?.focus({ preventScroll: true });
  };
  const openMenu = (entity: LibraryEntity, anchor: HTMLElement, left: number, top: number) => {
    setSelectedId(entity.entityId);
    setMenu({ entity, anchor, left: Math.min(left, window.innerWidth - 240), top: Math.min(top, window.innerHeight - 140) });
  };
  const open = (entity: LibraryEntity) => {
    setSelectedId(null);
    onOpen(entity);
  };
  return <>
    <div className="mp-lib-tag-list" role="listbox" aria-label={zhCN.library.entities.tagGrid}
      onClick={(event) => { if (event.target === event.currentTarget) setSelectedId(null); }}>
      {items.map((tag) => <div key={tag.entityId} className="mp-lib-tag-row" role="option" tabIndex={activeId === tag.entityId ? 0 : -1}
        data-entity-id={tag.entityId} aria-selected={selectedId === tag.entityId}
        aria-label={`${tag.name}，${zhCN.library.entities.works(tag.count)}作品`}
        onClick={(event) => setSelectedId((current) => current === tag.entityId && (event.ctrlKey || event.metaKey) ? null : tag.entityId)}
        onDoubleClick={() => open(tag)}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            open(tag);
          } else if (event.key === " " || event.key === "Spacebar") {
            event.preventDefault();
            setSelectedId((current) => current === tag.entityId ? null : tag.entityId);
          } else if (event.key === "Escape") {
            setSelectedId(null);
          } else if (event.key === "F2") {
            event.preventDefault();
            onRename(tag, event.currentTarget);
          } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            const index = ids.indexOf(String(tag.entityId));
            const next = items[Math.min(items.length - 1, Math.max(0, index + (event.key === "ArrowDown" ? 1 : -1)))];
            if (next) {
              setFocusId(next.entityId);
              focusRow(next.entityId);
            }
          }
        }}
        onContextMenu={(event) => {
          event.preventDefault();
          openMenu(tag, event.currentTarget, event.clientX, event.clientY);
        }}>
        <span className="mp-lib-tag-row-name">{tag.name}</span>
        <span className="mp-lib-tag-row-count">{zhCN.library.entities.works(tag.count)}</span>
      </div>)}
    </div>
    {menu && <DriveMenu className="mp-context-menu" label={zhCN.library.entities.rename} anchor={menu.anchor}
      position={{ left: menu.left, top: menu.top }} onClose={() => setMenu(null)}>
      <button type="button" role="menuitem" onClick={() => { const entity = menu.entity; setMenu(null); open(entity); }}>打开</button>
      <button type="button" role="menuitem" onClick={() => { const { entity, anchor } = menu; setMenu(null); onRename(entity, anchor); }}>{text.rename}<kbd>F2</kbd></button>
      <button type="button" role="menuitem" className="mp-menu-danger" onClick={() => { const { entity, anchor } = menu; setMenu(null); onDelete(entity, anchor); }}>{text.delete}</button>
    </DriveMenu>}
  </>;
}

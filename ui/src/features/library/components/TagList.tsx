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

export function TagList({ items, onOpen, onRename, onDelete }: Props) {
  const [menu, setMenu] = useState<{ entity: LibraryEntity; anchor: HTMLElement; left: number; top: number } | null>(null);
  const text = zhCN.library.entities;
  const openMenu = (entity: LibraryEntity, anchor: HTMLElement, left: number, top: number) => {
    setMenu({ entity, anchor, left: Math.min(left, window.innerWidth - 240), top: Math.min(top, window.innerHeight - 140) });
  };
  return <>
    <div className="mp-lib-tag-list" role="listbox" aria-label={zhCN.library.entities.tagGrid}>
      {items.map((tag) => <div key={tag.entityId} className="mp-lib-tag-row" role="option" tabIndex={0}
        data-entity-id={tag.entityId}
        aria-label={`${tag.name}，${zhCN.library.entities.works(tag.count)}作品`}
        onClick={() => onOpen(tag)}
        onKeyDown={(event) => {
          if (event.key === "Enter" || event.key === " ") {
            event.preventDefault();
            onOpen(tag);
          } else if (event.key === "F2") {
            event.preventDefault();
            onRename(tag, event.currentTarget);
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
      <button type="button" role="menuitem" onClick={() => { const entity = menu.entity; setMenu(null); onOpen(entity); }}>{text.filterByTag}</button>
      <button type="button" role="menuitem" onClick={() => { const { entity, anchor } = menu; setMenu(null); onRename(entity, anchor); }}>{text.rename}<kbd>F2</kbd></button>
      <button type="button" role="menuitem" className="mp-menu-danger" onClick={() => { const { entity, anchor } = menu; setMenu(null); onDelete(entity, anchor); }}>{text.delete}</button>
    </DriveMenu>}
  </>;
}
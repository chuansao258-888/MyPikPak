import { useState } from "react";
import { DriveMenu } from "../../../components/DriveMenu";
import { MenuItem } from "../../../components/MenuItem";
import { Truncate } from "../../../components/Truncate";
import type { LibraryEntity } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";
import { groupTags } from "../state/tagGroups";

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
  const [menu, setMenu] = useState<{ entity: LibraryEntity; anchor: HTMLElement; x: number; y: number } | null>(null);
  const text = zhCN.library.entities;
  const groups = groupTags(items);
  const orderedItems = groups.flatMap((group) => group.items);
  const ids = orderedItems.map((tag) => String(tag.entityId));
  const activeId = focusId !== null && ids.includes(String(focusId)) ? focusId : orderedItems[0]?.entityId ?? null;
  const focusRow = (entityId: number) => {
    document.querySelector<HTMLElement>(`.mp-lib-tag-list [data-entity-id="${entityId}"]`)?.focus({ preventScroll: true });
  };
  const openMenu = (entity: LibraryEntity, anchor: HTMLElement, left: number, top: number) => {
    setSelectedId(entity.entityId);
    setMenu({ entity, anchor, x: left, y: top });
  };
  const open = (entity: LibraryEntity) => {
    setSelectedId(null);
    onOpen(entity);
  };
  return <>
    <div className="mp-lib-tag-list" role="listbox" aria-label={zhCN.library.entities.tagGrid}
      onClick={(event) => { if (!(event.target as Element).closest(".mp-lib-tag-row")) setSelectedId(null); }}>
      {groups.map((group) => {
        const label = zhCN.library.tagGroups[group.key];
        return <div key={group.key} className="mp-lib-tag-group" role="group" aria-label={label}>
          {groups.length > 1 && <h2 className="mp-lib-tag-group-heading">
            <Truncate as="span" className="mp-lib-tag-group-name" text={label} />
            <span className="mp-lib-tag-group-count">{group.items.length}</span>
          </h2>}
          <div className="mp-lib-tag-grid">
            {group.items.map((tag) => <div key={tag.entityId} className="mp-lib-tag-row" role="option" tabIndex={activeId === tag.entityId ? 0 : -1}
              data-entity-id={tag.entityId} aria-selected={selectedId === tag.entityId}
              aria-label={zhCN.library.entities.worksAria(tag.name, zhCN.library.entities.works(tag.count))}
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
                } else if (event.key === "ArrowDown" || event.key === "ArrowRight" || event.key === "ArrowUp" || event.key === "ArrowLeft") {
                  event.preventDefault();
                  const index = ids.indexOf(String(tag.entityId));
                  const step = event.key === "ArrowDown" || event.key === "ArrowRight" ? 1 : -1;
                  const next = orderedItems[Math.min(orderedItems.length - 1, Math.max(0, index + step))];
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
              <Truncate as="span" className="mp-lib-tag-row-name" text={tag.name} />
              <span className="mp-lib-tag-row-count">{zhCN.library.entities.works(tag.count)}</span>
            </div>)}
          </div>
        </div>;
      })}
    </div>
    {menu && <DriveMenu className="mp-context-menu" label={zhCN.library.entities.rename} anchor={menu.anchor}
      point={{ x: menu.x, y: menu.y }} onClose={() => setMenu(null)}>
      <MenuItem onClick={() => { const entity = menu.entity; setMenu(null); open(entity); }}>{text.open}</MenuItem>
      <MenuItem onClick={() => { const { entity, anchor } = menu; setMenu(null); onRename(entity, anchor); }}>{text.rename}<kbd>F2</kbd></MenuItem>
      <MenuItem className="mp-menu-danger" onClick={() => { const { entity, anchor } = menu; setMenu(null); onDelete(entity, anchor); }}>{text.delete}</MenuItem>
    </DriveMenu>}
  </>;
}

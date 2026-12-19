import { useRef, useState } from "react";
import { ActionButton } from "../../../components/ActionButton";
import type { LibraryEntity } from "../../../domain/library";
import { useVirtualRows } from "../../../components/useVirtualRows";
import { useRowPitch } from "../../../components/useRowPitch";
import { zhCN } from "../../../locales/zh-CN";
import { Thumb } from "../../../components/Thumb";
import { gridColumns, moveGridFocus } from "../../../components/gridNavigation";

const ACTOR_ROW_HEIGHT = 184;

interface Props {
  items: LibraryEntity[];
  thumbnailUrls: ReadonlyMap<string, string>;
  onOpen: (entity: LibraryEntity) => void;
  /** CONS-R14/R17: single click selects, double-click/Enter opens. */
  selectedIds?: readonly string[];
  onSelect?: (entity: LibraryEntity, modifiers: { additive: boolean; range: boolean }) => void;
  onContext?: (entity: LibraryEntity, anchor: HTMLElement, x: number, y: number) => void;
  onClearSelection?: () => void;
}

/** H0-L30: the 200-per-page actor list reuses the shared row virtualiser so a
 *  long segment renders the visible rows instead of every avatar at once. */
export function ActorGrid({ items, thumbnailUrls, onOpen, selectedIds = [], onSelect, onContext, onClearSelection }: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const [focusId, setFocusId] = useState<string | null>(null);
  const rowHeight = useRowPitch({ listRef, cardSelector: ".mp-lib-actor", initial: ACTOR_ROW_HEIGHT });
  const { startIndex, endIndex, spacerStyle } = useVirtualRows({
    itemCount: items.length,
    viewMode: "grid",
    containerRef,
    listBodyRef: listRef,
    rowHeight,
    scrollSelector: ".mp-library-panel",
    overscanViewport: true,
  });
  const rendered = items.slice(startIndex, endIndex + 1);
  const ids = rendered.map((actor) => String(actor.entityId));
  const activeId = focusId && ids.includes(focusId) ? focusId : ids[0] ?? null;
  return <div className="mp-lib-actor-scroll" ref={containerRef} onClick={(event) => { if (event.target === event.currentTarget) onClearSelection?.(); }}>
    <div className="mp-lib-actor-grid" role="listbox" aria-label={zhCN.library.entities.actorGrid} ref={listRef} style={spacerStyle}
      onClick={(event) => { if (event.target === event.currentTarget) onClearSelection?.(); }}>
      {rendered.map((actor) => {
        const url = actor.avatarEntryId ? thumbnailUrls.get(actor.avatarEntryId) : undefined;
        const id = String(actor.entityId);
        return <ActionButton intent="row" key={actor.entityId} role="option" className="mp-lib-actor" data-entity-id={actor.entityId}
          aria-label={zhCN.library.entities.worksAria(actor.name, zhCN.library.entities.works(actor.count))}
          aria-selected={selectedIds.includes(id)} tabIndex={activeId === id ? 0 : -1}
          onClick={(event) => onSelect?.(actor, { additive: event.ctrlKey || event.metaKey, range: event.shiftKey })}
          onDoubleClick={() => onOpen(actor)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              onOpen(actor);
              return;
            }
            if (!/^Arrow(Left|Right|Up|Down)$/.test(event.key)) return;
            event.preventDefault();
            const next = moveGridFocus(ids, id, event.key, gridColumns(listRef.current));
            if (next !== null) {
              setFocusId(next);
              listRef.current?.querySelector<HTMLElement>(`[data-entity-id="${next}"]`)?.focus();
            }
          }}
          onContextMenu={(event) => {
            event.preventDefault();
            onContext?.(actor, event.currentTarget, event.clientX, event.clientY);
          }}>
          <span className="mp-lib-avatar" aria-hidden="true">
            <Thumb src={url} kind="avatar" fallback={<span>{actor.name.trim().charAt(0)}</span>} />
          </span>
          <span className="mp-lib-actor-name mp-text-truncate" title={actor.name}>{actor.name}</span>
          <span className="mp-lib-entity-count">{zhCN.library.entities.works(actor.count)}</span>
        </ActionButton>;
      })}
    </div>
  </div>;
}

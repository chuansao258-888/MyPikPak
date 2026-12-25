import { useEffect, useRef, useState } from "react";
import { ActionButton } from "../../../components/ActionButton";
import type { LibraryEntity } from "../../../domain/library";
import { useVirtualRows } from "../../../components/useVirtualRows";
import { useRowPitch } from "../../../components/useRowPitch";
import { zhCN } from "../../../locales/zh-CN";
import { Thumb } from "../../../components/Thumb";
import { gridColumns, moveGridFocus } from "../../../components/gridNavigation";
import { actorPhotoSource, type ActorPhotoUrls } from "../domain/actorPhoto";
import type { EntityGridItemProps } from "./entityGrid";

const ACTOR_ROW_HEIGHT = 184;
const NO_PHOTO_URLS: ActorPhotoUrls = new Map();

interface Props extends EntityGridItemProps {
  items: LibraryEntity[];
  thumbnailUrls: ReadonlyMap<string, string>;
  /** APH: local actor photo addresses for the visible rows. */
  photoUrls?: ActorPhotoUrls;
  /** V6: the picture behind an address could not be loaded. */
  onPhotoError?: (url: string) => void;
  /** APH: reports the virtualised rows that are on screen (thumbnails ask for them only). */
  onVisible?: (items: LibraryEntity[]) => void;
}

/** H0-L30: the 200-per-page actor list reuses the shared row virtualiser so a
 *  long segment renders the visible rows instead of every avatar at once. */
export function ActorGrid({ items, thumbnailUrls, photoUrls = NO_PHOTO_URLS, onPhotoError, onOpen, onVisible, selectedIds = [], onSelect, onContext, onClearSelection }: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const onVisibleRef = useRef(onVisible);
  onVisibleRef.current = onVisible;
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
  useEffect(() => {
    onVisibleRef.current?.(items.slice(startIndex, endIndex + 1));
  }, [items, startIndex, endIndex]);
  return <div className="mp-lib-actor-scroll" ref={containerRef} onClick={(event) => { if (event.target === event.currentTarget) onClearSelection?.(); }}>
    <div className="mp-lib-actor-grid" role="listbox" aria-label={zhCN.library.entities.actorGrid} ref={listRef} style={spacerStyle}
      onClick={(event) => { if (event.target === event.currentTarget) onClearSelection?.(); }}>
      {rendered.map((actor) => {
        const source = actorPhotoSource(actor, photoUrls, thumbnailUrls);
        const url = source.kind === "letter" ? undefined : source.url;
        const initial = actor.name.trim().charAt(0);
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
          <span className="mp-lib-avatar" aria-hidden="true" data-photo-source={source.kind}>
            <Thumb src={url} kind="avatar" placeholder={<span>{initial}</span>} fallback={<span>{initial}</span>} onError={onPhotoError} />
          </span>
          <span className="mp-lib-actor-name mp-text-truncate" title={actor.name}>{actor.name}</span>
          <span className="mp-lib-entity-count">{zhCN.library.entities.works(actor.count)}</span>
        </ActionButton>;
      })}
    </div>
  </div>;
}

import { useLayoutEffect, useRef, useState } from "react";
import type { LibraryEntity } from "../../../domain/library";
import { useVirtualRows } from "../../../components/useVirtualRows";
import { zhCN } from "../../../locales/zh-CN";

const ACTOR_ROW_HEIGHT = 184;

interface Props {
  items: LibraryEntity[];
  thumbnailUrls: ReadonlyMap<string, string>;
  onOpen: (entity: LibraryEntity) => void;
}

/** H0-L30: the 200-per-page actor list reuses the shared row virtualiser so a
 *  long segment renders the visible rows instead of every avatar at once. */
export function ActorGrid({ items, thumbnailUrls, onOpen }: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const [rowHeight, setRowHeight] = useState(ACTOR_ROW_HEIGHT);
  const { startIndex, endIndex, spacerStyle } = useVirtualRows({
    itemCount: items.length,
    viewMode: "grid",
    containerRef,
    listBodyRef: listRef,
    rowHeight,
    scrollSelector: ".mp-library-panel",
    overscanViewport: true,
  });
  useLayoutEffect(() => {
    const card = listRef.current?.querySelector<HTMLElement>(".mp-lib-actor");
    if (!card) return;
    const measure = () => {
      const height = card.getBoundingClientRect().height;
      if (height > 0) setRowHeight(height);
    };
    if (typeof ResizeObserver === "undefined") {
      measure();
      return;
    }
    const observer = new ResizeObserver(measure);
    observer.observe(card);
    return () => observer.disconnect();
  }, [items.length, startIndex]);
  return <div className="mp-lib-actor-scroll" ref={containerRef}>
    <div className="mp-lib-actor-grid" role="listbox" aria-label={zhCN.library.entities.actorGrid} ref={listRef} style={spacerStyle}>
      {items.slice(startIndex, endIndex + 1).map((actor) => {
        const url = actor.avatarEntryId ? thumbnailUrls.get(actor.avatarEntryId) : undefined;
        return <button key={actor.entityId} type="button" role="option" className="mp-lib-actor" data-entity-id={actor.entityId}
          aria-label={`${actor.name}，${zhCN.library.entities.works(actor.count)}作品`} onClick={() => onOpen(actor)}>
          <span className="mp-lib-avatar" aria-hidden="true">
            {url ? <img src={url} alt="" /> : <span>{actor.name.trim().charAt(0)}</span>}
          </span>
          <span className="mp-lib-actor-name">{actor.name}</span>
          <span className="mp-lib-entity-count">{zhCN.library.entities.works(actor.count)}</span>
        </button>;
      })}
    </div>
  </div>;
}

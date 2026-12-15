import { useRef } from "react";
import type { LibraryEntity } from "../../../domain/library";
import { useVirtualRows } from "../../../components/useVirtualRows";
import { useRowPitch } from "../../../components/useRowPitch";
import { zhCN } from "../../../locales/zh-CN";

const ENTITY_CARD_ROW_HEIGHT = 250;

interface Props {
  items: LibraryEntity[];
  coverFor: (folderId: string) => string | undefined;
  onOpen: (entity: LibraryEntity) => void;
}

/** LIB-B06: series/studio cards fan the three most recently added works.
 *  H0-L30: virtualised like the actor grid. */
export function EntityCardGrid({ items, coverFor, onOpen }: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const rowHeight = useRowPitch({ listRef, cardSelector: ".mp-lib-entity-card", initial: ENTITY_CARD_ROW_HEIGHT });
  const { startIndex, endIndex, spacerStyle } = useVirtualRows({
    itemCount: items.length,
    viewMode: "grid",
    containerRef,
    listBodyRef: listRef,
    rowHeight,
    scrollSelector: ".mp-library-panel",
    overscanViewport: true,
  });
  return <div className="mp-lib-entity-scroll" ref={containerRef}>
    <div className="mp-lib-entity-grid" role="listbox" aria-label={zhCN.library.entities.entityGrid} ref={listRef} style={spacerStyle}>
      {items.slice(startIndex, endIndex + 1).map((entity) => <button key={entity.entityId} type="button" role="option" className="mp-lib-entity-card"
        data-entity-id={entity.entityId} onClick={() => onOpen(entity)}>
        <span className="mp-lib-fan" aria-hidden="true">
          {Array.from({ length: 3 }, (_, index) => {
            const folder = entity.recentFolderIds[index];
            const url = folder ? coverFor(folder) : undefined;
            return <span key={index} className={`mp-lib-fan-slot mp-lib-fan-slot--${index}`}>
              {url ? <img src={url} alt="" /> : <span className="mp-lib-fan-fallback">{entity.name.charAt(0)}</span>}
            </span>;
          })}
        </span>
        <span className="mp-lib-entity-card-name">{entity.name}</span>
        <span className="mp-lib-entity-count">{zhCN.library.entities.works(entity.count)}</span>
      </button>)}
    </div>
  </div>;
}

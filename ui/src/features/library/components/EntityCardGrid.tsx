import type { LibraryEntity } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

interface Props {
  items: LibraryEntity[];
  coverFor: (folderId: string) => string | undefined;
  onOpen: (entity: LibraryEntity) => void;
}

/** LIB-B06: series/studio cards fan the three most recently added works. */
export function EntityCardGrid({ items, coverFor, onOpen }: Props) {
  return <div className="mp-lib-entity-grid" role="listbox" aria-label={zhCN.library.entities.entityGrid}>
    {items.map((entity) => <button key={entity.entityId} type="button" role="option" className="mp-lib-entity-card"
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
  </div>;
}
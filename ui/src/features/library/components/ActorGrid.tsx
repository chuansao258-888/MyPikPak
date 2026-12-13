import type { LibraryEntity } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

interface Props {
  items: LibraryEntity[];
  thumbnailUrls: ReadonlyMap<string, string>;
  onOpen: (entity: LibraryEntity) => void;
}

export function ActorGrid({ items, thumbnailUrls, onOpen }: Props) {
  return <div className="mp-lib-actor-grid" role="listbox" aria-label={zhCN.library.entities.actorGrid}>
    {items.map((actor) => {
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
  </div>;
}
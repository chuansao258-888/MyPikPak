import type { LibraryEntity } from "../../../domain/library";
import { BackButton } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

const KIND_LABEL: Record<string, string> = {
  actor: zhCN.library.segments.actors,
  series: zhCN.library.segments.series,
  studio: zhCN.library.segments.studios,
  label: zhCN.library.segments.studios,
  director: zhCN.library.metadata.facts.director,
  tag: zhCN.library.segments.tags,
};

/** H0-L12: the entity page carries the same 「影库 / 演员」 breadcrumb as the work
 *  page instead of a bare chevron; the header's meta stays on the wall only. */
export function EntityHeader({ entity, thumbnailUrls, onBack }: {
  entity: LibraryEntity;
  thumbnailUrls: ReadonlyMap<string, string>;
  onBack: () => void;
}) {
  const label = KIND_LABEL[entity.kind] ?? zhCN.library.segments.works;
  const url = entity.avatarEntryId ? thumbnailUrls.get(entity.avatarEntryId) : undefined;
  return <>
    <div className="mp-lib-entity-bar">
      <BackButton label={zhCN.library.ui.backTo(label)} onClick={onBack} />
      <nav aria-label={zhCN.library.ui.breadcrumb}>
        <span>
          <button type="button" title={zhCN.library.title} onClick={onBack}>{zhCN.library.title}</button>
        </span>
        <span aria-hidden="true"> / </span>
        <span>
          <button type="button" aria-current="page" title={label}>{label}</button>
        </span>
      </nav>
    </div>
    <header className="mp-lib-entity-header">
      {entity.kind === "actor" && <span className="mp-lib-avatar mp-lib-avatar--xl" aria-hidden="true">
        {url ? <img src={url} alt="" /> : entity.name.charAt(0)}
      </span>}
      <div>
        <h1 tabIndex={-1}>{entity.name}</h1>
        <p>{zhCN.library.entities.works(entity.count)}</p>
      </div>
    </header>
  </>;
}

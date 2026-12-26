import type { LibraryEntity } from "../../../domain/library";
import type { LibraryTrailCrumb, LibraryTrailTarget } from "../hooks/useWorkRoute";
import { zhCN } from "../../../locales/zh-CN";
import { LibraryTrail } from "./LibraryTrail";
import { Thumb } from "../../../components/Thumb";
import { actorPhotoSource, type ActorPhotoUrls } from "../domain/actorPhoto";

const NO_PHOTO_URLS: ActorPhotoUrls = new Map();

/** H0-L12/LUR2-4/R6: the entity page carries the real path (影库 / 分段 / 名称).
 *  Director and publisher pages have no count data, so the count row is not
 *  rendered at all (the CONS-R15 placeholder does not apply to hidden rows).
 *  NAV-CR-7: an entity opened from metadata before its listing loads passes
 *  `count: null` — the row is omitted until the real number is known. */
export function EntityHeader({ entity, count, thumbnailUrls, photoUrls = NO_PHOTO_URLS, onPhotoError, trail, onTrail, onBack }: {
  entity: LibraryEntity;
  count?: number | null;
  thumbnailUrls: ReadonlyMap<string, string>;
  photoUrls?: ActorPhotoUrls;
  onPhotoError?: (url: string) => void;
  trail: readonly LibraryTrailCrumb[];
  onTrail: (target: LibraryTrailTarget) => void;
  onBack?: () => void;
}) {
  const source = actorPhotoSource(entity, photoUrls, thumbnailUrls);
  const url = source.kind === "letter" ? undefined : source.url;
  const initial = entity.name.charAt(0);
  const works = count === undefined ? entity.count : count;
  const showCount = works !== null && entity.kind !== "director" && entity.kind !== "label";
  return <>
    <div className="mp-work-route-bar mp-lib-entity-bar">
      <LibraryTrail crumbs={trail} onSelect={onTrail} onBack={onBack} />
    </div>
    <header className="mp-lib-entity-header">
      {entity.kind === "actor" && <span className="mp-lib-avatar mp-lib-avatar--xl" aria-hidden="true" data-photo-source={source.kind}>
        <Thumb src={url} kind="avatar" placeholder={<span>{initial}</span>} fallback={<span>{initial}</span>} onError={onPhotoError} />
      </span>}
      <div>
        <h1 tabIndex={-1}>{entity.name}</h1>
        {showCount && <p>{zhCN.library.entities.works(works)}</p>}
      </div>
    </header>
  </>;
}

import { Input, SortMenu, useCompactViewport } from "../../../components";
import type { LibraryEntity, LibraryEntitySort } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";
import { ActorGrid } from "./ActorGrid";
import { EntityCardGrid } from "./EntityCardGrid";
import { TagList } from "./TagList";

interface Props {
  segment: "actors" | "series" | "studios" | "tags";
  items: LibraryEntity[];
  total: number;
  query: string;
  sort: LibraryEntitySort;
  onQuery: (value: string) => void;
  onSort: (value: LibraryEntitySort) => void;
  loading: boolean;
  error: string;
  thumbnailUrls: ReadonlyMap<string, string>;
  coverFor: (folderId: string) => string | undefined;
  onOpen: (entity: LibraryEntity) => void;
  onOpenTag: (tag: { entityId: number; name: string }) => void;
  onRenameTag: (tag: LibraryEntity, anchor: HTMLElement) => void;
  onDeleteTag: (tag: LibraryEntity, anchor: HTMLElement) => void;
}

const SORTS = [
  { value: "count" as const, label: zhCN.library.entities.sortByCount },
  { value: "name" as const, label: zhCN.library.entities.sortByName },
];

export function EntitySegment(props: Props) {
  const compact = useCompactViewport();
  const search = props.segment === "actors" ? zhCN.library.entities.search.actor
    : props.segment === "series" ? zhCN.library.entities.search.series
    : props.segment === "studios" ? zhCN.library.entities.search.studio : zhCN.library.entities.search.tag;
  return <>
    <div className="mp-library-entity-tools">
      <Input className="mp-library-entity-search" value={props.query} aria-label={search} placeholder={search} onChange={(event) => props.onQuery(event.target.value)} />
      <span className="mp-library-entity-total">{zhCN.library.entities.resultTotal(props.total)}</span>
      <SortMenu label={zhCN.library.entities.sort} value={props.sort} options={SORTS} compact={compact} onChange={props.onSort} />
    </div>
    {props.error && <p className="mp-library-error" role="alert">{props.error}</p>}
    {props.items.length === 0
      ? <p className="mp-lib-entities-empty">{props.loading ? zhCN.library.entities.loading : zhCN.library.entities.empty}</p>
      : props.segment === "tags"
        ? <TagList items={props.items} onOpen={props.onOpenTag} onRename={props.onRenameTag} onDelete={props.onDeleteTag} />
        : props.segment === "actors"
          ? <ActorGrid items={props.items} thumbnailUrls={props.thumbnailUrls} onOpen={props.onOpen} />
          : <EntityCardGrid items={props.items} coverFor={props.coverFor} onOpen={props.onOpen} />}
  </>;
}

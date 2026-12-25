import { useEffect, useState } from "react";
import { DriveMenu } from "../../../components/DriveMenu";
import { MenuItem } from "../../../components/MenuItem";
import { Button, EmptyState, ErrorState, InlineNotice, Input, LoadingState, SelectionSummary, SortMenu, useCompactViewport } from "../../../components";
import type { LibraryEntity, LibraryEntitySort } from "../../../domain/library";
import { selectInList, type ListSelection } from "../../../components/selection/listSelection";
import { zhCN } from "../../../locales/zh-CN";
import { ActorGrid } from "./ActorGrid";
import { ActorPhotoSlot } from "./ActorPhotoSlot";
import { EntityCardGrid } from "./EntityCardGrid";
import { TagList } from "./TagList";
import type { ActorPhotoUrls } from "../domain/actorPhoto";
import type { ActorPhotoRun } from "../hooks/useActorPhotoRun";

interface Props {
  segment: "actors" | "series" | "studios" | "tags";
  items: LibraryEntity[];
  total: number;
  query: string;
  sort: LibraryEntitySort;
  onQuery: (value: string) => void;
  onSort: (value: LibraryEntitySort) => void;
  loading: boolean;
  /** True after a successful read of this list in this session; the empty text and numbers need it (CONS-R10). */
  loaded: boolean;
  error: string;
  onRetry: () => void;
  /** V11: a later page has failed; the rows stay and a line at their end offers 重试. */
  appendError?: boolean;
  onLoadMore?: () => void;
  thumbnailUrls: ReadonlyMap<string, string>;
  /** APH: local actor photo addresses for the visible rows. */
  photoUrls?: ActorPhotoUrls;
  onPhotoError?: (url: string) => void;
  missingPhotos?: number | null;
  actorPhotoRun?: ActorPhotoRun;
  coverFor: (folderId: string) => string | undefined;
  onOpen: (entity: LibraryEntity) => void;
  onOpenTag: (tag: { entityId: number; name: string }) => void;
  onRenameTag: (tag: LibraryEntity, anchor: HTMLElement) => void;
  onDeleteTag: (tag: LibraryEntity, anchor: HTMLElement) => void;
  onVisibleActors?: (items: LibraryEntity[]) => void;
}

const SORTS = [
  { value: "count" as const, label: zhCN.library.entities.sortByCount },
  { value: "name" as const, label: zhCN.library.entities.sortByName },
];

const EMPTY_SELECTION: ListSelection = { selectedIds: [], anchorId: null };

export function EntitySegment(props: Props) {
  const compact = useCompactViewport();
  const [selection, setSelection] = useState<ListSelection>(EMPTY_SELECTION);
  const [menu, setMenu] = useState<{ entity: LibraryEntity; anchor: HTMLElement; x: number; y: number } | null>(null);
  const search = props.segment === "actors" ? zhCN.library.entities.search.actor
    : props.segment === "series" ? zhCN.library.entities.search.series
    : props.segment === "studios" ? zhCN.library.entities.search.studio : zhCN.library.entities.search.tag;
  const byId = (id: string) => props.items.find((item) => String(item.entityId) === id);
  const select = (entity: LibraryEntity, modifiers: { additive: boolean; range: boolean }) => {
    setSelection((current) => selectInList(props.items.map((item) => String(item.entityId)), current, String(entity.entityId), modifiers));
  };
  const openSelected = () => {
    const [id] = selection.selectedIds;
    const entity = id ? byId(id) : undefined;
    setSelection(EMPTY_SELECTION);
    if (entity) props.onOpen(entity);
  };
  const copyNames = (ids: readonly string[]) => {
    const names = ids.flatMap((id) => byId(id) ? [byId(id)!.name] : []).join("\n");
    if (names && typeof navigator !== "undefined" && navigator.clipboard) {
      void navigator.clipboard.writeText(names).catch(() => undefined);
    }
  };
  // CONS-R14: right-click selects the card before opening the entity menu.
  const onContext = (entity: LibraryEntity, anchor: HTMLElement, x: number, y: number) => {
    const id = String(entity.entityId);
    setSelection((current) => current.selectedIds.includes(id) ? current : { selectedIds: [id], anchorId: id });
    setMenu({ entity, anchor, x, y });
  };
  const clear = () => setSelection(EMPTY_SELECTION);
  // R17: opening from a card leaves no selection behind.
  const openEntity = (entity: LibraryEntity) => {
    setSelection(EMPTY_SELECTION);
    props.onOpen(entity);
  };
  useEffect(() => {
    setSelection(EMPTY_SELECTION);
    setMenu(null);
  }, [props.segment]);
  // CONS-R1: a search/sort reload narrows the rows; the selection must follow,
  // or hidden entities stay counted and the 打开 entry keeps pointing at them.
  useEffect(() => {
    const visible = new Set(props.items.map((item) => String(item.entityId)));
    setSelection((current) => {
      if (current.selectedIds.length === 0 && current.anchorId === null) return current;
      const selectedIds = current.selectedIds.filter((id) => visible.has(id));
      const anchorId = current.anchorId !== null && visible.has(current.anchorId) ? current.anchorId : null;
      return selectedIds.length === current.selectedIds.length && anchorId === current.anchorId
        ? current
        : { selectedIds, anchorId };
    });
    setMenu((current) => current && visible.has(String(current.entity.entityId)) ? current : null);
  }, [props.items, props.query]);
  const selectedCount = selection.selectedIds.length;
  const photoRun = props.segment === "actors" ? props.actorPhotoRun : undefined;
  return <>
    <div className="mp-library-entity-tools">
      <Input className="mp-library-entity-search" value={props.query} aria-label={search} placeholder={search} onChange={(event) => props.onQuery(event.target.value)} />
      {photoRun && <ActorPhotoSlot run={photoRun} missing={props.missingPhotos ?? 0} />}
      {props.query.trim() && props.loaded ? <span className="mp-library-entity-total">{zhCN.library.entities.resultFound(props.total)}</span> : null}
      {selectedCount > 0 && <SelectionSummary count={selectedCount} text={zhCN.library.entities.selectedCount(selectedCount)} clearLabel={zhCN.bubble.clearSelection} onClear={clear} />}
      {selectedCount === 1 && <Button variant="ghost" size="sm" className="mp-lib-entity-selection-action" onClick={openSelected}>{zhCN.library.entities.open}</Button>}
      {selectedCount > 0 && <Button variant="ghost" size="sm" className="mp-lib-entity-selection-action" onClick={() => copyNames(selection.selectedIds)}>{zhCN.library.entities.copyNames}</Button>}
      <SortMenu label={zhCN.library.entities.sort} value={props.sort} options={SORTS} compact={compact} onChange={props.onSort} />
    </div>
    {photoRun?.error && <InlineNotice tone="error" message={photoRun.error} />}
    {props.error && props.items.length > 0 && <ErrorState variant="inline" title={props.error} description={props.error}
      retryLabel={zhCN.library.retry} retrying={props.loading} onRetry={props.onRetry} />}
    {props.items.length === 0
      ? props.error
        ? <div className="mp-library-landing">
          <ErrorState title={props.error} description="" retryLabel={zhCN.library.retry} retrying={props.loading} onRetry={props.onRetry} />
        </div>
        : props.loading || !props.loaded
          ? <LoadingState variant="spinner" label={zhCN.library.entities.loading} delayMs={0} />
          : <EmptyState icon="search" title={zhCN.library.entities.empty} description="" />
      : props.segment === "tags"
        ? <TagList items={props.items} onOpen={props.onOpenTag} onRename={props.onRenameTag} onDelete={props.onDeleteTag} />
        : props.segment === "actors"
          ? <ActorGrid items={props.items} thumbnailUrls={props.thumbnailUrls} photoUrls={props.photoUrls} onPhotoError={props.onPhotoError} onOpen={openEntity}
            selectedIds={selection.selectedIds} onSelect={select} onContext={onContext} onClearSelection={clear}
            onVisible={props.onVisibleActors} />
          : <EntityCardGrid items={props.items} coverFor={props.coverFor} onOpen={openEntity}
            selectedIds={selection.selectedIds} onSelect={select} onContext={onContext} onClearSelection={clear} />}
    {props.appendError && props.items.length > 0 && <ErrorState variant="inline" title={zhCN.library.entities.appendError} description={zhCN.library.entities.appendError}
      retryLabel={zhCN.library.retry} retrying={props.loading} onRetry={() => props.onLoadMore?.()} />}
    {menu && <DriveMenu className="mp-context-menu" label={menu.entity.name} anchor={menu.anchor}
      point={{ x: menu.x, y: menu.y }} onClose={() => setMenu(null)}>
      <MenuItem onClick={() => { const entity = menu.entity; setMenu(null); clear(); props.onOpen(entity); }}>{zhCN.library.entities.open}</MenuItem>
      <MenuItem onClick={() => { copyNames(selection.selectedIds.length ? selection.selectedIds : [String(menu.entity.entityId)]); setMenu(null); }}>{zhCN.library.entities.copyNames}</MenuItem>
    </DriveMenu>}
  </>;
}

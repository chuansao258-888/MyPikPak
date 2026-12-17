import { memo, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { Icon } from "./Icon";
import { renderEntryName, type CollectionEntry, type CollectionMembershipBadge } from "./FileCard";
import { SelectionCircle } from "./SelectionCircle";
import { useThumbImageState } from "./useThumbImageState";
import { entryVisual } from "../domain/entryVisual";

export interface FileRowProps {
  entry: CollectionEntry;
  selected: boolean;
  starredLabel: string;
  /** Caller-owned accessible name for the selection badge (locale `selectItem`). */
  selectItemLabel?: (name: string) => string;
  /** Caller-owned pinned badge accessible name. */
  pinnedLabel?: string;
  thumbnailUrl?: string | null;
  /** THC-B11: the image failed, so the owner can drop and re-request it once. */
  onThumbnailError?: (entryId: string, url: string) => void;
  /** THC-S16: the image loaded; the owner may stop watching it for upgrade. */
  onThumbnailLoad?: (entryId: string) => void;
  ariaPosInSet?: number;
  ariaSetSize?: number;
  onSelect: (entryId: string, modifiers: { additive: boolean; range: boolean }) => void;
  onOpen: (entry: CollectionEntry) => void;
  onArrowNav: (currentId: string, direction: "next" | "prev", extendRange?: boolean) => void;
  itemRef?: (el: HTMLElement | null) => void;
  /** Optional trailing cell (e.g. trash inline actions); clicks do not toggle selection. */
  actions?: ReactNode;
  /** BRW-B18c: this row was re-inserted by a trash undo; show the restore tint. */
  restoring?: boolean;
  /** FE-PERF-01: stable `(event, entryId)` callback; the row supplies its own id. */
  onItemDragStart?: (event: React.DragEvent<HTMLDivElement>, entryId: string) => void;
  /** FE-PERF-01: separate badge prop so FileList never has to clone the entry. */
  collectionMembership?: CollectionMembershipBadge;
}

/**
 * Shared FileRow (DESIGN-UI-07 rule 5 & DEC-050: Name / Size / Modified, top inset separator,
 * no FX-02 pointer specular on frequent list items).
 */
export const FileRow = memo(function FileRow({
  entry,
  selected,
  starredLabel,
  selectItemLabel,
  pinnedLabel,
  thumbnailUrl,
  onThumbnailError,
  onThumbnailLoad,
  ariaPosInSet,
  ariaSetSize,
  onSelect,
  onOpen,
  onArrowNav,
  itemRef,
  actions,
  restoring,
  onItemDragStart,
  collectionMembership,
}: FileRowProps) {
  const resolvedThumbUrl = thumbnailUrl ?? entry.thumbnailUrl ?? null;
  const membership = collectionMembership ?? entry.collectionMembership;
  const visual = entryVisual(entry.kind, entry.category);
  const thumb = useThumbImageState(resolvedThumbUrl, onThumbnailLoad ? () => onThumbnailLoad(entry.id) : undefined);
  const handleClick = (event: MouseEvent<HTMLDivElement>) => {
    onSelect(entry.id, { additive: event.ctrlKey || event.metaKey, range: event.shiftKey });
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget) return;
    if (event.key === " ") {
      event.preventDefault();
      onSelect(entry.id, { additive: true, range: false });
    } else if (event.key === "Enter") {
      event.preventDefault();
      onOpen(entry);
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      onArrowNav(entry.id, "next", event.shiftKey);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      onArrowNav(entry.id, "prev", event.shiftKey);
    }
  };

  return (
    <div
      ref={itemRef}
      role="option"
      tabIndex={0}
      aria-selected={selected}
      aria-posinset={ariaPosInSet}
      aria-setsize={ariaSetSize}
      data-entry-id={entry.id}
      data-restoring={restoring ? "true" : undefined}
      className={`${actions === undefined ? "mp-file-row" : "mp-file-row mp-file-row--with-actions"}${entry.changeHighlighted ? " mp-change-highlight" : ""}`}
      draggable={onItemDragStart ? true : undefined}
      onDragStart={onItemDragStart ? (event) => onItemDragStart(event, entry.id) : undefined}
      onClick={handleClick}
      onMouseDown={(event) => { if (event.shiftKey) event.preventDefault(); }}
      onDoubleClick={() => onOpen(entry)}
      onKeyDown={handleKeyDown}
    >
      <div className="mp-file-row-name-cell">
        <span className="mp-selection-tile">
          <span className={`mp-type-tile mp-tile-${visual.tileClass}`} aria-hidden="true">
            <Icon name={visual.icon} size={18} />
            {entry.kind === "file" && resolvedThumbUrl && !thumb.failed ? (
              <img
                ref={thumb.imgRef}
                className={`mp-file-row-thumb-img${thumb.loaded ? ` is-loaded${thumb.cached ? "" : " mp-thumb-fade-in"}` : ""}${thumb.cached ? " is-cached" : ""}`}
                src={resolvedThumbUrl}
                alt=""
                loading="lazy"
                decoding="async"
                onLoad={thumb.onLoad}
                onError={() => {
                  thumb.onError();
                  if (resolvedThumbUrl) onThumbnailError?.(entry.id, resolvedThumbUrl);
                }}
              />
            ) : null}
          </span>
          <SelectionCircle badge entryId={entry.id} name={entry.name} label={selectItemLabel ? selectItemLabel(entry.name) : entry.name} selected={selected} onSelect={onSelect} />
        </span>
        <div className="mp-file-row-name-text">
          <span className="mp-file-row-name-line"><span className="mp-file-row-name mp-text-truncate" title={entry.name}>{renderEntryName(entry)}</span>
            {entry.pinned ? <span className="mp-pin-mark mp-pin-mark--inline" role="img" aria-label={pinnedLabel ?? starredLabel}><Icon name="pin" size={14} /></span> : null}
            {entry.starred ? <span className="mp-star-mark mp-star-mark--inline" role="img" aria-label={starredLabel}><Icon name="star" size={12} /></span> : null}
            {membership ? <span className="mp-collection-membership" title={membership.tooltip} aria-label={membership.tooltip}><Icon name="collection" size={12} />{membership.count}</span> : null}
          </span>
          {entry.secondaryLabel ? <span className="mp-file-row-secondary">{entry.secondaryLabel}</span> : null}
        </div>
      </div>
      <span className="mp-file-row-cell mp-text-truncate mp-list-size" title={entry.sizeTitle}>{entry.sizeLabel}</span>
      <span className="mp-file-row-cell mp-text-truncate" title={entry.modifiedTitle}>{entry.modifiedLabel}</span>
      {entry.addedAtLabel !== undefined ? <span className="mp-file-row-cell mp-text-truncate" title={entry.addedAtLabel}>{entry.addedAtLabel}</span> : null}
      {actions !== undefined ? (
        <span
          className="mp-file-row-actions"
          onClick={(event) => event.stopPropagation()}
          onDoubleClick={(event) => event.stopPropagation()}
        >
          {actions}
        </span>
      ) : null}
    </div>
  );
});

import { memo, type ReactNode } from "react";
import { Icon } from "./Icon";
import { renderEntryName } from "./FileCard";
import { SelectionCircle } from "./SelectionCircle";
import { useThumbImageState } from "./useThumbImageState";
import { entryVisual } from "../domain/entryVisual";
import {
  fileEntryClickHandler,
  fileEntryKeyDownHandler,
  fileEntryOptionProps,
  useFileEntryTabStop,
  type FileEntryCommonProps,
} from "./fileEntry";

export interface FileRowProps extends FileEntryCommonProps {
  /** Optional trailing cell (e.g. trash inline actions); clicks do not toggle selection. */
  actions?: ReactNode;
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
  tabStop = true,
  actions,
  restoring,
  onItemDragStart,
  collectionMembership,
}: FileRowProps) {
  const { setRootRef } = useFileEntryTabStop(tabStop, itemRef);
  const resolvedThumbUrl = thumbnailUrl ?? entry.thumbnailUrl ?? null;
  const membership = collectionMembership ?? entry.collectionMembership;
  const visual = entryVisual(entry.kind, entry.category);
  const thumb = useThumbImageState(resolvedThumbUrl, onThumbnailLoad ? () => onThumbnailLoad(entry.id) : undefined, { keep: true });
  const handleClick = fileEntryClickHandler(entry.id, onSelect);
  const handleKeyDown = fileEntryKeyDownHandler(entry, { onSelect, onOpen, onArrowNav }, { horizontal: false, selfTargetOnly: true });

  return (
    <div
      role="option"
      {...fileEntryOptionProps({
        entry, selected, ariaPosInSet, ariaSetSize, tabStop, restoring,
        className: `${actions === undefined ? "mp-file-row" : "mp-file-row mp-file-row--with-actions"}${entry.changeHighlighted ? " mp-change-highlight" : ""}`,
        onItemDragStart, setRootRef, onClick: handleClick, onDoubleClick: () => onOpen(entry), onKeyDown: handleKeyDown,
      })}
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

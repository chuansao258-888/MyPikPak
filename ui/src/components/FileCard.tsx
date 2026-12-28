import { memo, useCallback, useState } from "react";
import { Icon, type IconName } from "./Icon";
import { SelectionCircle } from "./SelectionCircle";
import { useThumbImageState } from "./useThumbImageState";
import {
  fileEntryClickHandler,
  fileEntryKeyDownHandler,
  fileEntryOptionProps,
  useFileEntryTabStop,
  type FileEntryCommonProps,
} from "./fileEntry";

export type EntryCategory = "folder" | "video" | "image" | "audio" | "doc" | "archive" | "other";

export interface CollectionPreviewChild {
  id: string;
  category: EntryCategory;
  modifiedAt?: string | null;
}

export interface CollectionMembershipBadge { count: number; tooltip: string }

export interface CollectionEntry {
  id: string;
  name: string;
  kind: "folder" | "file";
  category: EntryCategory;
  sizeLabel: string;
  modifiedLabel: string;
  /** Hover hint when a list cell shows a placeholder instead of a value. */
  sizeTitle?: string;
  modifiedTitle?: string;
  addedAtLabel?: string;
  modifiedAt?: string | null;
  secondaryLabel?: string;
  /** §9 T0: shows the in-place ★ marker when true (optional so trash/other lists are unaffected). */
  starred?: boolean;
  pinned?: boolean;
  /** M7 search hits only: <mark> segments; text and order are never changed. */
  highlight?: { text: string; matched: boolean }[];
  thumbnailUrl?: string | null;
  previewChildren?: readonly CollectionPreviewChild[];
  collectionMembership?: CollectionMembershipBadge;
  changeHighlighted?: boolean;
  /** LC-61: an action on this entry still runs; the labels say which one. */
  pending?: boolean;
}

export interface FileCardProps extends FileEntryCommonProps {
  metaText: string;
  pinnedStarredLabel?: string;
  previewThumbs?: readonly { id: string; url: string }[];
}

export const FileCard = memo(function FileCard({
  entry,
  selected,
  metaText,
  starredLabel,
  selectItemLabel,
  pinnedLabel,
  pinnedStarredLabel,
  thumbnailUrl,
  previewThumbs,
  onThumbnailError,
  onThumbnailLoad,
  ariaPosInSet,
  ariaSetSize,
  onSelect,
  onOpen,
  onArrowNav,
  itemRef,
  tabStop = true,
  restoring,
  onItemDragStart,
  collectionMembership,
}: FileCardProps) {
  const { setRootRef } = useFileEntryTabStop(tabStop, itemRef);
  const iconName: IconName = entry.category;
  const membership = collectionMembership ?? entry.collectionMembership;
  const resolvedThumbUrl = thumbnailUrl ?? entry.thumbnailUrl ?? null;
  const thumb = useThumbImageState(resolvedThumbUrl, onThumbnailLoad ? () => onThumbnailLoad(entry.id) : undefined, { keep: true });
  const [failedPreviewUrls, setFailedPreviewUrls] = useState<Record<string, true>>({});
  const handlePreviewFail = useCallback((url: string) => {
    setFailedPreviewUrls((prev) => ({ ...prev, [url]: true }));
  }, []);

  const activePreviewThumbs =
    entry.kind === "folder" && previewThumbs && previewThumbs.length > 0
      ? previewThumbs.filter((tile) => !failedPreviewUrls[tile.url]).slice(0, 3)
      : [];

  const handleClick = fileEntryClickHandler(entry.id, onSelect);
  const handleKeyDown = fileEntryKeyDownHandler(entry, { onSelect, onOpen, onArrowNav }, { horizontal: true, selfTargetOnly: false });

  return (
    <div
      role="option"
      {...fileEntryOptionProps({
        entry, selected, ariaPosInSet, ariaSetSize, tabStop, restoring,
        className: `mp-file-card${entry.changeHighlighted ? " mp-change-highlight" : ""}`,
        onItemDragStart, setRootRef, onClick: handleClick, onDoubleClick: () => onOpen(entry), onKeyDown: handleKeyDown,
      })}
    >
      <div className={`mp-file-card-thumb mp-cat-${entry.category}`}>
        <SelectionCircle entryId={entry.id} name={entry.name} label={selectItemLabel ? selectItemLabel(entry.name) : entry.name} selected={selected} onSelect={onSelect} />
        {activePreviewThumbs.length > 0 ? (
          <div
            className={`mp-folder-preview mp-folder-preview--${activePreviewThumbs.length}`}
            data-testid="folder-preview-tiles"
          >
            {activePreviewThumbs.map((tile, idx) => (
              <FolderPreviewTile
                key={`${tile.url}-${idx}`}
                id={tile.id}
                url={tile.url}
                onFail={handlePreviewFail}
                onThumbnailError={onThumbnailError}
                onThumbnailLoad={onThumbnailLoad}
              />
            ))}
          </div>
        ) : (
          <>
            <Icon name={iconName} size={32} />
            {entry.kind === "file" && resolvedThumbUrl && !thumb.failed ? (
              <img
                ref={thumb.imgRef}
                className={`mp-file-card-thumb-img${thumb.loaded ? ` is-loaded${thumb.cached ? "" : " mp-thumb-fade-in"}` : ""}${thumb.cached ? " is-cached" : ""}`}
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
          </>
        )}
        {entry.starred || entry.pinned ? (
          <span
            className={`mp-file-card-status-badge${entry.starred && entry.pinned ? " mp-file-card-status-badge--combined" : ""}`}
            role="img"
            aria-label={entry.pinned && entry.starred ? (pinnedStarredLabel ?? starredLabel) : entry.pinned ? (pinnedLabel ?? starredLabel) : starredLabel}
          >
            {entry.pinned ? <Icon name="pin" size={14} className="mp-file-card-status-icon--pin" /> : null}
            {entry.starred ? <Icon name="star" size={14} className="mp-file-card-status-icon--star" /> : null}
          </span>
        ) : null}
      </div>
      <p className="mp-file-card-name mp-text-truncate" title={entry.name}>
        {renderEntryName(entry)}{membership && <span className="mp-collection-membership" title={membership.tooltip} aria-label={membership.tooltip}><Icon name="collection" size={12} />{membership.count}</span>}
      </p>
      <p className="mp-file-card-meta mp-text-truncate" title={metaText}>{metaText}</p>
    </div>
  );
});

function FolderPreviewTile({
  id,
  url,
  onFail,
  onThumbnailError,
  onThumbnailLoad,
}: {
  id: string;
  url: string;
  onFail: (url: string) => void;
  onThumbnailError?: (entryId: string, url: string) => void;
  onThumbnailLoad?: (entryId: string) => void;
}) {
  const thumb = useThumbImageState(url, onThumbnailLoad ? () => onThumbnailLoad(id) : undefined, { keep: true });
  return (
    <img
      ref={thumb.imgRef}
      className={`mp-folder-preview-tile${thumb.loaded ? ` is-loaded${thumb.cached ? "" : " mp-thumb-fade-in"}` : ""}${thumb.cached ? " is-cached" : ""}`}
      src={url}
      alt=""
      loading="lazy"
      decoding="async"
      onLoad={thumb.onLoad}
      onError={() => {
        thumb.onError();
        onFail(url);
        onThumbnailError?.(id, url);
      }}
    />
  );
}

export function renderEntryName(entry: CollectionEntry) {
  if (!entry.highlight) return entry.name;
  return entry.highlight.map((segment, index) =>
    segment.matched ? <mark key={index} className="mp-search-mark">{segment.text}</mark> : segment.text,
  );
}

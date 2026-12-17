import { memo, useCallback, useState, type KeyboardEvent, type MouseEvent } from "react";
import { Icon, type IconName } from "./Icon";
import { SelectionCircle } from "./SelectionCircle";
import { useThumbImageState } from "./useThumbImageState";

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
}

export interface FileCardProps {
  entry: CollectionEntry;
  selected: boolean;
  metaText: string;
  starredLabel: string;
  /** Caller-owned accessible name for the selection badge (locale `selectItem`). */
  selectItemLabel?: (name: string) => string;
  /** Caller-owned pinned badge accessible names. */
  pinnedLabel?: string;
  pinnedStarredLabel?: string;
  thumbnailUrl?: string | null;
  previewThumbs?: readonly { id: string; url: string }[];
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
  /** BRW-B18c: this card was re-inserted by a trash undo; show the restore tint. */
  restoring?: boolean;
  /** FE-PERF-01: stable `(event, entryId)` callback; the card supplies its own id. */
  onItemDragStart?: (event: React.DragEvent<HTMLDivElement>, entryId: string) => void;
  /** FE-PERF-01: separate badge prop so FileList never has to clone the entry. */
  collectionMembership?: CollectionMembershipBadge;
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
  restoring,
  onItemDragStart,
  collectionMembership,
}: FileCardProps) {
  const iconName: IconName = entry.category;
  const membership = collectionMembership ?? entry.collectionMembership;
  const resolvedThumbUrl = thumbnailUrl ?? entry.thumbnailUrl ?? null;
  const thumb = useThumbImageState(resolvedThumbUrl, onThumbnailLoad ? () => onThumbnailLoad(entry.id) : undefined);
  const [failedPreviewUrls, setFailedPreviewUrls] = useState<Record<string, true>>({});
  const handlePreviewFail = useCallback((url: string) => {
    setFailedPreviewUrls((prev) => ({ ...prev, [url]: true }));
  }, []);

  const activePreviewThumbs =
    entry.kind === "folder" && previewThumbs && previewThumbs.length > 0
      ? previewThumbs.filter((tile) => !failedPreviewUrls[tile.url]).slice(0, 3)
      : [];

  const handleClick = (event: MouseEvent<HTMLDivElement>) => {
    onSelect(entry.id, { additive: event.ctrlKey || event.metaKey, range: event.shiftKey });
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === " ") {
      event.preventDefault();
      onSelect(entry.id, { additive: true, range: false });
    } else if (event.key === "Enter") {
      event.preventDefault();
      onOpen(entry);
    } else if (event.key === "ArrowRight" || event.key === "ArrowDown") {
      event.preventDefault();
      onArrowNav(entry.id, "next", event.shiftKey);
    } else if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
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
      className={`mp-file-card${entry.changeHighlighted ? " mp-change-highlight" : ""}`}
      draggable={onItemDragStart ? true : undefined}
      onDragStart={onItemDragStart ? (event) => onItemDragStart(event, entry.id) : undefined}
      onClick={handleClick}
      onMouseDown={(event) => { if (event.shiftKey) event.preventDefault(); }}
      onDoubleClick={() => onOpen(entry)}
      onKeyDown={handleKeyDown}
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
  const thumb = useThumbImageState(url, onThumbnailLoad ? () => onThumbnailLoad(id) : undefined);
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

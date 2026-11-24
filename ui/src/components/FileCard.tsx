import { memo, type KeyboardEvent, type MouseEvent } from "react";
import { Icon, type IconName } from "./Icon";

export type EntryCategory = "folder" | "video" | "image" | "audio" | "doc" | "archive" | "other";

export interface CollectionEntry {
  id: string;
  name: string;
  kind: "folder" | "file";
  category: EntryCategory;
  sizeLabel: string;
  modifiedLabel: string;
  secondaryLabel?: string;
  /** §9 T0: shows the in-place ★ marker when true (optional so trash/other lists are unaffected). */
  starred?: boolean;
  /** M7 search hits only: <mark> segments; text and order are never changed. */
  highlight?: { text: string; matched: boolean }[];
}

export interface FileCardProps {
  entry: CollectionEntry;
  selected: boolean;
  metaText: string;
  starredLabel: string;
  ariaPosInSet?: number;
  ariaSetSize?: number;
  onSelect: (entryId: string, additive: boolean) => void;
  onOpen: (entry: CollectionEntry) => void;
  onArrowNav: (currentId: string, direction: "next" | "prev") => void;
  itemRef?: (el: HTMLElement | null) => void;
}

export const FileCard = memo(function FileCard({
  entry,
  selected,
  metaText,
  starredLabel,
  ariaPosInSet,
  ariaSetSize,
  onSelect,
  onOpen,
  onArrowNav,
  itemRef,
}: FileCardProps) {
  const iconName: IconName = entry.category;

  const handleClick = (event: MouseEvent<HTMLDivElement>) => {
    onSelect(entry.id, event.ctrlKey || event.metaKey);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === " ") {
      event.preventDefault();
      onSelect(entry.id, true);
    } else if (event.key === "Enter") {
      event.preventDefault();
      onOpen(entry);
    } else if (event.key === "ArrowRight" || event.key === "ArrowDown") {
      event.preventDefault();
      onArrowNav(entry.id, "next");
    } else if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
      event.preventDefault();
      onArrowNav(entry.id, "prev");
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
      className="mp-file-card"
      onClick={handleClick}
      onDoubleClick={() => onOpen(entry)}
      onKeyDown={handleKeyDown}
    >
      <div className={`mp-file-card-thumb mp-cat-${entry.category}`}>
        <span className="mp-file-card-check" aria-hidden="true">
          <Icon name="check" size={14} />
        </span>
        <Icon name={iconName} size={24} />
        {entry.starred ? (
          <span className="mp-star-mark" role="img" aria-label={starredLabel}><Icon name="star" size={14} /></span>
        ) : null}
      </div>
      <p className="mp-file-card-name" title={entry.name}>
        {renderEntryName(entry)}
      </p>
      <p className="mp-file-card-meta">{metaText}</p>
    </div>
  );
});

export function renderEntryName(entry: CollectionEntry) {
  if (!entry.highlight) return entry.name;
  return entry.highlight.map((segment, index) =>
    segment.matched ? <mark key={index} className="mp-search-mark">{segment.text}</mark> : segment.text,
  );
}

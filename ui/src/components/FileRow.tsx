import type { KeyboardEvent, MouseEvent } from "react";
import { Icon } from "./Icon";
import type { CollectionEntry } from "./FileCard";

export interface FileRowProps {
  entry: CollectionEntry;
  selected: boolean;
  onSelect: (entryId: string, additive: boolean) => void;
  onOpen: (entry: CollectionEntry) => void;
  onArrowNav: (currentId: string, direction: "next" | "prev") => void;
  itemRef?: (el: HTMLElement | null) => void;
}

/**
 * Shared FileRow (DESIGN-UI-07 rule 5 & DEC-050: Name / Size / Modified, top inset separator,
 * no FX-02 pointer specular on frequent list items).
 */
export function FileRow({
  entry,
  selected,
  onSelect,
  onOpen,
  onArrowNav,
  itemRef,
}: FileRowProps) {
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
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      onArrowNav(entry.id, "next");
    } else if (event.key === "ArrowUp") {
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
      data-entry-id={entry.id}
      className="mp-file-row"
      onClick={handleClick}
      onDoubleClick={() => onOpen(entry)}
      onKeyDown={handleKeyDown}
    >
      <div className="mp-file-row-name-cell">
        <span className={`mp-type-tile mp-tile-${entry.category}`} aria-hidden="true">
          <Icon name={entry.category} size={18} />
          {selected ? (
            <span className="mp-type-check-badge">
              <Icon name="check" size={10} />
            </span>
          ) : null}
        </span>
        <span className="mp-file-row-name" title={entry.name}>
          {entry.name}
        </span>
      </div>
      <span className="mp-file-row-cell mp-list-size">{entry.sizeLabel}</span>
      <span className="mp-file-row-cell">{entry.modifiedLabel}</span>
    </div>
  );
}

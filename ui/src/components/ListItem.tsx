import type { ReactNode } from "react";
import { Icon, type IconName } from "./Icon";
import { entryVisual } from "../domain/entryVisual";

export interface ListItemProps {
  label: string;
  /** LC-53: a second line, such as the reason of a grey row. */
  description?: string;
  icon?: IconName;
  disabled?: boolean;
  selected?: boolean;
  trailing?: ReactNode;
  onClick?: () => void;
  onOpen?: () => void;
  onFocus?: () => void;
}

/**
 * Shared picker row (Figma 660:3839 List Item / Shared, 54 px row).
 * Single click selects, double click or trailing control drills in.
 */
export function ListItem({ label, description, icon, disabled = false, selected = false, trailing, onClick, onOpen, onFocus }: ListItemProps) {
  const visual = entryVisual("folder");
  const name = <span className="mp-list-item-label mp-text-truncate" title={label}>{label}</span>;
  return (
    <div
      role="option"
      aria-label={label}
      aria-description={description}
      tabIndex={disabled ? -1 : 0}
      onFocus={onFocus}
      aria-selected={selected}
      aria-disabled={disabled}
      className={`mp-list-item${disabled ? " mp-list-item--disabled" : ""}${selected ? " mp-list-item--selected" : ""}`}
      onClick={() => {
        if (!disabled) onClick?.();
      }}
      onKeyDown={(event) => {
        if (disabled || event.target !== event.currentTarget) return;
        if (event.key === " " || event.key === "Enter") {
          event.preventDefault();
          if (event.key === "Enter" && onOpen) onOpen();
          else onClick?.();
        }
      }}
      onDoubleClick={() => {
        if (!disabled) onOpen?.();
      }}
    >
      <span className={`mp-type-tile mp-tile-${visual.tileClass}`} aria-hidden="true">
        <Icon name={icon ?? visual.icon} size={18} />
      </span>
      {description ? (
        <span className="mp-list-item-text">
          {name}
          <small className="mp-text-truncate" title={description}>{description}</small>
        </span>
      ) : name}
      {trailing}
    </div>
  );
}

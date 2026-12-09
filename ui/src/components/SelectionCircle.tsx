import { type MouseEvent } from "react";
import { Icon } from "./Icon";

export interface SelectionCircleProps {
  entryId: string;
  name: string;
  selected: boolean;
  onSelect: (entryId: string, modifiers: { additive: boolean; range: boolean }) => void;
}

/**
 * BRW-B22a: the shared 20 px selection check (28 px hit area). A click toggles the item
 * additively (same as Ctrl+click, moves the anchor); Shift+click extends a range.
 * Space on the focused row already toggles, so the control itself stays out of the tab order.
 */
export function SelectionCircle({ entryId, name, selected, onSelect }: SelectionCircleProps) {
  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    onSelect(entryId, { additive: true, range: event.shiftKey });
  };
  return (
    <button
      type="button"
      className="mp-select-circle"
      role="checkbox"
      aria-checked={selected}
      aria-label={`选择 ${name}`}
      tabIndex={-1}
      onClick={handleClick}
      onMouseDown={(event) => event.stopPropagation()}
      onDoubleClick={(event) => event.stopPropagation()}
    >
      <span className="mp-select-circle-ring" aria-hidden="true">
        <Icon name="check" size={12} />
      </span>
    </button>
  );
}

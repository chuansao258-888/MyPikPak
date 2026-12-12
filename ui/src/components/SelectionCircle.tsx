import { type MouseEvent } from "react";
import { Icon } from "./Icon";

export interface SelectionCircleProps {
  entryId: string;
  name: string;
  selected: boolean;
  /** Mixed state for group toggles (select-all headers). */
  indeterminate?: boolean;
  /** Overrides the default `选择 ${name}` accessible name (e.g. the header's 全选). */
  label?: string;
  /** In the tab order: for lists whose rows have no Space-to-toggle (e.g. My Shares). */
  focusable?: boolean;
  /** SEL-R1: row badge variant — rides the tile as a sibling overlay (full tile hit area). */
  badge?: boolean;
  onSelect: (entryId: string, modifiers: { additive: boolean; range: boolean }) => void;
}

/**
 * BRW-B22a: the shared 20 px selection check (28 px hit area). A click toggles the item
 * additively (same as Ctrl+click, moves the anchor); Shift+click extends a range.
 * Space on the focused row already toggles, so the control itself stays out of the tab order.
 */
export function SelectionCircle({ entryId, name, selected, indeterminate = false, label, focusable = false, badge = false, onSelect }: SelectionCircleProps) {
  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    onSelect(entryId, { additive: true, range: event.shiftKey });
  };
  return (
    <button
      type="button"
      className={`mp-select-circle${badge ? " mp-select-circle--badge" : ""}`}
      role="checkbox"
      aria-checked={indeterminate ? "mixed" : selected}
      aria-label={label ?? `选择 ${name}`}
      tabIndex={focusable ? 0 : -1}
      onClick={handleClick}
      onMouseDown={(event) => event.stopPropagation()}
      onDoubleClick={(event) => event.stopPropagation()}
    >
      <span className="mp-select-circle-ring" aria-hidden="true">
        {selected ? <Icon name="check" size={badge ? 10 : 12} /> : indeterminate ? <span className="mp-select-circle-dash" /> : null}
      </span>
    </button>
  );
}

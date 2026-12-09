import { Icon } from "../../../components";

/**
 * SHR-UI-R6 row selection circle. Deliberately a standalone file so it can be
 * swapped for the shared BRW-B22 control when that lands on master.
 */
export function RowSelectionCircle({ checked, indeterminate = false, label, disabled, onToggle }: {
  checked: boolean;
  indeterminate?: boolean;
  label: string;
  disabled?: boolean;
  onToggle: () => void;
}) {
  return <button type="button" role="checkbox" aria-checked={indeterminate ? "mixed" : checked}
    className="mp-share-select-circle" disabled={disabled} aria-label={label}
    onClick={(event) => { event.stopPropagation(); onToggle(); }}>
    <span className="mp-share-select-circle-dot" aria-hidden="true">
      {checked ? <Icon name="check" size={12} /> : indeterminate ? <span className="mp-share-select-circle-dash" /> : null}
    </span>
  </button>;
}

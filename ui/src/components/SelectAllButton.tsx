import { HeaderActionButton } from "./HeaderActionButton";
import { PAGE_KEYS, useKeyHint } from "./shortcuts";

export interface SelectAllButtonProps {
  /** All currently loaded selectable ids, in filtered display order (incl. virtualized offscreen). */
  ids: readonly string[];
  selectedIds: readonly string[];
  onChange: (ids: string[]) => void;
  disabled?: boolean;
  /** Caller-owned wording (e.g. zhCN.transfers.toggleAllSelectionLabel); components may not import locales. */
  label: (allSelected: boolean) => string;
}

/** Exact all-selected membership over the loaded scope: one O(n) Set pass (SEL-F2). */
export function areAllSelected(ids: readonly string[], selectedIds: readonly string[]): boolean {
  if (ids.length === 0 || selectedIds.length !== ids.length) {
    return false;
  }
  const selected = new Set(selectedIds);
  return ids.every((id) => selected.has(id));
}

/**
 * SEL-R2/R3: the shared 36 px header 全选 / 取消全选 toggle. One click replaces the
 * selection with `ids` (never a union with hidden leftovers); an exact all-selection
 * clears. Membership runs through a Set, O(n) over the loaded ids.
 */
export function SelectAllButton({ ids, selectedIds, onChange, disabled = false, label }: SelectAllButtonProps) {
  const allSelected = areAllSelected(ids, selectedIds);
  const keyHint = useKeyHint();
  return (
    <HeaderActionButton
      // KBD-5: Ctrl+A selects; it never clears, so 取消全选 names no key.
      {...(allSelected ? null : keyHint(label(false), PAGE_KEYS.selectAll))}
      disabled={disabled || ids.length === 0}
      onClick={() => onChange(allSelected ? [] : [...ids])}
    >
      {label(allSelected)}
    </HeaderActionButton>
  );
}

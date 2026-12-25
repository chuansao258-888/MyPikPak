import type { CollectionViewMode } from "../ContentHeader";
import type { IconName } from "../Icon";
import { areAllSelected } from "../SelectAllButton";

/** One action of the page header, offered again by the page menu and the keyboard (CONS-R6). */
export interface PageCommand {
  id: string;
  label: string;
  icon: IconName;
  /** `origin` takes the focus back when a dialog opened from here closes. */
  onSelect: (origin: HTMLElement) => void;
  /** RCM-2: an entry that cannot run is shown disabled, never left out. */
  disabled?: boolean;
  tone?: "danger";
  /** What the key does when it differs from the entry (Ctrl+A never clears a full selection). */
  onKey?: () => void;
}

type CommandParts = Pick<PageCommand, "label" | "disabled"> & { onSelect: PageCommand["onSelect"] };

/** The ids that also answer to a key (KBD-1, KBD-4). */
export const REFRESH_COMMAND = "refresh";
export const SELECT_ALL_COMMAND = "select-all";
export const NEW_FOLDER_COMMAND = "new-folder";

export const refreshCommand = (parts: CommandParts): PageCommand => ({ id: REFRESH_COMMAND, icon: "refresh", ...parts });

export const newFolderCommand = (parts: CommandParts): PageCommand => ({ id: NEW_FOLDER_COMMAND, icon: "plus", ...parts });

/** Takes the same values as SelectAllButton, so the entry, the button and Ctrl+A share one scope (CONS-R1). */
// reuse-ignore: menu entry and key of SelectAllButton, shares its areAllSelected (CONS-R1)
export function selectAllCommand({ ids, selectedIds, onChange, disabled = false, label }: {
  ids: readonly string[];
  selectedIds: readonly string[];
  onChange: (ids: string[]) => void;
  disabled?: boolean;
  label: (allSelected: boolean) => string;
}): PageCommand {
  const allSelected = areAllSelected(ids, selectedIds);
  return {
    id: SELECT_ALL_COMMAND,
    icon: "check",
    label: label(allSelected),
    disabled: disabled || ids.length === 0,
    onSelect: () => onChange(allSelected ? [] : [...ids]),
    onKey: () => onChange([...ids]),
  };
}

/** The grid/list toggle of the header, named after the view it leads to. */
export function viewCommand({ viewMode, toGridLabel, toListLabel, onChange, disabled }: {
  viewMode: CollectionViewMode;
  toGridLabel: string;
  toListLabel: string;
  onChange: (mode: CollectionViewMode) => void;
  disabled?: boolean;
}): PageCommand {
  const next: CollectionViewMode = viewMode === "grid" ? "list" : "grid";
  return { id: "view", icon: next, label: next === "list" ? toListLabel : toGridLabel, disabled, onSelect: () => onChange(next) };
}

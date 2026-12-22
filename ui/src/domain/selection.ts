/** Shared selection transition shape for list pages (Files and Trash). */
export interface SelectAllState {
  items: readonly { id: string }[];
  selectedIds: readonly string[];
  selectionAnchorId: string | null;
}

/** Toggles the loaded list between all-selected and empty, then clears the anchor. */
export function toggleSelectAll<State extends SelectAllState>(state: State): State {
  if (state.items.length === 0) {
    return state;
  }
  const selected = new Set(state.selectedIds);
  const allSelected =
    state.selectedIds.length === state.items.length &&
    state.items.every((item) => selected.has(item.id));
  return {
    ...state,
    selectedIds: allSelected ? [] : state.items.map((item) => item.id),
    selectionAnchorId: null,
  } as State;
}

import type { FilesState } from "./types";
import { selectInList } from "../../../components/selection/listSelection";

/** BRW-B14: pointer/keyboard multi-select over the current loaded display order. */
export function selectFilesEntry(
  state: FilesState,
  entryId: string,
  modifiers: { additive: boolean; range: boolean } | boolean,
): FilesState {
  const next = selectInList(
    state.items.map((item) => item.id),
    { selectedIds: state.selectedIds, anchorId: state.selectionAnchorId },
    entryId,
    modifiers,
  );
  if (next.selectedIds === state.selectedIds && next.anchorId === state.selectionAnchorId) {
    return state;
  }
  return { ...state, selectedIds: next.selectedIds, selectionAnchorId: next.anchorId };
}

export function toggleSelectAllLoaded(state: FilesState): FilesState {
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
  };
}

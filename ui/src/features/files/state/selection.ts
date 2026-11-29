import type { FilesState } from "./types";

/** BRW-B14: pointer/keyboard multi-select over the current loaded display order. */
export function selectFilesEntry(
  state: FilesState,
  entryId: string,
  modifiers: { additive: boolean; range: boolean } | boolean,
): FilesState {
  const resolved = typeof modifiers === "boolean" ? { additive: modifiers, range: false } : modifiers;
  const targetIndex = state.items.findIndex((item) => item.id === entryId);
  if (targetIndex < 0) {
    return state;
  }
  const anchorIndex = state.selectionAnchorId === null ? -1 : state.items.findIndex((item) => item.id === state.selectionAnchorId);
  if (resolved.range && anchorIndex >= 0) {
    const range = state.items.slice(Math.min(anchorIndex, targetIndex), Math.max(anchorIndex, targetIndex) + 1).map((item) => item.id);
    return { ...state, selectedIds: resolved.additive ? [...new Set([...state.selectedIds, ...range])] : range };
  }
  if (!resolved.additive) {
    return {
      ...state,
      selectedIds: [entryId],
      selectionAnchorId: entryId,
    };
  }
  const exists = state.selectedIds.includes(entryId);
  return {
    ...state,
    selectedIds: exists
      ? state.selectedIds.filter((id) => id !== entryId)
      : [...state.selectedIds, entryId],
    selectionAnchorId: entryId,
  };
}

export function toggleSelectAllLoaded(state: FilesState): FilesState {
  if (state.items.length === 0) {
    return state;
  }
  const allSelected =
    state.selectedIds.length === state.items.length &&
    state.items.every((item) => state.selectedIds.includes(item.id));
  return {
    ...state,
    selectedIds: allSelected ? [] : state.items.map((item) => item.id),
  };
}

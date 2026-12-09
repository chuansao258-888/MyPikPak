export interface SharesSelection {
  selectedIds: string[];
  anchorId: string | null;
}

export const emptySelection: SharesSelection = { selectedIds: [], anchorId: null };

/** SHR-UI-R6: mirrors the BRW-B14 pointer/keyboard multi-select over the loaded display order. */
export function selectSharesEntry(
  ids: readonly string[],
  selection: SharesSelection,
  id: string,
  modifiers: { additive: boolean; range: boolean },
): SharesSelection {
  const targetIndex = ids.indexOf(id);
  if (targetIndex < 0) return selection;
  const anchorIndex = selection.anchorId === null ? -1 : ids.indexOf(selection.anchorId);
  if (modifiers.range && anchorIndex >= 0) {
    const range = ids.slice(Math.min(anchorIndex, targetIndex), Math.max(anchorIndex, targetIndex) + 1);
    return {
      selectedIds: modifiers.additive ? [...new Set([...selection.selectedIds, ...range])] : range,
      anchorId: selection.anchorId,
    };
  }
  if (!modifiers.additive) return { selectedIds: [id], anchorId: id };
  return selection.selectedIds.includes(id)
    ? { selectedIds: selection.selectedIds.filter((item) => item !== id), anchorId: id }
    : { selectedIds: [...selection.selectedIds, id], anchorId: id };
}

export function toggleSharesAll(ids: readonly string[], selection: SharesSelection): SharesSelection {
  if (!ids.length) return selection;
  const allSelected = ids.every((id) => selection.selectedIds.includes(id));
  return { selectedIds: allSelected ? [] : [...ids], anchorId: allSelected ? null : selection.anchorId };
}

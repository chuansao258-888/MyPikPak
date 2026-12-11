/** Standard list selection model (TOP-PR-14, BRW-B14 semantics).
 *  One implementation shared by Files and Playback history: click selects one row,
 *  Ctrl/Cmd toggles additively, Shift extends from the anchor, anchor moves on
 *  every non-range activation. */
export interface ListSelection {
  selectedIds: string[];
  anchorId: string | null;
}

export function selectInList(
  ids: readonly string[],
  selection: ListSelection,
  entryId: string,
  modifiers: { additive: boolean; range: boolean } | boolean,
): ListSelection {
  const resolved = typeof modifiers === "boolean" ? { additive: modifiers, range: false } : modifiers;
  const targetIndex = ids.indexOf(entryId);
  if (targetIndex < 0) {
    return selection;
  }
  const anchorIndex = selection.anchorId === null ? -1 : ids.indexOf(selection.anchorId);
  if (resolved.range && anchorIndex >= 0) {
    const range = ids.slice(Math.min(anchorIndex, targetIndex), Math.max(anchorIndex, targetIndex) + 1);
    return {
      selectedIds: resolved.additive ? [...new Set([...selection.selectedIds, ...range])] : [...range],
      anchorId: selection.anchorId,
    };
  }
  if (!resolved.additive) {
    return { selectedIds: [entryId], anchorId: entryId };
  }
  const exists = selection.selectedIds.includes(entryId);
  return {
    selectedIds: exists
      ? selection.selectedIds.filter((id) => id !== entryId)
      : [...selection.selectedIds, entryId],
    anchorId: entryId,
  };
}

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { selectInList, type ListSelection } from "../../../components/selection/listSelection";

const EMPTY_SELECTION: ListSelection = { selectedIds: [], anchorId: null };

export interface CloudSelectionController {
  selectedIds: string[];
  selectedIdSet: ReadonlySet<string>;
  select: (entryId: string, modifiers: { additive: boolean; range: boolean }) => void;
  replace: (ids: readonly string[]) => void;
  add: (ids: readonly string[]) => void;
  clear: () => void;
}

// reuse-ignore: holds the selection of this list; every click goes through selectInList.
export function useCloudSelection(visibleIds: readonly string[]): CloudSelectionController {
  const [selection, setSelection] = useState<ListSelection>(EMPTY_SELECTION);
  const visibleIdsRef = useRef(visibleIds);
  visibleIdsRef.current = visibleIds;

  useEffect(() => {
    const visible = new Set(visibleIds);
    setSelection((previous) => {
      const selectedIds = previous.selectedIds.filter((id) => visible.has(id));
      const anchorId = previous.anchorId !== null && visible.has(previous.anchorId) ? previous.anchorId : null;
      if (selectedIds.length === previous.selectedIds.length && anchorId === previous.anchorId) {
        return previous;
      }
      return { selectedIds, anchorId };
    });
  }, [visibleIds]);

  const select = useCallback((entryId: string, modifiers: { additive: boolean; range: boolean }) => {
    setSelection((previous) => selectInList(visibleIdsRef.current, previous, entryId, modifiers));
  }, []);

  const replace = useCallback((ids: readonly string[]) => {
    setSelection({ selectedIds: [...ids], anchorId: null });
  }, []);

  const add = useCallback((ids: readonly string[]) => {
    setSelection((previous) => {
      const next = new Set(previous.selectedIds);
      let changed = false;
      for (const id of ids) {
        if (next.has(id)) continue;
        next.add(id);
        changed = true;
      }
      return changed
        ? { selectedIds: [...next], anchorId: previous.anchorId ?? ids[ids.length - 1] ?? null }
        : previous;
    });
  }, []);

  const clear = useCallback(() => {
    setSelection(EMPTY_SELECTION);
  }, []);

  const selectedIdSet = useMemo(() => new Set(selection.selectedIds), [selection.selectedIds]);

  return {
    selectedIds: selection.selectedIds,
    selectedIdSet,
    select,
    replace,
    add,
    clear,
  };
}

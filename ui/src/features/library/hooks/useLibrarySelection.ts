import { useCallback, useEffect, useRef, useState } from "react";
import type { DriveEntry } from "../../../domain/drive";
import type { LibraryWork } from "../../../domain/library";
import { applyPosterSelection } from "../domain/facetQuery";

interface ContextMenuState {
  anchor: HTMLElement;
  x: number;
  y: number;
}

interface Options {
  works: LibraryWork[];
  jobOpen: boolean;
}

// reuse-ignore: moved page state; its range rule (applyPosterSelection) replaces on Ctrl+Shift where selectInList adds, see QR-R2
export function useLibrarySelection({ works, jobOpen }: Options) {
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [context, setContext] = useState<ContextMenuState | null>(null);
  const selected = works.filter((work) => selectedIds.includes(work.folderId));
  // R18: the range anchor is an id, not "the last selected card", so a shelf
  // click after a wall click can fall back to a plain select instead of slicing
  // the shelf's resume order from a wall anchor it does not contain.
  const selectionAnchorRef = useRef<string | null>(null);
  const selectedIdsRef = useRef(selectedIds);
  selectedIdsRef.current = selectedIds;
  useEffect(() => {
    if (selectedIds.length === 0) selectionAnchorRef.current = null;
  }, [selectedIds.length]);
  const selectFrom = useCallback((order: readonly string[]) => (id: string, modifiers: { additive: boolean; range: boolean }) => {
    const anchor = selectionAnchorRef.current;
    setSelectedIds(applyPosterSelection(selectedIdsRef.current, id, modifiers, order as string[], anchor));
    if (!modifiers.range || anchor === null || !order.includes(anchor)) selectionAnchorRef.current = id;
  }, []);
  const clearSelection = useCallback(() => {
    selectionAnchorRef.current = null;
    setSelectedIds([]);
  }, []);
  const closeContext = useCallback(() => setContext(null), []);
  const openCardContext = (entry: DriveEntry, anchor: HTMLElement, x: number, y: number) => {
    if (jobOpen) return;
    if (!selectedIds.includes(entry.id)) {
      setSelectedIds([entry.id]);
      selectionAnchorRef.current = entry.id;
    }
    setContext({ anchor, x, y });
  };
  return {
    selectedIds,
    setSelectedIds,
    selected,
    context,
    openCardContext,
    closeContext,
    selectFrom,
    clearSelection,
  };
}

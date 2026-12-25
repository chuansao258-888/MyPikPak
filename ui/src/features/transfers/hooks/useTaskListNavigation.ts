import { useCallback, useEffect, useRef, type FocusEvent } from "react";

export function useTaskListNavigation(visibleIds: readonly string[], scrollToIndex: (index: number) => void) {
  const itemRefs = useRef<Map<string, HTMLElement>>(new Map());
  const prevIdsRef = useRef<readonly string[]>(visibleIds);
  const lastFocusedRef = useRef<{ id: string; index: number } | null>(null);
  const scrollToIndexRef = useRef(scrollToIndex);
  scrollToIndexRef.current = scrollToIndex;

  const focusIndex = useCallback((ids: readonly string[], index: number) => {
    if (ids.length === 0) return;
    const clamped = Math.min(ids.length - 1, Math.max(0, index));
    const targetId = ids[clamped];
    if (!targetId) return;
    lastFocusedRef.current = { id: targetId, index: clamped };
    const element = itemRefs.current.get(targetId);
    if (element) {
      element.focus({ preventScroll: true });
    } else {
      scrollToIndexRef.current(clamped);
      requestAnimationFrame(() => itemRefs.current.get(targetId)?.focus({ preventScroll: true }));
    }
  }, []);

  const rememberFocus = useCallback((id: string) => {
    const idx = visibleIds.indexOf(id);
    if (idx !== -1) lastFocusedRef.current = { id, index: idx };
  }, [visibleIds]);

  const handleFocusCapture = useCallback((event: FocusEvent<HTMLElement>) => {
    const row = (event.target as HTMLElement | null)?.closest<HTMLElement>("[data-task-id]");
    const id = row?.dataset.taskId;
    if (!id) return;
    const idx = visibleIds.indexOf(id);
    if (idx !== -1) lastFocusedRef.current = { id, index: idx };
  }, [visibleIds]);

  // F8: when a focused row disappears, move focus to the nearest surviving visible row.
  useEffect(() => {
    const prevIds = prevIdsRef.current;
    prevIdsRef.current = visibleIds;
    const tracked = lastFocusedRef.current;
    if (!tracked) return;
    const survivingIndex = visibleIds.indexOf(tracked.id);
    if (survivingIndex !== -1) {
      tracked.index = survivingIndex;
      return;
    }
    if (visibleIds.length === 0) {
      lastFocusedRef.current = null;
      return;
    }
    const active = document.activeElement;
    const focusDropped = active === null || active === document.body || !active.isConnected;
    if (!focusDropped || document.querySelector('[aria-modal="true"], dialog[open]')) return;
    const oldIndex = prevIds.indexOf(tracked.id);
    focusIndex(visibleIds, oldIndex !== -1 ? oldIndex : tracked.index);
  }, [visibleIds, focusIndex]);

  const focusNearest = useCallback(() => {
    const tracked = lastFocusedRef.current;
    if (!tracked || visibleIds.length === 0) return;
    focusIndex(visibleIds, tracked.index);
  }, [visibleIds, focusIndex]);

  const handleArrowNav = (currentId: string, direction: "next" | "prev") => {
    const index = visibleIds.indexOf(currentId);
    if (index === -1) return;
    const targetIndex = direction === "next"
      ? Math.min(visibleIds.length - 1, index + 1)
      : Math.max(0, index - 1);
    const targetId = visibleIds[targetIndex];
    if (!targetId) return;
    lastFocusedRef.current = { id: targetId, index: targetIndex };
    const element = itemRefs.current.get(targetId);
    if (element) {
      element.focus();
    } else {
      scrollToIndex(targetIndex);
      requestAnimationFrame(() => itemRefs.current.get(targetId)?.focus());
    }
  };

  const registerRef = (id: string) => (el: HTMLElement | null) => {
    if (el) itemRefs.current.set(id, el);
    else itemRefs.current.delete(id);
  };

  return { itemRefs, handleArrowNav, registerRef, handleFocusCapture, rememberFocus, focusNearest };
}

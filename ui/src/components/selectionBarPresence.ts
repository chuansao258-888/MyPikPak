import { useLayoutEffect, useRef } from "react";
import { awaitSecondClick } from "./secondClick";

// FB-06 (user 2026-12-19): the selection bar shares the bottom-centre slot with the app toast.
// Bars publish their open state here so feedback timing never queries the DOM.
export interface SelectionBarPresence {
  readonly open: boolean;
  readonly closedAt: number;
}

const openBars = new Set<symbol>();
const listeners = new Set<() => void>();
let snapshot: SelectionBarPresence = { open: false, closedAt: 0 };

function commit(next: SelectionBarPresence) {
  snapshot = next;
  for (const listener of [...listeners]) listener();
}

export function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function getSnapshot(): SelectionBarPresence {
  return snapshot;
}

export function publishSelectionBar(token: symbol, open: boolean): void {
  const wasOpen = openBars.size > 0;
  if (open) openBars.add(token);
  else openBars.delete(token);
  const isOpen = openBars.size > 0;
  if (isOpen === wasOpen) return;
  commit(isOpen ? { open: true, closedAt: 0 } : { open: false, closedAt: Date.now() });
}

export function clearSelectionBarClosedAt(): void {
  if (!snapshot.open && snapshot.closedAt !== 0) commit({ open: false, closedAt: 0 });
}

/** Publishes a mounted bottom tray's open state to the shared FB-06 slot store. */
export function useSelectionBarPresence(open: boolean): void {
  const tokenRef = useRef<symbol | null>(null);
  if (tokenRef.current === null) tokenRef.current = Symbol("selection-bar");
  useLayoutEffect(() => {
    const token = tokenRef.current!;
    publishSelectionBar(token, open);
    return () => { publishSelectionBar(token, false); };
  }, [open]);
  useLayoutEffect(() => open ? awaitSecondClick() : undefined, [open]);
}

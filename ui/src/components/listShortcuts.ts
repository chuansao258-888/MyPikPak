import type { KeyboardEvent } from "react";

/**
 * CONS-R5 (2026-12-13): the one keyboard contract for every multi-select workspace list.
 * Ctrl/Cmd+A → select all (same scope as the 全选 button, CONS-R1); Delete → the page's
 * primary removal action (same function as its bottom bar, CONS-R6); F2 → rename the single
 * selection where the page can rename. A missing handler leaves the key to the browser.
 */
export interface ListShortcutHandlers {
  onSelectAll?: () => void;
  onDelete?: () => void;
  onRename?: () => void;
}

const EDITABLE = "input, textarea, select, [contenteditable='true']";

/** Returns true when the key was handled (default prevented). */
export function handleListShortcut(event: KeyboardEvent, handlers: ListShortcutHandlers): boolean {
  if (event.defaultPrevented || event.altKey) return false;
  const target = event.target as Element | null;
  if (target?.closest?.(EDITABLE)) return false;
  const primary = event.ctrlKey || event.metaKey;
  let run: (() => void) | undefined;
  if (primary && !event.shiftKey && event.key.toLowerCase() === "a") run = handlers.onSelectAll;
  else if (!primary && !event.shiftKey && event.key === "Delete") run = handlers.onDelete;
  else if (!primary && !event.shiftKey && event.key === "F2") run = handlers.onRename;
  if (!run) return false;
  event.preventDefault();
  run();
  return true;
}

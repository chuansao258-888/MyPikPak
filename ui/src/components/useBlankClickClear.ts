import { useEffect, useRef, type KeyboardEvent, type RefObject } from "react";
import { shortcutRegistry } from "./shortcuts";

const NON_BLANK_SELECTOR = [
  '[role="option"]',
  '[role="listitem"]',
  ".mp-file-card",
  ".mp-file-row",
  ".mp-task-row",
  ".mp-work-poster-card",
  "button",
  "a",
  "input",
  "select",
  "textarea",
  "summary",
  "label",
  '[role="button"]',
  '[role="link"]',
  '[role="menuitem"]',
  '[role="menuitemcheckbox"]',
  '[role="menuitemradio"]',
  '[role="tab"]',
  '[role="combobox"]',
  '[role="checkbox"]',
  '[role="switch"]',
  '[role="slider"]',
  '[role="searchbox"]',
  '[tabindex]:not([tabindex="-1"])',
  '[contenteditable="true"]',
  ".mp-selection-bar",
  ".mp-selection-header",
  ".mp-floating-bubble",
  ".mp-toast",
  ".mp-batch-result",
  '[role="menu"]',
  '[role="dialog"]',
  '[role="alertdialog"]',
  "dialog",
  ".mp-popover",
  ".mp-drive-menu",
  ".mp-crumb-popover",
].join(", ");

export const OPEN_OVERLAY_SELECTOR = '[role="menu"], dialog[open], [role="dialog"], [role="alertdialog"]';
/** UI-84: the scrape panel is no overlay, but the first Esc closes it and leaves the selection behind it. */
const ESCAPE_LAYER_SELECTOR = `${OPEN_OVERLAY_SELECTOR}, .mp-scrape-panel`;
const EDITABLE_SELECTOR = 'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="textbox"], [role="searchbox"]';

function isScrollbarClick(target: Element, event: MouseEvent | PointerEvent): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const rect = target.getBoundingClientRect();
  if (target.scrollHeight > target.clientHeight && target.clientWidth > 0 && event.clientX >= rect.left + target.clientWidth) {
    return true;
  }
  if (target.scrollWidth > target.clientWidth && target.clientHeight > 0 && event.clientY >= rect.top + target.clientHeight) {
    return true;
  }
  return false;
}

type PageEscapeHandler = (event: globalThis.KeyboardEvent) => void;
const selectionHandlers = new Set<PageEscapeHandler>();
const fallbackHandlers = new Set<PageEscapeHandler>();
let unregisterEscape: (() => void) | undefined;

function registerPageEscape(handlers: Set<PageEscapeHandler>, handler: PageEscapeHandler) {
  handlers.add(handler);
  unregisterEscape ??= shortcutRegistry.register({
    id: "page.escape",
    keys: "Escape",
    preventDefault: false,
    handler: ({ event }) => {
      for (const handle of [...selectionHandlers, ...fallbackHandlers]) {
        handle(event);
        if (event.defaultPrevented) break;
      }
    },
  }).unregister;

  return () => {
    handlers.delete(handler);
    if (selectionHandlers.size === 0 && fallbackHandlers.size === 0) {
      unregisterEscape?.();
      unregisterEscape = undefined;
    }
  };
}

export function usePageEscapeFallback(handler: PageEscapeHandler, enabled: boolean) {
  const handlerRef = useRef(handler);
  handlerRef.current = handler;
  useEffect(() => {
    if (enabled) return registerPageEscape(fallbackHandlers, (event) => handlerRef.current(event));
  }, [enabled]);
}

export function useBlankClickClear(containerRef: RefObject<HTMLDivElement | null>, onClear?: () => void, hasSelection = true) {
  const clearRef = useRef(onClear);
  clearRef.current = onClear;
  const hasSelectionRef = useRef(hasSelection);
  hasSelectionRef.current = hasSelection;
  const handleEscape = (event: KeyboardEvent<HTMLDivElement> | globalThis.KeyboardEvent) => {
    const list = containerRef.current;
    const nativeEvent = "nativeEvent" in event ? event.nativeEvent : event;
    if (event.key !== "Escape" || event.defaultPrevented || nativeEvent.isComposing
      || !hasSelectionRef.current || !clearRef.current || !list
      || list.closest('[hidden], [inert], [aria-hidden="true"]')
      || document.querySelector(ESCAPE_LAYER_SELECTOR)
      || (event.target instanceof Element && event.target.closest(EDITABLE_SELECTOR))) return;
    event.preventDefault();
    clearRef.current();
  };
  useEffect(() => {
    const list = containerRef.current;
    if (!list) return;
    const region = list.closest<HTMLElement>(".mp-shell") ?? list.closest<HTMLElement>(".mp-page-slot") ?? list;
    let startedBlank = false;
    let endedBlank = false;
    const blank = (event: MouseEvent | PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return false;
      if (document.querySelector(OPEN_OVERLAY_SELECTOR)) return false;
      if (isScrollbarClick(target, event)) return false;
      return !target.closest(NON_BLANK_SELECTOR);
    };
    const down = (event: PointerEvent) => {
      startedBlank = event.button === 0 && !event.ctrlKey && !event.metaKey && !event.shiftKey && blank(event);
      endedBlank = false;
    };
    const up = (event: PointerEvent) => {
      endedBlank = event.button === 0 && blank(event);
    };
    const click = (event: MouseEvent) => {
      if (
        startedBlank
        && endedBlank
        && event.button === 0
        && !event.ctrlKey
        && !event.metaKey
        && !event.shiftKey
        && blank(event)
        && (region === list || list.getClientRects().length > 0)
        && !window.getSelection()?.toString()
      ) {
        clearRef.current?.();
      }
      startedBlank = false;
      endedBlank = false;
    };
    const unregister = registerPageEscape(selectionHandlers, (event) => {
      if (list.getClientRects().length > 0) handleEscape(event);
    });
    region.addEventListener("pointerdown", down);
    region.addEventListener("pointerup", up);
    region.addEventListener("click", click);
    return () => {
      unregister();
      region.removeEventListener("pointerdown", down);
      region.removeEventListener("pointerup", up);
      region.removeEventListener("click", click);
    };
  });
  return handleEscape;
}

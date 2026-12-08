import { useEffect, useRef, type KeyboardEvent, type RefObject } from "react";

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
  ".mp-tar-panel",
  '[role="menu"]',
  '[role="dialog"]',
  '[role="alertdialog"]',
  "dialog",
  ".mp-popover",
  ".mp-drive-menu",
  ".mp-crumb-popover",
].join(", ");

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

export function useBlankClickClear(containerRef: RefObject<HTMLDivElement | null>, onClear?: () => void) {
  const clearRef = useRef(onClear);
  clearRef.current = onClear;
  useEffect(() => {
    const list = containerRef.current;
    if (!list) return;
    const region = list.closest<HTMLElement>(".mp-shell") ?? list.closest<HTMLElement>(".mp-page-slot") ?? list;
    let startedBlank = false;
    let endedBlank = false;
    const blank = (event: MouseEvent | PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return false;
      if (document.querySelector('[role="menu"], dialog[open], [role="dialog"]')) return false;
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
    region.addEventListener("pointerdown", down);
    region.addEventListener("pointerup", up);
    region.addEventListener("click", click);
    return () => {
      region.removeEventListener("pointerdown", down);
      region.removeEventListener("pointerup", up);
      region.removeEventListener("click", click);
    };
  });
  return (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape" && !event.defaultPrevented && !document.querySelector('[role="menu"], dialog[open], [role="dialog"]')) {
      event.preventDefault();
      clearRef.current?.();
    }
  };
}

const NON_BLANK_CONTEXT_SELECTOR = `${NON_BLANK_SELECTOR}, .mp-page-header, .mp-filter-chips, .mp-sidebar, .mp-toolbar`;

/**
 * Listens for blank-area right-clicks across the full `.mp-content-scroll` canvas
 * (including empty space below short lists, empty folders, and page margins) so the
 * folder blank-area context menu is always reachable without hunting for the list box.
 */
export function useBlankContextMenu(
  pageRef: RefObject<HTMLElement | null>,
  enabled: boolean,
  onBlankContext?: (anchor: HTMLElement, x: number, y: number) => void,
) {
  const handlerRef = useRef(onBlankContext);
  handlerRef.current = onBlankContext;
  useEffect(() => {
    if (!enabled) return;
    const page = pageRef.current;
    if (!page) return;
    const canvas = page.closest<HTMLElement>(".mp-content-scroll") ?? page;
    const onContextMenu = (event: MouseEvent) => {
      if (event.defaultPrevented) return;
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (document.querySelector('[role="menu"], dialog[open], [role="dialog"]')) return;
      if (isScrollbarClick(target, event)) return;
      if (target.closest(NON_BLANK_CONTEXT_SELECTOR)) return;
      event.preventDefault();
      handlerRef.current?.(canvas, event.clientX, event.clientY);
    };
    canvas.addEventListener("contextmenu", onContextMenu);
    return () => {
      canvas.removeEventListener("contextmenu", onContextMenu);
    };
  }, [enabled, pageRef]);
}

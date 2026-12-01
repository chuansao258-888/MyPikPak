import { useEffect, useRef, type KeyboardEvent, type RefObject } from "react";

export function useBlankClickClear(containerRef: RefObject<HTMLDivElement | null>, onClear?: () => void) {
  const clearRef = useRef(onClear);
  clearRef.current = onClear;
  useEffect(() => {
    const list = containerRef.current;
    if (!list) return;
    const region = list.closest<HTMLElement>(".mp-page-slot") ?? list;
    let startedBlank = false;
    let endedBlank = false;
    const blank = (target: EventTarget | null) => {
      if (!(target instanceof HTMLElement)) return false;
      if (target === list || target === list.querySelector('[role="listbox"]')) return true;
      return target.matches(".mp-page-slot, .mp-page, .mp-files-keepalive, .mp-files-root, .mp-page-canvas, .mp-file-region");
    };
    const down = (event: PointerEvent) => {
      startedBlank = event.button === 0 && !event.ctrlKey && !event.metaKey && !event.shiftKey && blank(event.target);
      endedBlank = false;
    };
    const up = (event: PointerEvent) => { endedBlank = event.button === 0 && blank(event.target); };
    const click = (event: MouseEvent) => {
      if (startedBlank && endedBlank && event.button === 0 && !event.ctrlKey && !event.metaKey && !event.shiftKey && blank(event.target)
        && (region === list || list.getClientRects().length > 0) && !window.getSelection()?.toString()) clearRef.current?.();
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

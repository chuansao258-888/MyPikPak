import { useEffect, useRef } from "react";

export interface DismissRef {
  readonly current: Element | null;
}

export interface DismissOnOutsideClickOptions {
  open: boolean;
  refs: readonly DismissRef[];
  /** Receives the pointer event of an outside press; nothing for Escape. */
  onDismiss: (event?: PointerEvent) => void;
  /** Listen in the capture phase, e.g. to win over portal/dialog handlers. */
  capture?: boolean;
  closeOnEscape?: boolean;
  /** Replace the default Escape behavior (preventDefault + onDismiss). */
  onEscape?: (event: KeyboardEvent) => void;
  /** Ignore pointer targets that a nested popover owns (e.g. a Select listbox). */
  isDismissIgnored?: (target: Node, event: PointerEvent) => boolean;
}

/**
 * Closes a popover when a pointerdown lands outside every supplied ref, and
 * optionally on Escape. Refs/options may change every render without
 * re-subscribing; only the open/capture/escape flags gate the listeners.
 */
export function useDismissOnOutsideClick({
  open,
  refs,
  onDismiss,
  capture = false,
  closeOnEscape = true,
  onEscape,
  isDismissIgnored,
}: DismissOnOutsideClickOptions): void {
  const latest = useRef({ refs, onDismiss, onEscape, isDismissIgnored });
  latest.current = { refs, onDismiss, onEscape, isDismissIgnored };

  useEffect(() => {
    if (!open) return undefined;

    const handlePointerDown = (event: PointerEvent) => {
      if (!(event.target instanceof Node)) return;
      if (latest.current.isDismissIgnored?.(event.target, event)) return;
      for (const ref of latest.current.refs) {
        if (ref.current?.contains(event.target)) return;
      }
      latest.current.onDismiss(event);
    };

    const handleKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (latest.current.onEscape) {
        latest.current.onEscape(event);
        return;
      }
      event.preventDefault();
      latest.current.onDismiss();
    };

    document.addEventListener("pointerdown", handlePointerDown, capture);
    if (closeOnEscape) {
      document.addEventListener("keydown", handleKeyDown, capture);
    }
    return () => {
      document.removeEventListener("pointerdown", handlePointerDown, capture);
      document.removeEventListener("keydown", handleKeyDown, capture);
    };
  }, [open, capture, closeOnEscape]);
}


import { useCallback, useEffect, useRef, type RefObject } from "react";

/**
 * VWR-B21: pointer use of the chrome must not pin it and must not keep playback
 * shortcuts away from the picture. Tracks the input modality of the last gesture,
 * so a focus change can be told apart as pointer- or keyboard-originated, and
 * hands focus back to the player root (`tabIndex={-1}`).
 */
export function usePointerFocusReturn(rootRef: RefObject<HTMLElement | null>) {
  const pointerOriginatedRef = useRef(false);

  useEffect(() => {
    // Window capture runs before React's handlers of the same gesture, so the
    // modality is already known when the control's focus event arrives.
    const handlePointerDown = () => {
      pointerOriginatedRef.current = true;
    };
    const handleKeyDown = () => {
      pointerOriginatedRef.current = false;
    };
    window.addEventListener("pointerdown", handlePointerDown, true);
    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("pointerdown", handlePointerDown, true);
      window.removeEventListener("keydown", handleKeyDown, true);
    };
  }, []);

  const isPointerOriginated = useCallback(() => pointerOriginatedRef.current, []);

  /** VWR-B21b: a pointer interaction ended, so the picture owns focus again. */
  const returnFocusToRoot = useCallback(() => {
    const root = rootRef.current;
    if (!root || !pointerOriginatedRef.current || document.activeElement === root) return;
    root.focus({ preventScroll: true });
  }, [rootRef]);

  /** VWR-B21c: chrome about to turn inert never keeps the focus. */
  const parkFocusOnRoot = useCallback(() => {
    const root = rootRef.current;
    const active = document.activeElement;
    if (!root || active === root || !(active instanceof Node) || !root.contains(active)) return;
    root.focus({ preventScroll: true });
  }, [rootRef]);

  return { isPointerOriginated, returnFocusToRoot, parkFocusOnRoot };
}

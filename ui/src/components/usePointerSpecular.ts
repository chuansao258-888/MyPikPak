import { useCallback, useEffect, useRef } from "react";
import type { PointerEvent } from "react";
import { isReducedMotionActive } from "./motion";

/** Cache bounds on entry and coalesce CSS custom-property writes to one per frame. */
export function usePointerSpecular<T extends HTMLElement>() {
  const bounds = useRef<DOMRect | null>(null);
  const latest = useRef<{ x: number; y: number } | null>(null);
  const frame = useRef<number | null>(null);
  useEffect(() => () => {
    if (frame.current !== null) cancelAnimationFrame(frame.current);
  }, []);
  const onPointerEnter = useCallback((event: PointerEvent<T>) => {
    if (isReducedMotionActive()) return;
    bounds.current = event.currentTarget.getBoundingClientRect();
  }, []);
  const onPointerMove = useCallback((event: PointerEvent<T>) => {
    if (isReducedMotionActive()) return;
    const rect = bounds.current ?? event.currentTarget.getBoundingClientRect();
    bounds.current = rect;
    const element = event.currentTarget;
    latest.current = { x: event.clientX - rect.left, y: event.clientY - rect.top };
    if (frame.current !== null) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = null;
      const point = latest.current;
      if (!point) return;
      element.style.setProperty("--mx", `${point.x}px`);
      element.style.setProperty("--my", `${point.y}px`);
    });
  }, []);

  if (isReducedMotionActive()) return { onPointerEnter: undefined, onPointerMove: undefined };
  return { onPointerEnter, onPointerMove };
}

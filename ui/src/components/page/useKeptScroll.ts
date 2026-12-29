import { useLayoutEffect, useRef, type RefObject } from "react";

const RESTORE_FRAME_LIMIT = 6;

export interface UseKeptScrollOptions {
  active: boolean;
  scopeKey: string;
  containerRef: RefObject<HTMLElement | null>;
  scrollSelector?: string;
  /** False when a child restores the value through its own layout phase. */
  restoreHere?: boolean;
}

export interface KeptScroll {
  restoreScrollTop: number | null;
}

/**
 * Keeps one scroll position for each page scope. The position is written only
 * while the page is active and restored in the first layout of a matching return.
 */
// reuse-ignore: page scroll restoration is separate from navigation indicator geometry
export function useKeptScroll({
  active,
  scopeKey,
  containerRef,
  scrollSelector = ".mp-content-scroll",
  restoreHere = true,
}: UseKeptScrollOptions): KeptScroll {
  const positions = useRef(new Map<string, number>());
  const lastActive = useRef(active);
  const restoreScrollTop = active && !lastActive.current
    ? positions.current.get(scopeKey) ?? null
    : null;

  useLayoutEffect(() => {
    const scroll = containerRef.current?.closest<HTMLElement>(scrollSelector) ?? null;
    if (!scroll) {
      lastActive.current = active;
      return;
    }

    const remember = () => {
      if (active) positions.current.set(scopeKey, Math.max(0, scroll.scrollTop));
    };
    if (active) scroll.addEventListener("scroll", remember, { passive: true });

    const returning = active && !lastActive.current;
    const target = returning ? positions.current.get(scopeKey) ?? null : null;
    let frame: number | null = null;
    let frames = 0;
    let expected: number | null = null;
    let stopped = false;

    const stop = () => {
      stopped = true;
      if (frame !== null) cancelAnimationFrame(frame);
      frame = null;
    };
    const onScroll = () => {
      if (expected !== null && Math.abs(scroll.scrollTop - expected) <= 1) {
        expected = null;
        return;
      }
      stop();
    };

    if (restoreHere && target !== null) {
      scroll.addEventListener("scroll", onScroll, { passive: true });
      const apply = () => {
        frame = null;
        if (stopped) return;
        if (scroll.scrollTop !== target) scroll.scrollTop = target;
        expected = scroll.scrollTop;
        if (scroll.scrollTop === target || frames >= RESTORE_FRAME_LIMIT) return;
        frames += 1;
        frame = requestAnimationFrame(apply);
      };
      apply();
    }

    lastActive.current = active;
    return () => {
      // Never read scrollTop here: the next page already stands above this one, and scroll anchoring has added its height.
      if (active) scroll.removeEventListener("scroll", remember);
      if (restoreHere && target !== null) scroll.removeEventListener("scroll", onScroll);
      if (frame !== null) cancelAnimationFrame(frame);
    };
  }, [active, containerRef, restoreHere, scopeKey, scrollSelector]);

  return { restoreScrollTop };
}

import { useLayoutEffect, useRef, type RefObject } from "react";
import { INDICATOR_DURATION_MS, isReducedMotionActive, SPRING_INDICATOR_EASING } from "./motion";

interface UseNavIndicatorOptions {
  activeKey: string | null;
  itemCount: number;
  activeSelector?: string;
}

export interface NavIndicatorRefs {
  listRef: RefObject<HTMLElement | null>;
  indicatorRef: RefObject<HTMLSpanElement | null>;
}

/** M-04 sliding selection plate shared by the primary and settings navigation. */
export function useNavIndicator({
  activeKey,
  itemCount,
  activeSelector = '[aria-current]',
}: UseNavIndicatorOptions): NavIndicatorRefs {
  const listRef = useRef<HTMLElement>(null);
  const indicatorRef = useRef<HTMLSpanElement>(null);
  const lastTop = useRef<number | null>(null);
  const animationRef = useRef<Animation | null>(null);

  useLayoutEffect(() => {
    const list = listRef.current;
    const plate = indicatorRef.current;
    if (!list || !plate) return;

    const active = list.querySelector<HTMLElement>(activeSelector);
    if (!active) {
      animationRef.current?.cancel();
      animationRef.current = null;
      plate.style.opacity = "0";
      lastTop.current = null;
      return;
    }

    const top = active.offsetTop;
    const from = lastTop.current;
    lastTop.current = top;
    plate.style.opacity = "1";
    plate.style.height = `${active.offsetHeight}px`;

    if (from === null || from === top || isReducedMotionActive()) {
      animationRef.current?.cancel();
      animationRef.current = null;
      plate.style.transform = `translateY(${top}px)`;
      return;
    }

    if (typeof plate.animate !== "function") {
      plate.style.transform = `translateY(${top}px)`;
      return;
    }

    const previous = animationRef.current;
    let fromTransform = `translateY(${from}px)`;
    if (previous && (previous.playState === "running" || previous.pending)) {
      try {
        previous.commitStyles?.();
        fromTransform = getComputedStyle(plate).transform;
      } catch {
        // Some browsers do not implement commitStyles.
      }
    }
    previous?.cancel();
    plate.style.transform = `translateY(${top}px)`;

    const animation = plate.animate(
      [{ transform: fromTransform }, { transform: `translateY(${top}px)` }],
      { duration: INDICATOR_DURATION_MS, easing: SPRING_INDICATOR_EASING, fill: "both" },
    );
    animationRef.current = animation;
    animation.onfinish = () => {
      if (animationRef.current !== animation) return;
      try {
        animation.commitStyles?.();
      } catch {
        // Some browsers do not implement commitStyles.
      }
      animation.cancel();
      animationRef.current = null;
    };
    animation.oncancel = () => {
      if (animationRef.current === animation) animationRef.current = null;
    };
  }, [activeKey, activeSelector, itemCount]);

  useLayoutEffect(() => () => {
    animationRef.current?.cancel();
  }, []);

  return { listRef, indicatorRef };
}

export function NavIndicator({ indicatorRef, className = "" }: {
  indicatorRef: RefObject<HTMLSpanElement | null>;
  className?: string;
}) {
  return <span ref={indicatorRef} className={`mp-nav-indicator ${className}`.trim()} aria-hidden="true" />;
}

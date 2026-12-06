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
  const lastActiveKey = useRef<string | null>(null);
  const animationRef = useRef<Animation | null>(null);
  const repositionRef = useRef<() => void>(() => {});
  const resizeObserverRef = useRef<ResizeObserver | null>(null);
  const observedActiveRef = useRef<HTMLElement | null>(null);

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
      lastActiveKey.current = null;
      return;
    }

    const previousActiveKey = lastActiveKey.current;
    lastActiveKey.current = activeKey;
    const top = active.offsetTop;
    const from = lastTop.current;
    lastTop.current = top;
    plate.style.opacity = "1";
    plate.style.height = `${active.offsetHeight}px`;

    const shouldAnimate = previousActiveKey !== null && previousActiveKey !== activeKey;
    if (!shouldAnimate || from === null || from === top || isReducedMotionActive()) {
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
      repositionRef.current();
    };
    animation.oncancel = () => {
      if (animationRef.current === animation) animationRef.current = null;
    };
  }, [activeKey, activeSelector, itemCount]);

  useLayoutEffect(() => {
    const list = listRef.current;
    if (!list) return;
    let disposed = false;
    const reposition = () => {
      if (disposed) return;
      const plate = indicatorRef.current;
      const currentList = listRef.current;
      const currentActive = currentList?.querySelector<HTMLElement>(activeSelector);
      if (!plate || !currentActive) return;
      const top = currentActive.offsetTop;
      lastTop.current = top;
      plate.style.opacity = "1";
      plate.style.height = `${currentActive.offsetHeight}px`;
      const animation = animationRef.current;
      if (animation && (animation.playState === "running" || animation.pending)) return;
      animationRef.current?.cancel();
      animationRef.current = null;
      plate.style.transform = `translateY(${top}px)`;
    };
    let ignoreInitialNotification = true;
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => {
      if (ignoreInitialNotification) {
        ignoreInitialNotification = false;
        return;
      }
      reposition();
    });
    repositionRef.current = reposition;
    resizeObserverRef.current = observer;
    observedActiveRef.current = list.querySelector<HTMLElement>(activeSelector);
    observer?.observe(list);
    if (observedActiveRef.current) observer?.observe(observedActiveRef.current);
    return () => {
      disposed = true;
      observer?.disconnect();
      if (resizeObserverRef.current === observer) resizeObserverRef.current = null;
      observedActiveRef.current = null;
      if (repositionRef.current === reposition) repositionRef.current = () => {};
    };
  }, [activeSelector]);

  useLayoutEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const observer = resizeObserverRef.current;
    const previousActive = observedActiveRef.current;
    const nextActive = list.querySelector<HTMLElement>(activeSelector);
    if (previousActive === nextActive) return;
    if (previousActive) observer?.unobserve(previousActive);
    observedActiveRef.current = nextActive;
    if (nextActive) observer?.observe(nextActive);
  }, [activeKey, activeSelector, itemCount]);

  useLayoutEffect(() => {
    let disposed = false;
    void document.fonts?.ready.then(() => {
      if (!disposed) repositionRef.current();
    });
    return () => { disposed = true; };
  }, []);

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

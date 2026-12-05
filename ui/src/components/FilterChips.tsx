import { useLayoutEffect, useRef, type ReactNode } from "react";
import { INDICATOR_DURATION_MS, isReducedMotionActive, SPRING_INDICATOR_EASING } from "./motion";

export function FilterChips({ ariaLabel, className, size = "md", children }: { ariaLabel: string; className?: string; size?: "md" | "sm"; children: ReactNode }) {
  const group = useRef<HTMLDivElement>(null);
  const plate = useRef<HTMLSpanElement>(null);
  const previous = useRef<{ left: number; width: number } | null>(null);
  const motion = useRef<Animation | null>(null);

  useLayoutEffect(() => {
    const host = group.current;
    const indicator = plate.current;
    const selected = host?.querySelector<HTMLElement>('.mp-filter-chip[aria-pressed="true"]');
    if (!host || !indicator || !selected) return;

    const next = { left: selected.offsetLeft, width: selected.offsetWidth };
    const from = previous.current;
    previous.current = next;
    if (!from || (from.left === next.left && from.width === next.width) || isReducedMotionActive()) {
      indicator.style.opacity = "1";
      indicator.style.width = `${next.width}px`;
      indicator.style.transform = `translateX(${next.left}px)`;
      return;
    }

    const active = motion.current;
    let source = { transform: `translateX(${from.left}px)`, width: `${from.width}px` };
    if (active?.playState === "running" || active?.pending) {
      try {
        active.commitStyles?.();
      } catch {
        // Some browsers do not implement commitStyles.
      }
      source = { transform: indicator.style.transform, width: indicator.style.width };
      active.cancel();
    }
    indicator.style.opacity = "1";
    indicator.style.width = `${next.width}px`;
    indicator.style.transform = `translateX(${next.left}px)`;
    const animation = indicator.animate(
      [
        source,
        { transform: `translateX(${next.left}px)`, width: `${next.width}px` },
      ],
      { duration: INDICATOR_DURATION_MS, easing: SPRING_INDICATOR_EASING, fill: "both" },
    );
    motion.current = animation;
    animation.onfinish = () => {
      if (motion.current !== animation) return;
      try {
        animation.commitStyles?.();
      } catch {
        // Some browsers do not implement commitStyles.
      }
      animation.cancel();
      motion.current = null;
    };
  });

  return <div ref={group} className={`mp-filter-chips${size === "sm" ? " mp-filter-chips--sm" : ""}${className ? ` ${className}` : ""}`} role="group" aria-label={ariaLabel}>
    <span ref={plate} className="mp-filter-chip-indicator" aria-hidden="true" />
    {children}
  </div>;
}

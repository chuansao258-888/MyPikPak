import { useLayoutEffect, useRef, type ButtonHTMLAttributes, type ReactNode, type Ref } from "react";
import { ActionButton } from "./ActionButton";
import { INDICATOR_DURATION_MS, isReducedMotionActive, SPRING_INDICATOR_EASING } from "./motion";

export function FilterChips({ ariaLabel, className, children }: { ariaLabel: string; className?: string; children: ReactNode }) {
  const group = useRef<HTMLDivElement>(null);
  const plate = useRef<HTMLSpanElement>(null);
  const previous = useRef<{ left: number; width: number } | null>(null);
  const motion = useRef<Animation | null>(null);

  useLayoutEffect(() => {
    const host = group.current;
    const indicator = plate.current;
    const selected = host?.querySelector<HTMLElement>('.mp-filter-chip[aria-pressed="true"]');
    if (!host || !indicator) return;
    if (!selected) {
      motion.current?.cancel();
      motion.current = null;
      indicator.style.opacity = "0";
      previous.current = null;
      return;
    }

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

  return <div ref={group} className={`mp-filter-chips${className ? ` ${className}` : ""}`} role="group" aria-label={ariaLabel}>
    <span ref={plate} className="mp-filter-chip-indicator" aria-hidden="true" />
    {children}
  </div>;
}

export interface FilterChipProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** Maps to aria-pressed; the group indicator tracks the pressed chip. */
  selected: boolean;
  ref?: Ref<HTMLButtonElement>;
  children: ReactNode;
}

/**
 * CONS-R16 / W4-A-2 (2026-12-19): the one chip button inside a FilterChips
 * group. The indicator animation queries `.mp-filter-chip[aria-pressed="true"]`,
 * so hand-rolled chips broke the group; this entry owns the chip class and the
 * pressed state. Feature chrome (e.g. `mp-press`) rides through className.
 */
export function FilterChip({ selected, className, type, ...chip }: FilterChipProps) {
  return <ActionButton intent={{ kind: "chip", selected }} {...chip} className={className ? `mp-filter-chip ${className}` : "mp-filter-chip"} />;
}

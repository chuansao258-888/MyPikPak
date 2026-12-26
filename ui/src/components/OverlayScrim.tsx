import type { HTMLAttributes, MouseEvent } from "react";

export interface OverlayScrimProps extends HTMLAttributes<HTMLDivElement> {
  /** "modal" covers the viewport; "column" dims a scrolling content column; "clear" draws nothing and only takes the click. */
  mode?: "modal" | "column" | "clear";
  /** Clicking the scrim itself dismisses the owning overlay. */
  onDismiss?: () => void;
  className?: string;
}

/**
 * UIF-R31 / GATE-D1 (2026-12-19): the single overlay scrim entry point.
 * Owns scrim tokens, the reduced-transparency fallback and aria-hidden; feature CSS
 * may not declare backdrop-filter (guard r31-scrim).
 */
// reuse-ignore: OverlayScrim is the single overlay scrim entry point (UIF-R31)
export function OverlayScrim({ mode = "modal", onDismiss, className = "", ...rest }: OverlayScrimProps) {
  const handleClick = (event: MouseEvent<HTMLDivElement>) => {
    rest.onClick?.(event);
    if (onDismiss && event.target === event.currentTarget) {
      event.stopPropagation();
      onDismiss();
    }
  };
  return (
    <div
      className={["mp-overlay-scrim", `mp-overlay-scrim--${mode}`, className].filter(Boolean).join(" ")}
      aria-hidden="true"
      {...rest}
      onClick={handleClick}
    />
  );
}

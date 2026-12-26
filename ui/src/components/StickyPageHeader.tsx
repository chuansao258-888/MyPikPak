import type { HTMLAttributes, ReactNode } from "react";

export interface StickyPageHeaderProps extends HTMLAttributes<HTMLDivElement> {
  children: ReactNode;
  className?: string;
}

/**
 * UIF-R32 / GATE-D2 (2026-12-19), UI-76: the single header container of a page whose panel
 * scrolls. Multi-row (title row + filter sub-row); it stands above the scroller, never inside it,
 * and has no surface (guard ui74-text-without-plate). Feature CSS may not declare
 * position: sticky (guard r32-sticky-header).
 */
// reuse-ignore: StickyPageHeader is the single sticky page header entry point (UIF-R32)
export function StickyPageHeader({ children, className = "", ...rest }: StickyPageHeaderProps) {
  return (
    <div className={`mp-sticky-page-header ${className}`.trim()} {...rest}>
      {children}
    </div>
  );
}

import type { MouseEvent, ReactNode } from "react";
import { Icon } from "./Icon";

export interface MenuTriggerProps {
  /** Accessible name when the visible label alone is ambiguous. Omit it when the
   *  content already names the trigger (e.g. library pickers show "标签：值"). */
  label?: string;
  expanded: boolean;
  /** CONS-R16: accent tint while the trigger carries a value/filter. */
  active?: boolean;
  haspopup?: "menu" | "listbox" | "dialog";
  className?: string;
  onClick: (event: MouseEvent<HTMLButtonElement>) => void;
  children: ReactNode;
}

/**
 * CONS-R16: the shared trigger for toolbar dropdowns. SortMenu and the library
 * entity pickers render through it, so height, padding, radius, type, border,
 * surface and shadow live only in `.mp-menu-trigger` (chips.css).
 */
export function MenuTrigger({
  label, expanded, active = false, haspopup = "menu", className = "", onClick, children,
}: MenuTriggerProps) {
  return (
    <button type="button"
      className={`mp-menu-trigger${active ? " is-active" : ""}${className ? ` ${className}` : ""}`}
      data-active={active ? "true" : undefined}
      aria-label={label} aria-haspopup={haspopup} aria-expanded={expanded}
      onClick={onClick}>
      <span className="mp-menu-trigger-value mp-text-truncate" title={typeof children === "string" ? children : undefined}>{children}</span>
      <Icon name="chevron-down" size={14} />
    </button>
  );
}

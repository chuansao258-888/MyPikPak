import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";
import { ActionButton } from "./ActionButton";

export interface TabButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** Maps to aria-selected. */
  selected: boolean;
  ref?: Ref<HTMLButtonElement>;
  children: ReactNode;
}

/**
 * CONS-R16 / W4-A-1 (2026-12-19): the one role="tab" entry for bespoke tab strips
 * (login method tabs, the player settings popover). SegmentedControl stays the
 * default for standard segment bars; this entry serves tablists whose surface a
 * feature owns, so the button contract (type, role, aria-selected) is not retyped
 * per page.
 */
export function TabButton({ selected, type, ...tab }: TabButtonProps) {
  return <ActionButton intent={{ kind: "tab", selected }} {...tab} />;
}

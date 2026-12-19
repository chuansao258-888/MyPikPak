import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";
import { ActionButton } from "./ActionButton";

export interface MenuItemProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** DriveMenu moves focus between rendered buttons; plain items default to menuitem. */
  role?: "menuitem" | "menuitemradio" | "menuitemcheckbox";
  /** Maps to aria-checked for the radio/checkbox roles (ignored for plain menuitems). */
  checked?: boolean;
  /** React 19 forwards `ref` through props, as in `Button`. */
  ref?: Ref<HTMLButtonElement>;
  children?: ReactNode;
}

/**
 * CONS-R16 / W4-A-1 (2026-12-19): the one menu item entry for shared menus
 * (DriveMenu popovers, context menus, toolbar and picker menus). The visible
 * surface (icon, label, danger tint) comes from the caller's className; the
 * entry owns the button contract: type, role and aria-checked.
 */
export function MenuItem({ role = "menuitem", checked, type, ...item }: MenuItemProps) {
  return <ActionButton intent={{ kind: "menu", role, checked }} {...item} />;
}

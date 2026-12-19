import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";

export type ActionIntent =
  | "link" | "row"
  | { kind: "menu"; role: "menuitem" | "menuitemradio" | "menuitemcheckbox"; checked?: boolean }
  | { kind: "tab"; selected: boolean }
  | { kind: "chip"; selected: boolean };

function actionAttributes(intent: ActionIntent) {
  if (typeof intent === "string") return { "data-action": intent };
  switch (intent.kind) {
    case "menu":
      return { role: intent.role, "aria-checked": intent.role === "menuitem" ? undefined : intent.checked };
    case "tab":
      return { role: "tab", "aria-selected": intent.selected };
    case "chip":
      return { "aria-pressed": intent.selected };
  }
}

export interface ActionButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type"> {
  /** String intents render as `data-action`: "link" = compact inline text/icon
   *  action; "row" = whole row, tile or card that acts as a button. */
  intent: ActionIntent;
  /** React 19 forwards `ref` through props, as in `Button`. */
  ref?: Ref<HTMLButtonElement>;
  children?: ReactNode;
}

/**
 * CONS-R16 / W4-A-1 (2026-12-19): the one non-submit action primitive for bespoke
 * button surfaces (task actions, link-style metadata actions, name rows, tiles,
 * cards). `type` is excluded from props and forced to "button", so a page can never
 * reintroduce an implicit submit. As a real focusable <button> it carries the app-wide
 * keyboard focus ring (shell.css `button:focus-visible`, `--color-accent-ring` token)
 * and native Enter/Space activation; role, aria-*, data-*, refs and handlers pass
 * through untouched, and the surface class stays with the caller.
 */
export function ActionButton({ intent, className, children, ...rest }: ActionButtonProps) {
  return (
    <button type="button" {...actionAttributes(intent)} className={className} {...rest}>
      {children}
    </button>
  );
}

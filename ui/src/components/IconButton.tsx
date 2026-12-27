import type { ButtonHTMLAttributes, MouseEvent, ReactNode, Ref } from "react";
import { useKeyHint, type KeyBinding } from "./shortcuts";
import { Spinner } from "./Spinner";

export interface IconButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** Required accessible name, also used as the tooltip. */
  label: string;
  /** LC-81: false where the name is shown another way, so it never stands there twice. */
  nativeTitle?: boolean;
  /** KBD-5: the key that does the same; named in the tooltip, never in the accessible name. */
  shortcut?: string | KeyBinding;
  size?: "sm" | "md";
  appearance?: "default" | "overlay" | "glass";
  tone?: "default" | "danger" | "accent";
  /** R28: shows the shared spinner, marks `aria-busy`, and blocks duplicate submits. */
  pending?: boolean;
  /** Forwarded to the button (React 19 ref-as-prop), as in `Button`. */
  ref?: Ref<HTMLButtonElement>;
  children: ReactNode;
}

/** Shared 28/32px icon control with an accessible name, tooltip, and visible keyboard focus. */
export function IconButton({
  label,
  nativeTitle = true,
  shortcut,
  size = "md",
  appearance = "default",
  tone = "default",
  pending = false,
  disabled,
  className = "",
  onClick,
  children,
  ...props
}: IconButtonProps) {
  const keyHint = useKeyHint();
  const keyProps = typeof shortcut === "string" ? { title: `${label} (${shortcut})` } : shortcut ? keyHint(label, shortcut) : null;
  const toneClass = tone === "default" ? "" : ` mp-icon-button--tone-${tone}`;
  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    if (pending) {
      event.preventDefault();
      return;
    }
    onClick?.(event);
  };
  return (
    <button {...props} type={props.type ?? "button"} aria-label={label} title={label} {...keyProps} {...(nativeTitle ? null : { title: undefined })}
      disabled={disabled || pending}
      aria-busy={pending ? true : undefined}
      onClick={handleClick}
      className={`mp-icon-button mp-icon-button--${size} mp-icon-button--${appearance}${toneClass}${pending ? " mp-icon-button--pending" : ""} ${className}`.trim()}>
      {pending ? <Spinner size="sm" aria-hidden="true" /> : children}
    </button>
  );
}

// Compile-time contract: callers cannot omit the accessible name.
// @ts-expect-error label is required
const missingLabel: IconButtonProps = { children: "icon" };
void missingLabel;

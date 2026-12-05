import type { ButtonHTMLAttributes, ReactNode } from "react";

export interface IconButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** Required accessible name, also used as the tooltip. */
  label: string;
  shortcut?: string;
  size?: "sm" | "md";
  appearance?: "default" | "overlay";
  children: ReactNode;
}

/** Shared 28/32px icon control with an accessible name, tooltip, and visible keyboard focus. */
export function IconButton({ label, shortcut, size = "md", appearance = "default", className = "", children, ...props }: IconButtonProps) {
  const title = shortcut ? `${label} (${shortcut})` : label;
  return (
    <button {...props} type={props.type ?? "button"} aria-label={label} title={title}
      className={`mp-icon-button mp-icon-button--${size} mp-icon-button--${appearance} ${className}`.trim()}>
      {children}
    </button>
  );
}

// Compile-time contract: callers cannot omit the accessible name.
// @ts-expect-error label is required
const missingLabel: IconButtonProps = { children: "icon" };
void missingLabel;

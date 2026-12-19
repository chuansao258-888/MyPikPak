import type { HTMLAttributes, ReactNode } from "react";

/** `form` matches a shared Input inside `.mp-form-field`; `toolbar` leaves the surface to the field stylesheet; `boxed` is the standalone rectangular shell. */
export type FieldShellVariant = "form" | "toolbar" | "boxed";

export interface FieldShellProps extends HTMLAttributes<HTMLDivElement> {
  /** Keeps the focus halo while an overlay/active state is open even without DOM focus. */
  active?: boolean;
  /** Shared control variant (CONS-R16); `form` is the default for form fields. */
  variant?: FieldShellVariant;
  children: ReactNode;
}

/**
 * FB-02 / GATE-D3 (2026-12-19): the single composite input shell. The shell owns the
 * `:focus-within` halo and suppresses the inner input's own focus outline in shared CSS.
 */
// reuse-ignore: FieldShell is the single composite-input shell entry point (GATE-D3)
export function FieldShell({ active = false, variant = "form", className = "", children, ...rest }: FieldShellProps) {
  return (
    <div
      className={`mp-field-shell mp-field-shell--${variant}${className ? ` ${className}` : ""}`}
      data-active={active ? "true" : undefined}
      {...rest}
    >
      {children}
    </div>
  );
}

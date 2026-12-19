import type { HTMLAttributes, ReactNode } from "react";

export interface FieldShellProps extends HTMLAttributes<HTMLDivElement> {
  /** Keeps the focus halo while an overlay/active state is open even without DOM focus. */
  active?: boolean;
  /** Shared control variant; `boxed` owns the visible field surface (CONS-R16). */
  variant?: "plain" | "boxed";
  children: ReactNode;
}

/**
 * FB-02 / GATE-D3 (2026-12-19): the single composite input shell. The shell owns the
 * `:focus-within` halo and suppresses the inner input's own focus outline in shared CSS.
 */
// reuse-ignore: FieldShell is the single composite-input shell entry point (GATE-D3)
export function FieldShell({ active = false, variant = "plain", className = "", children, ...rest }: FieldShellProps) {
  return (
    <div
      className={`mp-field-shell ${variant === "boxed" ? "mp-field-shell--boxed " : ""}${className}`.trim()}
      data-active={active ? "true" : undefined}
      {...rest}
    >
      {children}
    </div>
  );
}

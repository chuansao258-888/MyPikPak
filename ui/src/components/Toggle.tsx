import type { ButtonHTMLAttributes } from "react";

export interface ToggleProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "onChange" | "type"> {
  checked: boolean;
  onChange: (checked: boolean) => void;
  labelledBy?: string;
  ariaLabel?: string;
  busy?: boolean;
}

/**
 * Shared accessible switch control (44x26, pill track, accent when checked).
 */
export function Toggle({
  checked,
  onChange,
  labelledBy,
  ariaLabel,
  disabled = false,
  busy = false,
  className = "",
  ...rest
}: ToggleProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-busy={busy || undefined}
      aria-labelledby={labelledBy}
      aria-label={ariaLabel}
      disabled={disabled}
      className={`mp-switch ${className}`.trim()}
      onClick={() => {
        if (!busy) onChange(!checked);
      }}
      {...rest}
    >
      <span className="mp-switch-thumb" aria-hidden="true" />
    </button>
  );
}

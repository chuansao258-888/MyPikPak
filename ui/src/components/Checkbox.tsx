import { useEffect, useRef, type ReactNode } from "react";
import { Icon } from "./Icon";

export interface CheckboxProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  label: string;
  hint?: string;
  className?: string;
  /** Keeps the label for assistive tech while hiding it visually. */
  hideLabel?: boolean;
  /** Native mixed state; the box paints a dash instead of a check. */
  indeterminate?: boolean;
  /** Optional rich label content rendered after the box; `label` stays the accessible name. */
  children?: ReactNode;
}

export function Checkbox({
  checked,
  onChange,
  disabled = false,
  label,
  hint,
  className = "",
  hideLabel = false,
  indeterminate = false,
  children,
}: CheckboxProps) {
  const inputRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (inputRef.current) inputRef.current.indeterminate = indeterminate;
  }, [indeterminate]);
  return (
    <label
      className={`mp-checkbox${disabled ? " mp-checkbox--disabled" : ""}${hideLabel ? " mp-checkbox--bare" : ""}${className ? ` ${className}` : ""}`}
    >
      <input
        ref={inputRef}
        type="checkbox"
        checked={checked}
        disabled={disabled}
        aria-label={children ? label : undefined}
        onChange={(event) => onChange(event.target.checked)}
      />
      <span className="mp-checkbox-box" aria-hidden="true">
        {indeterminate ? <span className="mp-checkbox-dash" /> : checked ? <Icon name="check" size={14} /> : null}
      </span>
      {children ? (
        <span className="mp-checkbox-text">{children}</span>
      ) : hideLabel ? (
        <span className="mp-sr-only">{label}</span>
      ) : (
        <span className="mp-checkbox-text">
          <span className="mp-checkbox-label mp-text-truncate" title={label}>{label}</span>
          {hint ? <span className="mp-checkbox-hint">{hint}</span> : null}
        </span>
      )}
    </label>
  );
}

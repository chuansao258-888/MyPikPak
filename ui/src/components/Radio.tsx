import type { InputHTMLAttributes } from "react";

export interface RadioProps extends Omit<InputHTMLAttributes<HTMLInputElement>, "type" | "onChange"> {
  label: string;
  description?: string;
  checked: boolean;
  onChange: () => void;
}

/**
 * Shared accessible radio control (18 px indicator).
 */
export function Radio({
  label,
  description,
  checked,
  onChange,
  disabled = false,
  className = "",
  ...rest
}: RadioProps) {
  return (
    <label className={`mp-radio ${disabled ? "mp-radio--disabled" : ""} ${className}`.trim()}>
      <input
        type="radio"
        className="mp-radio-input"
        checked={checked}
        disabled={disabled}
        onChange={onChange}
        {...rest}
      />
      <span className="mp-radio-text">
        <span className="mp-radio-label">{label}</span>
        {description ? <span className="mp-radio-desc">{description}</span> : null}
      </span>
    </label>
  );
}

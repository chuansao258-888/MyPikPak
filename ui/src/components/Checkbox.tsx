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
}

export function Checkbox({
  checked,
  onChange,
  disabled = false,
  label,
  hint,
  className = "",
  hideLabel = false,
}: CheckboxProps) {
  return (
    <label
      className={`mp-checkbox${disabled ? " mp-checkbox--disabled" : ""}${hideLabel ? " mp-checkbox--bare" : ""}${className ? ` ${className}` : ""}`}
    >
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(event) => onChange(event.target.checked)}
      />
      <span className="mp-checkbox-box" aria-hidden="true">
        {checked ? <Icon name="check" size={14} /> : null}
      </span>
      {hideLabel ? (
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

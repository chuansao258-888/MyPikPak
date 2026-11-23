import { Icon } from "./Icon";

export interface CheckboxProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  label: string;
  hint?: string;
}

export function Checkbox({ checked, onChange, disabled = false, label, hint }: CheckboxProps) {
  return (
    <label className={`mp-checkbox${disabled ? " mp-checkbox--disabled" : ""}`}>
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(event) => onChange(event.target.checked)}
      />
      <span className="mp-checkbox-box" aria-hidden="true">
        {checked ? <Icon name="check" size={14} /> : null}
      </span>
      <span className="mp-checkbox-text">
        <span className="mp-checkbox-label">{label}</span>
        {hint ? <span className="mp-checkbox-hint">{hint}</span> : null}
      </span>
    </label>
  );
}
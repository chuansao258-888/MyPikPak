import type { ReactNode } from "react";

export interface SegmentedControlOption<Value extends string> {
  value: Value;
  label: ReactNode;
  disabled?: boolean;
}

export interface SegmentedControlProps<Value extends string> {
  options: readonly SegmentedControlOption<Value>[];
  value: Value;
  onChange: (value: Value) => void;
  ariaLabel: string;
  /** CONS-R16: "md" is the 36 px / 13 px toolbar scale; "sm" is the 30 px compact scale. */
  size?: "md" | "sm";
  className?: string;
}

/**
 * Mutually exclusive text segments. Toggle-button group semantics (role=group +
 * aria-pressed) keep every segment Tab-reachable, matching the old queue switch.
 */
export function SegmentedControl<Value extends string>({
  options, value, onChange, ariaLabel, size = "md", className,
}: SegmentedControlProps<Value>) {
  return (
    <div className={`mp-segmented${size === "sm" ? " mp-segmented--sm" : ""}${className ? ` ${className}` : ""}`} role="group" aria-label={ariaLabel}>
      {options.map((option) => (
        <button key={option.value} type="button" className="mp-segmented-item"
          aria-pressed={value === option.value} disabled={option.disabled}
          onClick={() => onChange(option.value)}>
          {option.label}
        </button>
      ))}
    </div>
  );
}

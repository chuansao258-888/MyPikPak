import { LOADING_COPY } from "../domain/format";

export interface ProgressBarProps {
  /** 0..1 fraction; null renders the indeterminate sweep (M-09). */
  value?: number | null;
  indeterminate?: boolean;
  label?: string;
  className?: string;
  appearance?: "default" | "overlay";
}

export function ProgressBar({ value = null, indeterminate: forceIndeterminate = false, label = LOADING_COPY, className = "", appearance = "default" }: ProgressBarProps) {
  const indeterminate = forceIndeterminate || value === null;
  const clamped = value === null ? 0 : Math.min(1, Math.max(0, value));
  return (
    <div
      className={`mp-progress${indeterminate ? " mp-progress--indeterminate" : ""} mp-progress--${appearance}${className ? ` ${className}` : ""}`}
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={indeterminate ? undefined : Math.round(clamped * 100)}
    >
      <span
        className="mp-progress-fill"
        style={indeterminate ? undefined : { transform: `scaleX(${clamped})` }}
      />
    </div>
  );
}

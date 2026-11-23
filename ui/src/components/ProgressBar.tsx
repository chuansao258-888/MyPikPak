export interface ProgressBarProps {
  /** 0..1 fraction; null renders the indeterminate sweep (M-09). */
  value: number | null;
  label?: string;
  className?: string;
}

export function ProgressBar({ value, label, className = "" }: ProgressBarProps) {
  const indeterminate = value === null;
  const clamped = value === null ? 0 : Math.min(1, Math.max(0, value));
  return (
    <div
      className={`mp-progress${indeterminate ? " mp-progress--indeterminate" : ""}${className ? ` ${className}` : ""}`}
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
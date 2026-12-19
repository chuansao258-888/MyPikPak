import { useRef, type CSSProperties } from "react";

export interface SliderProps {
  id?: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  disabled?: boolean;
  busy?: boolean;
  labelledBy?: string;
  ariaLabel?: string;
  valueText?: string;
  onChange: (value: number) => void;
  onCommit?: (value: number) => void;
  onDragChange?: (dragging: boolean) => void;
  className?: string;
  tabIndex?: number;
  /** CONS-R16 / W4-A-2: dark media surface variant (6 px track, 14 px thumb). */
  appearance?: "default" | "overlay";
}

/**
 * Shared range slider (4 px track, 18 px thumb). Fires `onChange` live and `onCommit`
 * on pointer release or keyboard adjustment.
 */
export function Slider({
  id,
  value,
  min,
  max,
  step = 1,
  disabled = false,
  busy = false,
  labelledBy,
  ariaLabel,
  valueText,
  onChange,
  onCommit,
  onDragChange,
  className = "",
  tabIndex,
  appearance = "default",
}: SliderProps) {
  const draggingRef = useRef(false);
  const lastCommittedRef = useRef(value);
  if (!draggingRef.current) lastCommittedRef.current = value;
  const span = max - min;
  const pct = span > 0 ? Math.max(0, Math.min(100, ((value - min) / span) * 100)) : 0;
  const appearanceClass = appearance === "overlay" ? " mp-slider--overlay" : "";

  const commit = (next: number) => {
    if (next !== lastCommittedRef.current) {
      lastCommittedRef.current = next;
      onCommit?.(next);
    }
  };

  return (
    <input
      id={id}
      type="range"
      min={min}
      max={max}
      step={step}
      value={value}
      disabled={disabled}
      aria-busy={busy || undefined}
      aria-labelledby={labelledBy}
      aria-label={ariaLabel}
      aria-valuetext={valueText}
      tabIndex={tabIndex}
      className={`mp-slider${appearanceClass}${className ? ` ${className}` : ""}`}
      style={{ "--mp-slider-pct": `${pct}%` } as CSSProperties}
      onPointerDown={() => {
        draggingRef.current = true;
        lastCommittedRef.current = value;
        onDragChange?.(true);
      }}
      onPointerUp={(event) => {
        draggingRef.current = false;
        onDragChange?.(false);
        commit(Number(event.currentTarget.value));
      }}
      onPointerCancel={() => {
        draggingRef.current = false;
        onDragChange?.(false);
      }}
      onChange={(event) => {
        if (busy) return;
        const next = Number(event.currentTarget.value);
        onChange(next);
        if (!draggingRef.current) {
          commit(next);
        }
      }}
      onBlur={(event) => {
        if (draggingRef.current) {
          draggingRef.current = false;
          onDragChange?.(false);
          commit(Number(event.currentTarget.value));
        }
      }}
    />
  );
}

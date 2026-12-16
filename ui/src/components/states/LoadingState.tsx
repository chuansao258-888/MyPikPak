import { useEffect, useState } from "react";
import { LOADING_COPY } from "../../domain/format";
import { Spinner } from "../Spinner";
import "../styles/components/states.css";

export const LOADING_STATE_DELAY_MS = 150;

export interface LoadingStateProps {
  /** Delay before the state appears; avoids flashing on fast loads. */
  delayMs?: number;
  variant?: "spinner" | "skeleton";
  label?: string;
  rows?: number;
  className?: string;
}

/** R24: shared loading state, delayed 150 ms by default, with an optional skeleton variant. */
// reuse-ignore: UIF R24 entry point; composes Spinner with the 150 ms delay
export function LoadingState({
  delayMs = LOADING_STATE_DELAY_MS,
  variant = "spinner",
  label = LOADING_COPY,
  rows = 3,
  className = "",
}: LoadingStateProps) {
  const [visible, setVisible] = useState(delayMs <= 0);

  useEffect(() => {
    if (delayMs <= 0) {
      setVisible(true);
      return undefined;
    }
    setVisible(false);
    const timer = window.setTimeout(() => setVisible(true), delayMs);
    return () => window.clearTimeout(timer);
  }, [delayMs]);

  if (!visible) return null;
  const classes = ["mp-loading-state", `mp-loading-state--${variant}`, className].filter(Boolean).join(" ");
  if (variant === "skeleton") {
    return (
      <div className={classes} role="status" aria-busy="true" aria-label={label}>
        <div className="mp-loading-skeleton" aria-hidden="true">
          {Array.from({ length: Math.max(1, rows) }, (_, index) => (
            <div className="mp-loading-skeleton-row" key={index}>
              <span className="mp-loading-skeleton-thumb" />
              <span className="mp-loading-skeleton-lines">
                <span className="mp-loading-skeleton-line" />
                <span className="mp-loading-skeleton-line mp-loading-skeleton-line--short" />
              </span>
            </div>
          ))}
        </div>
      </div>
    );
  }
  return (
    <div className={classes} aria-busy="true">
      <Spinner label={label} />
    </div>
  );
}

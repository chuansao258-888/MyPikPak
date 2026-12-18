import { useEffect, useRef, useState } from "react";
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
  const hostRef = useRef<HTMLDivElement>(null);
  // A kept-alive page keeps its loading state mounted while display:none; an
  // invisible spinner would sit at a 0x0 rect at the viewport origin.
  const [onScreen, setOnScreen] = useState(() => typeof IntersectionObserver === "undefined");

  useEffect(() => {
    if (delayMs <= 0) {
      setVisible(true);
      return undefined;
    }
    setVisible(false);
    const timer = window.setTimeout(() => setVisible(true), delayMs);
    return () => window.clearTimeout(timer);
  }, [delayMs]);

  useEffect(() => {
    if (!visible || typeof IntersectionObserver === "undefined") return undefined;
    const node = hostRef.current;
    if (!node) return undefined;
    const observer = new IntersectionObserver((entries) => {
      const entry = entries[entries.length - 1];
      if (entry) setOnScreen(entry.isIntersecting);
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, [visible]);

  if (!visible) return null;
  const classes = ["mp-loading-state", `mp-loading-state--${variant}`, className].filter(Boolean).join(" ");
  if (variant === "skeleton") {
    return (
      <div ref={hostRef} className={classes} role="status" aria-busy="true" aria-label={label}>
        {onScreen ? (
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
        ) : null}
      </div>
    );
  }
  return (
    <div ref={hostRef} className={classes} aria-busy="true">
      {onScreen ? <Spinner label={label} /> : null}
    </div>
  );
}

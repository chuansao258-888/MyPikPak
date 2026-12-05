import type { HTMLAttributes } from "react";
import { LOADING_COPY } from "../domain/format";

export interface SpinnerProps extends HTMLAttributes<HTMLSpanElement> {
  size?: "sm" | "md" | "lg";
  appearance?: "default" | "overlay";
  label?: string;
}

/** Shared loading indicator. Its motion is a single 1.2 second cycle. */
export function Spinner({ size = "md", appearance = "default", label = LOADING_COPY, className = "", ...props }: SpinnerProps) {
  return <span {...props} role="status" aria-label={label} className={`mp-spinner mp-spinner--${size} mp-spinner--${appearance} ${className}`.trim()} />;
}

import { Button } from "../Button";
import { EmptyState } from "../EmptyState";
import { InlineNotice } from "../InlineNotice";

export interface ErrorStateProps {
  title: string;
  description: string;
  retryLabel: string;
  onRetry: () => void;
  retrying?: boolean;
  /** CONS-R10: centered when the first screen has no data, inline when old data stays visible. */
  variant?: "centered" | "inline";
  className?: string;
}

/** R24 / CONS-R10: shared failure state carrying the retry action. */
// reuse-ignore: UIF R24 entry point (CONS-R10 error state); InlineNotice is the generic notice
export function ErrorState({
  title,
  description,
  retryLabel,
  onRetry,
  retrying = false,
  variant = "centered",
  className = "",
}: ErrorStateProps) {
  const retryButton = (
    <Button variant="secondary" size="sm" pending={retrying} onClick={onRetry}>
      {retryLabel}
    </Button>
  );
  if (variant === "inline") {
    return (
      <div className={`mp-error-state mp-error-state--inline ${className}`.trim()}>
        <InlineNotice tone="error" message={description || title} action={retryButton} />
      </div>
    );
  }
  return (
    <div className={`mp-error-state ${className}`.trim()}>
      <EmptyState icon="alert" title={title} description={description} action={retryButton} />
    </div>
  );
}

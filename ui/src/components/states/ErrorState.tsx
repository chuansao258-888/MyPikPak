import type { ReactNode } from "react";
import { Button } from "../Button";
import { InlineNotice } from "../InlineNotice";
import { PageState, StateBlock } from "./PageState";

export interface ErrorStateProps {
  title: string;
  description: string;
  retryLabel: string;
  /** Absent when asking again cannot help; then there is no button. */
  onRetry?: () => void;
  retrying?: boolean;
  /** CONS-R10: centered when the first screen has no data, inline when old data stays visible. */
  variant?: "centered" | "inline";
  /** Centered only: a way out beside 重试, e.g. back to the root folder. */
  secondaryAction?: ReactNode;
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
  secondaryAction,
  className = "",
}: ErrorStateProps) {
  const retryButton = onRetry ? (
    <Button variant="secondary" size="sm" pending={retrying} onClick={onRetry}>
      {retryLabel}
    </Button>
  ) : undefined;
  if (variant === "inline") {
    return (
      <div className={`mp-error-state mp-error-state--inline ${className}`.trim()}>
        <InlineNotice tone="error" message={description || title} action={retryButton} />
      </div>
    );
  }
  return (
    <PageState className={`mp-error-state ${className}`.trim()}>
      <StateBlock icon="alert" title={title} description={description}
        action={retryButton || secondaryAction ? <>{retryButton}{secondaryAction}</> : undefined} />
    </PageState>
  );
}

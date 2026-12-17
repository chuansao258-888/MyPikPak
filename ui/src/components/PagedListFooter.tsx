import type { CursorAppendStatus } from "./useCursorPagination";
import { Button } from "./Button";
import { ErrorState } from "./states/ErrorState";
import { InlineNotice } from "./InlineNotice";
import "./styles/components/paged-list-footer.css";

export interface PagedListFooterLabels {
  loadMore: string;
  loadingMore: string;
  appendError: string;
  appendRetry: string;
  appendStopped: string;
  reload: string;
}

export interface PagedListFooterProps {
  hasMore: boolean;
  append: CursorAppendStatus;
  onLoadMore: () => void;
  /** Defaults to onLoadMore. */
  onRetry?: () => void;
  onReload: () => void;
  reloadPending?: boolean;
  retrying?: boolean;
  labels: PagedListFooterLabels;
}

// reuse-ignore: CONS-R10 paged-list footer entry point; composes ErrorState and InlineNotice for append states
export function PagedListFooter({
  hasMore,
  append,
  onLoadMore,
  onRetry,
  onReload,
  reloadPending = false,
  retrying = false,
  labels,
}: PagedListFooterProps) {
  const loading = append === "loading";
  return (
    <>
      {hasMore ? (
        <div className="mp-load-more">
          <Button variant="secondary" size="sm" pending={loading} onClick={onLoadMore}>
            {loading ? labels.loadingMore : labels.loadMore}
          </Button>
        </div>
      ) : null}
      {append === "error" ? (
        <ErrorState variant="inline" title={labels.appendError} description={labels.appendError}
          retryLabel={labels.appendRetry} onRetry={onRetry ?? onLoadMore} retrying={retrying} />
      ) : null}
      {append === "stopped" ? (
        <InlineNotice tone="warning" message={labels.appendStopped}
          action={<Button variant="secondary" size="sm" pending={reloadPending} onClick={onReload}>{labels.reload}</Button>} />
      ) : null}
    </>
  );
}

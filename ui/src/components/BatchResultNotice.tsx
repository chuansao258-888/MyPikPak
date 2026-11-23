import { Button } from "./Button";
import { Icon } from "./Icon";

export interface BatchNoticeItem {
  entryId: string;
  name: string;
  outcome: "succeeded" | "failed" | "unknown";
  code?: string | null;
}

export interface BatchResultNoticeProps {
  results: readonly BatchNoticeItem[];
  groupSucceededLabel: (count: number) => string;
  groupFailedLabel: (count: number) => string;
  groupUnknownLabel: (count: number) => string;
  retryFailedLabel: string;
  reconcileLabel: string;
  closeLabel: string;
  onRetryFailed?: (failed: readonly BatchNoticeItem[]) => void;
  onReconcile?: () => void;
  onClose: () => void;
}

/**
 * Per-item batch outcome notice (Figma 167): succeeded/failed/unknown groups.
 * Only failed items may be retried (with a new requestId by the caller);
 * unknown items only reconcile — never blind resend (ERR-03).
 */
export function BatchResultNotice({
  results,
  groupSucceededLabel,
  groupFailedLabel,
  groupUnknownLabel,
  retryFailedLabel,
  reconcileLabel,
  closeLabel,
  onRetryFailed,
  onReconcile,
  onClose,
}: BatchResultNoticeProps) {
  const succeeded = results.filter((item) => item.outcome === "succeeded");
  const failed = results.filter((item) => item.outcome === "failed");
  const unknown = results.filter((item) => item.outcome === "unknown");

  const group = (
    key: string,
    items: readonly BatchNoticeItem[],
    label: string,
    tone: "ok" | "error" | "unknown",
  ) =>
    items.length === 0 ? null : (
      <section key={key} className={`mp-batch-group mp-batch-group--${tone}`}>
        <h3>
          <Icon name={tone === "ok" ? "check" : tone === "error" ? "x" : "clock"} size={16} />
          <span>{label}</span>
        </h3>
        <ul>
          {items.map((item) => (
            <li key={item.entryId} title={item.name}>{item.name}</li>
          ))}
        </ul>
      </section>
    );

  // Prototype M-08: an all-success result is a one-line ✓ capsule, not a list of names.
  if (failed.length === 0 && unknown.length === 0) {
    return (
      <div className="mp-batch-result mp-batch-result--compact" role="status"
        title={succeeded.map((item) => item.name).join("\n")}>
        <span className="mp-notice-icon mp-notice-icon--ok"><Icon name="check" size={16} /></span>
        <span className="mp-batch-result-text">{groupSucceededLabel(succeeded.length)}</span>
        <button type="button" className="mp-notice-close" aria-label={closeLabel} onClick={onClose}>
          <Icon name="x" size={14} />
        </button>
      </div>
    );
  }

  return (
    <div className="mp-batch-result mp-glass" role="status">
      <div className="mp-batch-groups">
        {group("ok", succeeded, groupSucceededLabel(succeeded.length), "ok")}
        {group("error", failed, groupFailedLabel(failed.length), "error")}
        {group("unknown", unknown, groupUnknownLabel(unknown.length), "unknown")}
      </div>
      <div className="mp-batch-result-actions">
        {failed.length > 0 && onRetryFailed ? (
          <Button variant="secondary" size="sm" onClick={() => onRetryFailed(failed)}>
            <Icon name="retry" size={14} />
            <span>{retryFailedLabel}</span>
          </Button>
        ) : null}
        {unknown.length > 0 && onReconcile ? (
          <Button variant="secondary" size="sm" onClick={onReconcile}>
            <Icon name="refresh" size={14} />
            <span>{reconcileLabel}</span>
          </Button>
        ) : null}
        <Button variant="ghost" size="sm" onClick={onClose}>{closeLabel}</Button>
      </div>
    </div>
  );
}

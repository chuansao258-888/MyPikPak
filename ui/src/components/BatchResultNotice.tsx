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
  /** §2.7: one-shot undo action bound to the App trash target (partial batches only). */
  action?: { label: string; onClick: () => void } | null;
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
  action,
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

  return (
    <div className="mp-batch-result mp-glass" role="status">
      <div className="mp-batch-groups">
        {group("ok", succeeded, groupSucceededLabel(succeeded.length), "ok")}
        {group("error", failed, groupFailedLabel(failed.length), "error")}
        {group("unknown", unknown, groupUnknownLabel(unknown.length), "unknown")}
      </div>
      <div className="mp-batch-result-actions">
        {action ? (
          <Button variant="secondary" size="sm" onClick={action.onClick}>
            <Icon name="retry" size={14} />
            <span>{action.label}</span>
          </Button>
        ) : null}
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

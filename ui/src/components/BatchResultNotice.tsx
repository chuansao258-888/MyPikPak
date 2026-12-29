import { useEffect, useLayoutEffect, useRef } from "react";
import { Button } from "./Button";
import { useOptionalFeedback } from "./feedback";
import { Icon } from "./Icon";
import { BATCH_NOTICE_OPENED } from "./noticeSlot";
import { NoticeCard, type NoticeCardTone } from "./NoticeCard";
import { DURATION, EASE, isReducedMotionActive, runSurfaceEnterAnimation } from "./motion";

export interface BatchNoticeItem {
  entryId: string;
  name: string;
  outcome: "succeeded" | "failed" | "skipped" | "unknown";
  code?: string | null;
  /** LC-54: one short sentence under the name. */
  reason?: string;
}

export interface BatchResultNoticeProps {
  results: readonly BatchNoticeItem[];
  groupSucceededLabel: (count: number) => string;
  groupFailedLabel: (count: number) => string;
  groupSkippedLabel?: (count: number) => string;
  groupUnknownLabel: (count: number) => string;
  retryFailedLabel: string;
  reconcileLabel: string;
  closeLabel: string;
  /** §2.7: one-shot undo action bound to the App trash target (partial batches only). */
  action?: { label: string; onClick: () => void } | null;
  onRetryFailed?: (failed: readonly BatchNoticeItem[]) => void;
  onReconcile?: () => void;
  reconciling?: boolean;
  /** Counts known without a list: the line above the groups. A `success` with an
   *  empty list is a toast. */
  summary?: { message: string; tone: "success" | "warning" };
  /** One more line under the list, for what the list does not hold. */
  moreLabel?: string;
  onCloseStart?: () => void;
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
  groupSkippedLabel,
  groupUnknownLabel,
  retryFailedLabel,
  reconcileLabel,
  closeLabel,
  action,
  onRetryFailed,
  onReconcile,
  reconciling = false,
  summary,
  moreLabel,
  onCloseStart,
  onClose,
}: BatchResultNoticeProps) {
  const feedback = useOptionalFeedback();
  const notice = useRef<HTMLDivElement>(null);
  const motion = useRef<Animation | null>(null);
  const exitAnim = useRef<Animation | null>(null);
  const closing = useRef(false);
  const actionRef = useRef(action);
  actionRef.current = action;
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const succeeded = results.filter((item) => item.outcome === "succeeded");
  const failed = results.filter((item) => item.outcome === "failed");
  const skipped = results.filter((item) => item.outcome === "skipped");
  const unknown = results.filter((item) => item.outcome === "unknown");
  const allSucceeded = succeeded.length > 0 && failed.length === 0 && skipped.length === 0 && unknown.length === 0;
  const useToast = (allSucceeded || (results.length === 0 && summary?.tone === "success")) && feedback !== null;
  const succeededMessage = summary?.message ?? groupSucceededLabel(succeeded.length);
  const publishKey = useToast
    ? `${succeededMessage}\0${results.map((item) => item.entryId).join("\0")}`
    : null;

  useEffect(() => {
    if (!useToast || !feedback || !publishKey) return;
    const currentAction = actionRef.current;
    const close = onCloseRef.current;
    let active = true;
    const key = feedback.publish({
      kind: "success",
      message: succeededMessage,
      action: currentAction
        ? { label: currentAction.label, onClick: () => { if (active) currentAction.onClick(); } }
        : undefined,
      onDone: () => { if (active) close(); },
    });
    return () => {
      active = false;
      feedback.clearTransient(key);
    };
  }, [useToast, feedback, publishKey, succeededMessage]);

  useLayoutEffect(() => {
    // A visible card takes over the slot before the next frame is painted.
    const card = notice.current;
    if (!useToast && card && !card.closest("[inert]")) {
      card.ownerDocument.dispatchEvent(new Event(BATCH_NOTICE_OPENED));
    }
  }, [useToast]);

  useEffect(() => {
    if (useToast) return undefined;
    runSurfaceEnterAnimation(notice.current, motion, [{ opacity: 0, transform: "translateY(8px)" }, { opacity: 1, transform: "translateY(0)" }], "normal");
    return () => motion.current?.cancel();
  }, [useToast]);

  // F9: an exit that already ended may not close the card that came after this one.
  useLayoutEffect(() => () => {
    const exit = exitAnim.current;
    exitAnim.current = null;
    exit?.cancel();
  }, []);

  if (useToast) return null;

  const requestClose = () => {
    if (closing.current) return;
    closing.current = true;
    onCloseStart?.();
    const exit = notice.current?.animate?.(
      isReducedMotionActive()
        ? [{ opacity: 1 }, { opacity: 0 }]
        : [{ opacity: 1, transform: "translateY(0)" }, { opacity: 0, transform: "translateY(8px)" }],
      { duration: isReducedMotionActive() ? DURATION.reduced : DURATION.exit, easing: EASE.exit, fill: "both" },
    );
    exitAnim.current = exit ?? null;
    if (!exit) {
      onClose();
      return;
    }
    exit.finished.then(() => { if (exitAnim.current === exit) onClose(); }).catch(() => undefined);
  };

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
            <li key={item.entryId} className="mp-text-truncate" title={item.name}>
              {item.name}
              {item.reason ? <small className="mp-batch-reason">{item.reason}</small> : null}
            </li>
          ))}
        </ul>
      </section>
    );

  const tone: NoticeCardTone = failed.length > 0 || unknown.length > 0 ? "error"
    : skipped.length > 0 ? "warning" : summary?.tone ?? "success";

  return (
    <NoticeCard
      ref={notice}
      className="mp-batch-result mp-notice-slot"
      role="status"
      tone={tone}
      icon={null}
      message={(
        <div className="mp-batch-groups">
          {summary ? <section className="mp-batch-group"><h3><span>{summary.message}</span></h3></section> : null}
          {group("ok", succeeded, groupSucceededLabel(succeeded.length), "ok")}
          {group("error", failed, groupFailedLabel(failed.length), "error")}
          {group("skipped", skipped, groupSkippedLabel ? groupSkippedLabel(skipped.length) : "", "unknown")}
          {group("unknown", unknown, groupUnknownLabel(unknown.length), "unknown")}
          {moreLabel ? <small className="mp-batch-reason">{moreLabel}</small> : null}
        </div>
      )}
      action={(
        <div className="mp-batch-result-actions">
          {action ? (
            <Button variant="secondary" size="sm" onClick={action.onClick}>
              <Icon name="restore" size={14} />
              <span>{action.label}</span>
            </Button>
          ) : null}
          {(failed.length + skipped.length > 0 || (results.length === 0 && summary?.tone === "warning")) && onRetryFailed ? (
            <Button variant="secondary" size="sm" onClick={() => onRetryFailed(failed)}>
              <Icon name="retry" size={14} />
              <span>{retryFailedLabel}</span>
            </Button>
          ) : null}
          {unknown.length > 0 && onReconcile ? (
            <Button variant="secondary" size="sm" disabled={reconciling} onClick={() => {
              if (!closing.current) onReconcile();
            }}>
              <Icon name="refresh" size={14} />
              <span>{reconcileLabel}</span>
            </Button>
          ) : null}
          <Button variant="secondary" size="sm" onClick={requestClose}>{closeLabel}</Button>
        </div>
      )}
    />
  );
}

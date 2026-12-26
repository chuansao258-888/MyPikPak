import { BatchResultNotice, type BatchNoticeItem } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { organizeReasonText, organizeUndoLeftText } from "./reasons";
import type { OrganizeModel } from "./useOrganize";

const text = zhCN.library.organize;

/** LIB-B40/B46: the result of a run or undo. Undo is offered here while the
 *  last run can be undone; a partial failure offers 重试 (继续整理). */
// reuse-ignore: maps the organize counts and issues onto the shared BatchResultNotice
export function OrganizeResultNotice({ model }: { model: OrganizeModel }) {
  const result = model.result;
  if (!result) return null;
  const labels = {
    groupUnknownLabel: text.groupUnknown,
    retryFailedLabel: text.retry,
    reconcileLabel: zhCN.files.reconcileLabel,
    closeLabel: text.close,
    onClose: model.dismissResult,
  };
  const more = (total: number, listed: number) => total > listed ? text.more(total - listed) : undefined;

  if (result.kind === "undone") {
    const left: BatchNoticeItem[] = (result.undo?.left ?? []).map((item) => ({
      entryId: item.entryId,
      name: item.name,
      outcome: "failed",
      reason: organizeUndoLeftText(item.reason),
    }));
    const summary = result.failed > 0
      ? { message: text.undoneLeft(result.done, result.failed), tone: "warning" as const }
      : { message: text.undoneToast(result.done), tone: "success" as const };
    return (
      <BatchResultNotice
        {...labels}
        results={left}
        summary={summary}
        moreLabel={more(result.undo?.leftTotal ?? 0, left.length)}
        groupSucceededLabel={text.groupRestored}
        groupFailedLabel={() => text.groupLeft(result.undo?.leftTotal ?? left.length)}
      />
    );
  }

  const issues: BatchNoticeItem[] = result.issues.map((issue) => ({
    entryId: issue.groupKey,
    name: issue.name,
    // ERR-03: an unknown outcome only reconciles, it is never listed as a plain failure.
    outcome: issue.reason === "outcome_unknown" ? "unknown" : issue.outcome,
    reason: organizeReasonText(issue.reason),
  }));
  const incomplete = result.failed + result.skipped;
  const partial = incomplete > 0 || issues.length > 0;
  const summary = partial
    ? { message: text.doneFailed(result.moved, incomplete), tone: "warning" as const }
    : { message: text.doneToast(result.moved), tone: "success" as const };
  const unknown = issues.some((item) => item.outcome === "unknown");
  // The heading of the failed ones holds the counts already.
  const listedFailed = issues.some((item) => item.outcome === "failed");
  return (
    <BatchResultNotice
      {...labels}
      results={issues}
      summary={listedFailed ? undefined : summary}
      moreLabel={more(result.issuesTotal, issues.length)}
      groupSucceededLabel={text.doneToast}
      groupFailedLabel={() => text.doneFailed(result.moved, result.failed)}
      groupSkippedLabel={() => text.groupSkipped(result.skipped)}
      action={model.canUndo ? { label: text.undoAction, onClick: () => void model.undoRun() } : null}
      onRetryFailed={partial && model.canResume ? () => void model.resume() : undefined}
      onReconcile={unknown && model.canResume ? () => void model.resume() : undefined}
    />
  );
}

import { Button, InlineNotice, ProgressBar, SpaceNotice } from "../../../components";
import { driveSpaceCode } from "../../../domain/driveSpace";
import { zhCN } from "../../../locales/zh-CN";
import { formatOrganizeClock, organizeEndedIncomplete, organizeErrorText } from "./reasons";
import type { OrganizeModel } from "./useOrganize";

const text = zhCN.library.organize;

/** LIB-B45/B46: one state of the run or undo, shared by the header popover and
 *  the dialog. The rate-limit wait names the time it goes on with a running
 *  clock; 停止 works in it. */
// reuse-ignore: the organize run section composing ProgressBar/Button/InlineNotice for the scrape popover
export function OrganizeRunPanel({ model }: { model: OrganizeModel }) {
  const { view, progress, run, waiting, waitingClock, undo, currentName } = model;
  const done = progress?.done ?? 0;
  const total = progress?.total ?? 0;
  const title = view === "undoing" || view === "undoWaiting"
    ? text.undoingTitle(done, total)
    : view === "undoStopped"
      ? text.undoStoppedTitle(done, total)
      : organizeEndedIncomplete(run)
        ? text.incompleteTitle(done, total)
        : view === "stopped" || view === "failed"
          ? text.stoppedTitle(done, total)
          : text.runningTitle(done, total);
  const stopCode = run?.errorCode ?? null;
  const showError = (view === "stopped" || view === "failed" || view === "undoStopped") && stopCode !== null && stopCode !== "stopped";
  const spaceCode = showError ? driveSpaceCode(stopCode) : null;
  return (
    <section className="mp-organize-run-panel" aria-label={text.panel}>
      <strong className="mp-scrape-progress-title">{title}</strong>
      <ProgressBar value={total > 0 ? done / total : null} label={text.progressLabel} />
      {waiting && (
        <span className="mp-scrape-progress-meta" role="status">
          {waitingClock !== null ? text.waiting(formatOrganizeClock(waitingClock)) : organizeErrorText("rate_limited")}
        </span>
      )}
      {undo
        ? <span className="mp-scrape-progress-meta">{text.restoredMeta(done)}</span>
        : currentName
          ? <span className="mp-scrape-progress-meta mp-text-truncate" title={text.moving(currentName)}>{text.moving(currentName)}</span>
          : <span className="mp-scrape-progress-meta">{text.movedMeta(progress?.moved ?? 0)}</span>}
      {model.active && <span className="mp-scrape-progress-meta">{undo ? text.undoBackgroundHint : text.backgroundHint}</span>}
      {spaceCode
        ? <SpaceNotice code={spaceCode} labels={zhCN.driveSpace} fullWidth undone={zhCN.driveSpace.undone.organized(Math.max(0, total - done))} />
        : showError && <InlineNotice tone="error" message={organizeErrorText(stopCode)} />}
      {model.error && <InlineNotice tone="error" message={model.error} />}
      <div className="mp-scrape-progress-footer">
        {model.active && (
          <Button size="sm" variant="secondary" pending={model.stopping} onClick={() => void model.stop()}>{text.stop}</Button>
        )}
        {!model.active && organizeEndedIncomplete(run) && model.result === null && (
          <Button size="sm" variant="secondary" onClick={model.openResult}>{text.viewResult}</Button>
        )}
        {model.canResume && (
          <Button size="sm" variant="primary" pending={model.resuming} onClick={() => void model.resume()}>{text.resume}</Button>
        )}
        {model.canContinueUndo && (
          <Button size="sm" variant="primary" pending={model.undoBusy} onClick={() => void model.undoRun()}>{text.resumeUndo}</Button>
        )}
      </div>
    </section>
  );
}

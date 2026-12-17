import { Button, ProgressBar } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { zhCN } from "../../../locales/zh-CN";
import type { BatchRenameProgress } from "../../../domain/batchRename";

interface ProgressViewProps {
  progress: BatchRenameProgress;
  onStop(): void;
}

const t = zhCN.batchRename;

/** BRN-06: serial progress, k of N, with Stop (finishes the current item). */
export function ProgressView({ progress, onStop }: ProgressViewProps) {
  const label = progress.kind === "undo"
    ? t.undoProgressLabel(progress.index, progress.total)
    : t.progressLabel(progress.index, progress.total);
  const value = progress.total > 0 ? Math.min(1, progress.index / progress.total) : 0;
  return (
    <div className="mp-batch-progress" role="status" aria-live="polite">
      <p className="mp-batch-progress-text">{progress.stopped && !progress.running ? t.progressStopped : label}</p>
      {progress.currentName && progress.running ? (
        <Truncate as="p" className="mp-batch-progress-current" text={progress.currentName} title={progress.currentName} />
      ) : null}
      <ProgressBar value={value} label={label} />
      <div className="mp-batch-progress-actions">
        <Button variant="secondary" onClick={onStop} disabled={!progress.running || progress.stopped}>
          {t.stopLabel}
        </Button>
      </div>
    </div>
  );
}
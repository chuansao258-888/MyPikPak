import { ActionTray, Button, Icon, ProgressBar } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { zhCN } from "../../../locales/zh-CN";
import type { BatchRenameProgress } from "../../../domain/batchRename";

interface ProgressViewProps {
  progress: BatchRenameProgress;
  onStop(): void;
  open?: never;
}

interface BatchRenameStatusTrayProps {
  open: boolean;
  progress: BatchRenameProgress;
  onStop(): void;
}

const t = zhCN.batchRename;

/** BRN-06 / UIF-R33: serial progress, k of N, with Stop — dialog layout, or the shared bottom
 *  ActionTray when `open` is supplied (BatchRenameStatusTray is this same component). */
export function ProgressView(props: ProgressViewProps | BatchRenameStatusTrayProps) {
  const { progress, onStop } = props;
  const label = progress.kind === "undo"
    ? t.undoProgressLabel(progress.index, progress.total)
    : t.progressLabel(progress.index, progress.total);
  const value = progress.total > 0 ? Math.min(1, progress.index / progress.total) : 0;
  const primary = progress.stopped && !progress.running ? t.progressStopped : label;
  if (props.open !== undefined) {
    const { open } = props;
    return (
      <ActionTray
        className="mp-task-tray"
        menuLabel={label}
        open={open}
        summary={open ? (
          <span className="mp-batch-status" role="status" aria-live="polite">
            <span className="mp-batch-status-label">{primary}</span>
            {progress.currentName && progress.running ? (
              <Truncate as="span" className="mp-batch-status-current" text={progress.currentName} title={progress.currentName} />
            ) : null}
          </span>
        ) : undefined}
        progress={open ? <ProgressBar className="mp-batch-status-bar" value={value} label={label} /> : undefined}
        actions={[{
          id: "stop",
          icon: <Icon name="x" />,
          label: t.stopLabel,
          disabled: !progress.running || progress.stopped,
          onSelect: onStop,
        }]}
      />
    );
  }
  return (
    <div className="mp-batch-progress" role="status" aria-live="polite">
      <p className="mp-batch-progress-text">{primary}</p>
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

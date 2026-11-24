import { useEffect, useRef, useState } from "react";
import { Icon, ProgressBar } from "../../../components";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { formatCompletedAt } from "../state/format";
import { isActiveState } from "../state/types";
import type { TransferTask } from "../state/types";

export function TaskStatus({ task, now }: { task: TransferTask; now: () => Date }) {
  const prevState = useRef(task.state);
  const [fadeOut, setFadeOut] = useState(false);
  useEffect(() => {
    const prev = prevState.current;
    prevState.current = task.state;
    if (task.state === "completed" && isActiveState(prev)) {
      setFadeOut(true);
      const timer = setTimeout(() => setFadeOut(false), 200);
      return () => clearTimeout(timer);
    }
  }, [task.state]);

  if (task.state === "completed") {
    return (
      <span className="mp-task-status">
        <span className="mp-task-status-text">
          <Icon name="check" size={14} className="mp-task-check" />
          {zhCN.transfers.completedAt(formatCompletedAt(task.completedAt, now()))}
        </span>
        {fadeOut ? <ProgressBar value={1} className="mp-progress--exit" /> : null}
      </span>
    );
  }
  if (task.state === "failed") {
    return (
      <span className="mp-task-status">
        <span className="mp-task-status-text mp-task-status-text--error">
          {resolveMessage(task.error?.messageKey ?? "transfer.source_failed")}
        </span>
      </span>
    );
  }
  const fraction =
    task.totalBytes !== null && task.totalBytes > 0
      ? Math.min(1, task.transferredBytes / task.totalBytes)
      : null;
  const percent = fraction === null ? null : Math.floor(fraction * 100);
  const stateLabel = task.queueKind === "upload" && task.state === "running"
    ? zhCN.uploads.running : zhCN.transfers.state[task.state];
  return (
    <span className="mp-task-status">
      <span className="mp-task-status-text">
        {stateLabel}
        {percent !== null && task.state !== "queued" ? ` ${percent}%` : ""}
      </span>
      {task.state === "paused" && task.error ? (
        <span className="mp-task-status-text">{resolveMessage(task.error.messageKey)}</span>
      ) : null}
      <ProgressBar
        value={task.state === "queued" ? null : fraction}
        label={`${task.name} ${stateLabel}`}
      />
    </span>
  );
}

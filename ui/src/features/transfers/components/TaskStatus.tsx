import { useEffect, useRef, useState } from "react";
import { Icon, ProgressBar } from "../../../components";
import { formatListTime } from "../../../domain/format";
import { formatBytes, transferStateLabel } from "../state/format";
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
          {formatListTime(task.completedAt ? Date.parse(task.completedAt) : null, now().getTime())}
        </span>
        {fadeOut ? <ProgressBar value={1} className="mp-progress--exit" /> : null}
      </span>
    );
  }
  if (task.state === "preparing" || task.state === "notAdded") {
    return <span className="mp-task-status"><span className="mp-task-status-text">{transferStateLabel(task)}</span></span>;
  }
  if (task.state === "failed") return <span className="mp-task-status">{transferStateLabel(task)}</span>;
  const fraction =
    task.totalBytes !== null && task.totalBytes > 0
      ? Math.min(1, task.transferredBytes / task.totalBytes)
      : null;
  const percent = fraction === null ? null : Math.floor(fraction * 100);
  const stateLabel = transferStateLabel(task);
  // TRF-UI-03 / LC-31(a): a running task's own speed; hashing or other states show no speed.
  const speed = task.state === "running" && !task.hashing ? task.speedBytesPerSec : null;
  return (
    <span className="mp-task-status">
      <span className="mp-task-status-text">
        {stateLabel}
        {percent !== null && task.state !== "queued" ? ` ${percent}%` : ""}
        {speed !== null && speed > 0 ? (
          <span className="mp-task-speed">{`${formatBytes(speed)}/s`}</span>
        ) : null}
      </span>
      <ProgressBar
        value={task.state === "queued" ? null : fraction}
        label={`${task.name} ${stateLabel}`}
      />
    </span>
  );
}

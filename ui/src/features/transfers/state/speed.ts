import type { TransferTask } from "./types";

/** TRF-UI-03: the queue's aggregate speed — only running tasks contribute. */
export function totalRunningSpeed(tasks: readonly TransferTask[]): number {
  let total = 0;
  for (const task of tasks) {
    if (task.state === "running" && !task.hashing) total += task.speedBytesPerSec ?? 0;
  }
  return total;
}

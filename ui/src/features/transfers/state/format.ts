import { zhCN } from "../../../locales/zh-CN";
import { formatByteSize } from "../../../domain/format";
import type { TransferTask } from "./types";

export function formatBytes(bytes: number | null): string {
  return formatByteSize(bytes, "file", zhCN.unknownMeta);
}

/** LC-31(b)/(a): single direction-aware state label shared by TaskStatus and TransferDeleteDialog. */
export function transferStateLabel(task: Pick<TransferTask, "state" | "queueKind" | "category" | "hashing">): string {
  if (task.state === "preparing" && task.category === "folder") {
    return zhCN.transfers.state.preparingFolder;
  }
  if (task.queueKind === "upload") {
    if (task.state === "running") return task.hashing ? zhCN.uploads.hashing : zhCN.uploads.running;
    if (task.state === "failed") return zhCN.uploads.failed;
  }
  return zhCN.transfers.state[task.state];
}

import { Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { formatBytes } from "../state/format";
import { totalRunningSpeed } from "../state/speed";
import type { TransferTask } from "../state/types";

export function TransferTotalSpeed({ tasks, upload }: { tasks: TransferTask[]; upload: boolean }) {
  const total = totalRunningSpeed(tasks);
  if (total <= 0) return null;
  const text = `${formatBytes(total)}/s`;
  return (
    <span className="mp-transfer-total-speed"
      aria-label={upload ? zhCN.transfers.totalSpeedUpload(text) : zhCN.transfers.totalSpeedDownload(text)}>
      <Icon name={upload ? "upload" : "download"} size={16} className="mp-transfer-total-speed-icon" />
      <span>{text}</span>
    </span>
  );
}

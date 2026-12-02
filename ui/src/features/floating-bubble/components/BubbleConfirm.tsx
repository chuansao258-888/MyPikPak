import { useState } from "react";
import { Button, Checkbox } from "../../../components";
import type { QueueSummaryItem } from "../../../domain/queues";
import { zhCN } from "../../../locales/zh-CN";
import type { Tab } from "../state/types";

const labels = zhCN.bubble;

export interface BubbleConfirmProps {
  mode: "delete" | "clear";
  tab: Tab;
  /** The rows the action will touch; `clear` on a cloud tab ignores this list. */
  rows: QueueSummaryItem[];
  busy: boolean;
  onCancel: () => void;
  onConfirm: (deleteFiles: boolean) => void;
}

/**
 * BUB-2c/2d: the bubble's inline confirmation. It stays inside the panel (the
 * bubble is a hover surface, so a real modal would steal it) and owns the
 *「同时删除云盘文件」choice, which is unchecked by default.
 */
export function BubbleConfirm({ mode, tab, rows, busy, onCancel, onConfirm }: BubbleConfirmProps) {
  const [deleteFiles, setDeleteFiles] = useState(false);
  const localCount = rows.filter((row) => row.source !== "cloud").length;
  const cloudCount = rows.length - localCount;
  const title = mode === "delete"
    ? labels.deleteConfirmTitle
    : labels.clearConfirmTitle(labels.tabs[tab]);
  return (
    <div className="mp-bubble-confirm" role="alertdialog" aria-label={title} data-busy={busy ? "true" : "false"}>
      <strong>{title}</strong>
      <p className="mp-bubble-confirm-hint">
        {mode === "delete" ? labels.deleteConfirmHint(rows.length) : labels.clearConfirmHint}
      </p>
      {localCount > 0 ? (
        <p className="mp-bubble-confirm-note">{labels.localFileNote(localCount)}</p>
      ) : null}
      {cloudCount > 0 || mode === "clear" ? (
        <Checkbox
          className="mp-bubble-confirm-files"
          checked={deleteFiles}
          disabled={busy}
          label={labels.deleteFilesTogether}
          onChange={setDeleteFiles}
        />
      ) : null}
      <div className="mp-bubble-confirm-actions">
        <Button variant="ghost" size="sm" disabled={busy} onClick={onCancel}>{labels.cancel}</Button>
        <Button variant="primary" size="sm" disabled={busy} onClick={() => onConfirm(deleteFiles)}>
          {busy ? labels.busy : labels.confirm}
        </Button>
      </div>
    </div>
  );
}

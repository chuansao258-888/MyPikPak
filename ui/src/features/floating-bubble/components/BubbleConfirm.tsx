import { useState } from "react";
import { Button, Checkbox } from "../../../components";
import type { QueueSummaryItem } from "../../../domain/queues";
import { zhCN } from "../../../locales/zh-CN";
import type { Tab } from "../state/types";

const labels = zhCN.bubble;

export interface BubbleConfirmValues {
  deleteLocalFiles: boolean;
  deleteCloudFiles: boolean;
}

export interface BubbleConfirmProps {
  mode: "delete" | "clear";
  tab: Tab;
  /** The rows the action will touch; `clear` on a cloud tab ignores this list. */
  rows: QueueSummaryItem[];
  busy: boolean;
  onCancel: () => void;
  onConfirm: (values: BubbleConfirmValues) => void;
}

/**
 * BUB-3-03: the bubble's inline confirmation. It stays inside the panel (the
 * bubble is a hover surface, so a real modal would steal it) and owns the two
 * independent file choices, both unchecked by default.
 *
 * TRF-D04: an upload-only action never offers to delete source files, so the
 * local-file checkbox is driven purely by the download rows in scope.
 */
export function BubbleConfirm({ mode, tab, rows, busy, onCancel, onConfirm }: BubbleConfirmProps) {
  const [deleteLocalFiles, setDeleteLocalFiles] = useState(false);
  const [deleteCloudFiles, setDeleteCloudFiles] = useState(false);
  const downloadCount = rows.filter((row) => row.source === "download").length;
  const uploadCount = rows.filter((row) => row.source === "upload").length;
  const cloudCount = rows.filter((row) => row.source === "cloud").length;
  const showLocalFiles = downloadCount > 0;
  const showCloudFiles = cloudCount > 0 || (mode === "clear" && tab === "cloud");
  const destructive = deleteLocalFiles || deleteCloudFiles;
  const title = mode === "delete"
    ? labels.deleteConfirmTitle
    : labels.clearConfirmTitle(labels.tabs[tab]);
  return (
    <div className="mp-bubble-confirm" role="alertdialog" aria-label={title} data-busy={busy ? "true" : "false"}>
      <strong>{title}</strong>
      <p className="mp-bubble-confirm-hint">
        {mode === "delete" ? labels.deleteConfirmHint(rows.length) : labels.clearConfirmHint}
      </p>
      {rows.length > 0 ? (
        <p className="mp-bubble-confirm-breakdown">
          {labels.confirmBreakdown(downloadCount, uploadCount, cloudCount)}
        </p>
      ) : null}
      {showLocalFiles ? (
        <Checkbox
          className="mp-bubble-confirm-files"
          checked={deleteLocalFiles}
          disabled={busy}
          label={labels.deleteLocalFiles(downloadCount)}
          hint={labels.deleteLocalFilesHint}
          onChange={setDeleteLocalFiles}
        />
      ) : null}
      {showCloudFiles ? (
        <Checkbox
          className="mp-bubble-confirm-files"
          checked={deleteCloudFiles}
          disabled={busy}
          label={labels.deleteCloudFiles}
          onChange={setDeleteCloudFiles}
        />
      ) : null}
      <div className="mp-bubble-confirm-actions">
        <Button variant="ghost" size="sm" disabled={busy} onClick={onCancel}>{labels.cancel}</Button>
        {/* CONS-R13: when files are deleted the confirm is a danger-tint secondary, not solid red. */}
        <Button
          variant={destructive ? "secondary" : "primary"}
          size="sm"
          className={destructive ? "mp-btn--danger-tint" : undefined}
          disabled={busy}
          onClick={() => onConfirm({ deleteLocalFiles, deleteCloudFiles })}
        >
          {busy ? labels.busy : destructive ? labels.confirmDestructive(mode) : labels.confirm}
        </Button>
      </div>
    </div>
  );
}
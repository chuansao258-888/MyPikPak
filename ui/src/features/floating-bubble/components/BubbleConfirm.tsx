import { useState } from "react";
import { Checkbox } from "../../../components";
import { ConfirmDialog } from "../../../components/ConfirmDialog";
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
  /** Folder rows the action takes too, though the panel lists only the first ones. */
  hiddenFolders?: number;
  busy: boolean;
  onCancel: () => void;
  onConfirm: (values: BubbleConfirmValues) => void;
}

/**
 * BUB-3-03 / UIF R25: the bubble's confirmation uses the shared tiered
 * ConfirmDialog and owns the two independent file choices, both unchecked by
 * default.
 *
 * TRF-D04: an upload-only action never offers to delete source files, so the
 * local-file checkbox is driven purely by the download rows in scope.
 */
export function BubbleConfirm({ mode, tab, rows, hiddenFolders = 0, busy, onCancel, onConfirm }: BubbleConfirmProps) {
  const [deleteLocalFiles, setDeleteLocalFiles] = useState(false);
  const [deleteCloudFiles, setDeleteCloudFiles] = useState(false);
  const downloadCount = rows.filter((row) => row.source === "download").length;
  const uploadCount = rows.filter((row) => row.source === "upload").length + hiddenFolders;
  const cloudCount = rows.filter((row) => row.source === "cloud").length;
  const confirmTab = ((): { label: string; clearIncludesCloud: boolean } => {
    switch (tab) {
      case "download": return { label: labels.tabs.download, clearIncludesCloud: false };
      case "upload": return { label: labels.tabs.upload, clearIncludesCloud: false };
      case "cloud": return { label: labels.tabs.cloud, clearIncludesCloud: true };
      case "scrape": return { label: labels.tabs.scrape, clearIncludesCloud: false };
      case "completed": return { label: labels.tabs.completed, clearIncludesCloud: false };
      default: {
        const exhaustive: never = tab;
        return exhaustive;
      }
    }
  })();
  const showLocalFiles = downloadCount > 0;
  const showCloudFiles = cloudCount > 0 || (mode === "clear" && confirmTab.clearIncludesCloud);
  const destructive = deleteLocalFiles || deleteCloudFiles;
  const title = mode === "delete"
    ? labels.deleteConfirmTitle
    : labels.clearConfirmTitle(confirmTab.label);
  const confirmLabel = busy
    ? labels.busy
    : destructive
      ? labels.confirmDestructive(mode)
      : labels.confirm;
  return (
    <ConfirmDialog
      open
      tier={destructive ? "destructive" : "light"}
      title={title}
      summary={mode === "delete" ? labels.deleteConfirmHint(rows.length) : labels.clearConfirmHint}
      body={rows.length > 0 ? labels.confirmBreakdown(downloadCount, uploadCount, cloudCount) : undefined}
      confirmLabel={confirmLabel}
      cancelLabel={labels.cancel}
      pending={busy}
      onConfirm={() => onConfirm({ deleteLocalFiles, deleteCloudFiles })}
      onClose={onCancel}
    >
      {showLocalFiles ? (
        <Checkbox
          checked={deleteLocalFiles}
          disabled={busy}
          label={labels.deleteLocalFiles(downloadCount)}
          hint={labels.deleteLocalFilesHint}
          onChange={setDeleteLocalFiles}
        />
      ) : null}
      {showCloudFiles ? (
        <Checkbox
          checked={deleteCloudFiles}
          disabled={busy}
          label={labels.deleteCloudFiles}
          onChange={setDeleteCloudFiles}
        />
      ) : null}
    </ConfirmDialog>
  );
}

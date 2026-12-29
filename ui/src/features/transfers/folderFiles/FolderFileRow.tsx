import { Icon, ProgressBar, TaskRow, type IconName } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { formatBytes } from "../state/format";
import type { UploadFolderJobState } from "../state/folderJobs";
import type { UploadFolderFileItem } from "./useFolderFiles";

const labels = zhCN.uploads;

const FILE_ICON_EXTS: ReadonlyArray<readonly [string, IconName]> = [
  [".jpg", "image"], [".jpeg", "image"], [".png", "image"], [".gif", "image"], [".webp", "image"], [".heic", "image"],
  [".mp4", "video"], [".mkv", "video"], [".mov", "video"], [".avi", "video"], [".webm", "video"],
  [".mp3", "audio"], [".m4a", "audio"], [".flac", "audio"], [".wav", "audio"],
  [".zip", "archive"], [".rar", "archive"], [".7z", "archive"], [".tar", "archive"],
];

function categoryForPath(relativePath: string): "image" | "video" | "audio" | "archive" | "doc" {
  const lower = relativePath.toLowerCase();
  const match = FILE_ICON_EXTS.find(([suffix]) => lower.endsWith(suffix))?.[1];
  if (match === "image" || match === "video" || match === "audio" || match === "archive") return match;
  return "doc";
}

function splitRelativePath(relativePath: string): { name: string; dir: string } {
  const normalized = relativePath.replace(/\\/g, "/");
  const slash = normalized.lastIndexOf("/");
  if (slash < 0) return { name: normalized, dir: "" };
  return { name: normalized.slice(slash + 1), dir: normalized.slice(0, slash) };
}

function FileStatus({ item, jobState }: { item: UploadFolderFileItem; jobState: UploadFolderJobState }) {
  if (item.state === "done") {
    return (
      <span className="mp-task-status">
        <span className="mp-task-status-text mp-folder-num">
          <Icon name="check" size={14} className="mp-task-check" />
          {labels.fileDone}
        </span>
      </span>
    );
  }
  if (item.state === "failed") {
    return (
      <span className="mp-task-status">
        <span className="mp-task-status-text mp-task-status-text--error">
          <Icon name="alert" size={14} />
          {labels.failureReason(item.reason ?? "file_failed")}
        </span>
      </span>
    );
  }
  if (item.state === "sending") {
    const fraction = item.sizeBytes > 0 ? Math.min(1, item.bytesDone / item.sizeBytes) : null;
    const percentText = fraction !== null ? `${Math.round(fraction * 100)}%` : "0%";
    const speedText = item.speedBps > 0 ? `${formatBytes(item.speedBps)}/s` : "";
    return (
      <span className="mp-task-status">
        <span className="mp-task-status-text mp-folder-num">
          {percentText}
          {speedText ? <span className="mp-task-speed">{speedText}</span> : null}
        </span>
        <ProgressBar value={fraction} label={splitRelativePath(item.path).name} />
      </span>
    );
  }
  const waitingText = jobState === "paused" || jobState === "stopped"
    ? labels.filePaused
    : labels.fileWaiting;
  return (
    <span className="mp-task-status">
      <span className="mp-task-status-text mp-task-status-text--muted">
        {waitingText}
      </span>
    </span>
  );
}

export function FolderFileRow({
  item,
  jobState,
  onArrowNav,
  itemRef,
}: {
  item: UploadFolderFileItem;
  jobState: UploadFolderJobState;
  onArrowNav: (currentId: string, direction: "next" | "prev") => void;
  itemRef?: (el: HTMLElement | null) => void;
}) {
  const { name, dir } = splitRelativePath(item.path);
  const sizeText = formatBytes(item.sizeBytes);
  const metaText = dir ? `${sizeText} · ${dir}` : sizeText;
  const rowState = item.state === "sending" ? "running"
    : item.state === "done" ? "completed"
      : item.state === "failed" ? "failed"
        : jobState === "paused" || jobState === "stopped" ? "paused" : "queued";

  return (
    <TaskRow
      taskId={item.path}
      name={name}
      category={categoryForPath(item.path)}
      metaText={metaText}
      state={rowState}
      onArrowNav={onArrowNav}
      itemRef={itemRef}
      trailing={<FileStatus item={item} jobState={jobState} />}
    />
  );
}

/** Keeps the list height steady while a visible window is still loading. */
export function FolderFilePlaceholderRow() {
  return <div className="mp-folder-file-placeholder" role="listitem" aria-hidden="true" />;
}

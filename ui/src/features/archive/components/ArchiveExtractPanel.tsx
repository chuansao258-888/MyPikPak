import { Button, Icon, ProgressBar } from "../../../components";
import type { IconName } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { ExtractJob } from "../hooks/useExtractJob";

const labels = zhCN.archive;

export function ArchiveExtractPanel({ job, extractSummary, pollingFailed, watching, busy, jobTerminal, jobReconcilable,
  stopWatching, checkStatus, setWatching, onRetryExtract, onOpenFolder, backToFiles }: {
  job: ExtractJob;
  extractSummary: { icon: IconName; title: string; body: string } | null;
  pollingFailed: boolean;
  watching: boolean;
  busy: boolean;
  jobTerminal: boolean;
  jobReconcilable: boolean;
  stopWatching: () => void;
  checkStatus: () => Promise<void>;
  setWatching: (value: boolean) => void;
  onRetryExtract: () => void;
  onOpenFolder: (folderId: string) => void;
  backToFiles: () => void;
}) {
  const openableFolderId = job.targetFolderId ?? job.resultFolderId;
  return (
    <section className="mp-archive-extract mp-glass-panel" aria-label={labels.extractPanelTitle}>
      <div className={`mp-archive-extract-icon mp-archive-extract-icon--${job.state}`}>
        <Icon name={extractSummary?.icon ?? "clock"} size={20} />
      </div>
      <div className="mp-archive-extract-body">
        <strong>{extractSummary?.title}</strong>
        <small>{extractSummary?.body}</small>
        {job.state === "extracting" && job.totalCount > 0 ? (
          <ProgressBar value={job.completedCount / job.totalCount} label={labels.extractPanelTitle} />
        ) : job.state === "extracting" && job.progress !== null ? (
          <ProgressBar value={job.progress / 100} label={labels.extractPanelTitle} />
        ) : job.state === "extracting" ? (
          <ProgressBar value={null} label={labels.extractPanelTitle} />
        ) : null}
        {pollingFailed ? <small className="mp-archive-extract-error">{labels.statusFailed}</small> : null}
      </div>
      <div className="mp-archive-extract-actions">
        {job.state === "extracting" && watching ? (
          <Button variant="secondary" size="sm" onClick={stopWatching}>{labels.stopWatching}</Button>
        ) : null}
        {job.state === "extracting" && !watching && !pollingFailed ? (
          <Button variant="secondary" size="sm" onClick={() => setWatching(true)}>{labels.resumeWatching}</Button>
        ) : null}
        {jobReconcilable ? (
          <Button variant="secondary" size="sm" pending={busy} disabled={busy} onClick={() => void checkStatus()}>
            {labels.reconcile}
          </Button>
        ) : null}
        {job.state === "failed" ? (
          <Button variant="primary" size="sm" onClick={onRetryExtract}>{labels.retryExtract}</Button>
        ) : null}
        {job.state === "completed" && openableFolderId !== null ? (
          <Button variant="primary" size="sm" onClick={() => onOpenFolder(openableFolderId)}>
            {labels.openFolderAction}
          </Button>
        ) : null}
        {jobTerminal ? (
          <Button variant="secondary" size="sm" onClick={backToFiles}>{labels.backToFiles}</Button>
        ) : null}
      </div>
    </section>
  );
}

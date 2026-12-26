import { BatchResultNotice, Button, Dialog, Icon, IconButton, InlineNotice } from "../../../components";
import { formatByteSize, formatCount } from "../../../domain/format";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { isLargeFolderDrop, type UploadAdmission, type UploadCandidate, type UploadError, type UploadMode, type UploadTarget } from "../state/types";

const labels = zhCN.uploads;
const formatBytes = (bytes: number) => formatByteSize(bytes, "file", "");
const MAX_VISIBLE_LARGE_ITEMS = 8;

export function UploadConfirmDialog({ candidates, target, chooseTarget, onPick, onRemove, onClose,
  onConfirm, busy, hidden, error, admission, large = false, freeSpaceBytes = null, originElement }: {
  candidates: UploadCandidate[];
  target: UploadTarget;
  chooseTarget?: (origin: HTMLElement) => void;
  onPick: (mode: UploadMode) => void;
  onRemove: (id: string) => void;
  onClose: () => void;
  onConfirm: () => void;
  busy: boolean;
  hidden: boolean;
  error: UploadError | null;
  admission: UploadAdmission | null;
  /** LUP-B10: large drop/pick layout (folder count, live scan totals, immediate start). */
  large?: boolean;
  /** LUP-B26: remaining cloud storage bytes from account quota; warns when total exceeds it. */
  freeSpaceBytes?: number | null;
  /** §2.5: file-picker admission is programmatic, so the caller explicitly centres it. */
  originElement?: HTMLElement | null;
}) {
  const files = candidates.reduce((sum, item) => sum + item.fileCount, 0);
  const bytes = candidates.reduce((sum, item) => sum + item.totalBytes, 0);
  const scanning = candidates.some((item) => item.scanning);
  const isLarge = large || isLargeFolderDrop(candidates);
  const folderCount = candidates.filter((item) => item.kind === "directory").length;
  const hasEmpty = candidates.some((item) => item.emptyDirectoryCount > 0);
  const spaceExceeded = freeSpaceBytes !== null && freeSpaceBytes >= 0 && bytes > freeSpaceBytes;
  const canConfirm = !busy && (isLarge ? candidates.length > 0 : files > 0);
  const visibleCandidates = isLarge && candidates.length > MAX_VISIBLE_LARGE_ITEMS
    ? candidates.slice(0, MAX_VISIBLE_LARGE_ITEMS)
    : candidates;
  const hiddenCount = candidates.length - visibleCandidates.length;
  const firstHidden = hiddenCount > 0 ? candidates[MAX_VISIBLE_LARGE_ITEMS] : undefined;
  const lastHidden = hiddenCount > 0 ? candidates[candidates.length - 1] : undefined;

  const summaryText = isLarge
    ? labels.largeSelection(
        folderCount > 0 ? folderCount : candidates.length,
        formatCount(files),
        formatBytes(bytes),
        scanning,
      )
    : labels.selection(candidates.length, files, formatBytes(bytes));

  return (
    <Dialog open={!hidden} closeDisabled={busy} labelledBy="upload-confirm-title" closeLabel={zhCN.common.close}
      title={<h2 id="upload-confirm-title">{labels.confirmTitle}</h2>}
      footer={<>
        <Button variant="secondary" disabled={busy} data-dialog-cancel>{labels.cancel}</Button>
        <Button data-dialog-confirm variant="primary" disabled={!canConfirm} onClick={onConfirm}>
          {isLarge ? labels.startImmediate : labels.start(files)}
        </Button>
      </>}
      className="mp-upload-confirm" originElement={originElement} onClose={onClose} pending={busy} dirty={candidates.length > 0}>
      <div className="mp-dialog-body">
      <div className="mp-upload-target">
        <Icon name="folder" size={20} />
        <div><small>{labels.target}</small><span>{labels.targetPath(target.name)}</span></div>
        {chooseTarget ? <Button variant="secondary" size={isLarge ? "sm" : undefined} disabled={busy} onClick={(event) => chooseTarget(event.currentTarget)}>{labels.change}</Button> : null}
      </div>
      <div className="mp-upload-draft-tools">
        <p className="mp-upload-num" aria-live="polite">{summaryText}</p>
        <div>
          <Button variant="secondary" size={isLarge ? "sm" : undefined} disabled={busy} onClick={() => onPick("files")}>{labels.add.files}</Button>
          <Button variant="secondary" size={isLarge ? "sm" : undefined} disabled={busy} onClick={() => onPick("folder")}>{labels.add.folder}</Button>
        </div>
      </div>
      <div className="mp-batch-list mp-upload-draft-list" role="list" aria-label={labels.sources}>
        {visibleCandidates.map((item) => {
          const subtitle = item.scanning && item.fileCount === 0
            ? labels.scanningCounts
            : [
                item.relativeDir,
                item.kind === "directory" ? labels.fileCount(item.fileCount) : null,
                formatBytes(item.totalBytes),
              ].filter(Boolean).join(" · ");
          return (
            <div key={item.sourceGrantId} className="mp-batch-item" role="listitem">
              <span className={`mp-task-tile mp-tile-${item.kind === "directory" ? "folder" : "doc"}`} aria-hidden="true">
                <Icon name={item.kind === "directory" ? "folder" : "doc"} size={16} />
              </span>
              <span className="mp-upload-source-name">
                <span className="mp-text-truncate" title={item.displayName}>{item.displayName}</span>
                <small className="mp-text-truncate mp-upload-num" title={subtitle}>{subtitle}</small>
              </span>
              <IconButton size="sm" tone="danger" className="mp-press" disabled={busy}
                label={labels.removeItem(item.displayName)} onClick={() => onRemove(item.sourceGrantId)}>
                <Icon name="x" size={16} />
              </IconButton>
            </div>
          );
        })}
        {hiddenCount > 0 && firstHidden && lastHidden ? (
          <div className="mp-upload-confirm-more">
            {labels.folderMoreSummary(hiddenCount, firstHidden.displayName, lastHidden.displayName)}
          </div>
        ) : null}
      </div>
      {!isLarge ? <p className="mp-upload-hint">{labels.conflicts}{hasEmpty ? ` ${labels.emptyDirectories}` : ""}</p> : null}
      {spaceExceeded ? (
        <InlineNotice
          tone="warning"
          size="sm"
          fullWidth
          message={labels.spaceWarning(formatBytes(bytes), formatBytes(freeSpaceBytes))}
        />
      ) : null}
      {error ? <InlineNotice tone="error" message={resolveMessage(error.messageKey)} /> : null}
      {admission?.rejectedCount ? (
        <ul className="mp-upload-admission-errors" aria-label={labels.rejections}>
          {admission.items.filter((item) => item.errorCode).map((item, index) => (
            <li key={index}>{item.candidate.displayName} · {resolveMessage(labels.errorKey(item.errorCode ?? ""))}</li>
          ))}
        </ul>
      ) : null}
      </div>
    </Dialog>
  );
}

export function UploadAdmissionNotice({ result, onClose }: { result: UploadAdmission; onClose: () => void }) {
  const items = result.items.filter((item) => !item.emptyDirectory);
  const hasFolders = (result.folders?.length ?? 0) > 0;
  return (
    <BatchResultNotice
      key={result.requestId}
      results={items.map((item, index) => {
        const acceptedFolder = !item.errorCode && item.candidate.kind === "directory" && hasFolders;
        const succeeded = Boolean(item.uploadId) || acceptedFolder;
        return {
          entryId: item.uploadId ?? (acceptedFolder ? `folder:${item.candidate.sourceGrantId}` : `rejected:${index}`),
          name: item.errorCode
            ? `${item.candidate.displayName} · ${resolveMessage(labels.errorKey(item.errorCode))}`
            : item.candidate.displayName,
          outcome: succeeded ? "succeeded" : "failed",
        };
      })}
      groupSucceededLabel={labels.accepted}
      groupFailedLabel={labels.rejected}
      groupSkippedLabel={zhCN.shell.components.batchSkipped}
      groupUnknownLabel={labels.unknownCount}
      retryFailedLabel={labels.retryFailed}
      reconcileLabel={labels.reconcile}
      closeLabel={labels.close}
      onClose={onClose}
    />
  );
}

import { BatchResultNotice, Button, Dialog, Icon, IconButton, InlineNotice } from "../../../components";
import { formatByteSize } from "../../../domain/format";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { UploadAdmission, UploadCandidate, UploadError, UploadMode, UploadTarget } from "../state/types";

const labels = zhCN.uploads;
const formatBytes = (bytes: number) => formatByteSize(bytes, "file", "");

export function UploadConfirmDialog({ candidates, target, chooseTarget, onPick, onRemove, onClose,
  onConfirm, busy, hidden, error, admission, originElement }: {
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
  /** §2.5: file-picker admission is programmatic, so the caller explicitly centres it. */
  originElement?: HTMLElement | null;
}) {
  const files = candidates.reduce((sum, item) => sum + item.fileCount, 0);
  const bytes = candidates.reduce((sum, item) => sum + item.totalBytes, 0);
  const hasEmpty = candidates.some((item) => item.emptyDirectoryCount > 0);
  return (
    <Dialog open={!hidden} closeDisabled={busy} labelledBy="upload-confirm-title" closeLabel={zhCN.common.close}
      title={<h2 id="upload-confirm-title">{labels.confirmTitle}</h2>}
      footer={<>
        <Button variant="secondary" disabled={busy} data-dialog-cancel>{labels.cancel}</Button>
        <Button data-dialog-confirm variant="primary" disabled={busy || files === 0} onClick={onConfirm}>{labels.start(files)}</Button>
      </>}
      className="mp-upload-confirm" originElement={originElement} onClose={onClose} pending={busy} dirty={candidates.length > 0}>
      <div className="mp-dialog-body">
      <div className="mp-upload-target">
        <Icon name="folder" size={20} />
        <div><small>{labels.target}</small><span>{labels.targetPath(target.name)}</span></div>
        {chooseTarget ? <Button variant="secondary" disabled={busy} onClick={(event) => chooseTarget(event.currentTarget)}>{labels.change}</Button> : null}
      </div>
      <div className="mp-upload-draft-tools">
        <p aria-live="polite">{labels.selection(candidates.length, files, formatBytes(bytes))}</p>
        <div>
          <Button variant="secondary" disabled={busy} onClick={() => onPick("files")}>{labels.add.files}</Button>
          <Button variant="secondary" disabled={busy} onClick={() => onPick("folder")}>{labels.add.folder}</Button>
        </div>
      </div>
      <div className="mp-batch-list mp-upload-draft-list" role="list" aria-label={labels.sources}>
        {candidates.map((item) => (
          <div key={item.sourceGrantId} className="mp-batch-item" role="listitem">
            <span className={`mp-task-tile mp-tile-${item.kind === "directory" ? "folder" : "doc"}`}>
              <Icon name={item.kind === "directory" ? "folder" : "doc"} size={16} />
            </span>
            <span className="mp-upload-source-name">
              <span className="mp-text-truncate" title={item.displayName}>{item.displayName}</span>
              <small className="mp-text-truncate" title={[item.relativeDir, item.kind === "directory" ? labels.fileCount(item.fileCount) : null,
                formatBytes(item.totalBytes)].filter(Boolean).join(" · ")}>{[item.relativeDir, item.kind === "directory" ? labels.fileCount(item.fileCount) : null,
                formatBytes(item.totalBytes)].filter(Boolean).join(" · ")}</small>
            </span>
            <IconButton size="sm" tone="danger" className="mp-press" disabled={busy}
              label={labels.removeItem(item.displayName)} onClick={() => onRemove(item.sourceGrantId)}>
              <Icon name="x" size={16} />
            </IconButton>
          </div>
        ))}
      </div>
      <p className="mp-upload-hint">{labels.conflicts}{hasEmpty ? ` ${labels.emptyDirectories}` : ""}</p>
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
  return (
    <BatchResultNotice
      key={result.requestId}
      results={items.map((item, index) => ({
        entryId: item.uploadId ?? `rejected:${index}`,
        name: item.errorCode
          ? `${item.candidate.displayName} · ${resolveMessage(labels.errorKey(item.errorCode))}`
          : item.candidate.displayName,
        outcome: item.uploadId ? "succeeded" : "failed",
      }))}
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

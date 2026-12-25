import { Button, Dialog } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

const labels = zhCN.uploads.conflict;

export interface UploadConflictDialogProps {
  open: boolean;
  /** First colliding top-level name; count > 1 renders the official `…等 N 项` form. */
  name: string;
  count: number;
  originElement?: HTMLElement | null;
  onCancel: () => void;
  onKeepBoth: () => void;
  onSkip: () => void;
}

/**
 * FB-23 (2026-12-19): the official three-choice same-name upload dialog
 * (`发现已上传的同名文件 {name}，您希望如何处理？`).
 */
// reuse-ignore: feature-specific three-choice upload conflict dialog composing the shared Dialog; distinct responsibility
export function UploadConflictDialog({
  open,
  name,
  count,
  originElement,
  onCancel,
  onKeepBoth,
  onSkip,
}: UploadConflictDialogProps) {
  return (
    <Dialog
      open={open}
      labelledBy="upload-conflict-title"
      className="mp-upload-conflict"
      originElement={originElement}
      onClose={onCancel}
    >
      <header className="mp-dialog-header">
        <h2 id="upload-conflict-title">{labels.dialogTitle}</h2>
      </header>
      <div className="mp-dialog-body">
        <p className="mp-dialog-desc">
          {count > 1 ? labels.titleMany(name, count) : labels.title(name)}
        </p>
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" onClick={onCancel}>{labels.cancel}</Button>
        <Button variant="secondary" onClick={onSkip}>{labels.skip}</Button>
        <Button data-dialog-confirm variant="primary" onClick={onKeepBoth}>{labels.keepBoth}</Button>
      </footer>
    </Dialog>
  );
}

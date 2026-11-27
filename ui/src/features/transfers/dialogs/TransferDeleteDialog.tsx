import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Button, Checkbox, Dialog, Icon, InlineNotice } from "../../../components";
import { closeNativeDialogAnimated, openNativeDialogAnimated } from "../../../components/motion";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { parseTransferPortError, partitionByActivity } from "../state/reducer";
import type { TransferPort, TransferPortError, TransferSnapshot, TransferTask } from "../state/types";

export interface TransferDeleteDialogProps {
  tasks: TransferTask[];
  sessionId: string;
  transferPort: TransferPort;
  onClose: () => void;
  onSnapshot: (snapshot: TransferSnapshot) => void;
  onNotice: (tone: "info" | "error", message: string) => void;
  onSessionChanged: (error: TransferPortError, expectedSessionId: string) => void;
  /** §2.5: upload-branch shared Dialog origin; the download branch keeps its native restore target. */
  originElement?: HTMLElement | null;
}

export function TransferDeleteDialog({
  tasks,
  sessionId,
  transferPort,
  onClose,
  onSnapshot,
  onNotice,
  onSessionChanged,
  originElement,
}: TransferDeleteDialogProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const outsidePointerDown = useRef(false);
  const closing = useRef(false);
  const restoreTarget = useRef<HTMLElement | null>(null);
  const mounted = useRef(true);
  const cancelledActive = useRef(false);
  const uploadOnly = tasks.every((task) => task.queueKind === "upload");
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<TransferPortError | null>(null);

  const { active, terminal } = partitionByActivity(tasks);
  const mode = terminal.length === 0 ? "cancel" : active.length === 0 ? "remove" : "mixed";
  const canDeleteFiles =
    mode === "remove" && terminal.every((task) => task.state === "completed" && task.canDeleteLocalFile);

  useEffect(() => {
    mounted.current = true;
    const node = dialog.current;
    restoreTarget.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    openNativeDialogAnimated(node, closeButton.current);
    return () => {
      mounted.current = false;
      node?.close?.();
      if (restoreTarget.current?.isConnected) restoreTarget.current.focus({ preventScroll: true });
    };
  }, []);
  const fail = (raw: unknown) => {
    if (!mounted.current) return;
    setBusy(false);
    const parsed = parseTransferPortError(raw);
    if (parsed.code === "session_changed") {
      onSessionChanged(parsed, sessionId);
      onClose();
      return;
    }
    setError(parsed);
  };

  const reportRemove = (result: { snapshot: TransferSnapshot; missingLocalFileNames: string[]; failedFileDeletes: { name: string }[] }) => {
    onSnapshot(result.snapshot);
    const messages: string[] = [];
    if (result.missingLocalFileNames.length > 0) {
      messages.push(zhCN.transfers.missingFiles(result.missingLocalFileNames.join("、")));
    }
    for (const failure of result.failedFileDeletes) {
      messages.push(zhCN.transfers.deleteFileFailed(failure.name));
    }
    if (messages.length) onNotice("error", messages.join(" "));
  };

  const handleConfirm = () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    const cancelActive = () =>
      transferPort.controlTask({
        transferIds: active.map((task) => task.transferId),
        action: "cancel",
        expectedSessionId: sessionId,
      }).then((result) => {
        if (!mounted.current) return null;
        cancelledActive.current = true;
        onSnapshot(result.snapshot);
        if (result.skippedCount > 0) onNotice("info", zhCN.transfers.skippedCount(result.skippedCount));
        return result;
      });
    const removeTerminal = () =>
      transferPort.removeRecords({
        transferIds: terminal.map((task) => task.transferId),
        deleteLocalFiles: canDeleteFiles && deleteFiles,
        expectedSessionId: sessionId,
      }).then((result) => {
        if (!mounted.current) return;
        reportRemove(result);
        onClose();
      });
    if (mode === "cancel") {
      void cancelActive().then((result) => {
        if (result && mounted.current) onClose();
      }, fail);
      return;
    }
    if (mode === "remove") {
      void removeTerminal().catch(fail);
      return;
    }
    const pending = cancelledActive.current ? Promise.resolve(null) : cancelActive();
    void pending.then(() => {
      if (!mounted.current) return;
      return removeTerminal();
    }).catch(fail);
  };

  const requestClose = () => {
    if (busy || closing.current) return;
    closing.current = true;
    closeNativeDialogAnimated(dialog.current, restoreTarget.current, onClose);
  };
  const single = tasks.length === 1 ? tasks[0] : null;
  const title = mode === "cancel"
    ? zhCN.transfers.cancelDialog.title
    : mode === "remove"
      ? zhCN.transfers.removeDialog.title
      : zhCN.transfers.removeDialog.mixedTitle;
  const desc = mode === "cancel"
    ? single
      ? zhCN.transfers.cancelDialog.descOne(single.name)
      : zhCN.transfers.cancelDialog.descMany(tasks.length)
    : mode === "remove"
      ? zhCN.transfers.removeDialog.desc
      : zhCN.transfers.removeDialog.mixedDesc(active.length, terminal.length);
  const confirmLabel = mode === "cancel"
    ? single ? zhCN.transfers.cancelDialog.confirmOne : zhCN.transfers.cancelDialog.confirmMany
    : canDeleteFiles && deleteFiles
      ? zhCN.transfers.removeDialog.removeAndFiles
      : zhCN.transfers.removeDialog.removeOnly;
  const closeLabel = mode === "cancel" ? zhCN.transfers.cancelDialog.close : zhCN.transfers.removeDialog.close;

  if (uploadOnly) {
    return (
      <Dialog open closeDisabled={busy} labelledBy="upload-remove-title"
        className="mp-upload-remove" originElement={originElement} onClose={onClose} dismissOnMask>
        <header className="mp-dialog-header">
          <h2 id="upload-remove-title">{zhCN.uploads.removeTitle}</h2>
          <button type="button" className="mp-detail-close" aria-label={zhCN.uploads.close}
            disabled={busy} data-dialog-cancel><Icon name="x" size={16} /></button>
        </header>
        {active.length > 0 ? <p>{zhCN.uploads.removeDescription}</p> : null}
        <p>{zhCN.uploads.removeSafety}</p>
        {error ? <InlineNotice tone="error" message={resolveMessage(error.messageKey)} /> : null}
        <footer className="mp-dialog-footer">
          <Button variant="secondary" disabled={busy} data-dialog-cancel>{zhCN.uploads.keep}</Button>
          <Button variant="secondary" className="mp-btn--danger-tint" disabled={busy} onClick={handleConfirm}>
            {zhCN.uploads.remove}
          </Button>
        </footer>
      </Dialog>
    );
  }

  return createPortal(
    <dialog ref={dialog} className="mp-dialog mp-glass mp-delete-dialog" data-dialog="transfer-delete"
      data-mode={mode}
      aria-labelledby="transfer-delete-title"
      onCancel={(event) => { event.preventDefault(); requestClose(); }}
      onKeyDown={(event) => { if (event.key === "Escape") { event.preventDefault(); requestClose(); } }}
      onPointerDown={(event) => {
        const rect = content.current?.getBoundingClientRect();
        outsidePointerDown.current = event.button === 0 && Boolean(rect) &&
          (event.clientX < rect!.left || event.clientX > rect!.right || event.clientY < rect!.top || event.clientY > rect!.bottom);
      }}
      onPointerUp={(event) => {
        const rect = content.current?.getBoundingClientRect();
        const outside = event.button === 0 && Boolean(rect) &&
          (event.clientX < rect!.left || event.clientX > rect!.right || event.clientY < rect!.top || event.clientY > rect!.bottom);
        if (outsidePointerDown.current && outside) requestClose();
        outsidePointerDown.current = false;
      }}
      onPointerCancel={() => { outsidePointerDown.current = false; }}>
      <div ref={content} className="mp-dialog-surface mp-delete-content">
        <header className="mp-dialog-header">
          <h2 id="transfer-delete-title">{title}</h2>
          <button ref={closeButton} type="button" aria-label={closeLabel} className="mp-detail-close"
            disabled={busy} onClick={requestClose}>×</button>
        </header>
        <div className="mp-dialog-body mp-delete-body">
          <p className="mp-delete-desc">{desc}</p>
          <ul className="mp-delete-items">
            {tasks.map((task) => (
              <li key={task.transferId} className="mp-delete-item">
                <span className={`mp-task-tile mp-tile-${task.category}`} aria-hidden="true">
                  <Icon name={task.category} size={16} />
                </span>
                <span className="mp-delete-item-name" title={task.name}>{task.name}</span>
                <span className="mp-delete-item-state">{zhCN.transfers.state[task.state]}</span>
              </li>
            ))}
          </ul>
          {mode !== "cancel" ? (
            <>
              <div className="mp-delete-divider" aria-hidden="true" />
              <Checkbox
                checked={canDeleteFiles && deleteFiles}
                onChange={setDeleteFiles}
                disabled={!canDeleteFiles}
                label={zhCN.transfers.removeDialog.deleteFiles}
                hint={canDeleteFiles ? undefined : zhCN.transfers.removeDialog.deleteFilesDisabledHint}
              />
            </>
          ) : null}
          {error ? <InlineNotice tone="error" message={resolveMessage(error.messageKey)} /> : null}
        </div>
        <footer className="mp-dialog-footer">
          <Button variant="secondary" disabled={busy} onClick={requestClose}>
            {mode === "cancel" ? zhCN.transfers.cancelDialog.keep : zhCN.transfers.removeDialog.cancel}
          </Button>
          <Button variant="secondary" className="mp-btn--danger-tint" disabled={busy} onClick={handleConfirm}>
            {confirmLabel}
          </Button>
        </footer>
      </div>
    </dialog>, document.body,
  );
}

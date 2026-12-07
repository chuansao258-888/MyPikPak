import { useEffect, useRef, useState } from "react";
import { Button, Icon, InlineNotice } from "../../../components";
import { closeNativeDialogAnimated, openNativeDialogAnimated } from "../../../components/motion";
import type { DriveEntry } from "../../../domain/drive";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { formatBytes } from "../state/format";
import { parseTransferPortError, transferFailureMessageKey } from "../state/reducer";
import type {
  DestinationDescriptor,
  EnqueueResult,
  PartialFailure,
  TransferPort,
  TransferPortError,
} from "../state/types";

export interface DownloadConfirmDialogProps {
  entries: DriveEntry[];
  /** Identity of the open request; a reopen during the exit must interrupt it even when entries are unchanged. */
  openRequest?: unknown;
  sessionId: string;
  transferPort: TransferPort;
  onClose: () => void;
  onEnqueued: (result: EnqueueResult) => void;
  onSessionChanged: (error: TransferPortError, expectedSessionId: string) => void;
}

export function DownloadConfirmDialog({
  entries,
  openRequest,
  sessionId,
  transferPort,
  onClose,
  onEnqueued,
  onSessionChanged,
}: DownloadConfirmDialogProps) {
  const mounted = useRef(true);
  const dialog = useRef<HTMLDialogElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const restoreTarget = useRef<HTMLElement | null>(null);
  const outsidePointerDown = useRef(false);
  const closing = useRef(false);
  const requestId = useRef<string | null>(null);
  const [destination, setDestination] = useState<DestinationDescriptor | null>(null);
  const [preparing, setPreparing] = useState(true);
  const [picking, setPicking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [destError, setDestError] = useState<TransferPortError | null>(null);
  const [enqueueError, setEnqueueError] = useState<TransferPortError | null>(null);
  const [failures, setFailures] = useState<PartialFailure[] | null>(null);

  const openDependency = openRequest ?? entries;
  useEffect(() => {
    const node = dialog.current;
    restoreTarget.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    closing.current = false;
    openNativeDialogAnimated(node, closeButton.current);
  }, [openDependency]);

  useEffect(() => {
    const node = dialog.current;
    return () => {
      node?.close?.();
      if (restoreTarget.current?.isConnected) restoreTarget.current.focus({ preventScroll: true });
    };
  }, []);

  const requestClose = () => {
    if (busy || closing.current) return;
    closing.current = true;
    closeNativeDialogAnimated(dialog.current, restoreTarget.current, onClose);
  };

  useEffect(() => {
    mounted.current = true;
    let disposed = false;
    void transferPort.prepareDestination({ expectedSessionId: sessionId }).then(
      (result) => {
        if (disposed) return;
        setDestination(result);
        setPreparing(false);
      },
      (error) => {
        if (disposed) return;
        const parsed = parseTransferPortError(error);
        setPreparing(false);
        if (parsed.code === "session_changed") {
          onSessionChanged(parsed, sessionId);
          return;
        }
        setDestError(parsed);
      },
    );
    return () => {
      disposed = true;
      mounted.current = false;
    };
  }, []);

  const handleChangeDestination = () => {
    if (picking || busy) return;
    setPicking(true);
    setDestError(null);
    void transferPort.pickDestination({ expectedSessionId: sessionId }).then(
      (result) => {
        if (!mounted.current) return;
        setPicking(false);
        if (!result.cancelled) {
          setDestination(result.destination);
          requestId.current = null;
        }
      },
      (error) => {
        if (!mounted.current) return;
        setPicking(false);
        const parsed = parseTransferPortError(error);
        if (parsed.code === "session_changed") {
          onSessionChanged(parsed, sessionId);
          return;
        }
        setDestError(parsed);
      },
    );
  };

  const handleConfirm = () => {
    if (!destination || busy || picking) return;
    requestId.current ??= crypto.randomUUID();
    setBusy(true);
    setEnqueueError(null);
    setFailures(null);
    void transferPort.enqueueDownload({
      entryIds: entries.map((entry) => entry.id),
      destinationGrant: destination.destinationGrant,
      expectedSessionId: sessionId,
      requestId: requestId.current,
    }).then(
      (result) => {
        if (!mounted.current) return;
        setBusy(false);
        if (result.acceptedTransferIds.length > 0) {
          closing.current = true;
          closeNativeDialogAnimated(dialog.current, restoreTarget.current, () => onEnqueued(result));
          return;
        }
        setFailures(result.partialFailures);
      },
      (error) => {
        if (!mounted.current) return;
        setBusy(false);
        const parsed = parseTransferPortError(error);
        if (parsed.code === "session_changed") {
          onSessionChanged(parsed, sessionId);
          return;
        }
        setEnqueueError(parsed);
      },
    );
  };

  const first = entries[0];
  const summary = entries.length === 1
    ? first?.name ?? ""
    : zhCN.transfers.downloadDialog.summaryMany(first?.name ?? "", entries.length);
  const summaryMeta = entries.length === 1 && first
    ? first.kind === "folder" ? zhCN.folderKindLabel : formatBytes(first.sizeBytes)
    : zhCN.files.itemCountText(entries.length);
  const labels = zhCN.transfers.downloadDialog;

  return (
    <dialog ref={dialog} className="mp-dialog mp-glass mp-download-dialog" aria-labelledby="download-confirm-title"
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
      }} onPointerCancel={() => { outsidePointerDown.current = false; }}>
      <div ref={content} className="mp-dialog-surface">
        <header className="mp-dialog-header mp-dialog-header--slots">
          <h2 id="download-confirm-title">{labels.title}</h2>
          <button ref={closeButton} type="button" aria-label="关闭" className="mp-detail-close" onClick={requestClose}>×</button>
        </header>
        <div className="mp-dialog-body">
          <div className="mp-download-summary">
            <span className={`mp-download-thumb mp-cat-${first?.category ?? "other"}`} aria-hidden="true">
              <Icon name={first?.category ?? "other"} size={40} />
            </span>
            <span className="mp-download-summary-text">
              <span className="mp-download-name" title={summary}>{summary}</span>
              <span className="mp-download-meta">{summaryMeta}</span>
            </span>
          </div>
          <div className="mp-download-form">
            <span className="mp-download-caption">{labels.destinationCaption}</span>
            <div className="mp-download-field">
              <span className="mp-download-dest" role="status">
                {picking ? labels.picking : destination ? destination.destinationLabel : preparing ? labels.preparing : "—"}
              </span>
              <button type="button" className="mp-download-change" disabled={preparing || picking || busy}
                onClick={handleChangeDestination}>{labels.change}</button>
            </div>
            {destError ? (
              <InlineNotice tone="error" message={resolveMessage(destError.messageKey)}
                action={<Button variant="secondary" size="sm" disabled={picking} onClick={handleChangeDestination}>{labels.pickDirectory}</Button>} />
            ) : null}
            {enqueueError ? (
              <InlineNotice tone="error" message={resolveMessage(enqueueError.messageKey)} />
            ) : null}
            {failures ? (
              <InlineNotice tone="error" message={
                failures.length === 0
                  ? labels.emptyFolderReason
                  : `${labels.zeroAccepted}${failures.map((failure) => `${failure.name}（${resolveMessage(transferFailureMessageKey(failure.code))}）`).join("、")}`
              } />
            ) : null}
          </div>
        </div>
        <footer className="mp-dialog-footer">
          <Button variant="secondary" disabled={busy} onClick={requestClose}>{labels.cancel}</Button>
          <Button variant="primary" disabled={!destination || busy || picking} onClick={handleConfirm}>
            {busy ? labels.enqueueing : labels.confirm}
          </Button>
        </footer>
      </div>
    </dialog>
  );
}

import { useEffect, useRef, useState } from "react";
import { ActionButton, Button, Dialog, Icon, InlineNotice } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import type { DriveEntry } from "../../../domain/drive";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { parseTransferPortError } from "../state/reducer";
import { formatBytes } from "../state/format";
import type {
  DestinationDescriptor,
  TransferPort,
  TransferPortError,
} from "../state/types";

export interface DownloadConfirmDialogProps {
  entries: DriveEntry[];
  /** Identity of the open request; kept for callers that reopen the dialog with unchanged entries. */
  openRequest?: unknown;
  sessionId: string;
  transferPort: TransferPort;
  onClose: () => void;
  onStartDownload?: (entries: DriveEntry[], destination: DestinationDescriptor, onEnqueued?: () => void) => void;
  onEnqueued?: () => void;
  onSessionChanged: (error: TransferPortError, expectedSessionId: string) => void;
}

export function DownloadConfirmDialog({
  entries,
  sessionId,
  transferPort,
  onClose,
  onStartDownload,
  onEnqueued,
  onSessionChanged,
}: DownloadConfirmDialogProps) {
  const mounted = useRef(true);
  const closing = useRef(false);
  const [destination, setDestination] = useState<DestinationDescriptor | null>(null);
  const [preparing, setPreparing] = useState(true);
  const [picking, setPicking] = useState(false);
  const [destError, setDestError] = useState<TransferPortError | null>(null);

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
    if (picking) return;
    setPicking(true);
    setDestError(null);
    void transferPort.pickDestination({ expectedSessionId: sessionId }).then(
      (result) => {
        if (!mounted.current) return;
        setPicking(false);
        if (!result.cancelled) {
          setDestination(result.destination);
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
    if (!destination || picking || closing.current) return;
    closing.current = true;
    onStartDownload?.(entries, destination, onEnqueued);
    onClose();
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
    <Dialog
      open
      labelledBy="download-confirm-title"
      closeLabel={zhCN.common.close}
      className="mp-download-dialog"
      surfaceClassName=""
      title={<h2 id="download-confirm-title">{labels.title}</h2>}
      body={(
        <>
          <div className="mp-download-summary">
            <span className={`mp-download-thumb mp-cat-${first?.category ?? "other"}`} aria-hidden="true">
              <Icon name={first?.category ?? "other"} size={40} />
            </span>
            <span className="mp-download-summary-text">
              <Truncate className="mp-download-name" text={summary} />
              <span className="mp-download-meta">{summaryMeta}</span>
            </span>
          </div>
          <div className="mp-download-form">
            <span className="mp-download-caption">{labels.destinationCaption}</span>
            <div className="mp-download-field">
              <span className="mp-download-dest" role="status">
                {picking ? labels.picking : destination ? destination.destinationLabel : preparing ? labels.preparing : "—"}
              </span>
              <ActionButton intent="link" className="mp-download-change" disabled={preparing || picking}
                onClick={handleChangeDestination}>{labels.change}</ActionButton>
            </div>
            {destError ? (
              <InlineNotice tone="error" message={resolveMessage(destError.messageKey)}
                action={<Button variant="secondary" size="sm" pending={picking} onClick={handleChangeDestination}>{labels.pickDirectory}</Button>} />
            ) : null}
          </div>
        </>
      )}
      footer={(
        <>
          <Button variant="secondary" data-dialog-cancel>{labels.cancel}</Button>
          <Button data-dialog-confirm variant="primary" disabled={!destination || picking} onClick={handleConfirm}>
            {labels.confirm}
          </Button>
        </>
      )}
      onClose={onClose}
    />
  );
}

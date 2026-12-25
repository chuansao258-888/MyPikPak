import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Dialog } from "../../../components";
import type { PickerFolder } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { newRequestId } from "../../../domain/id";
import { portErrorCode } from "../../../domain/portError";
import type { CloudAdmissionItem, CloudTarget } from "../../../domain/cloud";
import type { ClipboardMagnetHit } from "../../../domain/clipboard";
import { clipPopupCreateKind } from "../../../domain/clipboard";
import { useLinkPreview } from "../hooks/useLinkPreview";
import type { ClipboardCreatePort } from "../state/types";
import { ClipboardTargetPicker } from "./ClipboardTargetPicker";
import { ClipboardTargetRow } from "./ClipboardTargetRow";
import { ClipboardLinkCard, type ClipboardCardPhase } from "./ClipboardLinkCard";

const labels = zhCN.clipboard;

/** CLIP-3b / R-CLD3: the create surface this dialog needs, a `CloudPort` slice. */
export type MagnetCreatePort = ClipboardCreatePort;

export interface ClipboardMagnetDialogProps {
  hit: ClipboardMagnetHit;
  sessionId: string;
  port: MagnetCreatePort;
  target: CloudTarget;
  onTargetChange: (target: CloudTarget) => void;
  /** CLIP-3c: offers the folder picker when the drive listing is available. */
  listFolders?: (input: {
    parentId: string | null;
    cursor?: string | null;
    expectedSessionId: string;
  }) => Promise<{ items: PickerFolder[]; nextCursor: string | null }>;
  /** CLIP-3c: 「高级添加」hands the grant to CloudCreateDialog instead. */
  onOpenAdvanced: () => void;
  /** CLIP-3c: 「查看云下载」. */
  /** LC-59: gets the task that was just added; without an id its state is not known. */
  onOpenTasks: (taskIds: (string | null)[]) => void;
  onClose: () => void;
  originElement?: HTMLElement | null;
}

/**
 * LNK-3/LNK-5: the in-page magnet preview card. It uses the same upper card
 * as the popup (cover, title, subtitle) and transitions in place to the result
 * state after 云下载; blocked and failed stay in the card with the reason.
 */
export function ClipboardMagnetDialog({
  hit, sessionId, port, target, onTargetChange, listFolders, onOpenAdvanced, onOpenTasks, onClose, originElement,
}: ClipboardMagnetDialogProps) {
  const [phase, setPhase] = useState<ClipboardCardPhase>("confirm");
  const [admission, setAdmission] = useState<CloudAdmissionItem | null>(null);
  const [failed, setFailed] = useState(false);
  const [errorCode, setErrorCode] = useState<string | null>(null);
  const [choosingTarget, setChoosingTarget] = useState(false);
  const { preview, resourceStatus } = useLinkPreview({
    grantId: hit.grantId,
    sessionId,
    port,
    submitted: phase !== "confirm",
  });
  const blocked = resourceStatus === "limited" || resourceStatus === "error";
  const submitting = phase === "submitting";
  const added = phase === "result" && !failed;
  const requestId = useRef<string | null>(null);
  const operationId = useRef<string | null>(null);
  const mounted = useRef(true);
  mounted.current = true;

  useEffect(() => {
    requestId.current = null;
    operationId.current = null;
    setPhase("confirm");
    setAdmission(null);
    setFailed(false);
    setErrorCode(null);
  }, [hit.grantId]);

  useEffect(() => () => { mounted.current = false; }, []);

  const addNow = useCallback(async () => {
    if (submitting) return;
    // The operation id is minted once so a double click replays the same
    // submission rather than creating a second task; a failed attempt clears
    // it so 重试 is a new request.
    requestId.current ??= newRequestId();
    operationId.current ??= newRequestId();
    setPhase("submitting");
    setFailed(false);
    setErrorCode(null);
    try {
      const items = await port.createTasks({
        expectedSessionId: sessionId,
        requestId: requestId.current,
        targetFolderId: target.id,
        lines: [{
          index: 0, kind: clipPopupCreateKind(hit.kind), grantId: hit.grantId, operationId: operationId.current,
        }],
      });
      if (!mounted.current) return;
      const item = items[0] ?? null;
      const didFail = item === null || item.outcome === "failed";
      setAdmission(item);
      setFailed(didFail);
      setErrorCode(item?.errorCode ?? null);
      setPhase("result");
      if (didFail) {
        requestId.current = null;
        operationId.current = null;
      }
    } catch (error) {
      if (!mounted.current) return;
      setFailed(true);
      setErrorCode(portErrorCode(error));
      setPhase("result");
      requestId.current = null;
      operationId.current = null;
    }
  }, [submitting, port, sessionId, target.id, hit.grantId, hit.kind]);

  const reason = errorCode ? labels.popupFailureReasons[errorCode] ?? null : null;
  const canChoose = Boolean(listFolders) && phase !== "submitting" && !added;

  return (
    <>
      <Dialog
        open
        labelledBy="mp-clipboard-magnet-title"
        className="mp-clipboard-dialog mp-clipboard-magnet-dialog"
        originElement={originElement ?? null}
        onClose={onClose}
      >
        <ClipboardLinkCard hit={hit} phase={phase} admission={admission} failed={failed}
          preview={preview} resourceStatus={resourceStatus} target={target}
          onClose={submitting ? undefined : onClose} closeLabel={zhCN.common.close}
          failureReason={reason} titleId="mp-clipboard-magnet-title" />

        <div className="mp-clipboard-dialog-actions mp-clipboard-card-actions">
          {added ? (
            <>
              <Button data-dialog-confirm variant="primary" className="mp-clipboard-view-tasks"
                onClick={() => onOpenTasks([admission?.taskId ?? null])}>
                {labels.viewCloudTasks}
              </Button>
              <Button variant="secondary" className="mp-clipboard-magnet-done" onClick={onClose}>
                {labels.done}
              </Button>
            </>
          ) : phase === "result" ? (
            <Button data-dialog-confirm variant="primary" className="mp-clipboard-magnet-retry" pending={submitting}
              onClick={() => { void addNow(); }}>
              {labels.popupRetry}
            </Button>
          ) : submitting ? (
            <>
              <Button data-dialog-confirm variant="primary" className="mp-clipboard-magnet-add" pending disabled>
                {labels.downloadAction}
              </Button>
              <Button variant="ghost" className="mp-clipboard-magnet-cancel" onClick={onClose}>
                {labels.popupCancel}
              </Button>
            </>
          ) : (
            <Button data-dialog-confirm variant="primary" className="mp-clipboard-magnet-add" pending={submitting}
              disabled={blocked} onClick={() => { void addNow(); }}>
              {labels.downloadAction}
            </Button>
          )}
        </div>

        {!added ? (
          <ClipboardTargetRow target={target} variant="plain" canChoose={canChoose}
            onChoose={() => setChoosingTarget(true)}
            extra={hit.kind === "magnet" && phase === "confirm" ? (
              <Button variant="secondary" size="sm" className="mp-clipboard-magnet-advanced"
                disabled={blocked} onClick={onOpenAdvanced}>
                {labels.advancedAdd}
              </Button>
            ) : undefined} />
        ) : null}
      </Dialog>
      {choosingTarget && listFolders ? (
        <ClipboardTargetPicker sessionId={sessionId} listFolders={listFolders}
          onClose={() => setChoosingTarget(false)} onConfirm={onTargetChange} />
      ) : null}
    </>
  );
}

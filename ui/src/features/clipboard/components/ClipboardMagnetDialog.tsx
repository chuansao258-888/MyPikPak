import { useState } from "react";
import { Button, Dialog } from "../../../components";
import type { PickerFolder } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { CloudAdmissionItem, CloudTarget } from "../../../domain/cloud";
import type { ClipboardMagnetHit } from "../../../domain/clipboard";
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
  /** LC-124 R1/R4: hands the link to `useRunningSaves` and closes in the same frame. */
  onSubmit: (target: CloudTarget) => void;
  /** LC-124 R3: restored state after a failed or unknown attempt. */
  initialOutcome?: {
    phase: ClipboardCardPhase;
    admission: CloudAdmissionItem | null;
    failed: boolean;
    errorCode: string | null;
  };
  /** LC-124 R8: reconcile an unknown submission without resubmitting. */
  onReconcile?: (operationId: string) => void;
  onClose: () => void;
  originElement?: HTMLElement | null;
}

/**
 * LNK-3 / LC-124 R4: the in-page magnet preview card. Keeps confirm, blocked,
 * failed and unknown states; submitting hands off to the app owner and closes
 * in the same frame without waiting or showing a success card.
 */
export function ClipboardMagnetDialog({
  hit,
  sessionId,
  port,
  target,
  onTargetChange,
  listFolders,
  onOpenAdvanced,
  onSubmit,
  initialOutcome,
  onReconcile,
  onClose,
  originElement,
}: ClipboardMagnetDialogProps) {
  const [choosingTarget, setChoosingTarget] = useState(false);
  const phase: ClipboardCardPhase = initialOutcome?.phase ?? "confirm";
  const admission = initialOutcome?.admission ?? null;
  const failed = initialOutcome?.failed ?? false;
  const errorCode = initialOutcome?.errorCode ?? null;
  const isUnknown = phase === "result" && admission?.outcome === "outcome_unknown";

  const { preview, resourceStatus } = useLinkPreview({
    grantId: hit.grantId,
    sessionId,
    port,
    submitted: phase !== "confirm",
  });
  const blocked = resourceStatus === "limited" || resourceStatus === "error";
  const reason = errorCode ? labels.popupFailureReasons[errorCode] ?? null : null;
  const canChoose = Boolean(listFolders) && !isUnknown;

  return (
    <>
      <Dialog
        open
        labelledBy="mp-clipboard-magnet-title"
        className="mp-clipboard-dialog mp-clipboard-magnet-dialog"
        originElement={originElement ?? null}
        onClose={onClose}
      >
        <ClipboardLinkCard
          hit={hit}
          phase={phase}
          admission={admission}
          failed={failed}
          preview={preview}
          resourceStatus={resourceStatus}
          target={target}
          onClose={onClose}
          closeLabel={zhCN.common.close}
          failureReason={reason}
          titleId="mp-clipboard-magnet-title"
        />

        <div className="mp-clipboard-dialog-actions mp-clipboard-card-actions">
          {isUnknown ? (
            <>
              {onReconcile && admission ? (
                <Button
                  data-dialog-confirm
                  variant="primary"
                  className="mp-clipboard-magnet-reconcile"
                  onClick={() => onReconcile(admission.operationId)}
                >
                  {zhCN.cloud.reconcile}
                </Button>
              ) : null}
              <Button variant="secondary" className="mp-clipboard-magnet-close" onClick={onClose}>
                {zhCN.common.close}
              </Button>
            </>
          ) : phase === "result" ? (
            <Button
              data-dialog-confirm
              variant="primary"
              className="mp-clipboard-magnet-retry"
              onClick={() => onSubmit(target)}
            >
              {labels.popupRetry}
            </Button>
          ) : (
            <Button
              data-dialog-confirm
              variant="primary"
              className="mp-clipboard-magnet-add"
              disabled={blocked}
              onClick={() => onSubmit(target)}
            >
              {labels.downloadAction}
            </Button>
          )}
        </div>

        <ClipboardTargetRow
          target={target}
          variant="plain"
          canChoose={canChoose}
          onChoose={() => setChoosingTarget(true)}
          extra={hit.kind === "magnet" && phase === "confirm" ? (
            <Button
              variant="secondary"
              size="sm"
              className="mp-clipboard-magnet-advanced"
              disabled={blocked}
              onClick={onOpenAdvanced}
            >
              {labels.advancedAdd}
            </Button>
          ) : undefined}
        />
      </Dialog>
      {choosingTarget && listFolders ? (
        <ClipboardTargetPicker
          sessionId={sessionId}
          listFolders={listFolders}
          onClose={() => setChoosingTarget(false)}
          onConfirm={onTargetChange}
        />
      ) : null}
    </>
  );
}

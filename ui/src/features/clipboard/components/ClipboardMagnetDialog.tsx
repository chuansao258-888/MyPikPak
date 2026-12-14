import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Dialog, FolderPickerDialog, Icon } from "../../../components";
import { formatByteSize } from "../../../domain/format";
import { newRequestId } from "../../../domain/id";
import type { CloudAdmissionItem, CloudTarget } from "../../../domain/cloud";
import type { ClipboardMagnetHit } from "../../../domain/clipboard";
import { zhCN } from "../../../locales/zh-CN";
import type { PickerFolder } from "../../../components";

const labels = zhCN.clipboard;
const cloudLabels = zhCN.cloud;

/** CLIP-3b: the create surface this dialog needs, structurally a `CloudPort`. */
export interface MagnetCreatePort {
  createTasks(input: {
    expectedSessionId: string;
    requestId: string;
    targetFolderId: string | null;
    lines: { index: number; kind: "magnet"; grantId: string; operationId: string }[];
  }): Promise<CloudAdmissionItem[]>;
}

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
  onOpenTasks: () => void;
  onClose: () => void;
  originElement?: HTMLElement | null;
}

type Phase = "confirm" | "submitting" | "result";

/** Stable short form of the 40-char fingerprint, for the badge only. */
export function shortFingerprint(fingerprint: string): string {
  return fingerprint.slice(0, 8);
}

/**
 * CLIP-3c: the clipboard magnet modal. It opens on the 16:10 ambient preview
 * card, and after「立即添加云下载」it transitions in place to the official
 * SpeedSave result card (blurred ambient behind the returned thumbnail) rather
 * than closing and throwing the user back at the page.
 */
export function ClipboardMagnetDialog({
  hit, sessionId, port, target, onTargetChange, listFolders, onOpenAdvanced, onOpenTasks, onClose, originElement,
}: ClipboardMagnetDialogProps) {
  const [phase, setPhase] = useState<Phase>("confirm");
  const [admission, setAdmission] = useState<CloudAdmissionItem | null>(null);
  const [failed, setFailed] = useState(false);
  const [choosingTarget, setChoosingTarget] = useState(false);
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
  }, [hit.grantId]);

  useEffect(() => () => { mounted.current = false; }, []);

  const addNow = useCallback(async () => {
    if (phase !== "confirm") return;
    // The operation id is minted once so a double click replays the same
    // submission rather than creating a second task.
    requestId.current ??= newRequestId();
    operationId.current ??= newRequestId();
    setPhase("submitting");
    try {
      const items = await port.createTasks({
        expectedSessionId: sessionId,
        requestId: requestId.current,
        targetFolderId: target.id,
        lines: [{
          index: 0, kind: "magnet", grantId: hit.grantId, operationId: operationId.current,
        }],
      });
      if (!mounted.current) return;
      const item = items[0] ?? null;
      setAdmission(item);
      setFailed(item === null || item.outcome === "failed");
      setPhase("result");
    } catch {
      if (!mounted.current) return;
      setFailed(true);
      setPhase("result");
    }
  }, [phase, port, sessionId, target.id, hit.grantId]);

  const thumbnail = admission?.thumbnailPreviewUrl ?? null;
  const resultName = admission?.fileName ?? hit.displayName;
  const resultSize = admission?.fileSize ?? null;
  const badge = failed
    ? labels.failedBadge
    : admission?.outcome === "confirmed"
      ? labels.addedBadge
      : labels.unknownBadge;
  const linkType = labels.linkType(hit.kind);

  return (
    <>
    <Dialog
      open
      labelledBy="mp-clipboard-magnet-title"
      className="mp-clipboard-dialog mp-clipboard-magnet-dialog"
      originElement={originElement ?? null}
      onClose={onClose}
    >
      <header className="mp-clipboard-dialog-head">
        <strong id="mp-clipboard-magnet-title">
          {hit.kind === "magnet" ? labels.magnetTitle : labels.detectedLinkTitle(linkType)}
        </strong>
        <span className="mp-clipboard-dialog-badge" data-tone={hit.kind}>{linkType}</span>
      </header>

      <div className="mp-clipboard-preview" data-phase={phase} data-thumbnail={thumbnail ? "true" : "false"}>
        {thumbnail ? (
          <img className="mp-clipboard-preview-ambient" src={thumbnail} alt="" aria-hidden="true" />
        ) : null}
        {thumbnail && phase !== "confirm" ? (
          <img className="mp-clipboard-preview-image" src={thumbnail} alt="" />
        ) : (
          <span className="mp-clipboard-preview-glyph" aria-hidden="true">
            <Icon name="download" size={40} />
          </span>
        )}
        <div className="mp-clipboard-preview-veil">
          {phase === "confirm" ? (
            <>
              <span className="mp-clipboard-preview-name" title={hit.displayName}>{hit.displayName}</span>
              {hit.kind === "magnet" ? (
                <span className="mp-clipboard-preview-meta">
                  {labels.fingerprint}
                  <code>{shortFingerprint(hit.fingerprint)}</code>
                </span>
              ) : null}
            </>
          ) : (
            <>
              <span className="mp-clipboard-preview-icon" aria-hidden="true">
                <Icon name="doc" size={16} />
              </span>
              <span className="mp-clipboard-preview-name" title={resultName}>{resultName}</span>
              <span className="mp-clipboard-preview-meta">
                {resultSize
                  ? formatByteSize(resultSize, "file", labels.unknownSize)
                  : labels.unknownSize}
              </span>
              <span className="mp-clipboard-preview-status" data-failed={failed ? "true" : "false"}>
                {badge}
              </span>
            </>
          )}
        </div>
        {phase === "submitting" ? (
          <span className="mp-clipboard-preview-busy">{labels.submitting}</span>
        ) : null}
      </div>

      {phase === "confirm" ? (
        <div className="mp-clipboard-target">
          <span className="mp-clipboard-target-label">{labels.targetFolder}</span>
          <span className="mp-clipboard-target-name" title={target.name}>{target.name}</span>
          {listFolders ? (
            <Button variant="ghost" size="sm" className="mp-clipboard-target-pick"
              onClick={() => setChoosingTarget(true)}>
              {labels.chooseFolder}
            </Button>
          ) : null}
        </div>
      ) : null}

      <div className="mp-clipboard-dialog-actions">
        {phase === "confirm" ? (
          <>
            {hit.kind === "magnet" ? (
              <>
                <Button variant="primary" className="mp-clipboard-magnet-add" onClick={() => { void addNow(); }}>
                  {labels.addNow}
                </Button>
                <Button variant="secondary" onClick={onOpenAdvanced}>{labels.advancedAdd}</Button>
              </>
            ) : (
              <Button variant="primary" onClick={onOpenAdvanced}>{labels.add}</Button>
            )}
            <Button variant="ghost" className="mp-clipboard-magnet-ignore" onClick={onClose}>
              {labels.ignore}
            </Button>
          </>
        ) : (
          <>
            <Button variant="primary" className="mp-clipboard-view-tasks" onClick={onOpenTasks}>
              {labels.viewCloudTasks}
            </Button>
            <Button variant="secondary" className="mp-clipboard-magnet-done" onClick={onClose}>
              {labels.done}
            </Button>
          </>
        )}
      </div>
    </Dialog>
      {choosingTarget && listFolders ? (
        <FolderPickerDialog open mode="copy" sourceIds={[]} sessionId={sessionId}
          labels={{
            title: labels.chooseFolder,
            rootLabel: cloudLabels.root,
            backLabel: zhCN.files.pickerBackLabel,
            currentLocationLabel: zhCN.files.pickerCurrentLocationLabel,
            loadingLabel: zhCN.files.pickerLoadingLabel,
            emptyLabel: zhCN.files.pickerEmptyLabel,
            retryLabel: zhCN.files.pickerRetryLabel,
            reloadLabel: zhCN.files.pickerReloadLabel,
            confirmLabel: cloudLabels.useTarget,
            cancelLabel: cloudLabels.cancel,
          }}
          listFolders={listFolders}
          originElement={null}
          onClose={() => setChoosingTarget(false)}
          onConfirm={(picked) => {
            setChoosingTarget(false);
            onTargetChange(picked);
          }} />
      ) : null}
    </>
  );
}

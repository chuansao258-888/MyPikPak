import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Dialog, FolderPickerDialog } from "../../../components";
import { newRequestId } from "../../../domain/id";
import { clipPopupCreateKind } from "../../../domain/clipboard";
import type { CloudAdmissionItem, CloudTarget } from "../../../domain/cloud";
import type { ClipboardMagnetHit } from "../../../domain/clipboard";
import { zhCN } from "../../../locales/zh-CN";
import type { PickerFolder } from "../../../components";
import { ClipboardLinkCard, type ClipboardCardPhase } from "./ClipboardLinkCard";
import { useLinkPreview, type LinkPreviewPort } from "../hooks/useLinkPreview";

const labels = zhCN.clipboard;
const cloudLabels = zhCN.cloud;

/**
 * CLIP-3b / R-CLD3: the create surface this dialog needs, a `CloudPort` slice.
 * CLD-PV-2 adds the optional preview call for single-link cards.
 */
export interface MagnetCreatePort extends LinkPreviewPort {
  createTasks(input: {
    expectedSessionId: string;
    requestId: string;
    targetFolderId: string | null;
    lines: { index: number; kind: "magnet" | "url"; grantId: string; operationId: string }[];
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

/**
 * CLIP-3c: the clipboard magnet modal. It opens on the 16:10 ambient preview
 * card, and after「立即添加」it transitions in place to the official SpeedSave
 * result card (blurred ambient behind the returned thumbnail) rather than
 * closing and throwing the user back at the page. R-CLD3: every link kind has
 * 立即添加; magnet→"magnet", the rest→"url".
 */
export function ClipboardMagnetDialog({
  hit, sessionId, port, target, onTargetChange, listFolders, onOpenAdvanced, onOpenTasks, onClose, originElement,
}: ClipboardMagnetDialogProps) {
  const [phase, setPhase] = useState<ClipboardCardPhase>("confirm");
  const [admission, setAdmission] = useState<CloudAdmissionItem | null>(null);
  const [failed, setFailed] = useState(false);
  const [choosingTarget, setChoosingTarget] = useState(false);
  const { preview, resourceStatus } = useLinkPreview({
    grantId: hit.grantId,
    sessionId,
    port,
    submitted: phase !== "confirm",
  });
  const blocked = resourceStatus === "limited" || resourceStatus === "error";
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
          index: 0, kind: clipPopupCreateKind(hit.kind), grantId: hit.grantId, operationId: operationId.current,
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
  }, [phase, port, sessionId, target.id, hit.grantId, hit.kind]);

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
        preview={preview} resourceStatus={resourceStatus} target={target} />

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
            <Button variant="primary" className="mp-clipboard-magnet-add" disabled={blocked}
              onClick={() => { void addNow(); }}>
              {labels.addNow}
            </Button>
            {hit.kind === "magnet" ? (
              <Button variant="secondary" disabled={blocked} onClick={onOpenAdvanced}>
                {labels.advancedAdd}
              </Button>
            ) : null}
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

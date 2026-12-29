import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Icon, IconButton, InlineNotice } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { useShortcut } from "../../../components/shortcuts";
import type { ClipPopupHandOverInput, ClipPopupPayload } from "../../../domain/clipboard";
import type { CloudTarget } from "../../../domain/cloud";
import { zhCN } from "../../../locales/zh-CN";
import type { PickerFolder } from "../../../components";
import type { ClipboardCreatePort } from "../state/types";
import { ClipboardLinkCard } from "./ClipboardLinkCard";
import { ClipboardShareCard, type ClipShareCardPort, type ClipShareSaveSubmit } from "./ClipboardShareCard";
import { ClipboardTargetPicker } from "./ClipboardTargetPicker";
import { ClipboardTargetRow } from "./ClipboardTargetRow";
import { useLinkPreview } from "../hooks/useLinkPreview";

const labels = zhCN.clipboard;

/**
 * CLD-POP-3 (user ruling via plan D): the popup does NOT submit on open yet.
 * Flip this single constant to `true` to auto-submit when a popup appears.
 */
export const AUTO_SUBMIT_ON_OPEN = false;

/** The create surface the popup needs, structurally a slice of `CloudPort`. */
export type ClipPopupCreatePort = ClipboardCreatePort;

export interface ClipPopupViewProps {
  payload: ClipPopupPayload;
  sessionId: string;
  port: ClipPopupCreatePort;
  /** LNK-4: the remembered cloud folder shared with the in-page card and create form. */
  target: CloudTarget;
  onTargetChange: (target: CloudTarget) => void;
  onClose: () => void;
  /** R-CLD2「在主窗口查看」: raise the workspace and prefill its create dialog. */
  onOpenMain?: () => void;
  /** LC-115: share-card port used when `payload.share` is present. */
  sharePort?: ClipShareCardPort;
  /** LC-115: popup 「查看文件夹」 raises the workspace and opens the saved folder. */
  onOpenFolder?: (folderId: string | null, folderName: string) => void;
  /** LC-124 R6: hands the save order to the workspace and closes ONLY when accepted. */
  onHandOver?: (input: ClipPopupHandOverInput) => Promise<void>;
  listFolders?: (input: {
    parentId: string | null;
    cursor?: string | null;
    expectedSessionId: string;
  }) => Promise<{ items: PickerFolder[]; nextCursor: string | null }>;
  autoSubmitOnOpen?: boolean;
}

/**
 * LNK-1/LNK-3 / LC-124 R6: the independent clipboard window. It hands its save
 * order to the workspace via `clip_popup_hand_over` and closes only after the
 * host confirms receipt; if refused, the window stays open with the reason.
 * Waiting, countdown and success phases are removed.
 */
export function ClipPopupView({
  payload,
  sessionId,
  port,
  target,
  onTargetChange,
  onClose,
  onOpenMain,
  sharePort,
  onOpenFolder,
  onHandOver,
  listFolders,
  autoSubmitOnOpen = AUTO_SUBMIT_ON_OPEN,
}: ClipPopupViewProps) {
  const [items, setItems] = useState(payload.items);
  const [handingOver, setHandingOver] = useState(false);
  const [handOverError, setHandOverError] = useState<string | null>(null);
  const [choosingTarget, setChoosingTarget] = useState(false);
  const mounted = useRef(true);
  const requestSeq = useRef(0);
  mounted.current = true;

  // CLD-PV-2 (R6): only a single-link popup previews; the summary never does.
  const singleGrantId = !payload.summary && items.length === 1 ? items[0]?.grantId ?? "" : "";
  const { preview, resourceStatus } = useLinkPreview({
    grantId: singleGrantId,
    sessionId,
    port: singleGrantId ? port : null,
    submitted: false,
  });
  const blocked = singleGrantId !== "" && (resourceStatus === "limited" || resourceStatus === "error");

  useEffect(() => () => { mounted.current = false; }, []);
  useEffect(() => { setItems(payload.items); }, [payload.items]);

  const dismiss = useCallback(() => {
    requestSeq.current += 1;
    onClose();
  }, [onClose]);

  useShortcut("clip-popup.dismiss", "Escape", (context) => {
    if (choosingTarget) return;
    context.event.preventDefault();
    dismiss();
  }, { scope: "window", preventDefault: false });

  const submitLinks = useCallback(async () => {
    if (handingOver || items.length === 0 || !onHandOver) return;
    const seq = ++requestSeq.current;
    setHandingOver(true);
    setHandOverError(null);
    try {
      await onHandOver({
        expectedSessionId: sessionId,
        targetFolderId: target.id,
        targetFolderName: target.name,
        grantIds: items.map((item) => item.grantId),
      });
      if (!mounted.current || seq !== requestSeq.current) return;
      onClose();
    } catch {
      if (!mounted.current || seq !== requestSeq.current) return;
      setHandOverError(labels.popupHandOverFailed);
      setHandingOver(false);
    }
  }, [handingOver, items, onClose, onHandOver, sessionId, target.id, target.name]);

  const submitShare = useCallback(async (input: ClipShareSaveSubmit) => {
    if (handingOver || !onHandOver) return;
    const seq = ++requestSeq.current;
    setHandingOver(true);
    setHandOverError(null);
    try {
      await onHandOver({
        expectedSessionId: sessionId,
        targetFolderId: input.stayInShared ? null : input.target.id,
        targetFolderName: input.target.name,
        passcode: input.passcode,
        stayInShared: input.stayInShared,
        title: input.title,
        itemCount: input.itemCount,
        sizeBytes: input.sizeBytes,
      });
      if (!mounted.current || seq !== requestSeq.current) return;
      onClose();
    } catch {
      if (!mounted.current || seq !== requestSeq.current) return;
      setHandOverError(labels.popupHandOverFailed);
      setHandingOver(false);
    }
  }, [handingOver, onClose, onHandOver, sessionId]);

  useEffect(() => {
    if (!autoSubmitOnOpen || payload.share) return;
    void submitLinks();
    // Runs once on open; `submitLinks` is stable for the initial payload.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const removeItem = (grantId: string) => {
    const next = items.filter((item) => item.grantId !== grantId);
    setItems(next);
    if (next.length === 0) dismiss();
  };

  const single = !payload.summary ? items[0] ?? null : null;
  const title = payload.summary
    ? labels.popupSummaryTitle(items.length)
    : labels.popupTitle;

  if (payload.share && sharePort) {
    return (
      <section className="mp-clip-popup mp-clip-popup--link" aria-label={labels.shareTitle}>
        <ClipboardShareCard
          key={payload.share.grantId}
          share={payload.share}
          sessionId={sessionId}
          port={sharePort}
          listFolders={listFolders}
          onClose={dismiss}
          onOpenFolder={(folderId, folderName) => {
            onOpenFolder?.(folderId, folderName);
            dismiss();
          }}
          onSave={(input) => { void submitShare(input); }}
          handOverError={handOverError}
          onViewFiles={dismiss}
          draggable
          pickerVariant="sheet"
        />
      </section>
    );
  }

  return (
    <section
      className={`mp-clip-popup${single ? " mp-clip-popup--link" : ""}`}
      aria-label={single ? labels.saveTitle : labels.popupTitle}
    >
      {single ? (
        <>
          <ClipboardLinkCard
            hit={single}
            phase={handOverError ? "result" : "confirm"}
            admission={null}
            failed={Boolean(handOverError)}
            preview={preview}
            resourceStatus={resourceStatus}
            target={target}
            onClose={dismiss}
            closeLabel={zhCN.common.close}
            failureReason={handOverError}
            draggable
          />

          <div className="mp-clipboard-dialog-actions mp-clipboard-card-actions">
            {handOverError ? (
              <Button
                variant="primary"
                className="mp-clip-popup-retry"
                pending={handingOver}
                disabled={handingOver}
                onClick={() => { void submitLinks(); }}
              >
                {labels.popupRetry}
              </Button>
            ) : (
              <Button
                variant="primary"
                className="mp-clip-popup-add"
                pending={handingOver}
                disabled={blocked || handingOver}
                onClick={() => { void submitLinks(); }}
              >
                {labels.downloadAction}
              </Button>
            )}
          </div>

          <ClipboardTargetRow
            target={target}
            variant="plain"
            canChoose={Boolean(listFolders) && !handingOver}
            onChoose={() => setChoosingTarget(true)}
          />
        </>
      ) : (
        <>
          <header className="mp-clip-popup-titlebar" data-tauri-drag-region>
            <Icon name="download" size={16} />
            <strong>{title}</strong>
          </header>

          <div className="mp-clip-popup-summary">
            <span className="mp-clip-popup-summary-hint">{labels.popupSummaryHint}</span>
            <ul>
              {items.map((item, index) => (
                <li key={item.grantId} title={item.displayName}>
                  <span className="mp-clip-popup-summary-index" aria-hidden="true">{index + 1}</span>
                  <span className="mp-clipboard-dialog-badge" data-tone={item.kind}>
                    {labels.linkType(item.kind)}
                  </span>
                  <Truncate text={item.displayName} className="mp-clip-popup-summary-name" />
                  <IconButton
                    size="sm"
                    tone="danger"
                    label={labels.popupRemove(item.displayName)}
                    onClick={() => removeItem(item.grantId)}
                  >
                    <Icon name="x" size={14} />
                  </IconButton>
                </li>
              ))}
            </ul>
          </div>

          <ClipboardTargetRow
            target={target}
            canChoose={Boolean(listFolders) && !handingOver}
            onChoose={() => setChoosingTarget(true)}
          />

          {handOverError ? <InlineNotice tone="error" message={handOverError} /> : null}

          <div className="mp-clipboard-dialog-actions">
            {handOverError ? (
              <>
                <Button
                  variant="primary"
                  className="mp-clip-popup-retry"
                  pending={handingOver}
                  disabled={handingOver}
                  onClick={() => { void submitLinks(); }}
                >
                  {labels.popupRetry}
                </Button>
                <Button variant="ghost" onClick={dismiss}>{labels.ignore}</Button>
              </>
            ) : (
              <>
                <Button
                  variant="primary"
                  className="mp-clip-popup-add-all"
                  pending={handingOver}
                  disabled={handingOver}
                  onClick={() => { void submitLinks(); }}
                >
                  {labels.popupAddAll}
                </Button>
                {onOpenMain ? (
                  <Button variant="secondary" onClick={() => { onOpenMain(); dismiss(); }}>
                    {labels.popupOpenMain}
                  </Button>
                ) : null}
                <Button variant="ghost" onClick={dismiss}>{labels.ignore}</Button>
              </>
            )}
          </div>
        </>
      )}

      {choosingTarget && listFolders ? (
        <ClipboardTargetPicker
          sessionId={sessionId}
          listFolders={listFolders}
          variant="sheet"
          onClose={() => setChoosingTarget(false)}
          onConfirm={onTargetChange}
        />
      ) : null}
    </section>
  );
}

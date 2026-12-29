import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Icon, IconButton, InlineNotice } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { useShortcut } from "../../../components/shortcuts";
import { newRequestId } from "../../../domain/id";
import { portErrorCode } from "../../../domain/portError";
import { clipPopupCreateKind } from "../../../domain/clipboard";
import type { ClipPopupPayload } from "../../../domain/clipboard";
import type { CloudAdmissionItem, CloudTarget } from "../../../domain/cloud";
import { zhCN } from "../../../locales/zh-CN";
import type { PickerFolder } from "../../../components";
import type { ClipboardCreatePort } from "../state/types";
import { ClipboardLinkCard, type ClipboardCardPhase } from "./ClipboardLinkCard";
import { ClipboardShareCard, type ClipShareCardPort } from "./ClipboardShareCard";
import { ClipboardTargetPicker } from "./ClipboardTargetPicker";
import { ClipboardTargetRow } from "./ClipboardTargetRow";
import { useAutoCloseCountdown } from "../hooks/useAutoCloseCountdown";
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
  listFolders?: (input: {
    parentId: string | null;
    cursor?: string | null;
    expectedSessionId: string;
  }) => Promise<{ items: PickerFolder[]; nextCursor: string | null }>;
  autoSubmitOnOpen?: boolean;
  /** Test seam: how long the success card stays up before the popup closes. */
  closeDelayMs?: number;
}

type Phase = "confirm" | "submitting" | "result";

/**
 * LNK-1/LNK-3: the independent clipboard window. A single link uses the
 * official landing card (cover with close button, title, 云下载, folder row);
 * the summary window for more than five links keeps its list layout.
 * L06: every branch has a way out, Escape always closes, and a stale
 * submission can never repaint the window.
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
  listFolders,
  autoSubmitOnOpen = AUTO_SUBMIT_ON_OPEN,
  closeDelayMs = 4_000,
}: ClipPopupViewProps) {
  const [phase, setPhase] = useState<Phase>("confirm");
  const [items, setItems] = useState(payload.items);
  const [admissions, setAdmissions] = useState<CloudAdmissionItem[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [errorCode, setErrorCode] = useState<string | null>(null);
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
    submitted: phase !== "confirm",
  });
  const blocked = singleGrantId !== "" && (resourceStatus === "limited" || resourceStatus === "error");

  useEffect(() => () => { mounted.current = false; }, []);
  useEffect(() => { setItems(payload.items); }, [payload.items]);

  const dismiss = useCallback(() => {
    requestSeq.current += 1;
    onClose();
  }, [onClose]);

  // L06: the window is frameless, always-on-top and taskbar-less, so Escape is
  // the only keyboard exit a user can always reach.
  useShortcut("clip-popup.dismiss", "Escape", (context) => {
    if (choosingTarget) return;
    context.event.preventDefault();
    dismiss();
  }, { scope: "window", preventDefault: false });

  const submit = useCallback(async () => {
    const seq = ++requestSeq.current;
    if (items.length === 0) {
      setFailed(true);
      setErrorCode(null);
      setPhase("result");
      return;
    }
    setPhase("submitting");
    setFailed(false);
    setErrorCode(null);
    try {
      const requestId = newRequestId();
      const result = await port.createTasks({
        expectedSessionId: sessionId,
        requestId,
        targetFolderId: target.id,
        lines: items.map((item, index) => ({
          index,
          kind: clipPopupCreateKind(item.kind),
          grantId: item.grantId,
          operationId: `${requestId}-${index}`,
        })),
      });
      if (!mounted.current || seq !== requestSeq.current) return;
      setAdmissions(result);
      setFailed(result.length === 0 || result.some((item) => item.outcome === "failed"));
      setErrorCode(result.find((item) => item.outcome === "failed")?.errorCode ?? null);
      setPhase("result");
    } catch (error) {
      if (!mounted.current || seq !== requestSeq.current) return;
      setFailed(true);
      setErrorCode(portErrorCode(error));
      setPhase("result");
    }
  }, [items, port, sessionId, target.id]);

  useEffect(() => {
    if (!autoSubmitOnOpen) return;
    void submit();
    // Runs once on open; `submit` is stable for the initial payload.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const succeeded = phase === "result" && !failed;
  const submitting = phase === "submitting";
  const shownCountdown = useAutoCloseCountdown(succeeded, closeDelayMs, dismiss);

  const removeItem = (grantId: string) => {
    const next = items.filter((item) => item.grantId !== grantId);
    setItems(next);
    if (next.length === 0) dismiss();
  };

  const single = !payload.summary ? items[0] ?? null : null;
  const admission = admissions?.[0] ?? null;
  const cardPhase: ClipboardCardPhase = phase;
  const reason = errorCode ? labels.popupFailureReasons[errorCode] ?? null : null;
  const title = payload.summary
    ? labels.popupSummaryTitle(items.length)
    : succeeded
      ? labels.popupAddedTitle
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
          onViewFiles={dismiss}
          draggable
          pickerVariant="sheet"
          autoClose
          closeDelayMs={closeDelayMs}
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
          <ClipboardLinkCard hit={single} phase={cardPhase} admission={admission} failed={failed}
            preview={preview} resourceStatus={resourceStatus} target={target}
            onClose={submitting ? undefined : dismiss} closeLabel={zhCN.common.close}
            failureReason={reason} draggable />

          <div className="mp-clipboard-dialog-actions mp-clipboard-card-actions">
            {phase === "confirm" ? (
              <Button variant="primary" className="mp-clip-popup-add" pending={submitting} disabled={blocked}
                onClick={() => { void submit(); }}>
                {labels.downloadAction}
              </Button>
            ) : phase === "submitting" ? (
              <>
                <Button variant="primary" className="mp-clip-popup-add" pending disabled>
                  {labels.downloadAction}
                </Button>
                <Button variant="ghost" className="mp-clip-popup-cancel" onClick={dismiss}>
                  {labels.popupCancel}
                </Button>
              </>
            ) : failed ? (
              <Button variant="primary" className="mp-clip-popup-retry" pending={submitting}
                onClick={() => { void submit(); }}>
                {labels.popupRetry}
              </Button>
            ) : (
              <>
                {onOpenMain ? (
                  <Button variant="secondary" className="mp-clip-popup-open-main"
                    onClick={() => { onOpenMain(); dismiss(); }}>
                    {labels.popupOpenMain}
                  </Button>
                ) : null}
                <Button variant="ghost" className="mp-clip-popup-close" onClick={dismiss}>
                  {labels.popupCloseCountdown(shownCountdown)}
                </Button>
              </>
            )}
          </div>

          {phase !== "result" || failed ? (
            <ClipboardTargetRow target={target} variant="plain"
              canChoose={Boolean(listFolders) && phase !== "submitting"}
              onChoose={() => setChoosingTarget(true)} />
          ) : null}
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
                  {phase === "confirm" ? (
                    <IconButton size="sm" tone="danger"
                      label={labels.popupRemove(item.displayName)} onClick={() => removeItem(item.grantId)}>
                      <Icon name="x" size={14} />
                    </IconButton>
                  ) : null}
                </li>
              ))}
            </ul>
            {succeeded ? <span className="mp-clip-popup-done">{labels.popupDone}</span> : null}
          </div>

          {phase === "confirm" ? (
            <ClipboardTargetRow target={target} canChoose={Boolean(listFolders)}
              onChoose={() => setChoosingTarget(true)} />
          ) : null}

          {failed ? <InlineNotice tone="error" message={reason ? labels.popupFailedWithReason(reason) : labels.popupFailed} /> : null}

          <div className="mp-clipboard-dialog-actions">
            {succeeded ? <span className="mp-clip-popup-countdown" role="status">{labels.popupCountdown(shownCountdown)}</span> : null}
            {phase === "confirm" ? (
              <>
                <Button variant="primary" className="mp-clip-popup-add-all" pending={submitting} onClick={() => { void submit(); }}>
                  {labels.popupAddAll}
                </Button>
                {onOpenMain ? (
                  <Button variant="secondary" onClick={() => { onOpenMain(); dismiss(); }}>
                    {labels.popupOpenMain}
                  </Button>
                ) : null}
                <Button variant="ghost" onClick={dismiss}>{labels.ignore}</Button>
              </>
            ) : phase === "submitting" ? (
              <>
                <span className="mp-clipboard-preview-busy">{labels.submitting}</span>
                <Button variant="ghost" className="mp-clip-popup-cancel" onClick={dismiss}>{labels.popupCancel}</Button>
              </>
            ) : failed ? (
              <>
                <Button variant="primary" className="mp-clip-popup-retry" pending={submitting} onClick={() => { void submit(); }}>
                  {labels.popupRetry}
                </Button>
                <Button variant="ghost" onClick={dismiss}>{labels.ignore}</Button>
              </>
            ) : (
              <>
                {onOpenMain ? (
                  <Button variant="secondary" className="mp-clip-popup-open-main" onClick={() => { onOpenMain(); dismiss(); }}>
                    {labels.popupOpenMain}
                  </Button>
                ) : null}
                <Button variant="ghost" className="mp-clip-popup-close" onClick={dismiss}>{zhCN.common.close}</Button>
              </>
            )}
          </div>
        </>
      )}

      {choosingTarget && listFolders ? (
        <ClipboardTargetPicker sessionId={sessionId} listFolders={listFolders} variant="sheet"
          onClose={() => setChoosingTarget(false)} onConfirm={onTargetChange} />
      ) : null}
    </section>
  );
}

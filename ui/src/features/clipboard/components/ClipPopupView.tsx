import { useCallback, useEffect, useRef, useState } from "react";
import { Button, FolderPickerDialog, Icon, IconButton } from "../../../components";
import { newRequestId } from "../../../domain/id";
import { clipPopupCreateKind } from "../../../domain/clipboard";
import type { ClipPopupPayload } from "../../../domain/clipboard";
import type { CloudAdmissionItem, CloudTarget } from "../../../domain/cloud";
import { zhCN } from "../../../locales/zh-CN";
import type { PickerFolder } from "../../../components";
import { ClipboardLinkCard, type ClipboardCardPhase } from "./ClipboardLinkCard";
import { useLinkPreview, type LinkPreviewPort } from "../hooks/useLinkPreview";

const labels = zhCN.clipboard;
const cloudLabels = zhCN.cloud;

/**
 * CLD-POP-3 (user ruling via plan D): the popup does NOT submit on open yet.
 * Flip this single constant to `true` to auto-submit when a popup appears.
 */
export const AUTO_SUBMIT_ON_OPEN = false;

/** The create surface the popup needs, structurally a slice of `CloudPort`. */
export interface ClipPopupCreatePort extends LinkPreviewPort {
  createTasks(input: {
    expectedSessionId: string;
    requestId: string;
    targetFolderId: string | null;
    lines: { index: number; kind: "magnet" | "url"; grantId: string; operationId: string }[];
  }): Promise<CloudAdmissionItem[]>;
}

export interface ClipPopupViewProps {
  payload: ClipPopupPayload;
  sessionId: string;
  port: ClipPopupCreatePort;
  onClose: () => void;
  /** R-CLD2「在主窗口查看」: raise the workspace and prefill its create dialog. */
  onOpenMain?: () => void;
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

/** The normalized IPC error shape carries the stable code; no ipc import here (FE-AC-09). */
function thrownCode(error: unknown): string | null {
  if (typeof error !== "object" || error === null || !("code" in error)) return null;
  const code = (error as { code?: unknown }).code;
  return typeof code === "string" ? code : null;
}

/**
 * CLD-POP-3: the independent clipboard window. All link kinds have 立即添加;
 * a successful add shows the cover card from `CloudAdmissionDto` for ~3 s and
 * closes itself; a failure keeps the window open with an error and 重试.
 * L06: every branch (load error, submitting, failure) has a way out, Escape
 * always closes, and a stale submission can never repaint the window.
 * L07: the success state names what happened and offers 在主窗口查看 / 关闭.
 */
export function ClipPopupView({
  payload,
  sessionId,
  port,
  onClose,
  onOpenMain,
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
  const [target, setTarget] = useState<CloudTarget>({ id: null, name: cloudLabels.root });
  const [countdown, setCountdown] = useState(0);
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
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !choosingTarget) {
        event.preventDefault();
        dismiss();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [dismiss, choosingTarget]);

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
      setErrorCode(thrownCode(error));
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
  useEffect(() => {
    if (!succeeded) return;
    setCountdown(Math.max(1, Math.ceil(closeDelayMs / 1000)));
    const tick = window.setInterval(() => setCountdown((value) => Math.max(0, value - 1)), 1_000);
    const timer = window.setTimeout(() => { if (mounted.current) dismiss(); }, closeDelayMs);
    return () => {
      window.clearInterval(tick);
      window.clearTimeout(timer);
    };
  }, [succeeded, closeDelayMs, dismiss]);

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

  return (
    <section className="mp-clip-popup" aria-label={labels.popupTitle}>
      <header className="mp-clip-popup-titlebar" data-tauri-drag-region>
        <Icon name="download" size={16} />
        <strong>{title}</strong>
      </header>

      {single ? (
        <ClipboardLinkCard hit={single} phase={cardPhase} admission={admission} failed={failed}
          preview={preview} resourceStatus={resourceStatus} target={target}
          title={succeeded ? "" : undefined} />
      ) : (
        <div className="mp-clip-popup-summary">
          <span className="mp-clip-popup-summary-hint">{labels.popupSummaryHint}</span>
          <ul>
            {items.map((item, index) => (
              <li key={item.grantId} title={item.displayName}>
                <span className="mp-clip-popup-summary-index" aria-hidden="true">{index + 1}</span>
                <span className="mp-clipboard-dialog-badge" data-tone={item.kind}>
                  {labels.linkType(item.kind)}
                </span>
                <span className="mp-clip-popup-summary-name">{item.displayName}</span>
                {phase === "confirm" ? (
                  <IconButton size="sm" className="mp-clip-popup-summary-remove"
                    label={labels.popupRemove(item.displayName)} onClick={() => removeItem(item.grantId)}>
                    <Icon name="x" size={14} />
                  </IconButton>
                ) : null}
              </li>
            ))}
          </ul>
          {succeeded ? <span className="mp-clip-popup-done">{labels.popupDone}</span> : null}
        </div>
      )}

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

      {failed ? <p className="mp-clip-popup-error" role="alert">{reason ? labels.popupFailedWithReason(reason) : labels.popupFailed}</p> : null}

      <div className="mp-clipboard-dialog-actions">
        {succeeded ? <span className="mp-clip-popup-countdown" role="status">{labels.popupCountdown(countdown)}</span> : null}
        {phase === "confirm" && payload.summary ? (
          <>
            <Button variant="primary" className="mp-clip-popup-add-all" onClick={() => { void submit(); }}>
              {labels.popupAddAll}
            </Button>
            {onOpenMain ? (
              <Button variant="secondary" onClick={() => { onOpenMain(); dismiss(); }}>
                {labels.popupOpenMain}
              </Button>
            ) : null}
            <Button variant="ghost" onClick={dismiss}>{labels.ignore}</Button>
          </>
        ) : phase === "confirm" ? (
          <>
            <Button variant="primary" className="mp-clip-popup-add" disabled={blocked}
              onClick={() => { void submit(); }}>
              {labels.popupAddNow}
            </Button>
            <Button variant="ghost" onClick={dismiss}>{labels.ignore}</Button>
          </>
        ) : phase === "submitting" ? (
          <>
            <span className="mp-clipboard-preview-busy">{labels.submitting}</span>
            <Button variant="ghost" className="mp-clip-popup-cancel" onClick={dismiss}>{labels.popupCancel}</Button>
          </>
        ) : failed ? (
          <>
            <Button variant="primary" className="mp-clip-popup-retry" onClick={() => { void submit(); }}>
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
          onConfirm={(picked) => { setChoosingTarget(false); setTarget(picked); }} />
      ) : null}
    </section>
  );
}

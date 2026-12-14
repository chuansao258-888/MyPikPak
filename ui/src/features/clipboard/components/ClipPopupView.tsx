import { useCallback, useEffect, useRef, useState } from "react";
import { Button, FolderPickerDialog, Icon } from "../../../components";
import { newRequestId } from "../../../domain/id";
import { clipPopupCreateKind } from "../../../domain/clipboard";
import type { ClipPopupPayload } from "../../../domain/clipboard";
import type { CloudAdmissionItem, CloudTarget } from "../../../domain/cloud";
import { zhCN } from "../../../locales/zh-CN";
import type { PickerFolder } from "../../../components";
import { ClipboardLinkCard, type ClipboardCardPhase } from "./ClipboardLinkCard";

const labels = zhCN.clipboard;
const cloudLabels = zhCN.cloud;

/**
 * CLD-POP-3 (user ruling via plan D): the popup does NOT submit on open yet.
 * Flip this single constant to `true` to auto-submit when a popup appears.
 */
export const AUTO_SUBMIT_ON_OPEN = false;

/** The create surface the popup needs, structurally a slice of `CloudPort`. */
export interface ClipPopupCreatePort {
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

/**
 * CLD-POP-3: the independent clipboard window. All link kinds have 立即添加;
 * a successful add shows the cover card from `CloudAdmissionDto` for ~3 s and
 * closes itself; a failure keeps the window open with an error and 重试.
 */
export function ClipPopupView({
  payload,
  sessionId,
  port,
  onClose,
  onOpenMain,
  listFolders,
  autoSubmitOnOpen = AUTO_SUBMIT_ON_OPEN,
  closeDelayMs = 3_000,
}: ClipPopupViewProps) {
  const [phase, setPhase] = useState<Phase>("confirm");
  const [admissions, setAdmissions] = useState<CloudAdmissionItem[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [choosingTarget, setChoosingTarget] = useState(false);
  const [target, setTarget] = useState<CloudTarget>({ id: null, name: cloudLabels.root });
  const mounted = useRef(true);
  mounted.current = true;

  useEffect(() => () => { mounted.current = false; }, []);

  const submit = useCallback(async () => {
    if (payload.items.length === 0) {
      setFailed(true);
      setPhase("result");
      return;
    }
    setPhase("submitting");
    setFailed(false);
    try {
      const requestId = newRequestId();
      const items = await port.createTasks({
        expectedSessionId: sessionId,
        requestId,
        targetFolderId: target.id,
        lines: payload.items.map((item, index) => ({
          index,
          kind: clipPopupCreateKind(item.kind),
          grantId: item.grantId,
          operationId: `${requestId}-${index}`,
        })),
      });
      if (!mounted.current) return;
      setAdmissions(items);
      setFailed(items.length === 0 || items.some((item) => item.outcome === "failed"));
      setPhase("result");
    } catch {
      if (!mounted.current) return;
      setFailed(true);
      setPhase("result");
    }
  }, [payload.items, port, sessionId, target.id]);

  useEffect(() => {
    if (!autoSubmitOnOpen) return;
    void submit();
    // Runs once on open; `submit` is stable for the initial payload.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const succeeded = phase === "result" && !failed;
  useEffect(() => {
    if (!succeeded) return;
    const timer = setTimeout(() => { if (mounted.current) onClose(); }, closeDelayMs);
    return () => clearTimeout(timer);
  }, [succeeded, closeDelayMs, onClose]);

  const single = !payload.summary ? payload.items[0] ?? null : null;
  const admission = admissions?.[0] ?? null;
  const cardPhase: ClipboardCardPhase = phase;

  return (
    <section className="mp-clip-popup" aria-label={labels.popupTitle}>
      <header className="mp-clip-popup-titlebar" data-tauri-drag-region>
        <Icon name="download" size={16} />
        <strong>
          {payload.summary ? labels.popupSummaryTitle(payload.items.length) : labels.popupTitle}
        </strong>
      </header>

      {single ? (
        <ClipboardLinkCard hit={single} phase={cardPhase} admission={admission} failed={failed} />
      ) : (
        <div className="mp-clip-popup-summary">
          <span className="mp-clip-popup-summary-hint">{labels.popupSummaryHint}</span>
          <ul>
            {payload.items.map((item) => (
              <li key={item.grantId} title={item.displayName}>
                <span className="mp-clipboard-dialog-badge" data-tone={item.kind}>
                  {labels.linkType(item.kind)}
                </span>
                <span className="mp-clip-popup-summary-name">{item.displayName}</span>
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

      {failed ? <p className="mp-clip-popup-error" role="alert">{labels.popupFailed}</p> : null}

      <div className="mp-clipboard-dialog-actions">
        {phase === "confirm" && payload.summary ? (
          <>
            <Button variant="primary" className="mp-clip-popup-add-all" onClick={() => { void submit(); }}>
              {labels.popupAddAll}
            </Button>
            {onOpenMain ? (
              <Button variant="secondary" onClick={() => { onOpenMain(); onClose(); }}>
                {labels.popupOpenMain}
              </Button>
            ) : null}
            <Button variant="ghost" onClick={onClose}>{labels.ignore}</Button>
          </>
        ) : phase === "confirm" ? (
          <>
            <Button variant="primary" className="mp-clip-popup-add" onClick={() => { void submit(); }}>
              {labels.popupAddNow}
            </Button>
            <Button variant="ghost" onClick={onClose}>{labels.ignore}</Button>
          </>
        ) : phase === "submitting" ? (
          <span className="mp-clipboard-preview-busy">{labels.submitting}</span>
        ) : failed ? (
          <>
            <Button variant="primary" className="mp-clip-popup-retry" onClick={() => { void submit(); }}>
              {labels.popupRetry}
            </Button>
            <Button variant="ghost" onClick={onClose}>{labels.ignore}</Button>
          </>
        ) : null}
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

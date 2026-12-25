import { useRef, useState } from "react";
import { Button, Dialog, Icon, Toggle } from "../../../components";
import { dateLabel } from "../../../components/DatePickerPopover";
import { formatByteSize } from "../../../domain/format";
import { newRequestId } from "../../../domain/id";
import { shares as copy } from "../../../locales/zh-CN/shares";
import type { DriveEntry, DrivePortError } from "../../files";
import { asExpiration, ExpirationField, permanentDraft, todayDay } from "../components/ExpirationField";
import { ShareFeedback, shareError } from "../components/ShareFeedback";
import { copyShare, ShareLinkFields } from "../components/ShareLinkFields";
import type { SessionChanged, ShareDetail, SharePort } from "../state/types";

interface CreateProps {
  entries: DriveEntry[];
  sessionId: string;
  port: SharePort;
  now?: () => Date;
  /** §2.5: visible click caller passes its trigger; keyboard/programmatic callers pass null. */
  originElement?: HTMLElement | null;
  onClose: () => void;
  onChanged: () => void;
  onSessionChanged: SessionChanged;
}

export function ShareCreateDialog({ entries, sessionId, port, now, originElement, onClose, onChanged, onSessionChanged }: CreateProps) {
  const [draft, setDraft] = useState(permanentDraft);
  const [password, setPassword] = useState(false);
  const [created, setCreated] = useState<(ShareDetail & { clipboardCopied: boolean }) | null>(null);
  const [copyOutcome, setCopyOutcome] = useState<"link" | "password" | "both" | "failed" | null>(null);
  const [error, setError] = useState<DrivePortError | null>(null);
  const [reconciled, setReconciled] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [copying, setCopying] = useState(false);
  const running = useRef(false);
  const receipt = useRef<string | null>(null);
  const today = todayDay(now);
  const expiration = asExpiration(draft, today);
  const submit = async () => {
    const value = asExpiration(draft, todayDay(now));
    if (running.current || receipt.current || !value || !port.create) return;
    running.current = true;
    setPending(true);
    setError(null);
    try {
      const result = await port.create({
        expectedSessionId: sessionId, requestId: newRequestId(),
        entryIds: entries.map((item) => item.id), expiration: value, requirePassword: password,
      });
      setCreated(result);
    } catch (failure) {
      const parsed = shareError(failure, sessionId, onSessionChanged);
      if (parsed.retry === "reconcile") receipt.current = parsed.operationId ?? null;
      setError(parsed);
    } finally {
      running.current = false;
      setPending(false);
    }
  };

  const reconcile = async (id: string) => {
    if (running.current) return;
    running.current = true;
    setPending(true);
    try {
      const outcome = await port.reconcile({ expectedSessionId: sessionId, mutationReceiptId: id });
      if (outcome.status !== "resolved") return;
      const result = outcome.results[0];
      setError(null);
      if (result?.outcome !== "succeeded") {
        receipt.current = null;
        setReconciled(copy.create.reconciledMissing);
      } else {
        setReconciled(copy.create.reconciledCreated);
      }
    } catch (failure) {
      setError(shareError(failure, sessionId, onSessionChanged));
    } finally {
      running.current = false;
      setPending(false);
    }
  };

  const copyResult = async (kind: "link" | "password" | "both") => {
    if (!created || running.current) return;
    running.current = true;
    setCopying(true);
    try {
      const { copied } = await copyShare(port, sessionId, created, kind);
      setError(null);
      setCopyOutcome(copied ? kind : "failed");
    } catch (failure) {
      setCopyOutcome("failed");
      setError(shareError(failure, sessionId, onSessionChanged));
    } finally {
      running.current = false;
      setCopying(false);
    }
  };

  const copied = copyOutcome ?? (created?.clipboardCopied ? (created.passcode ? "both" : "link") : "failed");
  const copyLabel = copied !== "failed" && created?.passcode ? copy.copyBoth : copy.copyLink;
  const copyNotice = copy.create.copyNotice[copied];
  const resultClass = created && !created.clipboardCopied && !created.passcode
    ? "mp-share-success mp-share-success-compact" : "mp-share-success";
  const title = created ? copy.create.successTitle : copy.create.title;
  const category = entries[0]?.category ?? "other";
  // LC-8: the create answer often has no size; the card then keeps what it already showed.
  // UI-33: a folder has no meaningful size; never show 0 B (omit the line when unknown).
  const single = entries.length === 1 ? entries[0] : null;
  const folderShare = single?.kind === "folder";
  const draftSize = single?.sizeBytes ?? null;
  const draftSummary = entries.length > 1 ? copy.itemsCount(entries.length) : formatByteSize(draftSize, "file", "—");
  const createdSize = created?.record.sizeBytes ?? null;
  const shownSummary = folderShare
    ? (createdSize !== null && createdSize > 0 ? formatByteSize(createdSize, "file", "—")
      : draftSize !== null && draftSize > 0 ? draftSummary : null)
    : (createdSize === null ? draftSummary : formatByteSize(createdSize, "file", "—"));
  return <Dialog open labelledBy="mp-share-create-title" originElement={originElement} onClose={() => {
    if (created || (reconciled && receipt.current)) onChanged();
    onClose();
  }} closeDisabled={pending} pending={pending} dirty={!created && (draft.option !== permanentDraft.option || draft.day !== permanentDraft.day || password)}
    className={`mp-share-dialog ${created ? resultClass : "mp-share-create"}`}>
    <header className="mp-dialog-header"><h2 id="mp-share-create-title">{title}</h2></header>
    <div className="mp-dialog-body mp-share-body">
      <div className="mp-share-summary">
        <div className={`mp-share-summary-thumb mp-cat-${category}`}><Icon name={category} size={28} /></div>
        <div><strong>{created?.record.name ?? entries.map((item) => item.name).join("、")}</strong>
          {shownSummary ? <p>{shownSummary}</p> : null}</div>
      </div>
      {created ? <>
        <div className="mp-share-field"><span>{copy.expiration.label}</span><span>{draft.day !== null ? dateLabel(draft.day) : created.record.expirationDisplayLabel ?? "—"}</span></div>
        <ShareLinkFields detail={created} copy={(kind) => void copyResult(kind)} />
        <p role="status" className="mp-dialog-desc">{copyNotice}</p>
      </> : <>
        <fieldset className="mp-share-draft" disabled={pending || receipt.current !== null}>
          <ExpirationField draft={draft} today={today} onChange={setDraft} />
          <div className="mp-share-field mp-share-password">
            <span id="mp-share-password-label">{copy.create.password}</span>
            <div>
              <Toggle labelledBy="mp-share-password-label" checked={password} onChange={setPassword} />
              <p className="mp-dialog-desc">{password ? copy.create.passwordOn : copy.create.passwordOff}</p>
            </div>
          </div>
        </fieldset>
        {reconciled ? <p role="status">{reconciled}</p> : null}
      </>}
      <ShareFeedback error={error} onReconcile={(id) => void reconcile(id)} onReload={() => { onChanged(); onClose(); }} />
    </div>
    <footer className="mp-dialog-footer">
      <Button data-dialog-cancel variant="secondary" disabled={pending}>{copy.create.cancel}</Button>
      {created ? <Button data-dialog-confirm variant="primary" pending={copying} onClick={() => void copyResult(created.passcode ? "both" : "link")}>{copyLabel}</Button>
        : <Button data-dialog-confirm variant="primary" pending={pending} disabled={pending || !expiration || Boolean(receipt.current)} onClick={() => void submit()}>{copy.create.submit}</Button>}
    </footer>
  </Dialog>;
}

import { useRef, useState } from "react";
import { Button, Dialog, Icon } from "../../../components";
import { dateLabel } from "../../../components/DatePickerPopover";
import { Toggle } from "../../../components/FormField";
import { formatByteSize } from "../../../domain/format";
import { newRequestId } from "../../../domain/id";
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
        setReconciled("未发现该分享，请核对后重新创建。");
      } else {
        setReconciled("已核对分享创建成功，请在「我的分享」查看。");
      }
    } catch (failure) {
      setError(shareError(failure, sessionId, onSessionChanged));
    } finally {
      running.current = false;
      setPending(false);
    }
  };

  const copy = async (kind: "link" | "password" | "both") => {
    if (!created || running.current) return;
    running.current = true;
    try {
      const { copied } = await copyShare(port, sessionId, created, kind);
      setError(null);
      setCopyOutcome(copied ? kind : "failed");
    } catch (failure) {
      setCopyOutcome("failed");
      setError(shareError(failure, sessionId, onSessionChanged));
    } finally { running.current = false; }
  };

  const copied = copyOutcome ?? (created?.clipboardCopied ? (created.passcode ? "both" : "link") : "failed");
  const copyLabel = copied !== "failed" && created?.passcode ? "复制链接和密码" : "复制链接";
  const copyNotice = {
    both: "分享链接和密码已复制到剪贴板", link: "分享链接已复制到剪贴板",
    password: "分享密码已复制到剪贴板", failed: "未能写入剪贴板，请点击“复制链接”重试",
  }[copied];
  const resultClass = created && !created.clipboardCopied && !created.passcode
    ? "mp-share-success mp-share-success-compact" : "mp-share-success";
  const title = created ? "分享链接创建成功" : "分享详情";
  const category = entries[0]?.category ?? "other";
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
          <p>{created ? formatByteSize(created.record.sizeBytes, "file", "—")
            : entries.length > 1 ? `${entries.length} 个项目` : formatByteSize(entries[0]?.sizeBytes ?? null, "file", "—")}</p></div>
      </div>
      {created ? <>
        <div className="mp-share-field"><span>有效期</span><span>{draft.day !== null ? dateLabel(draft.day) : created.record.expirationDisplayLabel ?? "—"}</span></div>
        <ShareLinkFields detail={created} copy={(kind) => void copy(kind)} />
        <p role="status" className="mp-dialog-desc">{copyNotice}</p>
      </> : <>
        <fieldset className="mp-share-draft" disabled={pending || receipt.current !== null}>
          <ExpirationField draft={draft} today={today} onChange={setDraft} />
          <div className="mp-share-field mp-share-password">
            <span id="mp-share-password-label">密码</span>
            <div>
              <Toggle className="mp-share-toggle" labelledBy="mp-share-password-label" checked={password} onChange={setPassword} />
              <p className="mp-dialog-desc">{password ? "访问此分享需要密码" : "当前链接任何人都可以访问"}</p>
            </div>
          </div>
        </fieldset>
        {reconciled ? <p role="status">{reconciled}</p> : null}
      </>}
      <ShareFeedback error={error} onReconcile={(id) => void reconcile(id)} onReload={() => { onChanged(); onClose(); }} />
    </div>
    <footer className="mp-dialog-footer">
      <Button data-dialog-cancel variant="secondary" disabled={pending}>取消</Button>
      {created ? <Button variant="primary" onClick={() => void copy(created.passcode ? "both" : "link")}>{copyLabel}</Button>
        : <Button variant="primary" disabled={pending || !expiration || Boolean(receipt.current)} onClick={() => void submit()}>创建分享</Button>}
    </footer>
  </Dialog>;
}

import { useEffect, useRef, useState } from "react";
import { ActionButton, Button, Dialog, Icon, IconButton, InlineNotice, LoadingState } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { dateLabel } from "../../../components/DatePickerPopover";
import { shareEntryVisual } from "../../../domain/entryVisual";
import { formatByteSize } from "../../../domain/format";
import { newRequestId } from "../../../domain/id";
import { openShareExternally } from "../../../domain/shareView";
import { shareTexts, shares } from "../../../locales/zh-CN/shares";
import type { DrivePortError } from "../../files";
import { asExpiration, ExpirationField, todayDay, type ExpirationDraft } from "../components/ExpirationField";
import { ShareFeedback, shareError } from "../components/ShareFeedback";
import { copyShare } from "../components/ShareLinkFields";
import { isValidShareLink, shareStatusLabel } from "../state/shareStatus";
import type { SessionChanged, ShareDetail, ShareExpiration, SharePort, ShareRecord } from "../state/types";

const statistic = (value: number | null) => value ?? "—";

export function ShareDetailDialog({ id, sessionId, port, now, initialRecord, originElement, onClose, onChanged, onRevoke, onSessionChanged }: {
  id: string; sessionId: string; port: SharePort; now?: () => Date;
  /** List row already in memory: paint it immediately instead of a blocking spinner. */
  initialRecord?: ShareRecord;
  originElement?: HTMLElement | null;
  onClose: () => void; onChanged: () => void; onRevoke?: (record: ShareRecord) => void;
  onSessionChanged: SessionChanged;
}) {
  const [detail, setDetail] = useState<ShareDetail | null>(null);
  const [error, setError] = useState<DrivePortError | null>(null);
  const [draft, setDraft] = useState<ExpirationDraft>({ option: "current", day: null });
  const [editing, setEditing] = useState(false);
  const [notice, setNotice] = useState<{ tone: "success" | "warning" | "error"; message: string } | null>(null);
  const [displayDate, setDisplayDate] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [copying, setCopying] = useState(false);
  const [loadVersion, setLoadVersion] = useState(0);
  const running = useRef(false);
  const receipt = useRef<string | null>(null);
  const primary = useRef<HTMLButtonElement>(null);
  const today = todayDay(now);

  const notifySuccess = (message: string) => setNotice({ tone: "success", message });

  useEffect(() => {
    let current = true;
    void port.get?.({ shareId: id, expectedSessionId: sessionId }).then((value) => {
      if (current) setDetail(value);
    }, (failure) => {
      if (current) setError(shareError(failure, sessionId, onSessionChanged));
    });
    return () => { current = false; };
  }, [id, sessionId, port, onSessionChanged, loadVersion]);

  // SHR-UI-R5: the primary copy button answers Return.
  useEffect(() => {
    if (!detail) return;
    const raf = requestAnimationFrame(() => primary.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(raf);
  }, [detail]);

  const reload = () => { setError(null); setLoadVersion((n) => n + 1); };
  const settle = (record?: ShareRecord, applied?: ExpirationDraft) => {
    if (record) setDetail((prev) => prev ? { ...prev, record } : null);
    else reload();
    setDisplayDate(applied?.day != null ? dateLabel(applied.day) : null);
    setDraft({ option: "current", day: null });
    setEditing(false);
    receipt.current = null;
    notifySuccess(shares.detail.updated);
    onChanged();
  };

  const save = async (value: ShareExpiration, applied: ExpirationDraft) => {
    if (running.current || receipt.current || !port.update) return;
    running.current = true;
    setPending(true);
    setError(null);
    setNotice(null);
    try {
      const { record } = await port.update({ shareId: id, expiration: value, expectedSessionId: sessionId, requestId: newRequestId() });
      settle(record, applied);
    } catch (failure) {
      const parsed = shareError(failure, sessionId, onSessionChanged);
      if (parsed.retry === "reconcile") receipt.current = parsed.operationId ?? null;
      setError(parsed);
    } finally { running.current = false; setPending(false); }
  };

  // SHR-UI-R4: picking a new 有效期 saves immediately through the existing update path.
  const commitExpiration = (next: ExpirationDraft) => {
    setDraft(next);
    const value = asExpiration(next, todayDay(now));
    if (!value) return;
    setEditing(false);
    void save(value, next);
  };

  const reconcile = async (mutationReceiptId: string) => {
    if (running.current) return;
    running.current = true;
    setPending(true);
    try {
      const result = await port.reconcile({ expectedSessionId: sessionId, mutationReceiptId });
      if (result.status === "resolved") {
        setError(null);
        if (result.results[0]?.outcome === "succeeded") settle();
        else {
          receipt.current = null;
          setEditing(false);
          setNotice({ tone: "warning", message: shares.detail.noExpirationChange });
          reload();
        }
      }
    } catch (failure) {
      setError(shareError(failure, sessionId, onSessionChanged));
    } finally { running.current = false; setPending(false); }
  };

  const copy = async (kind: "link" | "password" | "both") => {
    if (!detail || copying) return;
    if (!isValidShareLink(detail.record.status)) return;
    setCopying(true);
    try {
      const { copied } = await copyShare(port, sessionId, detail, kind);
      if (copied) notifySuccess(shares.copied);
      else setNotice({ tone: "error", message: shares.copyFailed });
    } catch (failure) { setError(shareError(failure, sessionId, onSessionChanged)); }
    finally { setCopying(false); }
  };

  const record = detail?.record ?? initialRecord ?? null;
  const active = record ? isValidShareLink(record.status) : false;
  const canEditExpiration = Boolean(active && port.update);
  const visual = record ? shareEntryVisual(record.name, record.fileCount, record.entryKind) : null;
  const hasPasscode = Boolean(detail?.passcode);
  return <Dialog open className="mp-share-dialog mp-share-details" labelledBy="mp-share-details-title" originElement={originElement}
    closeDisabled={pending} pending={pending} onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="mp-share-details-title">{shares.detail.title}</h2></header>
    <div className="mp-dialog-body mp-share-body">
      {!record && !error ? <LoadingState label={shares.detail.loading} /> : null}
      {record && visual ? <>
        <section className="mp-share-hero" aria-label={shares.detail.summaryAria}>
          <div className={`mp-share-hero-media mp-type-tile mp-tile-${visual.tileClass}`} aria-hidden="true">
            <Icon name={visual.icon} size={30} />
          </div>
          <p className="mp-share-hero-name">
            <Truncate as="span" lines={2} className="mp-share-hero-title" text={record.name} />
            <span className="mp-share-hero-meta">
              {formatByteSize(record.sizeBytes, "file", "—")}
              {record.fileCount !== null ? shares.fileCountInline(record.fileCount) : ""}
            </span>
          </p>
          <p className="mp-share-hero-status" data-status={record.status}>{shareStatusLabel(record)}</p>
          {detail ? <ActionButton intent="link" className="mp-share-hero-link"
            onClick={() => { openShareExternally(detail.shareUrl); onClose(); }}>{shares.detail.viewFiles}</ActionButton> : null}
        </section>
        <section className="mp-share-stats" aria-label={shares.detail.statsAria}>
          <div><span className="mp-share-stat-value">{statistic(record.viewCount)}</span><span className="mp-share-stat-label">{shares.detail.views}</span></div>
          <div><span className="mp-share-stat-value">{statistic(record.saveCount)}</span><span className="mp-share-stat-label">{shares.detail.saves}</span></div>
          <div><span className="mp-share-stat-value">{statistic(record.followerCount)}</span><span className="mp-share-stat-label">{shares.detail.followers}</span></div>
        </section>
        {detail ? <section className="mp-share-fields" aria-label={shares.detail.linksAria}>
          <div className="mp-share-field-row">
            <span className="mp-share-field-label">{shares.detail.link}</span>
            <Truncate as="span" className="mp-share-field-value mp-share-link-text" text={detail.shareUrl} />
            {active ? <IconButton size="sm" label={shares.copyLink} pending={copying || pending} onClick={() => void copy("link")}><Icon name="copy" size={15} /></IconButton> : null}
          </div>
          {hasPasscode ? <div className="mp-share-field-row">
            <span className="mp-share-field-label">{shares.detail.passcode}</span>
            <Truncate as="span" className="mp-share-field-value" text={detail.passcode ?? ""} />
            {active ? <IconButton size="sm" label={shares.copyPasscode} pending={copying || pending} onClick={() => void copy("password")}><Icon name="copy" size={15} /></IconButton> : null}
          </div> : null}
          <div className="mp-share-field-row">
            <span className="mp-share-field-label">{shares.detail.expiration}</span>
            {editing && canEditExpiration ? <div className="mp-share-expiry-editor">
              <ExpirationField draft={draft} today={today} onChange={commitExpiration} hideLabel
                current={displayDate ?? shareStatusLabel(record)} />
            </div> : <Truncate as="span" className="mp-share-field-value" text={displayDate ?? shareStatusLabel(record)} />}
            {canEditExpiration && !editing ? <Button variant="ghost" size="sm" disabled={pending || Boolean(receipt.current)}
              onClick={() => { setEditing(true); setNotice(null); }}>{shares.expiration.update}</Button> : null}
          </div>
        </section> : null}
      </> : null}
      {notice ? <InlineNotice tone={notice.tone} message={notice.message} /> : null}
      <ShareFeedback error={error} onReconcile={(id2) => void reconcile(id2)} onReload={reload} />
      {!detail && error?.retry === "manual" ? <Button variant="secondary" onClick={reload}>{shareTexts.retryAction}</Button> : null}
    </div>
    <footer className="mp-dialog-footer">
      {record && onRevoke ? <Button variant="dangerTint" className="mp-share-revoke-lead"
        disabled={pending} onClick={() => onRevoke(record)}>{shareTexts.revokeAction}</Button> : null}
      <Button data-dialog-cancel variant="secondary" disabled={pending}>{shares.detail.close}</Button>
      {detail && active ? <Button data-dialog-confirm variant="primary" ref={primary} pending={copying || pending}
        onClick={() => void copy(hasPasscode ? "both" : "link")}>{hasPasscode ? shares.copyBoth : shares.copyLink}</Button> : null}
    </footer>
  </Dialog>;
}

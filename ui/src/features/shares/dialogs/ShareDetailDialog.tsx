import { useEffect, useRef, useState } from "react";
import { Button, Dialog, Icon, IconButton } from "../../../components";
import { dateLabel } from "../../../components/DatePickerPopover";
import { shareEntryVisual } from "../../../domain/entryVisual";
import { formatByteSize } from "../../../domain/format";
import { newRequestId } from "../../../domain/id";
import { openShareExternally } from "../../../domain/shareView";
import type { DrivePortError } from "../../files";
import { asExpiration, ExpirationField, todayDay, type ExpirationDraft } from "../components/ExpirationField";
import { ShareFeedback, shareError } from "../components/ShareFeedback";
import { copyShare } from "../components/ShareLinkFields";
import { shareStatusLabel } from "../state/shareStatus";
import type { SessionChanged, ShareDetail, ShareExpiration, SharePort, ShareRecord } from "../state/types";

const statistic = (value: number | null) => value ?? "—";

export function ShareDetailDialog({ id, sessionId, port, now, originElement, onClose, onChanged, onRevoke, onSessionChanged }: {
  id: string; sessionId: string; port: SharePort; now?: () => Date;
  originElement?: HTMLElement | null;
  onClose: () => void; onChanged: () => void; onRevoke?: (record: ShareRecord) => void;
  onSessionChanged: SessionChanged;
}) {
  const [detail, setDetail] = useState<ShareDetail | null>(null);
  const [error, setError] = useState<DrivePortError | null>(null);
  const [draft, setDraft] = useState<ExpirationDraft>({ option: "current", day: null });
  const [editing, setEditing] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [displayDate, setDisplayDate] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [loadVersion, setLoadVersion] = useState(0);
  const running = useRef(false);
  const receipt = useRef<string | null>(null);
  const primary = useRef<HTMLButtonElement>(null);
  const today = todayDay(now);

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
    setNotice("已更新有效期");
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
          setNotice("未发现有效期变更，请重新核对分享详情。");
          reload();
        }
      }
    } catch (failure) {
      setError(shareError(failure, sessionId, onSessionChanged));
    } finally { running.current = false; setPending(false); }
  };

  const copy = async (kind: "link" | "password" | "both") => {
    if (!detail) return;
    try {
      const { copied } = await copyShare(port, sessionId, detail, kind);
      setNotice(copied ? "已复制到剪贴板" : "未能写入剪贴板，请重试。");
    } catch (failure) { setError(shareError(failure, sessionId, onSessionChanged)); }
  };

  const record = detail?.record ?? null;
  const active = record?.status === "active";
  const canEditExpiration = Boolean(active && port.update);
  const visual = record ? shareEntryVisual(record.name, record.fileCount, record.entryKind) : null;
  const hasPasscode = Boolean(detail?.passcode);
  return <Dialog open className="mp-share-dialog mp-share-details" labelledBy="mp-share-details-title" originElement={originElement}
    closeDisabled={pending} pending={pending} onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="mp-share-details-title">分享详情</h2></header>
    <div className="mp-dialog-body mp-share-body">
      {!detail && !error ? <p role="status">正在读取分享详情…</p> : null}
      {detail && record && visual ? <>
        <section className="mp-share-hero" aria-label="分享摘要">
          <div className={`mp-share-hero-media mp-type-tile mp-tile-${visual.tileClass}`} aria-hidden="true">
            <Icon name={visual.icon} size={30} />
          </div>
          <p className="mp-share-hero-name">
            <span className="mp-share-hero-title" title={record.name}>{record.name}</span>
            <span className="mp-share-hero-meta">
              {formatByteSize(record.sizeBytes, "file", "—")}
              {record.fileCount !== null ? ` · ${record.fileCount} 个文件` : ""}
            </span>
          </p>
          <p className="mp-share-hero-status" data-status={record.status}>{shareStatusLabel(record)}</p>
          <button type="button" className="mp-share-hero-link"
            onClick={() => { openShareExternally(detail.shareUrl); onClose(); }}>查看分享文件</button>
        </section>
        <section className="mp-share-stats" aria-label="分享数据">
          <div><span className="mp-share-stat-value">{statistic(record.viewCount)}</span><span className="mp-share-stat-label">浏览</span></div>
          <div><span className="mp-share-stat-value">{statistic(record.saveCount)}</span><span className="mp-share-stat-label">转存</span></div>
          <div><span className="mp-share-stat-value">{statistic(record.followerCount)}</span><span className="mp-share-stat-label">关注</span></div>
        </section>
        <section className="mp-share-fields" aria-label="分享链接">
          <div className="mp-share-field-row">
            <span className="mp-share-field-label">链接</span>
            <span className="mp-share-field-value mp-share-link-text" title={detail.shareUrl}>{detail.shareUrl}</span>
            <IconButton size="sm" label="复制链接" onClick={() => void copy("link")}><Icon name="copy" size={15} /></IconButton>
          </div>
          {hasPasscode ? <div className="mp-share-field-row">
            <span className="mp-share-field-label">密码</span>
            <span className="mp-share-field-value">{detail.passcode}</span>
            <IconButton size="sm" label="复制密码" onClick={() => void copy("password")}><Icon name="copy" size={15} /></IconButton>
          </div> : null}
          <div className="mp-share-field-row">
            <span className="mp-share-field-label">有效期</span>
            {editing && canEditExpiration ? <div className="mp-share-expiry-editor">
              <ExpirationField draft={draft} today={today} onChange={commitExpiration} hideLabel
                current={displayDate ?? shareStatusLabel(record)} />
            </div> : <span className="mp-share-field-value">{displayDate ?? shareStatusLabel(record)}</span>}
            {canEditExpiration && !editing ? <Button variant="ghost" size="sm" disabled={pending || Boolean(receipt.current)}
              onClick={() => { setEditing(true); setNotice(null); }}>修改</Button> : null}
          </div>
        </section>
      </> : null}
      {notice ? <p role="status" className="mp-share-notice">{notice}</p> : null}
      <ShareFeedback error={error} onReconcile={(id2) => void reconcile(id2)} onReload={reload} />
      {!detail && error?.retry === "manual" ? <Button variant="secondary" onClick={reload}>重试</Button> : null}
    </div>
    <footer className="mp-dialog-footer">
      {record && active && onRevoke ? <Button variant="secondary" className="mp-btn--danger-tint mp-share-revoke-lead"
        disabled={pending} onClick={() => onRevoke(record)}>取消分享</Button> : null}
      <Button data-dialog-cancel variant="secondary" disabled={pending}>关闭</Button>
      {detail ? <Button variant="primary" ref={primary} disabled={pending}
        onClick={() => void copy(hasPasscode ? "both" : "link")}>{hasPasscode ? "复制链接和密码" : "复制链接"}</Button> : null}
    </footer>
  </Dialog>;
}

import { useEffect, useRef, useState } from "react";
import { Button, Dialog } from "../../../components";
import { dateLabel } from "../../../components/DatePickerPopover";
import { formatByteSize } from "../../../domain/format";
import { newRequestId } from "../../../domain/id";
import type { DrivePortError } from "../../files";
import { asExpiration, ExpirationField, todayDay } from "../components/ExpirationField";
import { ShareFeedback, shareError } from "../components/ShareFeedback";
import { copyShare, ShareLinkFields } from "../components/ShareLinkFields";
import type { SessionChanged, ShareDetail, SharePort, ShareRecord } from "../state/types";

export function ShareDetailDialog({ id, sessionId, port, now, originElement, onClose, onChanged, onRevoke, onSessionChanged }: {
  id: string; sessionId: string; port: SharePort; now?: () => Date;
  originElement?: HTMLElement | null;
  onClose: () => void; onChanged: () => void; onRevoke?: (record: ShareRecord) => void;
  onSessionChanged: SessionChanged;
}) {
  const [detail, setDetail] = useState<ShareDetail | null>(null);
  const [error, setError] = useState<DrivePortError | null>(null);
  const [draft, setDraft] = useState<{ option: string; day: number | null }>({ option: "current", day: null });
  const [notice, setNotice] = useState<string | null>(null);
  const [displayDate, setDisplayDate] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [loadVersion, setLoadVersion] = useState(0);
  const running = useRef(false);
  const receipt = useRef<string | null>(null);
  const today = todayDay(now);
  const expiration = asExpiration(draft, today);

  useEffect(() => {
    let current = true;
    void port.get?.({ shareId: id, expectedSessionId: sessionId }).then((value) => {
      if (current) setDetail(value);
    }, (failure) => {
      if (current) setError(shareError(failure, sessionId, onSessionChanged));
    });
    return () => { current = false; };
  }, [id, sessionId, port, onSessionChanged, loadVersion]);

  const reload = () => { setError(null); setLoadVersion((n) => n + 1); };
  const settle = (record?: ShareRecord) => {
    if (record) setDetail((prev) => prev ? { ...prev, record } : null);
    else reload();
    setDisplayDate(draft.day !== null ? dateLabel(draft.day) : null);
    setDraft({ option: "current", day: null });
    receipt.current = null;
    setNotice("已更新有效期");
    onChanged();
  };

  const update = async () => {
    const value = asExpiration(draft, todayDay(now));
    if (running.current || receipt.current || !value || !port.update) return;
    running.current = true;
    setPending(true);
    setError(null);
    setNotice(null);
    try {
      const { record } = await port.update({ shareId: id, expiration: value, expectedSessionId: sessionId, requestId: newRequestId() });
      settle(record);
    } catch (failure) {
      const parsed = shareError(failure, sessionId, onSessionChanged);
      if (parsed.retry === "reconcile") receipt.current = parsed.operationId ?? null;
      setError(parsed);
    } finally { running.current = false; setPending(false); }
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
  const active = detail?.record.status === "active";
  return <Dialog open className="mp-share-dialog mp-share-details" labelledBy="mp-share-details-title" originElement={originElement} closeDisabled={pending} pending={pending} dirty={draft.option !== "current" || draft.day !== null} onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="mp-share-details-title">分享详情</h2></header>
    <div className="mp-dialog-body mp-share-body">
      {!detail && !error ? <p role="status">正在读取分享详情…</p> : null}
      {detail ? <>
        <div className="mp-share-summary"><div><strong>{detail.record.name}</strong>
          <p>{formatByteSize(detail.record.sizeBytes, "file", "—")}</p></div></div>
        {active && port.update ? <fieldset className="mp-share-draft" disabled={pending || Boolean(receipt.current)}>
          <ExpirationField draft={draft} today={today} onChange={setDraft}
            current={displayDate ?? detail.record.expirationDisplayLabel} />
          <Button variant="secondary" disabled={!expiration} onClick={() => void update()}>保存有效期</Button>
        </fieldset> : <div className="mp-share-field"><span>有效期</span><span>{detail.record.expirationDisplayLabel ?? "—"}</span></div>}
        <ShareLinkFields detail={detail} copy={(kind) => void copy(kind)} />
      </> : null}
      {notice ? <p role="status">{notice}</p> : null}
      <ShareFeedback error={error} onReconcile={(id) => void reconcile(id)} onReload={reload} />
      {!detail && error?.retry === "manual" ? <Button variant="secondary" onClick={reload}>重试</Button> : null}
    </div>
    <footer className="mp-dialog-footer">
      <Button data-dialog-cancel variant="secondary" disabled={pending}>关闭</Button>
      {detail && active && onRevoke ? <Button variant="secondary" className="mp-share-destructive"
        disabled={pending} onClick={() => onRevoke(detail.record)}>取消分享</Button> : null}
      {detail ? <Button variant="primary" onClick={() => void copy("link")}>复制链接</Button> : null}
    </footer>
  </Dialog>;
}

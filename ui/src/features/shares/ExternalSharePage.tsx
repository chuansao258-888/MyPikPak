import { useEffect, useRef, useState } from "react";
import { BatchResultNotice, Button, EmptyState, FolderPickerDialog, FormField, Icon, PageHeader } from "../../components";
import { formatByteSize } from "../../domain/format";
import { newRequestId } from "../../domain/id";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import type { BatchItemResult, DrivePortError } from "../files";
import { ShareFeedback, shareError } from "./components/ShareFeedback";
import type { ResolveShare, SessionChanged, ShareFolderList, SharePort } from "./state/types";

const unavailable = { expired: "分享已过期", revoked: "分享已撤销", not_found: "分享不存在" };
const pickerLabels = {
  title: "保存到网盘", rootLabel: "我的云盘", backLabel: "返回上一级",
  currentLocationLabel: (name: string) => `当前位置：${name}`, loadingLabel: "正在读取文件夹…",
  emptyLabel: "没有子文件夹", retryLabel: "重试", reloadLabel: "重新读取",
  confirmLabel: "保存到此处", cancelLabel: "取消",
};

interface ExternalShareProps {
  shareCode: string;
  sessionId: string;
  /** FE-NAV-04: a passcode carried from ShareCodeDialog / clipboard. */
  initialPasscode?: string;
  port: SharePort;
  listFolders?: ShareFolderList;
  onBack: () => void;
  onContentRevision: () => void;
  onSessionChanged?: SessionChanged;
  /** §2.2/§9: the shell owns transient T2 feedback; this page never owns a toast timer. */
  onPublishFeedback?: (message: string, action: { label: string; onClick: () => void }) => void;
}

interface Batch {
  target: string | null;
  results: BatchItemResult[];
  receipt: string | null;
}

export function ExternalSharePage({ shareCode, sessionId, initialPasscode, port, listFolders, onBack, onContentRevision, onSessionChanged, onPublishFeedback }: ExternalShareProps) {
  const [resolved, setResolved] = useState<ResolveShare | null>(null);
  const [passcode, setPasscode] = useState(initialPasscode ?? "");
  const [acceptedPasscode, setAcceptedPasscode] = useState<string | null>(null);
  const [passcodeError, setPasscodeError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [picker, setPicker] = useState<{ origin: HTMLElement | null } | null>(null);
  const [batch, setBatch] = useState<Batch | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<DrivePortError | null>(null);
  const [resolveVersion, setResolveVersion] = useState(0);
  const running = useRef(false);
  const scope = useRef(0);

  useEffect(() => {
    const expected = ++scope.current;
    setResolved(null);
    setAcceptedPasscode(null);
    setPasscode(initialPasscode ?? "");
    setSelected([]);
    setError(null);
    setBatch(null);
    setPicker(null);
    setPending(false);
    running.current = false;
    void port.resolve?.({ shareCode, passcode: initialPasscode, expectedSessionId: sessionId }).then((value) => {
      if (scope.current === expected) {
        setResolved(value);
        if (value.status === "ok" && initialPasscode) setAcceptedPasscode(initialPasscode);
      }
    }, (failure) => {
      if (scope.current === expected) setError(shareError(failure, sessionId, onSessionChanged));
    });
    return () => { scope.current += 1; };
  }, [shareCode, sessionId, initialPasscode, port, resolveVersion, onSessionChanged]);

  const unlock = async () => {
    if (!passcode || !port.resolve || running.current) return;
    const expected = scope.current;
    running.current = true;
    setPending(true);
    setPasscodeError(null);
    try {
      const value = await port.resolve({ shareCode, passcode, expectedSessionId: sessionId });
      if (scope.current !== expected) return;
      setResolved(value);
      if (value.status === "ok") setAcceptedPasscode(passcode);
      if (value.status === "passcode_required") setPasscodeError("请输入提取码。");
    } catch (failure) {
      if (scope.current !== expected) return;
      const parsed = shareError(failure, sessionId, onSessionChanged);
      setPasscodeError(resolveMessage(parsed.messageKey));
    } finally {
      if (scope.current === expected) { running.current = false; setPending(false); }
    }
  };

  const items = resolved?.status === "ok" ? resolved.snapshot.items : [];

  const save = async (itemIds: string[], target: string | null, previous: BatchItemResult[] = []) => {
    if (!port.save || !itemIds.length || running.current || batch?.receipt) return;
    const expected = scope.current;
    running.current = true;
    setPending(true);
    setPicker(null);
    setError(null);
    try {
      const result = await port.save({ expectedSessionId: sessionId, requestId: newRequestId(),
        shareCode, passcode: acceptedPasscode, itemIds, targetFolderId: target });
      if (scope.current !== expected) return;
      const results = [...previous.filter((item) => !itemIds.includes(item.entryId)), ...result.results];
      const receipt = results.find((item) => item.outcome === "unknown" && item.operationId)?.operationId ?? null;
      setBatch(results.some((item) => item.outcome !== "succeeded") ? { target, results, receipt } : null);
      if (result.savedCount > 0) onContentRevision();
      if (results.every((item) => item.outcome === "succeeded")) {
        onPublishFeedback?.("已保存到网盘", { label: zhCN.files.viewAction, onClick: onBack });
        setSelected([]);
      }
    } catch (failure) {
      if (scope.current !== expected) return;
      const parsed = shareError(failure, sessionId, onSessionChanged);
      if (parsed.retry === "reconcile" && parsed.operationId) {
        const results: BatchItemResult[] = [
          ...previous.filter((item) => !itemIds.includes(item.entryId)),
          ...items.filter((item) => itemIds.includes(item.id)).map((item) => ({
            entryId: item.id, name: item.name, outcome: "unknown" as const, operationId: parsed.operationId,
          })),
        ];
        setBatch({ target, results, receipt: parsed.operationId });
      } else setError(parsed);
    } finally {
      if (scope.current === expected) { running.current = false; setPending(false); }
    }
  };

  const reconcile = async () => {
    if (!batch?.receipt || running.current) return;
    const expected = scope.current;
    running.current = true;
    setPending(true);
    setError(null);
    try {
      const outcome = await port.reconcile({ expectedSessionId: sessionId, mutationReceiptId: batch.receipt });
      if (scope.current !== expected) return;
      const observed = new Map(outcome.results.map((item) => [item.entryId, item]));
      const results = batch.results.map((item) => observed.get(item.entryId) ?? item);
      const unresolved = results.some((item) => item.outcome === "unknown");
      const hasFailures = results.some((item) => item.outcome === "failed");
      setBatch(unresolved || hasFailures ? { ...batch, results, receipt: unresolved ? batch.receipt : null } : null);
      if (outcome.results.some((item) => item.outcome === "succeeded")) onContentRevision();
      if (!unresolved && !hasFailures) {
        onPublishFeedback?.("已核对转存结果", { label: zhCN.files.viewAction, onClick: onBack });
        setSelected([]);
      }
    } catch (failure) {
      if (scope.current === expected) setError(shareError(failure, sessionId, onSessionChanged));
    } finally {
      if (scope.current === expected) { running.current = false; setPending(false); }
    }
  };

  return <div className="mp-external-share">
    <Button variant="ghost" className="mp-share-back" onClick={onBack}><Icon name="chevron-left" size={16} />返回文件列表</Button>
    <PageHeader
      className="mp-share-page-header"
      title="来自分享的文件"
      meta="分享链接 · 预览，不会自动转存"
      rightSlot={resolved?.status === "ok" && listFolders && port.save ? (
        <Button variant="primary" size="sm" className="mp-external-save"
          disabled={!selected.length || pending || Boolean(batch)}
          onClick={(event) => setPicker({ origin: event.currentTarget })}>保存到网盘</Button>
      ) : null}
    />
    {!resolved && !error ? <p role="status">正在读取分享…</p> : null}
    {resolved?.status === "passcode_required" ? <form className="mp-external-passcode" onSubmit={(event) => {
      event.preventDefault(); void unlock();
    }}>
      <FormField label="提取码" type="password" value={passcode} onChange={setPasscode} error={passcodeError} />
      <Button type="submit" variant="primary" disabled={!passcode || pending}>查看文件</Button>
    </form> : null}
    {resolved?.status === "unavailable" ? <EmptyState icon="alert" title={unavailable[resolved.reason]} description="无法读取此分享的文件。" /> : null}
    {resolved?.status === "ok" ? <ul className="mp-external-items" aria-label={resolved.snapshot.titleLabel ?? "分享文件"}>
      {items.map((item) => <li key={item.id}>
        <button type="button" className="mp-share-row-name" aria-pressed={selected.includes(item.id)}
          onClick={() => setSelected((current) => current.includes(item.id) ? current.filter((id) => id !== item.id) : [...current, item.id])}>
          <Icon name={item.kind === "folder" ? "folder" : "doc"} />
          <strong>{item.name}</strong><small className="mp-external-item-status">可预览</small>
          <small>{formatByteSize(item.sizeBytes, item.kind === "folder" ? "folder" : "file", "—")}</small>
        </button>
      </li>)}
    </ul> : null}
    <ShareFeedback error={error} onReload={() => { onContentRevision(); onBack(); }} />
    {!resolved && error?.retry === "manual" ? <Button variant="secondary" onClick={() => setResolveVersion((n) => n + 1)}>重试读取</Button> : null}
    {picker && listFolders ? <FolderPickerDialog open mode="copy" sourceIds={selected} sessionId={sessionId}
      labels={pickerLabels} listFolders={listFolders} originElement={picker.origin}
      onClose={() => setPicker(null)}
      onConfirm={(target) => void save(selected, target.id)} /> : null}
    {batch ? <BatchResultNotice results={batch.results}
      groupSucceededLabel={zhCN.files.batchSucceededLabel} groupFailedLabel={zhCN.files.batchFailedLabel}
      groupUnknownLabel={zhCN.files.batchUnknownLabel} retryFailedLabel={zhCN.files.retryFailedLabel}
      reconcileLabel={zhCN.files.reconcileLabel} closeLabel="关闭"
      onRetryFailed={!pending && !batch.receipt && !batch.results.some((item) => item.outcome === "unknown")
        ? (failed) => void save(failed.map((item) => item.entryId), batch.target, batch.results) : undefined}
      onReconcile={batch.receipt && !pending ? () => void reconcile() : undefined}
      onClose={() => { if (!batch.results.some((item) => item.outcome === "unknown")) setBatch(null); else onBack(); }} /> : null}
  </div>;
}

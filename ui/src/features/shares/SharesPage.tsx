import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { FilterChips } from "../../components/FilterChips";
import { BatchResultNotice, Button, Dialog, EmptyState, Icon, InlineNotice, PageHeader, Toast, type IconName } from "../../components";
import { DriveMenu } from "../../components/DriveMenu";
import { useBlankContextMenu } from "../../components/useBlankClickClear";
import { ShareTable, type ShareTableColumn } from "../../components/ShareTable";
import { formatByteSize, formatListTime } from "../../domain/format";
import { IconButton } from "../../components/IconButton";
import { shareEntryVisual } from "../../domain/entryVisual";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import type { BatchItemResult, DrivePortError } from "../files";
import { ShareDetailDialog } from "./dialogs/ShareDetailDialog";
import { ShareFeedback, shareError } from "./components/ShareFeedback";
import { useSharePages } from "./hooks/useSharePages";
import type { SessionChanged, ShareFilter, SharePort, ShareRecord } from "./state/types";

const columns = [
  { heading: "名称", align: "start" }, { heading: "浏览", align: "center", width: 64, numeric: true },
  { heading: "保存", align: "center", width: 64, numeric: true }, { heading: "关注人数", align: "center", width: 84, numeric: true, compactHidden: true },
  { heading: "分享时间", align: "start", width: 108, numeric: true }, { heading: "分享状态", align: "start", width: 104 },
  { heading: "大小", align: "end", width: 96, numeric: true, padEnd: 24 }, { heading: "修改时间", align: "start", width: 108, numeric: true, compactHidden: true },
  // UXC-H: the action track is sized in CSS so compact widths give the freed
  // space to the name column.
  { heading: "", align: "end" },
] satisfies readonly ShareTableColumn[];
const filters = { all: "全部", active: "有效", expired: "已过期" } satisfies Record<ShareFilter, string>;
const statuses = { active: "有效", expired: "已过期", revoked: "已撤销" };
const statistic = (value: number | null) => value ?? "—";
interface Confirmation {
  record: ShareRecord;
  token: string | null;
  reconfirm: boolean;
  origin: HTMLElement | null;
}

export function SharesPage({ port, sessionId, contentRevision, onSessionChanged, now, onPublishFeedback, active = true }: {
  port: SharePort; sessionId: string; contentRevision: number; onSessionChanged: SessionChanged; now?: () => Date;
  onPublishFeedback?: (message: string, icon?: IconName) => void;
  active?: boolean;
}) {
  const [filter, setFilter] = useState<ShareFilter>("all");
  const [selected, setSelected] = useState<string | null>(null);
  const [detail, setDetail] = useState<{ id: string; origin: HTMLElement | null } | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<DrivePortError | null>(null);
  const [batch, setBatch] = useState<BatchItemResult[]>([]);
  const [batchError, setBatchError] = useState<DrivePortError | null>(null);
  const [revision, setRevision] = useState(0);
  const [refreshing, setRefreshing] = useState(false);
  const [removed, setRemoved] = useState<Set<string>>(() => new Set());
  const busy = useRef(false);
  const { load, page, tail, fetch } = useSharePages(
    port.list,
    sessionId,
    filter,
    onSessionChanged,
    contentRevision + revision,
    active,
    port.loadSnapshot,
  );
  const activeRef = useRef(active);
  activeRef.current = active;
  const savedScrollTop = useRef(0);
  useEffect(() => {
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroll) return;
    const record = () => {
      if (activeRef.current) savedScrollTop.current = scroll.scrollTop;
    };
    scroll.addEventListener("scroll", record, { passive: true });
    return () => scroll.removeEventListener("scroll", record);
  }, [page]);
  useLayoutEffect(() => {
    if (!active) return;
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroll) return;
    scroll.scrollTop = savedScrollTop.current;
    const raf = requestAnimationFrame(() => {
      scroll.scrollTop = savedScrollTop.current;
      scroll.dispatchEvent(new Event("scroll"));
    });
    return () => cancelAnimationFrame(raf);
  }, [active, page]);
  const reload = () => setRevision((n) => n + 1);
  // UXC-F: the shared silent first-page path replaces the list without clearing it.
  const refresh = async () => {
    if (refreshing) return;
    setRefreshing(true);
    try {
      await fetch(null, { silent: true });
    } finally {
      setRefreshing(false);
    }
  };
  const removeSucceeded = (results: BatchItemResult[]) => {
    const succeeded = results.filter((item) => item.outcome === "succeeded");
    if (!succeeded.length) return;
    setSelected(null);
    setRemoved((previous) => new Set([...previous, ...succeeded.map((item) => item.entryId)]));
    if (onPublishFeedback) onPublishFeedback("已撤销分享");
    else setNotice("已撤销分享");
  };

  const selectRow = useCallback((record: ShareRecord, origin: HTMLElement | null = null) => {
    if (selected === record.id && port.get) setDetail({ id: record.id, origin });
    else setSelected(record.id);
  }, [selected, port]);

  const issue = useCallback(async (record: ShareRecord, reconfirm = false, origin: HTMLElement | null = null) => {
    if (!port.issueConfirmation || busy.current) return;
    busy.current = true;
    setPending(true);
    setDetail(null);
    setConfirmation({ record, token: null, reconfirm, origin });
    setError(null);
    try {
      const result = await port.issueConfirmation({ expectedSessionId: sessionId, shareIds: [record.id] });
      setConfirmation({ record, token: result.confirmationToken, reconfirm, origin });
    } catch (failure) {
      setError(shareError(failure, sessionId, onSessionChanged));
    } finally { busy.current = false; setPending(false); }
  }, [port, sessionId, onSessionChanged]);

  const revoke = async () => {
    if (!confirmation || !port.revoke || busy.current) return;
    if (!confirmation.token) { void issue(confirmation.record, confirmation.reconfirm); return; }
    busy.current = true;
    setPending(true);
    setError(null);
    try {
      const { results } = await port.revoke({ expectedSessionId: sessionId, confirmationToken: confirmation.token });
      removeSucceeded(results);
      setConfirmation(null);
      setBatchError(null);
      if (results.some((item) => item.outcome !== "succeeded")) setBatch(results);
      reload();
    } catch (failure) {
      const parsed = shareError(failure, sessionId, onSessionChanged);
      const invalidated = parsed.code === "confirmation_invalidated";
      setError(parsed);
      setConfirmation({ record: confirmation.record, token: null, reconfirm: invalidated, origin: confirmation.origin });
      if (invalidated) reload();
    } finally { busy.current = false; setPending(false); }
  };

  const receipt = batch.find((item) => item.outcome === "unknown" && item.operationId)?.operationId;
  const reconcile = async () => {
    if (!receipt || busy.current) return;
    busy.current = true;
    setPending(true);
    setBatchError(null);
    try {
      const outcome = await port.reconcile({ expectedSessionId: sessionId, mutationReceiptId: receipt });
      removeSucceeded(outcome.results.filter((item) => batch.some((old) =>
        old.entryId === item.entryId && old.outcome === "unknown")));
      setBatch(outcome.results.every((item) => item.outcome === "succeeded") ? [] : outcome.results);
      reload();
    } catch (failure) {
      setBatchError(shareError(failure, sessionId, onSessionChanged));
    } finally { busy.current = false; setPending(false); }
  };

  const visible = useMemo(
    () => load.page?.items.filter((record) => !removed.has(record.id)) ?? [],
    [load.page, removed],
  );
  const canRevoke = Boolean(port.issueConfirmation && port.revoke);
  const rows = useMemo(() => visible.map((record) => {
    const visual = shareEntryVisual(record.name, record.fileCount, record.entryKind);
    return {
      id: record.id, selected: selected === record.id, onSelect: (origin: HTMLElement) => selectRow(record, origin),
      cells: [
        <button type="button" className="mp-share-row-name" title={record.name}
          aria-pressed={selected === record.id}
          onClick={(event) => { event.stopPropagation(); selectRow(record, event.currentTarget); }}>
          <span className={`mp-type-tile mp-tile-${visual.tileClass}`} aria-hidden="true">
            <Icon name={visual.icon} size={18} />
          </span>
          <span className="mp-file-row-name-text">
            <span className="mp-file-row-name" title={record.name}>{record.name}</span>
            {record.fileCount !== null ? <span className="mp-file-row-secondary">{record.fileCount} 个文件</span> : null}
          </span>
        </button>,
        statistic(record.viewCount), statistic(record.saveCount), statistic(record.followerCount),
        formatListTime(record.createdAt ? Date.parse(record.createdAt) : null, (now?.() ?? new Date()).getTime()),
        <span className="mp-share-status-pill" data-status={record.status}>{statuses[record.status]}</span>,
        formatByteSize(record.sizeBytes, "file", "—"),
        formatListTime(record.modifiedAt ? Date.parse(record.modifiedAt) : null, (now?.() ?? new Date()).getTime()),
        canRevoke && record.status === "active" ? <IconButton size="sm" className="mp-share-row-action"
          label={`撤销分享 ${record.name}`} onClick={(event) => { event.stopPropagation(); void issue(record, false, event.currentTarget); }}>
          <Icon name="ellipsis" size={16} />
        </IconButton> : null,
      ],
    };
  }), [visible, selected, canRevoke, now, selectRow, issue]);

  const [blankContext, setBlankContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  useBlankContextMenu(page, active, (anchor, x, y) => {
    setBlankContext({ anchor, x, y });
  });

  return <div className="mp-shares-page mp-page" ref={page}>
    <PageHeader className="mp-share-page-header" title="我的分享"
      controls={<IconButton size="md" className="mp-glass mp-lit mp-press" label="刷新" disabled={refreshing} onClick={() => void refresh()}>
        <Icon name="refresh" size={15} />
      </IconButton>} />
    <div className="mp-page-canvas">
    <FilterChips ariaLabel="分享状态筛选">
      {(Object.keys(filters) as ShareFilter[]).map((key) => <button type="button" className="mp-filter-chip mp-press"
        aria-pressed={filter === key} key={key} onClick={() => { setFilter(key); setSelected(null); }}>
        {filters[key]}{load.page?.counts ? ` ${load.page.counts[key]}` : ""}
      </button>)}
    </FilterChips>
    {load.status === "loading" ? <p role="status">正在读取分享…</p> : null}
    {load.page ? <ShareTable columns={columns} rows={rows} /> : null}
    {load.status === "ready" && !rows.length ? <EmptyState icon="share" title="暂无分享" description="当前筛选下没有分享链接。" /> : null}
    <div ref={tail} data-pagination-status={load.status} className="mp-share-tail">
      {load.status === "appending" ? <p role="status">正在加载更多…</p> : null}
      {load.status === "duplicate" ? <InlineNotice tone="warning" message="已停止加载重复的分享分页。" /> : null}
      {load.error ? <InlineNotice tone="error" message={resolveMessage(load.error.messageKey)} action={
        load.status === "reload" || ((load.status === "initial_error" || load.status === "refresh_error") && load.error.retry === "manual")
          ? <Button variant="secondary" onClick={reload}>重新读取</Button>
          : load.status === "append_error" && load.error.retry === "manual"
            ? <Button variant="secondary" onClick={() => void fetch(load.page?.nextCursor ?? null)}>重试加载更多</Button>
            : undefined
      } /> : null}
      {load.status === "ready" && load.page?.nextCursor ? (
        <button type="button" className="mp-sr-only mp-share-tail-button" onFocus={() => void fetch(load.page!.nextCursor)}
          onClick={() => void fetch(load.page!.nextCursor)}>加载更多分享</button>
      ) : null}
    </div>
    </div>
    {detail ? <ShareDetailDialog key={detail.id} id={detail.id} sessionId={sessionId} port={port} now={now}
      originElement={detail.origin}
      onClose={() => setDetail(null)} onChanged={reload} onSessionChanged={onSessionChanged}
      onRevoke={canRevoke ? (record) => void issue(record) : undefined} /> : null}
    {confirmation ? <Dialog open closeDisabled={pending} onClose={() => setConfirmation(null)}
      className="mp-share-dialog mp-share-revoke mp-dialog-panel--alert" labelledBy="mp-share-revoke-title"
      originElement={confirmation.origin}>
      <header className="mp-dialog-header"><h2 id="mp-share-revoke-title">撤销这个分享？</h2></header>
      <div className="mp-dialog-body">
        <p className="mp-dialog-desc">撤销后原链接失效；源文件不受影响。</p>
        <ul><li>{confirmation.record.name}</li></ul>
        {error ? <InlineNotice tone="error" message={resolveMessage(error.messageKey)} /> : null}
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" data-dialog-cancel disabled={pending}>取消</Button>
        <Button variant="secondary" disabled={pending}
          onClick={() => void revoke()}>{confirmation.token ? "确认撤销" : confirmation.reconfirm ? "重新确认" : "重试确认"}</Button>
      </footer>
    </Dialog> : null}
    {notice ? <Toast message={notice} onDone={() => setNotice(null)} /> : null}
    {batch.length ? <BatchResultNotice results={batch}
      groupSucceededLabel={zhCN.files.batchSucceededLabel} groupFailedLabel={zhCN.files.batchFailedLabel}
      groupUnknownLabel={zhCN.files.batchUnknownLabel} retryFailedLabel={zhCN.files.retryFailedLabel}
      reconcileLabel={zhCN.files.reconcileLabel} closeLabel="关闭" onClose={() => { setBatch([]); setBatchError(null); }}
      onReconcile={receipt && !pending ? () => void reconcile() : undefined} /> : null}
    <ShareFeedback error={batchError} onReload={() => { reload(); setBatchError(null); setBatch([]); }} />
    {blankContext ? (
      <DriveMenu className="mp-context-menu" label="分享空白处操作" anchor={blankContext.anchor} dismissOnAnchorClick
        position={{ left: Math.max(8, Math.min(blankContext.x, window.innerWidth - 223)), top: Math.max(8, Math.min(blankContext.y, window.innerHeight - 80)) }}
        onClose={(restore) => { if (restore) blankContext.anchor.focus({ preventScroll: true }); setBlankContext(null); }}>
        <button type="button" role="menuitem" onClick={() => { setBlankContext(null); void refresh(); }}>
          <Icon name="refresh" size={16} />刷新
        </button>
      </DriveMenu>
    ) : null}
  </div>;
}

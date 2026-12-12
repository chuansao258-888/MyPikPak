import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type MouseEvent, type ReactNode } from "react";
import { FilterChips } from "../../components/FilterChips";
import { BatchResultNotice, Button, Dialog, EmptyState, HeaderActionButton, Icon, InlineNotice, PageHeader, SelectionActionBar, SelectionCircle, SelectionSummary, Toast, type IconName, type SelectionAction } from "../../components";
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
import { emptySelection, selectSharesEntry, toggleSharesAll, type SharesSelection } from "./state/selection";
import { shareStatusLabel } from "./state/shareStatus";
import type { SessionChanged, ShareFilter, SharePort, ShareRecord } from "./state/types";

const filters = { all: "全部", active: "有效", expired: "已过期" } satisfies Record<ShareFilter, string>;
const statistic = (value: number | null) => value ?? "—";
interface Confirmation {
  records: ShareRecord[];
  token: string | null;
  reconfirm: boolean;
  origin: HTMLElement | null;
}

export function SharesPage({ port, sessionId, contentRevision, onSessionChanged, now, onPublishFeedback, active = true, prefetchedSnapshot }: {
  port: SharePort; sessionId: string; contentRevision: number; onSessionChanged: SessionChanged; now?: () => Date;
  onPublishFeedback?: (message: string, icon?: IconName) => void;
  active?: boolean;
  prefetchedSnapshot?: import("./state/types").SharePage | null;
}) {
  const [filter, setFilter] = useState<ShareFilter>("all");
  const [selection, setSelection] = useState<SharesSelection>(emptySelection);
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
  const [isCompactTable, setIsCompactTable] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth <= 1180 : false,
  );
  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
    const mq = window.matchMedia("(max-width: 1180px)");
    const update = () => setIsCompactTable(mq.matches);
    update();
    mq.addEventListener("change", update);
    return () => mq.removeEventListener("change", update);
  }, []);
  const busy = useRef(false);
  // AUD-R08: rows from the previous scope cannot be actioned, so drop its selection with them.
  const prevScope = useRef({ sessionId, filter });
  useLayoutEffect(() => {
    if (prevScope.current.sessionId === sessionId && prevScope.current.filter === filter) return;
    prevScope.current = { sessionId, filter };
    setSelection(emptySelection);
  }, [sessionId, filter]);
  const { load, page, tail, fetch } = useSharePages(
    port.list,
    sessionId,
    filter,
    onSessionChanged,
    contentRevision + revision,
    active,
    port.loadSnapshot,
    prefetchedSnapshot,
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
    const ids = new Set(succeeded.map((item) => item.entryId));
    setSelection((previous) => ({
      selectedIds: previous.selectedIds.filter((id) => !ids.has(id)),
      anchorId: previous.anchorId && ids.has(previous.anchorId) ? null : previous.anchorId,
    }));
    setRemoved((previous) => new Set([...previous, ...succeeded.map((item) => item.entryId)]));
    if (onPublishFeedback) onPublishFeedback("已撤销分享");
    else setNotice("已撤销分享");
  };

  const activateRow = useCallback((record: ShareRecord, origin: HTMLElement, modifiers: { additive: boolean; range: boolean }) => {
    if (modifiers.additive || modifiers.range) {
      setSelection((previous) => selectSharesEntry(visibleIdsRef.current, previous, record.id, modifiers));
      return;
    }
    if (port.get) setDetail({ id: record.id, origin });
    else setSelection({ selectedIds: [record.id], anchorId: record.id });
  }, [port]);

  const toggleRow = useCallback((entryId: string) => {
    setSelection((previous) => selectSharesEntry(visibleIdsRef.current, previous, entryId, { additive: true, range: false }));
  }, []);

  const issue = useCallback(async (records: ShareRecord[], reconfirm = false, origin: HTMLElement | null = null) => {
    if (!port.issueConfirmation || busy.current) return;
    busy.current = true;
    setPending(true);
    setDetail(null);
    setConfirmation({ records, token: null, reconfirm, origin });
    setError(null);
    try {
      const result = await port.issueConfirmation({ expectedSessionId: sessionId, shareIds: records.map((record) => record.id) });
      setConfirmation({ records, token: result.confirmationToken, reconfirm, origin });
    } catch (failure) {
      setError(shareError(failure, sessionId, onSessionChanged));
    } finally { busy.current = false; setPending(false); }
  }, [port, sessionId, onSessionChanged]);

  const revoke = async () => {
    if (!confirmation || !port.revoke || busy.current) return;
    if (!confirmation.token) { void issue(confirmation.records, confirmation.reconfirm); return; }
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
      setConfirmation({ records: confirmation.records, token: null, reconfirm: invalidated, origin: confirmation.origin });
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
  const visibleIdsRef = useRef<string[]>([]);
  visibleIdsRef.current = visible.map((record) => record.id);
  const selectedRecords = useMemo(
    () => visible.filter((record) => selection.selectedIds.includes(record.id)),
    [visible, selection.selectedIds],
  );
  const canRevoke = Boolean(port.issueConfirmation && port.revoke);

  // SHR-UI-R6: batch copy joins one link (and its password) per line through copyLink.
  const batchCopy = async () => {
    if (busy.current || !port.get) return;
    busy.current = true;
    setPending(true);
    try {
      const details = await Promise.all(selection.selectedIds
        .map((shareId) => port.get!({ shareId, expectedSessionId: sessionId })));
      const text = details.map((item) => (item.passcode ? `${item.shareUrl} 密码:${item.passcode}` : item.shareUrl)).join("\n");
      const { copied } = await port.copyLink({ expectedSessionId: sessionId, shareUrl: text, passcode: null });
      if (onPublishFeedback) onPublishFeedback(copied ? "已复制到剪贴板" : "未能写入剪贴板，请重试。", copied ? "check" : "alert");
      else setNotice(copied ? "已复制到剪贴板" : "未能写入剪贴板，请重试。");
    } catch (failure) {
      if (onPublishFeedback) onPublishFeedback("未能写入剪贴板，请重试。", "alert");
      else setNotice("未能写入剪贴板，请重试。");
      setError(shareError(failure, sessionId, onSessionChanged));
    } finally { busy.current = false; setPending(false); }
  };

  const clearSelection = () => setSelection(emptySelection);
  const allSelected = visible.length > 0 && visibleIdsRef.current.every((id) => selection.selectedIds.includes(id));
  const someSelected = selection.selectedIds.length > 0 && !allSelected;

  const columns: ShareTableColumn[] = [
    {
      heading: "名称", align: "start",
      header: <SelectionCircle focusable entryId="*" name="全选" label="全选" selected={allSelected} indeterminate={someSelected}
        onSelect={() => setSelection((previous) => toggleSharesAll(visibleIdsRef.current, previous))} />,
    },
    { heading: "分享时间", align: "start", width: 108, numeric: true },
    { heading: "浏览", align: "end", width: 64, numeric: true },
    { heading: "转存", align: "end", width: 64, numeric: true },
    { heading: "关注人数", align: "end", width: 84, numeric: true, compactHidden: true },
    { heading: "大小", align: "end", width: isCompactTable ? 88 : 96, numeric: true },
    { heading: "分享状态", align: "end", width: isCompactTable ? 96 : 108 },
    // UXC-H: the action track is sized in CSS so compact widths give the freed
    // space to the name column.
    { heading: "", align: "end" },
  ];

  const rows = useMemo(() => visible.map((record) => {
    const isSelected = selection.selectedIds.includes(record.id);
    const visual = shareEntryVisual(record.name, record.fileCount, record.entryKind);
    const nameCell = (
      <div className="mp-share-row-name-cell">
        <SelectionCircle focusable entryId={record.id} name={record.name} selected={isSelected} onSelect={toggleRow} />
        <button type="button" className="mp-share-row-name" title={record.name}>
          <span className={`mp-type-tile mp-tile-${visual.tileClass}`} aria-hidden="true">
            <Icon name={visual.icon} size={18} />
          </span>
          <span className="mp-file-row-name-text">
            <span className="mp-file-row-name" title={record.name}>{record.name}</span>
            {record.fileCount !== null ? <span className="mp-file-row-secondary">{record.fileCount} 个文件</span> : null}
          </span>
        </button>
      </div>
    ) as ReactNode;
    return {
      id: record.id, selected: isSelected,
      onSelect: (event: MouseEvent<HTMLTableRowElement>) => activateRow(record, event.currentTarget, {
        additive: event.ctrlKey || event.metaKey, range: event.shiftKey,
      }),
      cells: [
        nameCell,
        formatListTime(record.createdAt ? Date.parse(record.createdAt) : null, (now?.() ?? new Date()).getTime()),
        statistic(record.viewCount), statistic(record.saveCount), statistic(record.followerCount),
        formatByteSize(record.sizeBytes, "file", "—"),
        <span className="mp-share-status" data-status={record.status}>{shareStatusLabel(record)}</span>,
        canRevoke && record.status === "active" ? <IconButton size="sm" className="mp-share-row-action"
          label={`撤销分享 ${record.name}`} onClick={(event) => { event.stopPropagation(); void issue([record], false, event.currentTarget); }}>
          <Icon name="ellipsis" size={16} />
        </IconButton> : null,
      ],
    };
  }), [visible, selection.selectedIds, canRevoke, now, activateRow, toggleRow, issue]);

  const selectionGroups: readonly (readonly SelectionAction[])[] = [
    [{ id: "copy-links", icon: <Icon name="copy" />, label: "复制链接", onSelect: () => void batchCopy(), disabled: pending || !port.get }],
    [{ id: "revoke-shares", icon: <Icon name="unlink" />, label: "取消分享", tone: "danger", onSelect: () => void issue(selectedRecords), disabled: pending || !canRevoke || !selectedRecords.some((record) => record.status === "active") }],
  ];

  const [blankContext, setBlankContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  useBlankContextMenu(page, active, (anchor, x, y) => {
    clearSelection();
    setBlankContext({ anchor, x, y });
  });

  return <div className="mp-shares-page mp-page" ref={page}>
    <PageHeader className="mp-share-page-header" title="我的分享"
      controls={<IconButton size="md" className="mp-glass mp-lit mp-press" label="刷新" disabled={refreshing} onClick={() => void refresh()}>
        <Icon name="refresh" size={15} />
      </IconButton>}
      // TOP-R1: tools → actions → summary, the summary last (DESIGN-PREF-44).
      rightSlot={<div className="mp-header-end">
        {selection.selectedIds.length > 0 ? <div className="mp-header-actions">
          <HeaderActionButton disabled={pending || !port.get} onClick={() => void batchCopy()}>
            <Icon name="copy" size={14} />
            <span>复制链接</span>
          </HeaderActionButton>
          <HeaderActionButton tone="danger"
            disabled={pending || !canRevoke || !selectedRecords.some((record) => record.status === "active")}
            onClick={() => void issue(selectedRecords)}>
            <Icon name="unlink" size={14} />
            <span>取消分享</span>
          </HeaderActionButton>
        </div> : null}
        <SelectionSummary count={selection.selectedIds.length} text={zhCN.files.selectionCountText(selection.selectedIds.length)}
          clearLabel={zhCN.bubble.clearSelection} onClear={clearSelection} />
      </div>} />
    <div className="mp-page-canvas">
    <FilterChips ariaLabel="分享状态筛选">
      {(Object.keys(filters) as ShareFilter[]).map((key) => <button type="button" className="mp-filter-chip mp-press"
        aria-pressed={filter === key} key={key} onClick={() => setFilter(key)}>
        {filters[key]}{load.page?.counts ? ` ${load.page.counts[key]}` : ""}
      </button>)}
    </FilterChips>
    {load.status === "loading" ? <p role="status">正在读取分享…</p> : null}
    {load.page ? <ShareTable columns={columns} rows={rows} /> : null}
    {load.status === "ready" && !rows.length ? <EmptyState icon="share" title="暂无分享" description="当前筛选下没有分享链接。" /> : null}
    <div ref={tail} data-pagination-status={load.status} className="mp-share-tail">
      {load.status === "appending" && load.page?.nextCursor ? <p role="status">正在加载更多…</p> : null}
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
    <SelectionActionBar open={selection.selectedIds.length > 0} groups={selectionGroups} />
    {detail ? <ShareDetailDialog key={detail.id} id={detail.id} sessionId={sessionId} port={port} now={now}
      originElement={detail.origin}
      onClose={() => setDetail(null)} onChanged={reload} onSessionChanged={onSessionChanged}
      onRevoke={canRevoke ? (record) => void issue([record]) : undefined} /> : null}
    {confirmation ? <Dialog open closeDisabled={pending} onClose={() => setConfirmation(null)}
      className="mp-share-dialog mp-share-revoke mp-dialog-panel--alert" labelledBy="mp-share-revoke-title"
      originElement={confirmation.origin}>
      <header className="mp-dialog-header"><h2 id="mp-share-revoke-title">{confirmation.records.length > 1 ? "撤销这些分享？" : "撤销这个分享？"}</h2></header>
      <div className="mp-dialog-body">
        <p className="mp-dialog-desc">撤销后原链接失效；源文件不受影响。</p>
        <ul>{confirmation.records.map((record) => <li key={record.id}>{record.name}</li>)}</ul>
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

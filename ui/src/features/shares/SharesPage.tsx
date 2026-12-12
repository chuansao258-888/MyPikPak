import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { FilterChips } from "../../components/FilterChips";
import { BatchResultNotice, Button, Dialog, EmptyState, HeaderActionButton, Icon, IconButton, InlineNotice, PageHeader, SelectAllButton, SelectionActionBar, SelectionActionMenuItems, SelectionCircle, SelectionSummary, Toast, type IconName, type SelectionAction } from "../../components";
import { DriveMenu } from "../../components/DriveMenu";
import { useBlankClickClear, useBlankContextMenu } from "../../components/useBlankClickClear";
import { handleListShortcut } from "../../components/listShortcuts";
import { formatByteSize, formatListTime } from "../../domain/format";
import { shareEntryVisual } from "../../domain/entryVisual";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { shareTexts } from "../../locales/zh-CN/shares";
import type { BatchItemResult, DrivePortError } from "../files";
import { ShareDetailDialog } from "./dialogs/ShareDetailDialog";
import { ShareFeedback, shareError } from "./components/ShareFeedback";
import { useSharePages } from "./hooks/useSharePages";
import { emptySelection, selectSharesEntry, type SharesSelection } from "./state/selection";
import { shareStatusLabel } from "./state/shareStatus";
import type { SessionChanged, ShareFilter, SharePort, ShareRecord } from "./state/types";

const filters = { all: "全部", active: "有效", expired: "已过期" } satisfies Record<ShareFilter, string>;
const statistic = (value: number | null) => value ?? "—";

interface ShareColumn {
  heading: string;
  align: "start" | "center" | "end";
  width?: number;
  numeric?: boolean;
  compactHidden?: boolean;
}

// CONS-R4: the shared blank hooks treat these selectors as list content (NON_BLANK_*);
// the table is rendered here so every row keeps matching them without editing the hooks.
function columnClassName(column: ShareColumn) {
  return `mp-share-table-align--${column.align}${column.numeric ? " mp-share-table-numeric" : ""}${column.compactHidden ? " mp-share-table-col--compact-hidden" : ""}`;
}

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
  const [rowMenu, setRowMenu] = useState<{ record: ShareRecord; anchor: HTMLElement; x: number; y: number } | null>(null);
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
  const rowRefs = useRef(new Map<string, HTMLTableRowElement>());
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
    setRemoved((previous) => new Set([...previous, ...ids]));
    // CONS-R8: the one verb for this action is 取消分享; the copy lives in the locale.
    if (onPublishFeedback) onPublishFeedback(shareTexts.revokeSuccess);
    else setNotice(shareTexts.revokeSuccess);
  };

  // CONS-R2 (updated rule, table lists): the row body click only selects — plain single,
  // Ctrl toggle, Shift range, via the same selectSharesEntry as the badges. 分享详情 opens on
  // double-click, Enter or the name button, never on a plain click.
  const selectRow = useCallback((record: ShareRecord, modifiers: { additive: boolean; range: boolean }) => {
    setSelection((previous) => selectSharesEntry(visibleIdsRef.current, previous, record.id, modifiers));
  }, []);
  const openDetails = useCallback((record: ShareRecord, origin: HTMLElement) => {
    if (port.get) setDetail({ id: record.id, origin });
  }, [port]);

  // SEL-A03 (CONS-R2): the badge forwards its Shift state too, so icon Shift == body Shift.
  const toggleRow = useCallback((entryId: string, modifiers: { additive: boolean; range: boolean }) => {
    setSelection((previous) => selectSharesEntry(visibleIdsRef.current, previous, entryId, { additive: true, range: modifiers.range }));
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
    if (!confirmation.token) { void issue(confirmation.records, confirmation.reconfirm, confirmation.origin); return; }
    busy.current = true;
    setPending(true);
    setError(null);
    const ids = confirmation.records.map((record) => record.id);
    const idSet = new Set(ids);
    // UX-01 / CONS-R7 (CON-P-3): the confirmed rows disappear in the same frame the
    // confirmation is accepted; a failure below rolls them back in-page.
    setRemoved((previous) => new Set([...previous, ...ids]));
    setSelection((previous) => ({
      selectedIds: previous.selectedIds.filter((id) => !idSet.has(id)),
      anchorId: previous.anchorId && idSet.has(previous.anchorId) ? null : previous.anchorId,
    }));
    // CONS-R7: the dialog closes with the rows; a failure below reopens it with the error.
    const token = confirmation.token;
    setConfirmation(null);
    try {
      const { results } = await port.revoke({ expectedSessionId: sessionId, confirmationToken: token });
      const succeeded = new Set(results.filter((item) => item.outcome === "succeeded").map((item) => item.entryId));
      const rolledBack = ids.filter((id) => !succeeded.has(id));
      if (rolledBack.length) setRemoved((previous) => { const next = new Set(previous); rolledBack.forEach((id) => next.delete(id)); return next; });
      if (succeeded.size) {
        if (onPublishFeedback) onPublishFeedback(shareTexts.revokeSuccess);
        else setNotice(shareTexts.revokeSuccess);
      }
      setBatchError(null);
      if (results.some((item) => item.outcome !== "succeeded")) setBatch(results);
      reload();
    } catch (failure) {
      const parsed = shareError(failure, sessionId, onSessionChanged);
      const invalidated = parsed.code === "confirmation_invalidated";
      // UX-01: rollback on failure — rows (and their selection) return, the error shows in the dialog.
      setRemoved((previous) => { const next = new Set(previous); ids.forEach((id) => next.delete(id)); return next; });
      setSelection((previous) => ({
        selectedIds: [...previous.selectedIds, ...ids.filter((id) => !previous.selectedIds.includes(id))],
        anchorId: previous.anchorId,
      }));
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
  const visibleIds = useMemo(() => visible.map((record) => record.id), [visible]);
  // SEL-R3: Set membership keeps row and action filtering O(1) per record.
  const selectedIdSet = useMemo(() => new Set(selection.selectedIds), [selection.selectedIds]);
  const selectedRecords = useMemo(
    () => visible.filter((record) => selectedIdSet.has(record.id)),
    [visible, selectedIdSet],
  );
  const canRevoke = Boolean(port.issueConfirmation && port.revoke);
  const revokeBlocked = pending || !canRevoke || !selectedRecords.some((record) => record.status === "active");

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
  // CONS-R1/R5: Ctrl+A resolves to exactly the same id set as the 全选 button; Delete runs
  // the same function as the bottom-bar 取消分享 (opens the T4 confirm, CONS-R6).
  const selectAllLoaded = useCallback(() => {
    setSelection({ selectedIds: [...visibleIdsRef.current], anchorId: null });
  }, []);
  const revokeSelectionShortcut = useCallback(() => {
    if (revokeBlocked || !selectedRecords.length) return;
    void issue(selectedRecords);
  }, [revokeBlocked, selectedRecords, issue]);

  const columns: ShareColumn[] = [
    // SEL-R2: the superseded header checkbox is gone; the group toggle lives in the header.
    { heading: "名称", align: "start" },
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

  const handleRowKeyDown = (event: KeyboardEvent<HTMLTableRowElement>, record: ShareRecord) => {
    if (event.target !== event.currentTarget) return;
    if (event.key === " ") {
      event.preventDefault();
      toggleRow(record.id, { additive: true, range: false });
    } else if (event.key === "Enter") {
      // CONS-R5: Enter on a focused row opens 分享详情 (details, not selection).
      event.preventDefault();
      openDetails(record, event.currentTarget);
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const index = visibleIds.indexOf(record.id);
      const nextId = visibleIds[index + (event.key === "ArrowDown" ? 1 : -1)];
      if (!nextId) return;
      if (event.shiftKey) setSelection((previous) => selectSharesEntry(visibleIds, previous, nextId, { additive: false, range: true }));
      rowRefs.current.get(nextId)?.focus({ preventScroll: false });
    }
  };

  const rows = visible.map((record) => {
    const isSelected = selectedIdSet.has(record.id);
    const visual = shareEntryVisual(record.name, record.fileCount, record.entryKind);
    // SEL-R1: the badge overlays the icon tile as a sibling of the name button, so no button
    // nests; the badge click toggles additively and the row click single-selects (CONS-R2).
    const nameCell = (
      <div className="mp-share-row-name-cell">
        <span className="mp-selection-tile">
          <span className={`mp-type-tile mp-tile-${visual.tileClass}`} aria-hidden="true">
            <Icon name={visual.icon} size={18} />
          </span>
          <SelectionCircle badge entryId={record.id} name={record.name} selected={isSelected} onSelect={toggleRow} />
        </span>
        {/* CONS-R2: the name is part of the row — a single click selects like files;
            double-click or Enter opens 分享详情. */}
        <button type="button" className="mp-share-row-name" title={record.name} tabIndex={-1}>
          <span className="mp-file-row-name-text">
            <span className="mp-file-row-name" title={record.name}>{record.name}</span>
            {record.fileCount !== null ? <span className="mp-file-row-secondary">{record.fileCount} 个文件</span> : null}
          </span>
        </button>
      </div>
    ) as ReactNode;
    const cells: ReactNode[] = [
      nameCell,
      formatListTime(record.createdAt ? Date.parse(record.createdAt) : null, (now?.() ?? new Date()).getTime()),
      statistic(record.viewCount), statistic(record.saveCount), statistic(record.followerCount),
      formatByteSize(record.sizeBytes, "file", "—"),
      <span className="mp-share-status" data-status={record.status}>{shareStatusLabel(record)}</span>,
      canRevoke && record.status === "active" ? <IconButton size="sm" className="mp-share-row-action"
        label={shareTexts.revokeRowAction(record.name)} onClick={(event) => { event.stopPropagation(); void issue([record], false, event.currentTarget); }}>
        <Icon name="ellipsis" size={16} />
      </IconButton> : null,
    ];
    return (
      // CON-R-1 (CONS-R5): rows are focusable and carry the selection state for AT, like
      // FileRow/TaskRow. The tabIndex also marks the row as list content for the shared
      // blank hooks, so a click/right-click on any cell never counts as blank (SEL-A02).
      <tr key={record.id} data-selected={isSelected} aria-selected={isSelected} tabIndex={0}
        ref={(el) => { if (el) rowRefs.current.set(record.id, el); else rowRefs.current.delete(record.id); }}
        onClick={(event: MouseEvent<HTMLTableRowElement>) => selectRow(record, {
          additive: event.ctrlKey || event.metaKey, range: event.shiftKey,
        })}
        // CONS-R2: double-click opens 分享详情; the two plain clicks already left the
        // selection on this row (single-select is idempotent).
        onDoubleClick={(event: MouseEvent<HTMLTableRowElement>) => openDetails(record, event.currentTarget)}
        onMouseDown={(event) => { if (event.shiftKey) event.preventDefault(); }}
        onContextMenu={(event: MouseEvent<HTMLTableRowElement>) => {
          // CONS-R4: any cell right-click is a row right-click. A selected row keeps the
          // bulk set; an unselected row collapses the selection to itself.
          event.preventDefault();
          if (!selectedIdSet.has(record.id)) setSelection({ selectedIds: [record.id], anchorId: record.id });
          setRowMenu({ record, anchor: event.currentTarget, x: event.clientX, y: event.clientY });
        }}
        onKeyDown={(event) => handleRowKeyDown(event, record)}>
        {cells.map((cell, index) => <td key={columns[index]!.heading || "actions"} className={columnClassName(columns[index]!)}>{cell}</td>)}
      </tr>
    );
  });

  const selectionGroups: readonly (readonly SelectionAction[])[] = [
    [{ id: "copy-links", icon: <Icon name="copy" />, label: "复制链接", onSelect: () => void batchCopy(), disabled: pending || !port.get }],
    [{ id: "revoke-shares", icon: <Icon name="unlink" />, label: shareTexts.revokeAction, tone: "danger", onSelect: () => void issue(selectedRecords), disabled: revokeBlocked }],
  ];

  const [blankContext, setBlankContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  // CONS-R3: blank left-click and Esc clear the selection; blank right-click only gives the
  // page menu (rows are excluded as list content via their tabIndex, so this never fires on them).
  const handleClearKey = useBlankClickClear(page, clearSelection);
  useBlankContextMenu(page, active, (anchor, x, y) => {
    clearSelection();
    setBlankContext({ anchor, x, y });
  });
  const clampMenuPosition = (x: number, y: number, width: number, height: number) => ({
    left: Math.max(8, Math.min(x, window.innerWidth - width)),
    top: Math.max(8, Math.min(y, window.innerHeight - height)),
  });

  return <div className="mp-shares-page mp-page" ref={page} onKeyDown={handleClearKey}>
    <PageHeader className="mp-share-page-header" title="我的分享"
      controls={<IconButton size="sm" className="mp-glass mp-lit mp-press" label="刷新" disabled={refreshing} onClick={() => void refresh()}>
        <Icon name="refresh" size={15} />
      </IconButton>}
      // TOP-R1: tools → actions → summary, the summary last (DESIGN-PREF-44).
      rightSlot={<div className="mp-header-end">
        {/* SEL-R2: the group toggle sits before the destructive actions and the summary. */}
        <SelectAllButton ids={visibleIds} selectedIds={selection.selectedIds}
          onChange={(ids) => setSelection({ selectedIds: [...ids], anchorId: null })}
          disabled={visibleIds.length === 0} />
        {selection.selectedIds.length > 0 ? <div className="mp-header-actions">
          <HeaderActionButton disabled={pending || !port.get} onClick={() => void batchCopy()}>
            <Icon name="copy" size={14} />
            <span>复制链接</span>
          </HeaderActionButton>
          <HeaderActionButton tone="danger" disabled={revokeBlocked} onClick={() => void issue(selectedRecords)}>
            <Icon name="unlink" size={14} />
            <span>{shareTexts.revokeAction}</span>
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
    {/* CONS-R10: a first-load failure without data is the shared centred failure state with 重试. */}
    {!load.page && load.status === "initial_error" ? <EmptyState icon="share" title={shareTexts.loadFailedTitle}
      description={resolveMessage(load.error?.messageKey ?? "share.load_failed")}
      action={<Button variant="primary" onClick={reload}><Icon name="retry" size={16} /><span>{shareTexts.retryAction}</span></Button>} /> : null}
    {load.page ? <div className="mp-share-table-wrap" onKeyDown={(event) => {
      if (handleListShortcut(event, { onSelectAll: selectAllLoaded, onDelete: revokeSelectionShortcut })) return;
      handleClearKey(event);
    }}>
      <table className="mp-share-table" aria-label="分享列表">
        <colgroup>
          {columns.map((column) => <col key={column.heading} className={column.compactHidden ? "mp-share-table-col--compact-hidden" : undefined} style={column.width ? { width: column.width } : undefined} />)}
        </colgroup>
        <thead><tr>{columns.map((column) => <th key={column.heading} scope="col" className={columnClassName(column)}>
          {column.heading || <span className="mp-sr-only">操作</span>}
        </th>)}</tr></thead>
        <tbody>{rows}</tbody>
      </table>
    </div> : null}
    {load.status === "ready" && !load.error && !rows.length ? <EmptyState icon="share" title="暂无分享" description="当前筛选下没有分享链接。" /> : null}
    <div ref={tail} data-pagination-status={load.status} className="mp-share-tail">
      {load.status === "appending" && load.page?.nextCursor ? <p role="status">正在加载更多…</p> : null}
      {load.status === "duplicate" ? <InlineNotice tone="warning" message="已停止加载重复的分享分页。" /> : null}
      {load.error && load.page ? <InlineNotice tone="error" message={resolveMessage(load.error.messageKey)} action={
        // CONS-R10: with data already shown, the failure keeps the inline notice; the retry
        // button label is the shared 重试 (CONS-R8).
        (load.status === "reload" || load.status === "refresh_error" || (load.status === "initial_error" && load.error.retry === "manual"))
          ? <Button variant="secondary" onClick={reload}>{shareTexts.retryAction}</Button>
          : load.status === "append_error" && load.error.retry === "manual"
            ? <Button variant="secondary" onClick={() => void fetch(load.page?.nextCursor ?? null)}>{shareTexts.retryAction}</Button>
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
      {/* CONS-R8: title names the object and the count; the confirm button repeats the one
          verb 取消分享; the dismiss button uses 保留 so closing never shares the action word. */}
      <header className="mp-dialog-header"><h2 id="mp-share-revoke-title">{shareTexts.revokeConfirmTitle(confirmation.records.length)}</h2></header>
      <div className="mp-dialog-body">
        <p className="mp-dialog-desc">{shareTexts.revokeConfirmBody}</p>
        <ul>{confirmation.records.map((record) => <li key={record.id}>{record.name}</li>)}</ul>
        {error ? <InlineNotice tone="error" message={resolveMessage(error.messageKey)} /> : null}
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" data-dialog-cancel disabled={pending}>{shareTexts.keepAction}</Button>
        {/* CONS-R13: the T4 confirm is the shared danger-tint secondary (light red), rightmost; 保留 stays plain. */}
        <Button variant="secondary" className="mp-btn--danger-tint" disabled={pending} onClick={() => void revoke()}>{shareTexts.revokeAction}</Button>
      </footer>
    </Dialog> : null}
    {notice ? <Toast message={notice} onDone={() => setNotice(null)} /> : null}
    {batch.length ? <BatchResultNotice results={batch}
      groupSucceededLabel={zhCN.files.batchSucceededLabel} groupFailedLabel={zhCN.files.batchFailedLabel}
      groupUnknownLabel={zhCN.files.batchUnknownLabel} retryFailedLabel={zhCN.files.retryFailedLabel}
      reconcileLabel={zhCN.files.reconcileLabel} closeLabel="关闭" onClose={() => { setBatch([]); setBatchError(null); }}
      onReconcile={receipt && !pending ? () => void reconcile() : undefined} /> : null}
    <ShareFeedback error={batchError} onReload={() => { reload(); setBatchError(null); setBatch([]); }} />
    {rowMenu ? (
      // CONS-R4/R6: the row menu reuses the bottom-bar descriptors (same names, same order,
      // same functions; 取消分享 stays permission-filtered like the bar button).
      <DriveMenu className="mp-context-menu" label="分享操作" anchor={rowMenu.anchor} dismissOnAnchorClick
        position={clampMenuPosition(rowMenu.x, rowMenu.y, 223, 96)}
        onClose={(restore) => { if (restore) rowMenu.anchor.focus({ preventScroll: true }); setRowMenu(null); }}>
        <SelectionActionMenuItems groups={selectionGroups} onSelect={(action) => {
          const anchor = rowMenu.anchor;
          // The contextmenu handler already narrowed the selection when the row was unselected,
          // so the menu always acts on the same set the header/bottom bar shows.
          const targets = selectedIdSet.has(rowMenu.record.id) ? selectedRecords : [rowMenu.record];
          setRowMenu(null);
          if (action.id === "copy-links") void batchCopy();
          else void issue(targets, false, anchor);
        }} />
      </DriveMenu>
    ) : null}
    {blankContext ? (
      <DriveMenu className="mp-context-menu" label="分享空白处操作" anchor={blankContext.anchor} dismissOnAnchorClick
        position={clampMenuPosition(blankContext.x, blankContext.y, 223, 80)}
        onClose={(restore) => { if (restore) blankContext.anchor.focus({ preventScroll: true }); setBlankContext(null); }}>
        <button type="button" role="menuitem" onClick={() => { setBlankContext(null); void refresh(); }}>
          <Icon name="refresh" size={16} />刷新
        </button>
      </DriveMenu>
    ) : null}
  </div>;
}

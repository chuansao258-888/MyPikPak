import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { ActionButton, BatchResultNotice, Button, EmptyState, ErrorState, FeedbackRegion, FilterChip, FilterChips, HeaderActionButton, Icon, IconButton, InlineNotice, LoadingState, PageHeader, SelectAllButton, SelectionActionBar, SelectionActionMenuItems, SelectionCircle, SelectionSummary, type IconName, type SelectionAction } from "../../components";
import { DriveMenu } from "../../components/DriveMenu";
import { Truncate } from "../../components/Truncate";
import { refreshCommand, selectAllCommand, useKeptScroll, usePagePanel } from "../../components/page";
import { PAGE_KEYS } from "../../components/shortcuts";
import { useBlankClickClear } from "../../components/useBlankClickClear";
import { formatByteSize, formatListTime } from "../../domain/format";
import { shareEntryVisual } from "../../domain/entryVisual";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { shareTexts, shares } from "../../locales/zh-CN/shares";
import type { BatchItemResult, DrivePortError } from "../files";
import { ShareDetailDialog } from "./dialogs/ShareDetailDialog";
import { ShareFeedback, shareError } from "./components/ShareFeedback";
import { useOptionalFeedback } from "../../components";
import { useSharePages } from "./hooks/useSharePages";
import { emptySelection, selectSharesEntry, type SharesSelection } from "./state/selection";
import { isValidShareLink, shareStatusLabel } from "./state/shareStatus";
import type { SessionChanged, ShareFilter, SharePort, ShareRecord } from "./state/types";

const filters = shares.filters;
const statistic = (value: number | null) => (value === null ? "—" : String(value));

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

function columnElement(column: ShareColumn) {
  const compactClass = column.compactHidden ? "mp-share-table-col--compact-hidden" : undefined;
  const colStyle = column.width ? { width: column.width } : undefined;
  return <col key={column.heading} className={compactClass} style={colStyle} />;
}

function headerCellElement(column: ShareColumn) {
  const label = column.heading ? column.heading : <span className="mp-sr-only">{shares.columns.actions}</span>;
  return <th key={column.heading} scope="col" className={columnClassName(column)}>{label}</th>;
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
  const [detail, setDetail] = useState<{ id: string; record: ShareRecord; origin: HTMLElement | null } | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  const [pending, setPending] = useState(false);
  const [issuing, setIssuing] = useState(false);
  const [notice, setNotice] = useState<{ tone: "success" | "error"; message: string } | null>(null);
  const [error, setError] = useState<DrivePortError | null>(null);
  const [batch, setBatch] = useState<{ key: number; results: BatchItemResult[] } | null>(null);
  const [batchError, setBatchError] = useState<DrivePortError | null>(null);
  const [revision, setRevision] = useState(0);
  const [refreshing, setRefreshing] = useState(false);
  const [removed, setRemoved] = useState<Set<string>>(() => new Set());
  const [rowMenu, setRowMenu] = useState<{ record: ShareRecord; anchor: HTMLElement; point: { x: number; y: number } | null } | null>(null);
  const feedback = useOptionalFeedback();
  const publishSuccess = useCallback((message: string) => {
    if (onPublishFeedback) onPublishFeedback(message);
    else if (feedback) feedback.publish({ kind: "success", tone: "success", message });
    else setNotice({ tone: "success", message });
  }, [feedback, onPublishFeedback]);
  const publishError = useCallback((message: string) => {
    if (feedback) feedback.publish({ kind: "error", tone: "error", message, region: "shares", replaceKey: "shares-page" });
    else setNotice({ tone: "error", message });
  }, [feedback]);
  const busy = useRef(false);
  const lifecycleRef = useRef({ mounted: true, active });
  lifecycleRef.current.active = active;
  useEffect(() => {
    lifecycleRef.current.mounted = true;
    return () => { lifecycleRef.current.mounted = false; };
  }, []);
  const confirmationRef = useRef<Confirmation | null>(null);
  confirmationRef.current = confirmation;
  const submittedConfirmationRef = useRef<Confirmation | null>(null);
  const revokeBatchSeqRef = useRef(0);
  const inFlightRevokeIdsRef = useRef(new Map<number, string[]>());
  const batchKey = useRef(0);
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
  useKeptScroll({ active, scopeKey: `${sessionId}:${filter}`, containerRef: page });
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
    publishSuccess(shareTexts.revokeSuccess);
  };

  // CONS-R2 (updated rule, table lists): the row body click only selects — plain single,
  // Ctrl toggle, Shift range, via the same selectSharesEntry as the badges. 分享详情 opens on
  // double-click, Enter or the name button, never on a plain click.
  const selectRow = useCallback((record: ShareRecord, modifiers: { additive: boolean; range: boolean }) => {
    setSelection((previous) => selectSharesEntry(visibleIdsRef.current, previous, record.id, modifiers));
  }, []);
  const openDetails = useCallback((record: ShareRecord, origin: HTMLElement) => {
    if (port.get) setDetail({ id: record.id, record, origin });
  }, [port]);

  // SEL-A03 (CONS-R2): the badge forwards its Shift state too, so icon Shift == body Shift.
  const toggleRow = useCallback((entryId: string, modifiers: { additive: boolean; range: boolean }) => {
    setSelection((previous) => selectSharesEntry(visibleIdsRef.current, previous, entryId, { additive: true, range: modifiers.range }));
  }, []);

  const issue = useCallback(async (records: ShareRecord[], reconfirm = false, origin: HTMLElement | null = null) => {
    if (!port.issueConfirmation || busy.current) return;
    busy.current = true;
    setIssuing(true);
    setPending(true);
    setDetail(null);
    setConfirmation({ records, token: null, reconfirm, origin });
    setError(null);
    try {
      const result = await port.issueConfirmation({ expectedSessionId: sessionId, shareIds: records.map((record) => record.id) });
      setConfirmation({ records, token: result.confirmationToken, reconfirm, origin });
    } catch (failure) {
      setError(shareError(failure, sessionId, onSessionChanged));
    } finally { busy.current = false; setIssuing(false); setPending(inFlightRevokeIdsRef.current.size > 0); }
  }, [port, sessionId, onSessionChanged]);

  const revoke = async () => {
    const activeConfirm = confirmation;
    if (!activeConfirm || !port.revoke || submittedConfirmationRef.current === activeConfirm) return;
    if (!activeConfirm.token) { void issue(activeConfirm.records, activeConfirm.reconfirm, activeConfirm.origin); return; }
    submittedConfirmationRef.current = activeConfirm;
    const batchId = ++revokeBatchSeqRef.current;
    const ids = activeConfirm.records.map((record) => record.id);
    const idSet = new Set(ids);
    inFlightRevokeIdsRef.current.set(batchId, ids);
    setPending(true);
    setError(null);
    // UX-01 / CONS-R7 (CON-P-3): the confirmed rows disappear in the same frame the
    // confirmation is accepted; a failure below rolls them back in-page.
    setRemoved((previous) => new Set([...previous, ...ids]));
    setSelection((previous) => ({
      selectedIds: previous.selectedIds.filter((id) => !idSet.has(id)),
      anchorId: previous.anchorId && idSet.has(previous.anchorId) ? null : previous.anchorId,
    }));
    // CONS-R7: the dialog closes with the rows; a failure below reopens it with the error.
    const token = activeConfirm.token;
    setConfirmation(null);
    try {
      const { results } = await port.revoke({ expectedSessionId: sessionId, confirmationToken: token });
      inFlightRevokeIdsRef.current.delete(batchId);
      const stillInFlight = new Set<string>();
      for (const otherIds of inFlightRevokeIdsRef.current.values()) {
        for (const id of otherIds) stillInFlight.add(id);
      }
      const succeeded = new Set(results.filter((item) => item.outcome === "succeeded").map((item) => item.entryId));
      const rolledBack = ids.filter((id) => !succeeded.has(id) && !stillInFlight.has(id));
      if (rolledBack.length) setRemoved((previous) => { const next = new Set(previous); rolledBack.forEach((id) => next.delete(id)); return next; });
      if (succeeded.size) publishSuccess(shareTexts.revokeSuccess);
      setBatchError(null);
      if (results.some((item) => item.outcome !== "succeeded")) setBatch({ key: ++batchKey.current, results });
      reload();
    } catch (failure) {
      inFlightRevokeIdsRef.current.delete(batchId);
      const stillInFlight = new Set<string>();
      for (const otherIds of inFlightRevokeIdsRef.current.values()) {
        for (const id of otherIds) stillInFlight.add(id);
      }
      const restoreIds = ids.filter((id) => !stillInFlight.has(id));
      const parsed = shareError(failure, sessionId, onSessionChanged);
      const invalidated = parsed.code === "confirmation_invalidated";
      // UX-01: rollback on failure — rows (and their selection) return.
      if (restoreIds.length > 0) {
        setRemoved((previous) => { const next = new Set(previous); restoreIds.forEach((id) => next.delete(id)); return next; });
        setSelection((previous) => ({
          selectedIds: [...previous.selectedIds, ...restoreIds.filter((id) => !previous.selectedIds.includes(id))],
          anchorId: previous.anchorId,
        }));
      }
      const reason = resolveMessage(parsed.messageKey);
      const anyDialogOpen = typeof document !== "undefined"
        && document.querySelector("dialog[open], [role='dialog']") !== null;
      const canShowInPage = lifecycleRef.current.mounted && lifecycleRef.current.active;
      if (invalidated && canShowInPage && confirmationRef.current === null && !anyDialogOpen) {
        setError(parsed);
        setConfirmation({ records: activeConfirm.records, token: null, reconfirm: invalidated, origin: activeConfirm.origin });
        reload();
      } else if (!invalidated && canShowInPage) {
        // A definite failure restores the rows and reports through the T3 notice.
        setError(null);
        publishError(reason);
      } else {
        setError(null);
        feedback?.publish({
          kind: "error",
          tone: "error",
          region: "app",
          replaceKey: `shares-revoke:${batchId}`,
          message: shareTexts.revokeFailedCount(ids.length, reason),
        });
        if (invalidated && lifecycleRef.current.mounted) reload();
      }
    } finally {
      inFlightRevokeIdsRef.current.delete(batchId);
      setPending(busy.current || inFlightRevokeIdsRef.current.size > 0);
    }
  };

  const receipt = batch?.results.find((item) => item.outcome === "unknown" && item.operationId)?.operationId;
  const reconcile = async () => {
    if (!receipt || !batch || busy.current) return;
    busy.current = true;
    setPending(true);
    setBatchError(null);
    try {
      const outcome = await port.reconcile({ expectedSessionId: sessionId, mutationReceiptId: receipt });
      removeSucceeded(outcome.results.filter((item) => batch.results.some((old) =>
        old.entryId === item.entryId && old.outcome === "unknown")));
      setBatch(outcome.results.every((item) => item.outcome === "succeeded") ? null : { key: batch.key, results: outcome.results });
      reload();
    } catch (failure) {
      setBatchError(shareError(failure, sessionId, onSessionChanged));
    } finally { busy.current = false; setPending(inFlightRevokeIdsRef.current.size > 0); }
  };

  const { visible, visibleCounts } = useMemo(() => {
    const visible: ShareRecord[] = [];
    const visibleCounts = load.page?.counts ? { ...load.page.counts } : null;
    for (const record of load.page?.items ?? []) {
      if (!removed.has(record.id)) {
        visible.push(record);
      } else if (visibleCounts) {
        visibleCounts.all = Math.max(0, visibleCounts.all - 1);
        if (record.status === "active" || record.status === "expired") {
          visibleCounts[record.status] = Math.max(0, visibleCounts[record.status] - 1);
        }
      }
    }
    return { visible, visibleCounts };
  }, [load.page, removed]);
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
  // FB-14: 取消分享 applies to every share row regardless of status.
  const revokeBlocked = !canRevoke || selectedRecords.length === 0;
  // FB-15: only active rows carry a usable link.
  const selectedCopyable = useMemo(
    () => selectedRecords.filter((record) => isValidShareLink(record.status)),
    [selectedRecords],
  );
  const copyBlocked = pending || !port.get || selectedCopyable.length === 0;

  // SHR-UI-R6: batch copy joins one link (and its password) per line through copyLink.
  const batchCopy = async (records?: ShareRecord[]) => {
    if (busy.current || !port.get) return;
    const targets = (records ?? selectedCopyable).filter((record) => isValidShareLink(record.status));
    if (!targets.length) return;
    busy.current = true;
    setPending(true);
    try {
      const details = await Promise.all(targets
        .map((record) => port.get!({ shareId: record.id, expectedSessionId: sessionId })));
      const text = details.map((item) => (item.passcode ? shares.shareUrlWithPasscode(item.shareUrl, item.passcode) : item.shareUrl)).join("\n");
      const { copied } = await port.copyLink({ expectedSessionId: sessionId, shareUrl: text, passcode: null });
      if (copied) publishSuccess(shares.copied);
      else publishError(shares.copyFailed);
    } catch (failure) {
      publishError(shares.copyFailed);
      setError(shareError(failure, sessionId, onSessionChanged));
    } finally { busy.current = false; setPending(inFlightRevokeIdsRef.current.size > 0); }
  };

  const clearSelection = () => setSelection(emptySelection);
  const selectIds = (ids: readonly string[]) => setSelection({ selectedIds: [...ids], anchorId: null });
  // CONS-R5: Delete runs the same function as the bottom-bar 取消分享 (opens the T4 confirm, CONS-R6).
  const revokeSelectionShortcut = useCallback(() => {
    if (revokeBlocked || !selectedRecords.length) return;
    void issue(selectedRecords);
  }, [revokeBlocked, selectedRecords, issue]);

  // FB-17: one shared column template for <th> and <td> (same width, alignment and padding).
  const columns: ShareColumn[] = [
    // SEL-R2: the superseded header checkbox is gone; the group toggle lives in the header.
    { heading: shares.columns.name, align: "start" },
    { heading: shares.columns.views, align: "end", width: 72, numeric: true },
    { heading: shares.columns.saves, align: "end", width: 72, numeric: true },
    { heading: shares.columns.followers, align: "end", width: 88, numeric: true, compactHidden: true },
    { heading: shares.columns.size, align: "end", width: 96, numeric: true },
    { heading: shares.columns.modifiedAt, align: "start", width: 132, numeric: true },
    { heading: shares.columns.status, align: "start", width: 116 },
    { heading: "", align: "end", width: 56 },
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
    const modifiedSource = record.modifiedAt ?? record.createdAt;
    const modifiedText = formatListTime(modifiedSource ? Date.parse(modifiedSource) : null, (now?.() ?? new Date()).getTime());
    const viewText = statistic(record.viewCount);
    const saveText = statistic(record.saveCount);
    const followerText = statistic(record.followerCount);
    const sizeText = formatByteSize(record.sizeBytes, "file", "—");
    const statusText = shareStatusLabel(record);
    // SEL-R1: the badge overlays the icon tile as a sibling of the name button, so no button
    // nests; the badge click toggles additively and the row click single-selects (CONS-R2).
    const nameCell = (
      <div className="mp-share-row-name-cell">
        <span className="mp-selection-tile">
          <span className={`mp-type-tile mp-tile-${visual.tileClass}`} aria-hidden="true">
            <Icon name={visual.icon} size={18} />
          </span>
          <SelectionCircle badge entryId={record.id} name={record.name} label={zhCN.shell.components.selectItem(record.name)} selected={isSelected} onSelect={toggleRow} />
        </span>
        {/* CONS-R2: the name is part of the row — a single click selects like files;
            double-click or Enter opens 分享详情. */}
        <ActionButton intent="row" className="mp-share-row-name" title={record.name} tabIndex={-1}>
          <span className="mp-file-row-name-text">
            <span className="mp-file-row-name mp-text-truncate" title={record.name}>{record.name}</span>
            {record.fileCount !== null ? <span className="mp-file-row-secondary">{shares.fileCount(record.fileCount)}</span> : null}
          </span>
        </ActionButton>
      </div>
    ) as ReactNode;
    // FB-17: truncation lives on an inner element, never on the table cell itself.
    const cells: ReactNode[] = [
      nameCell,
      <Truncate as="span" className="mp-share-cell-text" text={viewText} />,
      <Truncate as="span" className="mp-share-cell-text" text={saveText} />,
      <Truncate as="span" className="mp-share-cell-text" text={followerText} />,
      <Truncate as="span" className="mp-share-cell-text" text={sizeText} />,
      <Truncate as="span" className="mp-share-cell-text" text={modifiedText} />,
      <span className="mp-share-status" data-status={record.status}>
        <Truncate as="span" className="mp-share-status-text" text={statusText} />
      </span>,
      // FB-14/15: every row carries the trailing menu trigger; it never revokes directly.
      <IconButton size="sm" className="mp-share-row-action" pending={pending}
        label={shareTexts.rowActions(record.name)} aria-haspopup="menu"
        aria-expanded={rowMenu?.record.id === record.id}
        onClick={(event) => {
          event.stopPropagation();
          setRowMenu({ record, anchor: event.currentTarget, point: null });
        }}>
        <Icon name="ellipsis" size={16} />
      </IconButton>,
    ];
    const cellTitles: (string | undefined)[] = [
      record.name, viewText, saveText, followerText, sizeText, modifiedText, statusText, undefined,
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
          setRowMenu({ record, anchor: event.currentTarget, point: { x: event.clientX, y: event.clientY } });
        }}
        onKeyDown={(event) => handleRowKeyDown(event, record)}>
        {cells.map((cell, index) => (
          <td key={columns[index]!.heading || "actions"} className={columnClassName(columns[index]!)} title={cellTitles[index]}>{cell}</td>
        ))}
      </tr>
    );
  });

  const selectionGroups: readonly (readonly SelectionAction[])[] = [
    [{ id: "copy-links", icon: <Icon name="copy" />, label: shares.copyLink, onSelect: () => void batchCopy(selectedCopyable), disabled: copyBlocked }],
    [{ id: "revoke-shares", icon: <Icon name="unlink" />, label: shareTexts.revokeAction, tone: "danger", onSelect: () => void issue(selectedRecords), disabled: revokeBlocked }],
  ];
  // FB-14/15: the row menu follows the same state rules — 复制链接 is omitted for an
  // invalid single row and disabled for a batch with no active row; 取消分享 stays.
  const rowMenuTargets = rowMenu ? (selectedIdSet.has(rowMenu.record.id) ? selectedRecords : [rowMenu.record]) : [];
  const rowMenuCopyable = rowMenuTargets.filter((record) => isValidShareLink(record.status));
  const rowMenuShowCopy = rowMenuTargets.length > 1 || (rowMenuTargets[0] !== undefined && isValidShareLink(rowMenuTargets[0].status));
  const rowMenuGroups: readonly (readonly SelectionAction[])[] = rowMenu ? [
    ...(rowMenuShowCopy ? [[{
      id: "copy-links", icon: <Icon name="copy" />, label: shares.copyLink,
      disabled: pending || !port.get || rowMenuCopyable.length === 0,
      onSelect: () => { setRowMenu(null); void batchCopy(rowMenuCopyable); },
    }]] : []),
    [{
      id: "revoke-shares", icon: <Icon name="unlink" />, label: shareTexts.revokeAction, tone: "danger",
      disabled: pending || !canRevoke || rowMenuTargets.length === 0,
      onSelect: () => {
        const anchor = rowMenu.anchor;
        setRowMenu(null);
        void issue(rowMenuTargets, false, anchor);
      },
    }],
  ] : [];

  // CONS-R3: blank left-click and Esc clear the selection; the page menu never touches it (RCM-4).
  const handleClearKey = useBlankClickClear(page, clearSelection);
  const pageMenu = usePagePanel({
    page, active, menuLabel: shares.blankActionsAria,
    commands: [
      refreshCommand({ label: shares.refresh, disabled: refreshing, onSelect: () => void refresh() }),
      selectAllCommand({ ids: visibleIds, selectedIds: selection.selectedIds, onChange: selectIds, label: zhCN.shell.components.selectAllLabel }),
    ],
    selection: { count: selection.selectedIds.length, onDelete: revokeSelectionShortcut },
  });

  const appending = load.status === "appending";
  const columnDefs = columns.map(columnElement);
  const headerCells = columns.map(headerCellElement);
  const empty = load.status === "ready" && !load.error && rows.length === 0;

  return <div className="mp-shares-page mp-page" ref={page} onKeyDown={handleClearKey}>
    <PageHeader className="mp-share-page-header" title={shares.title}
      controls={<IconButton size="sm" className="mp-glass mp-lit mp-press" label={shares.refresh} shortcut={PAGE_KEYS.refresh} pending={refreshing} onClick={() => void refresh()}>
        <Icon name="refresh" size={15} />
      </IconButton>}
      // TOP-R1: tools → actions → summary, the summary last (DESIGN-PREF-44).
      rightSlot={<div className="mp-header-end">
        {/* SEL-R2: the group toggle sits before the destructive actions and the summary. */}
        <SelectAllButton ids={visibleIds} selectedIds={selection.selectedIds} label={zhCN.shell.components.selectAllLabel}
          onChange={selectIds} disabled={visibleIds.length === 0} />
        {selection.selectedIds.length > 0 ? <div className="mp-header-actions">
          <HeaderActionButton pending={pending} disabled={copyBlocked} onClick={() => void batchCopy(selectedCopyable)}>
            <Icon name="copy" size={14} />
            <span>{shares.copyLink}</span>
          </HeaderActionButton>
          <HeaderActionButton tone="danger" pending={issuing} disabled={revokeBlocked} onClick={() => void issue(selectedRecords)}>
            <Icon name="unlink" size={14} />
            <span>{shareTexts.revokeAction}</span>
          </HeaderActionButton>
        </div> : null}
        <SelectionSummary count={selection.selectedIds.length} text={zhCN.files.selectionCountText(selection.selectedIds.length)}
          clearLabel={zhCN.bubble.clearSelection} onClear={clearSelection} />
      </div>}
      filters={<FilterChips ariaLabel={shares.filterAria}>
        {(Object.keys(filters) as ShareFilter[]).map((key) => <FilterChip className="mp-press"
          selected={filter === key} key={key} onClick={() => {
            if (key === filter) return;
            const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
            if (scroll) scroll.scrollTop = 0;
            setFilter(key);
          }}>
          {filters[key]}{visibleCounts ? ` ${visibleCounts[key]}` : ""}
        </FilterChip>)}
      </FilterChips>} />
    <div className="mp-page-canvas">
    <FeedbackRegion id="shares" />
    {load.status === "loading" ? <LoadingState label={shares.loading} showLabel /> : null}
    {/* CONS-R10: a first-load failure without data is the shared centred failure state with 重试. */}
    {!load.page && load.status === "initial_error" ? <ErrorState title={shareTexts.loadFailedTitle}
      description={load.error && load.error.messageKey !== "share.load_failed"
        ? resolveMessage(load.error.messageKey) : shareTexts.loadFailedDescription}
      retryLabel={shareTexts.retryAction} onRetry={reload} /> : null}
    {/* UI-46: without a share there is no head of a table either; the empty state has the place of the other states. */}
    {load.page && !empty ? <div className="mp-share-table-wrap" onKeyDown={handleClearKey}>
      <table className="mp-share-table" aria-label={shares.listAria}>
        <colgroup>{columnDefs}</colgroup>
        <thead><tr>{headerCells}</tr></thead>
        <tbody>{rows}</tbody>
      </table>
    </div> : null}
    {empty ? <EmptyState icon="share" title={shares.emptyTitle} description={shares.emptyDesc} /> : null}
    <div ref={tail} data-pagination-status={load.status} className="mp-share-tail">
      {load.status === "appending" && load.page?.nextCursor ? <p role="status">{shares.loadingMore}</p> : null}
      {load.status === "duplicate" ? <InlineNotice tone="warning" message={shares.duplicateNotice} /> : null}
      {load.error && load.page ? <InlineNotice tone="error" message={resolveMessage(load.error.messageKey)} action={
        // CONS-R10: with data already shown, the failure keeps the inline notice; the retry
        // button label is the shared 重试 (CONS-R8).
        (load.status === "reload" || load.status === "refresh_error" || (load.status === "initial_error" && load.error.retry === "manual"))
          ? <Button variant="secondary" onClick={reload}>{shareTexts.retryAction}</Button>
          : load.status === "append_error" && load.error.retry === "manual"
            ? <Button variant="secondary" pending={appending} onClick={() => void fetch(load.page?.nextCursor ?? null)}>{shareTexts.retryAction}</Button>
            : undefined
      } /> : null}
      {load.status === "ready" && load.page?.nextCursor ? (
        <ActionButton intent="row" className="mp-sr-only mp-share-tail-button" onFocus={() => void fetch(load.page!.nextCursor)}
          onClick={() => void fetch(load.page!.nextCursor)}>{shares.loadMore}</ActionButton>
      ) : null}
    </div>
    </div>
    <SelectionActionBar menuLabel={zhCN.shell.components.selectionMenuLabel} open={selection.selectedIds.length > 0} groups={selectionGroups} />
    {detail ? <ShareDetailDialog key={detail.id} id={detail.id} initialRecord={detail.record} sessionId={sessionId} port={port} now={now}
      originElement={detail.origin}
      onClose={() => setDetail(null)} onChanged={reload} onSessionChanged={onSessionChanged}
      onRevoke={canRevoke ? (record) => void issue([record]) : undefined} /> : null}
    {confirmation ? <ConfirmDialog open tier="destructive"
      className="mp-share-dialog mp-share-revoke mp-dialog-panel--alert"
      title={shareTexts.revokeConfirmTitle(confirmation.records.length)}
      body={<>
        {/* CONS-R8: title names the object and the count; the confirm button repeats the one
            verb 取消分享; the dismiss button uses 保留 so closing never shares the action word. */}
        <p className="mp-dialog-desc">{shareTexts.revokeConfirmBody}</p>
        <ul>{confirmation.records.map((record) => <li key={record.id}>{record.name}</li>)}</ul>
        {error ? <InlineNotice tone="error" message={resolveMessage(error.messageKey)} /> : null}
      </>}
      confirmLabel={shareTexts.revokeAction}
      cancelLabel={shareTexts.keepAction}
      originElement={confirmation.origin}
      onConfirm={() => void revoke()}
      onClose={() => setConfirmation(null)}
    /> : null}
    {notice ? <InlineNotice tone={notice.tone} message={notice.message} /> : null}
    {batch ? <BatchResultNotice key={batch.key} results={batch.results}
      groupSucceededLabel={zhCN.files.batchSucceededLabel} groupFailedLabel={zhCN.files.batchFailedLabel} groupSkippedLabel={zhCN.shell.components.batchSkipped}
      groupUnknownLabel={zhCN.files.batchUnknownLabel} retryFailedLabel={zhCN.files.retryFailedLabel}
      reconcileLabel={zhCN.files.reconcileLabel} closeLabel={shares.detail.close} onClose={() => { setBatch(null); setBatchError(null); }}
      onReconcile={receipt && !pending ? () => void reconcile() : undefined} /> : null}
    <ShareFeedback error={batchError} onReload={() => { reload(); setBatchError(null); setBatch(null); }} />
    {rowMenu ? (
      // CONS-R4/R6: the row menu reuses the bottom-bar descriptors (same names, same order,
      // same functions; 取消分享 stays permission-filtered like the bar button).
      <DriveMenu className="mp-context-menu" label={shares.actionsAria} anchor={rowMenu.anchor} dismissOnAnchorClick
        placement={rowMenu.point ? "bottom-start" : "bottom-end"} point={rowMenu.point}
        onClose={(restore) => { if (restore) rowMenu.anchor.focus({ preventScroll: true }); setRowMenu(null); }}>
        <SelectionActionMenuItems groups={rowMenuGroups} />
      </DriveMenu>
    ) : null}
    {pageMenu}
  </div>;
}

import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  Button, EmptyState, Icon, InlineNotice, LoadingState, PageHeader, SelectAllButton, SelectionActionBar,
  SelectionSummary, SpaceNotice, type SelectionAction,
} from "../../../components";
import { FilterChip, FilterChips } from "../../../components/FilterChips";
import { usePagePanel } from "../../../components/page";
import { selectAllCommand } from "../../../components/page/pageCommands";
import { useBlankClickClear } from "../../../components/useBlankClickClear";
import { useNarrowerThan } from "../../../components/useNarrowerThan";
import { useTaskListNavigation } from "../../../components/useTaskListNavigation";
import { useWindowedList } from "../../../components/useWindowedList";
import { driveSpaceCode } from "../../../domain/driveSpace";
import { formatCount } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import { CandidateDialog } from "../components/CandidateDialog";
import { SiteCheckNotice } from "../components/SiteCheckNotice";
import { failedRows, needsCheck, rowFailed } from "../components/scrapeResult";
import { libraryWorkLabel, workUnread } from "../domain/workLabel";
import { ScrapeStopDialog } from "../components/ScrapeStopDialog";
import { useScrapeJobActions, useScrapeJobState } from "../scrapeJob";
import { ScrapeSummaryCard } from "./ScrapeSummaryCard";
import { ScrapeTaskRow } from "./ScrapeTaskRow";
import { useScrapeRows, type ScrapeChip } from "./useScrapeRows";
import "./scrape-page.css";

const text = zhCN.library.scrape;
const ROW_HEIGHT = 56;
const FULL_SELECTION_WIDTH = 840;
const CHIPS: readonly ScrapeChip[] = ["all", "writable", "choose", "unmatched", "written"];

export interface ScrapePageProps {
  /** SCT-1: the control with the segments of 传输. */
  segments?: ReactNode;
  initialFilter?: ScrapeChip;
  onFilterChange?: (filter: ScrapeChip) => void;
  onPageReady?: (page: HTMLElement | null) => void;
  onGoToLibrary: () => void;
}

// reuse-ignore: the page composes SelectionActionBar and the other shared list parts.
export function ScrapePage({ segments, initialFilter = "all", onFilterChange, onPageReady, onGoToLibrary }: ScrapePageProps) {
  const actions = useScrapeJobActions();
  const ready = useScrapeJobState((state) => state.ready);
  const sessionId = useScrapeJobState((state) => state.sessionId);
  const libraryPort = useScrapeJobState((state) => state.libraryPort);
  const jobId = useScrapeJobState((state) => state.jobId);
  const rows = useScrapeJobState((state) => state.rows);
  const writes = useScrapeJobState((state) => state.writes);
  const unfinished = useScrapeJobState((state) => state.unfinished);
  const eligible = useScrapeJobState((state) => state.eligible);
  const writable = useScrapeJobState((state) => state.writable);
  const names = useScrapeJobState((state) => state.names);
  const lookup = useScrapeJobState((state) => state.lookup);
  const loadingList = useScrapeJobState((state) => state.loadingList);
  const error = useScrapeJobState((state) => state.error);
  const overwrite = useScrapeJobState((state) => state.overwrite);
  const busy = useScrapeJobState((state) => state.busy);
  const retrying = useScrapeJobState((state) => state.retrying);
  const siteCheck = useScrapeJobState((state) => state.siteCheck);
  const siteCheckNeeded = useScrapeJobState((state) => state.siteCheckNeeded);

  const [chip, setChip] = useState<ScrapeChip>(initialFilter);
  const [selection, setSelection] = useState<readonly string[]>([]);
  const [choosing, setChoosing] = useState<{ folderId: string; anchor: HTMLElement } | null>(null);
  const [asking, setAsking] = useState<"stop" | "discard" | null>(null);

  const { items, counts } = useScrapeRows({ rows, writes, unfinished, eligible, chip });
  const visibleIds = useMemo(() => items.map((item) => item.folderId), [items]);
  // CONS-R1: only what the chip shows is selected.
  const selectedIds = useMemo(() => {
    if (!selection.length) return selection;
    const visible = new Set(visibleIds);
    return selection.filter((id) => visible.has(id));
  }, [selection, visibleIds]);
  useEffect(() => { if (selectedIds.length !== selection.length) setSelection(selectedIds); }, [selectedIds, selection]);
  const selected = useMemo(() => new Set(selectedIds), [selectedIds]);
  const writeIds = useMemo(() => {
    const ids = writable.map((row) => row.work.folderId);
    return selected.size ? ids.filter((id) => selected.has(id)) : ids;
  }, [writable, selected]);

  const page = useRef<HTMLDivElement>(null);
  const windowed = useWindowedList(items.length, ROW_HEIGHT);
  const navigation = useTaskListNavigation(visibleIds, windowed.scrollToIndex);
  const navigationRef = useRef(navigation);
  navigationRef.current = navigation;
  // The rows are memoised: what they get must stay the same function.
  const onArrowNav = useCallback((id: string, direction: "next" | "prev") => navigationRef.current.handleArrowNav(id, direction), []);
  const itemRefCache = useRef(new Map<string, (element: HTMLElement | null) => void>());
  const itemRef = (id: string) => {
    let ref = itemRefCache.current.get(id);
    if (!ref) {
      ref = (element) => navigationRef.current.registerRef(id)(element);
      itemRefCache.current.set(id, ref);
    }
    return ref;
  };
  const onSelect = useCallback((id: string, additive: boolean) => setSelection((current) =>
    !additive ? [id] : current.includes(id) ? current.filter((other) => other !== id) : [...current, id]), []);
  const onChoose = useCallback((folderId: string, anchor: HTMLElement) => setChoosing({ folderId, anchor }), []);

  const clearSelection = () => setSelection([]);
  const handleClearKey = useBlankClickClear(page, clearSelection, selectedIds.length > 0);
  const compact = useNarrowerThan(page, FULL_SELECTION_WIDTH);
  const pageMenu = usePagePanel({
    page, menuLabel: zhCN.transfers.blankMenuLabel,
    commands: [selectAllCommand({ ids: visibleIds, selectedIds, onChange: setSelection, label: zhCN.shell.components.selectAllLabel })],
    selection: { count: selectedIds.length },
  });

  useEffect(() => { onPageReady?.(page.current); }, [onPageReady]);
  // SCT-8: the results are read when the list is shown; `ready` covers a page that came before its host.
  useEffect(() => { void actions.loadResults(); }, [actions, ready]);
  const shownIds = visibleIds.slice(windowed.start, windowed.end);
  const shownKey = shownIds.join("\n");
  useEffect(() => { if (shownKey) actions.nameVisible(shownKey.split("\n")); }, [actions, ready, shownKey, names]);

  const write = () => {
    void actions.commitWorks(writeIds);
    clearSelection();
  };
  // LIB-B33: without a waiting result there is nothing to ask about.
  const ask = (action: "stop" | "discard") => (lookup.dropCount ? setAsking(action) : void actions.stopPreview());

  const failed = useMemo(() => failedRows(rows, unfinished), [rows, unfinished]);
  const checkCount = useMemo(() => rows.filter(needsCheck).length, [rows]);
  const showSiteCheck = checkCount > 0 || (siteCheckNeeded && rows.length > 0);
  const notFound = failed.some((row) => row.outcome?.kind === "not_found");
  const space = useMemo(() => {
    for (const op of unfinished) {
      const code = driveSpaceCode(op.error);
      if (code) return code;
    }
    return null;
  }, [unfinished]);
  const unfinishedButtons = unfinished.length > 1 ? <>
    <Button variant="secondary" size="sm" pending={busy} onClick={() => void actions.retryAllOps()}>{text.retryAll}</Button>
    <Button variant="ghost" size="sm" pending={busy} onClick={() => void actions.discardAllOps()}>{text.discardAll}</Button>
  </> : undefined;

  const choosingRow = choosing ? rows.find((row) => row.work.folderId === choosing.folderId) : undefined;
  const choices = choosingRow?.outcome?.kind === "ambiguous" ? choosingRow.outcome.value : null;
  const choosingCode = choosingRow
    ? choosingRow.detail?.code || choosingRow.work.manualCode || choosingRow.work.code
      || libraryWorkLabel(names.get(choosingRow.work.folderId) ?? choosingRow.work)
    : "";
  useEffect(() => { if (choosing && !choices) setChoosing(null); }, [choosing, choices]);
  const reading = !counts.all && (loadingList || (lookup.visible && !error));
  const selectionActions: SelectionAction[][] = [[{
    id: "write", icon: <Icon name="upload" />, label: text.commitCount(writeIds.length), disabled: !writeIds.length, onSelect: write,
  }]];

  return (
    <div ref={page} className="mp-scrape-page mp-page">
      <PageHeader
        title={zhCN.transfers.title}
        controls={segments}
        controlsPlacement="start"
        rightSlot={<div className="mp-header-end">
          <div className="mp-header-actions" role="group" aria-label={text.listAria}>
            {visibleIds.length > 0 && <SelectAllButton ids={visibleIds} selectedIds={selectedIds} label={zhCN.shell.components.selectAllLabel}
              onChange={setSelection} />}
          </div>
          <SelectionSummary count={selectedIds.length}
            text={compact ? formatCount(selectedIds.length) : zhCN.transfers.selectionCountText(selectedIds.length)}
            ariaLabel={zhCN.transfers.selectionCountText(selectedIds.length)} clearLabel={zhCN.bubble.clearSelection}
            onClear={clearSelection} />
        </div>}
        filters={<FilterChips ariaLabel={text.chipsAria}>
          {CHIPS.map((item) => (
            <FilterChip key={item} selected={chip === item} className="mp-press"
              onClick={() => { setChip(item); onFilterChange?.(item); }}>
              {`${text.chips[item]} ${formatCount(counts[item])}`}
            </FilterChip>
          ))}
        </FilterChips>}
      />
      <div className="mp-page-canvas">
        <ScrapeSummaryCard count={writeIds.length} onWrite={write} onAsk={ask} />
        {unfinished.length || failed.length > 1 || showSiteCheck || (error && !space) ? (
          <div className="mp-scrape-page-lines">
            {space ? (
              <SpaceNotice code={space} labels={zhCN.driveSpace} undone={zhCN.driveSpace.undone.works(unfinished.length)}>
                {(message, viewSpace) => <InlineNotice tone="error" message={message} action={<>{viewSpace}{unfinishedButtons}</>} />}
              </SpaceNotice>
            ) : unfinished.length ? (
              <InlineNotice tone="warning" message={text.unfinishedCount(unfinished.length)} action={unfinishedButtons} />
            ) : null}
            {failed.length > 1 ? (
              <InlineNotice tone="warning" message={notFound ? text.unmatchedCount(failed.length) : text.failedCount(failed.length)}
                action={<Button variant="secondary" size="sm" pending={busy}
                  onClick={() => void actions.retryPreview(failed.map((row) => row.work.folderId))}>{text.retryAll}</Button>} />
            ) : null}
            {showSiteCheck && <SiteCheckNotice count={checkCount} needed={siteCheckNeeded} state={siteCheck} onOpen={actions.openSiteCheck} />}
            {error && !space ? <InlineNotice tone="error" message={error} /> : null}
          </div>
        ) : null}

        {reading ? <LoadingState label={text.reading} showLabel /> : !counts.all ? (
          <EmptyState icon="collection" title={text.emptyTitle} description={text.emptyDescription}
            action={<Button variant="secondary" onClick={onGoToLibrary}>{text.goLibrary}</Button>} />
        ) : !items.length ? (
          <EmptyState icon="collection" title={text.emptyChip} description={text.emptyChipDescription} />
        ) : (
          <div ref={windowed.ref} style={windowed.style} className="mp-task-list mp-glass-panel" role="listbox"
            aria-multiselectable="true" aria-label={text.listAria} onFocusCapture={navigation.handleFocusCapture}
            onKeyDown={(event) => {
              handleClearKey(event);
              if (event.key !== "Home" && event.key !== "End") return;
              event.preventDefault();
              const index = event.key === "End" ? items.length - 1 : 0;
              const id = visibleIds[index]!;
              const element = navigation.itemRefs.current.get(id);
              if (element) element.focus();
              else {
                windowed.scrollToIndex(index);
                requestAnimationFrame(() => navigationRef.current.itemRefs.current.get(id)?.focus());
              }
            }}>
            {items.slice(windowed.start, windowed.end).map(({ folderId, kind, row, op }) => (
              <ScrapeTaskRow key={folderId} folderId={folderId} kind={kind} row={row} op={op}
                work={names.get(folderId) ?? row?.work} unread={workUnread(names, folderId, row?.work)} selected={selected.has(folderId)} overwrite={overwrite}
                siteCheck={siteCheck}
                busy={busy && (kind === "unfinished" || (kind === "lookup" && rowFailed(row!)))} retrying={op !== undefined && retrying === op.opId}
                actions={actions} itemRef={itemRef(folderId)} onSelect={onSelect} onArrowNav={onArrowNav} onChoose={onChoose} />
            ))}
          </div>
        )}
        {choosing && choices ? (
          <CandidateDialog
            open
            sessionId={sessionId ?? ""}
            jobId={jobId}
            folderId={choosing.folderId}
            code={choosingCode}
            candidates={choices}
            port={libraryPort}
            originElement={choosing.anchor}
            onClose={() => setChoosing(null)}
            onLeaveOut={() => actions.leaveOut(choosing.folderId)}
            onChoose={(choice) => {
              navigation.itemRefs.current.get(choosing.folderId)?.focus({ preventScroll: true });
              setChoosing(null);
              void actions.chooseCandidate(choosingRow!, choice);
            }}
          />
        ) : null}
        {pageMenu}
      </div>
      <SelectionActionBar menuLabel={zhCN.shell.components.selectionMenuLabel} open={selectedIds.length > 0} groups={selectionActions} />
      {asking ? (
        <ScrapeStopDialog action={asking} onClose={() => setAsking(null)}
          onConfirm={() => { setAsking(null); void actions.stopPreview(); }} />
      ) : null}
    </div>
  );
}

import { type CSSProperties, type KeyboardEvent, type MutableRefObject } from "react";
import { Button, Checkbox, ProgressBar } from "../../../components";
import { formatByteSize } from "../../../domain/format";
import type { QueueKind, QueueSectionSummary, QueueSummaryItem } from "../../../domain/queues";
import { zhCN } from "../../../locales/zh-CN";
import { TAB_ORDER, type FailedKind, type Tab } from "../state/types";

const labels = zhCN.bubble;

export interface BubblePanelProps {
  tab: Tab;
  cloud: QueueSectionSummary | undefined;
  upload: QueueSectionSummary | undefined;
  download: QueueSectionSummary | undefined;
  completedRows: QueueSummaryItem[];
  selected: ReadonlySet<string>;
  busy: boolean;
  style: CSSProperties;
  canMutate: boolean;
  onTabKeyDown: (event: KeyboardEvent<HTMLDivElement>) => void;
  onTabChange: (tab: Tab) => void;
  tabRefs: MutableRefObject<Array<HTMLButtonElement | null>>;
  onOpenFull: (tab: Tab) => void;
  onClose: () => void;
  onOpenFailed: (kind: FailedKind) => void;
  onToggle: (key: string, source: QueueKind) => void;
  onSelectAll: (rows: QueueSummaryItem[]) => void;
  onClearSelection: () => void;
  onRequestDelete: () => void;
  onRequestClear: () => void;
}

/** A row is addressed by (source, id): cloud task ids and transfer ids are
 *  separate namespaces, so the pair is the only stable selection key. */
export function rowKey(source: QueueKind, taskId: string): string {
  return `${source}\u0000${taskId}`;
}

export function BubblePanel({
  tab,
  cloud,
  upload,
  download,
  completedRows,
  selected,
  busy,
  style,
  canMutate,
  onTabKeyDown,
  onTabChange,
  tabRefs,
  onOpenFull,
  onClose,
  onOpenFailed,
  onToggle,
  onSelectAll,
  onClearSelection,
  onRequestDelete,
  onRequestClear,
}: BubblePanelProps) {
  const rowsFor = (section: QueueSectionSummary | undefined): QueueSummaryItem[] =>
    section?.recent ?? [];

  const activeRows = tab === "cloud" ? rowsFor(cloud)
    : tab === "upload" ? rowsFor(upload) : completedRows;

  const renderList = (rows: QueueSummaryItem[], empty: string) => {
    if (rows.length === 0) return <p className="mp-bubble-empty">{empty}</p>;
    return (
      <ul className="mp-bubble-list mp-bubble-recent">
        {rows.map((item) => {
          const key = rowKey(item.source, item.taskId);
          const checked = selected.has(key);
          return (
            <li key={key} className="mp-bubble-recent-row" data-selected={checked ? "true" : "false"}>
              <Checkbox
                className="mp-bubble-check"
                checked={checked}
                disabled={busy}
                hideLabel
                label={labels.rowAria(item.name)}
                onChange={() => onToggle(key, item.source)}
              />
              <span className="mp-bubble-dot" data-state={item.state} aria-hidden="true" />
              <span className="mp-bubble-recent-name" title={item.name}>{item.name}</span>
              {tab === "completed" ? (
                <span className="mp-bubble-source" data-source={item.source}>
                  {labels.source[item.source]}
                </span>
              ) : null}
              <small>
                {tab !== "completed" && item.progressPercent !== undefined
                  ? `${item.progressPercent}%`
                  : (labels.state as Record<string, string>)[item.state] ?? item.state}
              </small>
            </li>
          );
        })}
      </ul>
    );
  };

  const completedRow = (kind: FailedKind, section: QueueSectionSummary | undefined, title: string) => {
    const failed = section?.failedCount ?? 0;
    return (
      <div className="mp-bubble-completed-row" key={kind}>
        <span className="mp-bubble-completed-title">{title}</span>
        <span>{labels.completedCount(section?.completedCount ?? 0)}</span>
        {failed > 0 ? (
          <button type="button" className="mp-bubble-failed mp-press"
            onClick={() => onOpenFailed(kind)}>{labels.failedCount(failed)}</button>
        ) : (
          <span className="mp-bubble-nofail">{labels.failedCount(0)}</span>
        )}
      </div>
    );
  };

  const selectedCount = activeRows.filter((row) => selected.has(rowKey(row.source, row.taskId))).length;
  const allSelected = activeRows.length > 0 && selectedCount === activeRows.length;
  const hasClearable = activeRows.length > 0
    || (tab === "completed" && ((cloud?.completedCount ?? 0) + (cloud?.failedCount ?? 0) > 0));

  return (
    <section
      className="mp-bubble-panel mp-glass"
      aria-label={labels.panelAria}
      style={style}
    >
      <header className="mp-bubble-titlebar">
        <strong>{labels.panelTitle}</strong>
        <div className="mp-bubble-title-actions">
          <Button variant="ghost" size="sm" onClick={() => onOpenFull(tab)}>{labels.fullTransfers}</Button>
          <Button variant="ghost" size="sm" onClick={onClose}>{labels.collapse}</Button>
        </div>
      </header>
      <div className="mp-bubble-tabs" role="tablist" aria-label={labels.tabsAria}
        onKeyDown={onTabKeyDown}>
        {TAB_ORDER.map((item, index) => (
          <button
            key={item}
            ref={(element) => { tabRefs.current[index] = element; }}
            type="button"
            role="tab"
            id={`mp-bubble-tab-${item}`}
            aria-selected={tab === item}
            aria-controls={`mp-bubble-panel-${item}`}
            tabIndex={tab === item ? 0 : -1}
            className="mp-bubble-tab mp-press"
            onClick={() => onTabChange(item)}>
            {labels.tabs[item]}
          </button>
        ))}
      </div>
      <div className="mp-bubble-body" role="tabpanel" id={`mp-bubble-panel-${tab}`}
        aria-labelledby={`mp-bubble-tab-${tab}`}>
        {tab === "cloud" ? (
          <div className="mp-bubble-section">
            <div className="mp-bubble-metrics">
              <span>{labels.activeCount(cloud?.activeCount ?? 0)}</span>
              {cloud && (cloud.totalBytes ?? 0) > 0 ? (
                <small>{formatByteSize(cloud.transferredBytes ?? 0, "file", "—")} / {formatByteSize(cloud.totalBytes ?? null, "file", "—")}</small>
              ) : null}
            </div>
            {cloud && (cloud.totalBytes ?? 0) > 0 ? (
              <ProgressBar value={(cloud.transferredBytes ?? 0) / (cloud.totalBytes ?? 1)} label={labels.tabs.cloud} />
            ) : cloud && cloud.activeCount > 0 ? (
              <ProgressBar value={null} label={labels.tabs.cloud} />
            ) : null}
            {(cloud?.unresolvedCount ?? 0) > 0 ? (
              <p className="mp-bubble-unresolved">{labels.unresolvedCount(cloud?.unresolvedCount ?? 0)}</p>
            ) : null}
            {renderList(rowsFor(cloud), labels.emptyCloud)}
          </div>
        ) : tab === "upload" ? (
          <div className="mp-bubble-section">
            <div className="mp-bubble-metrics">
              <span>{labels.activeCount(upload?.activeCount ?? 0)}</span>
            </div>
            {renderList(rowsFor(upload), labels.emptyUpload)}
          </div>
        ) : (
          <div className="mp-bubble-section mp-bubble-completed">
            {completedRow("cloud", cloud, labels.tabs.cloud)}
            {completedRow("upload", upload, labels.tabs.upload)}
            {completedRow("download", download, labels.downloadHistory)}
            {renderList(completedRows, labels.emptyCompleted)}
          </div>
        )}
        {canMutate && hasClearable ? (
          <div className="mp-bubble-actions">
            {selectedCount > 0 ? (
              <>
                <span className="mp-bubble-actions-count">{labels.selectedCount(selectedCount)}</span>
                <Button variant="ghost" size="sm" disabled={busy}
                  onClick={allSelected ? onClearSelection : () => onSelectAll(activeRows)}>
                  {allSelected ? labels.clearSelection : labels.selectAll}
                </Button>
                <Button variant="secondary" size="sm" disabled={busy} onClick={onRequestDelete}>
                  {labels.deleteTasks}
                </Button>
              </>
            ) : (
              <>
                {activeRows.length > 0 ? (
                  <Button variant="ghost" size="sm" disabled={busy} onClick={() => onSelectAll(activeRows)}>
                    {labels.selectAll}
                  </Button>
                ) : null}
                <Button variant="ghost" size="sm" disabled={busy} onClick={onRequestClear}>
                  {labels.clearAll}
                </Button>
              </>
            )}
          </div>
        ) : null}
      </div>
    </section>
  );
}

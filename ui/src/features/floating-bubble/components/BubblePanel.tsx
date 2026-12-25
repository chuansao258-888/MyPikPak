import { type CSSProperties, type KeyboardEvent, type MutableRefObject, type ReactNode } from "react";
import { ActionButton, Button, EmptyState, Icon, IconButton, ProgressBar, SegmentedControl, type IconName } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { formatByteSize } from "../../../domain/format";
import type { QueueKind, QueueSectionSummary, QueueSummaryItem } from "../../../domain/queues";
import { zhCN } from "../../../locales/zh-CN";
import { TAB_ORDER, type FailedKind, type Tab } from "../state/types";

const labels = zhCN.bubble;

const ACTIVE_STATES = new Set(["queued", "running", "pausing", "paused"]);

const CATEGORY_ICON: ReadonlyArray<readonly [string, IconName]> = [
  [".mp4", "video"], [".mkv", "video"], [".mov", "video"], [".avi", "video"], [".webm", "video"],
  [".jpg", "image"], [".jpeg", "image"], [".png", "image"], [".gif", "image"], [".webp", "image"], [".heic", "image"],
  [".mp3", "audio"], [".m4a", "audio"], [".aac", "audio"], [".flac", "audio"], [".wav", "audio"],
  [".zip", "archive"], [".rar", "archive"], [".7z", "archive"], [".tar", "archive"], [".gz", "archive"],
  [".pdf", "doc"], [".doc", "doc"], [".docx", "doc"], [".txt", "doc"], [".xls", "doc"], [".xlsx", "doc"], [".ppt", "doc"], [".pptx", "doc"],
];

function categoryIcon(name: string): IconName {
  const lower = name.toLowerCase();
  return CATEGORY_ICON.find(([suffix]) => lower.endsWith(suffix))?.[1] ?? "other";
}

function tileCategory(icon: IconName): string {
  return icon === "folder" || icon === "video" || icon === "image" || icon === "audio"
    || icon === "archive" || icon === "doc" ? icon : "other";
}

export interface BubblePanelProps {
  tab: Tab;
  cloud: QueueSectionSummary | undefined;
  upload: QueueSectionSummary | undefined;
  download: QueueSectionSummary | undefined;
  completedRows: QueueSummaryItem[];
  completedHiddenFolderCount?: number;
  busy: boolean;
  style: CSSProperties;
  canMutate: boolean;
  onTabKeyDown: (event: KeyboardEvent<HTMLDivElement>) => void;
  onTabChange: (tab: Tab) => void;
  tabRefs: MutableRefObject<Array<HTMLButtonElement | null>>;
  onOpenFull: (tab: Tab) => void;
  onOpenCreate: (origin: HTMLElement | null) => void;
  onClose: () => void;
  onOpenFailed: (kind: FailedKind) => void;
  onRequestRemove: (row: QueueSummaryItem) => void;
  onRequestClear: () => void;
  confirmOverlay?: ReactNode;
}

/** A row is addressed by (source, id): cloud task ids and transfer ids are
 *  separate namespaces, so the pair is the only stable key. */
export function rowKey(source: QueueKind, taskId: string): string {
  return `${source}\u0000${taskId}`;
}

export function BubblePanel({
  tab,
  cloud,
  upload,
  download,
  completedRows,
  completedHiddenFolderCount = 0,
  busy,
  style,
  canMutate,
  onTabKeyDown,
  onTabChange,
  tabRefs,
  onOpenFull,
  onOpenCreate,
  onClose,
  onOpenFailed,
  onRequestRemove,
  onRequestClear,
  confirmOverlay,
}: BubblePanelProps) {
  const rowsFor = (section: QueueSectionSummary | undefined): QueueSummaryItem[] =>
    section?.recent ?? [];

  const activeRows = tab === "download" ? rowsFor(download)
    : tab === "upload" ? rowsFor(upload)
    : tab === "cloud" ? rowsFor(cloud) : completedRows;
  const activeHiddenFolders = tab === "upload" ? (upload?.hiddenFolderCount ?? 0)
    : tab === "completed" ? completedHiddenFolderCount : 0;

  const activeCounts: Record<Tab, number> = {
    download: download?.activeCount ?? 0,
    upload: upload?.activeCount ?? 0,
    cloud: cloud?.activeCount ?? 0,
    completed: 0,
  };

  const failedTotal = (download?.failedCount ?? 0) + (upload?.failedCount ?? 0) + (cloud?.failedCount ?? 0);
  const firstFailedKind: FailedKind | null = failedTotal === 0 ? null
    : (download?.failedCount ?? 0) > 0 ? "download"
    : (upload?.failedCount ?? 0) > 0 ? "upload" : "cloud";

  const renderList = (rows: QueueSummaryItem[], empty: string, hiddenFolders = 0) => {
    if (rows.length === 0 && hiddenFolders === 0) return <EmptyState icon="download" title={empty} description="" />;
    return (
      <ul className="mp-bubble-list mp-bubble-recent">
        {rows.map((item) => {
          const key = rowKey(item.source, item.taskId);
          const icon = item.isFolder ? "folder" : categoryIcon(item.name);
          const active = ACTIVE_STATES.has(item.state);
          const meta = tab !== "completed" && item.progressPercent !== undefined
            ? `${item.progressPercent}%`
            : (labels.state as Record<string, string>)[item.state] ?? item.state;
          return (
            <li key={key} className="mp-bubble-recent-row" data-state={item.state}>
              <span className="mp-bubble-row-tile" data-category={tileCategory(icon)} aria-hidden="true">
                <Icon name={icon} size={16} />
              </span>
              <div className="mp-bubble-row-main">
                <div className="mp-bubble-row-top">
                  <Truncate text={item.name} className="mp-bubble-recent-name" />
                  {tab === "completed" ? (
                    <span className="mp-bubble-source" data-source={item.source}>
                      {labels.source[item.source]}
                    </span>
                  ) : null}
                  <small className="mp-bubble-row-meta">{meta}</small>
                </div>
                {tab !== "completed" && active ? (
                  <ProgressBar
                    value={item.progressPercent !== undefined ? item.progressPercent / 100 : null}
                    label={labels.tabs[tab]}
                  />
                ) : null}
              </div>
              {canMutate ? (
                <IconButton
                  size="sm"
                  className="mp-bubble-row-remove"
                  label={labels.removeItem(item.name)}
                  disabled={busy}
                  onClick={() => onRequestRemove(item)}
                >
                  <Icon name="x" size={14} />
                </IconButton>
              ) : <span className="mp-bubble-row-spacer" aria-hidden="true" />}
            </li>
          );
        })}
        {hiddenFolders > 0 ? (
          <li className="mp-bubble-more-folders">{labels.moreFolders(hiddenFolders)}</li>
        ) : null}
      </ul>
    );
  };

  const clearable = activeRows.length > 0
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
          {tab === "cloud" ? (
            <Button variant="ghost" size="sm" onClick={(event) => onOpenCreate(event.currentTarget)}>
              {labels.cloudCreate}
            </Button>
          ) : null}
          <Button variant="ghost" size="sm" onClick={() => onOpenFull(tab)}>{labels.fullTransfers}</Button>
          <Button variant="ghost" size="sm" onClick={onClose}>{labels.collapse}</Button>
        </div>
      </header>
      <SegmentedControl
        className="mp-bubble-tabs"
        ariaLabel={labels.tabsAria}
        size="sm"
        value={tab}
        onChange={onTabChange}
        tabs={{
          tabId: (item) => `mp-bubble-tab-${item}`,
          panelId: (item) => `mp-bubble-panel-${item}`,
          onKeyDown: onTabKeyDown,
          itemRef: (_item, index) => (element) => { tabRefs.current[index] = element; },
        }}
        options={TAB_ORDER.map((item) => ({
          value: item,
          className: "mp-bubble-tab mp-lit mp-press",
          label: (
            <>
              <span>{labels.tabs[item]}</span>
              {activeCounts[item] > 0 ? (
                <span className="mp-bubble-tab-badge" aria-hidden="true">
                  {activeCounts[item] > 99 ? "99+" : activeCounts[item]}
                </span>
              ) : null}
            </>
          ),
        }))}
      />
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
            {renderList(rowsFor(upload), labels.emptyUpload, upload?.hiddenFolderCount ?? 0)}
          </div>
        ) : tab === "download" ? (
          <div className="mp-bubble-section">
            <div className="mp-bubble-metrics">
              <span>{labels.activeCount(download?.activeCount ?? 0)}</span>
            </div>
            {renderList(rowsFor(download), labels.emptyDownload)}
          </div>
        ) : (
          <div className="mp-bubble-section mp-bubble-completed">
            {firstFailedKind ? (
              <ActionButton intent="row" className="mp-bubble-alert mp-press"
                onClick={() => onOpenFailed(firstFailedKind)}>
                <Icon name="alert" size={14} />
                <span className="mp-bubble-alert-text">{labels.failedSummary(failedTotal)}</span>
                <span className="mp-bubble-alert-action">{labels.goView}</span>
              </ActionButton>
            ) : null}
            {renderList(completedRows, labels.emptyCompleted, completedHiddenFolderCount)}
          </div>
        )}
        {activeRows.length > 0 || activeHiddenFolders > 0 || (canMutate && clearable) ? (
          <footer className="mp-bubble-actions">
            <span className="mp-bubble-actions-count">{labels.summaryCount(activeRows.length + activeHiddenFolders)}</span>
            {canMutate && clearable ? (
              <Button variant="ghost" size="sm" className="mp-bubble-clear" disabled={busy} onClick={onRequestClear}>
                {labels.clearAction}
              </Button>
            ) : null}
          </footer>
        ) : null}
      </div>
      {confirmOverlay}
    </section>
  );
}
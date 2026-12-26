import { type CSSProperties, type KeyboardEvent, type MutableRefObject, type ReactNode } from "react";
import { ActionButton, Button, EmptyState, Icon, IconButton, ProgressBar, SegmentedControl, type IconName } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { formatByteSize } from "../../../domain/format";
import type { QueueKind, QueueSectionSummary, QueueSummaryItem, ScrapeSection } from "../../../domain/queues";
import { zhCN } from "../../../locales/zh-CN";
import { shownTabs, type FailedKind, type Tab } from "../state/types";
import { bubbleHiddenFoldersForTab, bubbleRowsForTab } from "../state/tabData";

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

interface ScrapePanelCopy {
  primary: string;
  secondary?: string;
  progress?: number | null;
}

// reuse-ignore: maps the scrape section's phase to panel copy; the data type is not reusable logic
function scrapePanelCopy(section: ScrapeSection): ScrapePanelCopy {
  switch (section.phase) {
    case "reading":
      return { primary: labels.scrape.reading, progress: null };
    case "looking":
      return {
        primary: labels.scrape.looking(section.done, section.total),
        secondary: labels.scrape.tally(section.matched, section.unmatched),
        progress: section.total > 0 ? section.done / section.total : null,
      };
    case "waiting":
      return {
        primary: labels.scrape.waiting(section.total),
        secondary: labels.scrape.tally(section.matched, section.unmatched),
      };
    case "writing":
      return {
        primary: labels.scrape.writing(section.done, section.total),
        progress: section.total > 0 ? section.done / section.total : null,
      };
    default: {
      const exhaustive: never = section.phase;
      return exhaustive;
    }
  }
}

interface ListPresentation {
  metaProgress: boolean;
  sourceBadge: boolean;
  activeProgress: boolean;
  progressLabel: string;
}

function listPresentationForTab(item: Exclude<Tab, "scrape">): ListPresentation {
  switch (item) {
    case "download":
    case "upload":
    case "cloud":
      return { metaProgress: true, sourceBadge: false, activeProgress: true, progressLabel: labels.tabs[item] };
    case "completed":
      return { metaProgress: false, sourceBadge: true, activeProgress: false, progressLabel: labels.tabs[item] };
    default: {
      const exhaustive: never = item;
      return exhaustive;
    }
  }
}

export interface BubblePanelProps {
  tab: Tab;
  cloud: QueueSectionSummary | undefined;
  upload: QueueSectionSummary | undefined;
  download: QueueSectionSummary | undefined;
  scrape?: ScrapeSection;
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
  onScrapeAction?: (action: ScrapeSection["action"]) => void;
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
  scrape,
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
  onScrapeAction,
  confirmOverlay,
}: BubblePanelProps) {
  const shown = shownTabs(Boolean(scrape));
  const tabData = {
    cloud,
    upload,
    download,
    completedRows,
    completedHiddenFolderCount,
  };
  const rowsForTab = (item: Tab): QueueSummaryItem[] => bubbleRowsForTab(item, tabData);
  const hiddenFoldersForTab = (item: Tab): number => bubbleHiddenFoldersForTab(item, tabData);

  const activeCountForTab = (item: Tab): number => {
    switch (item) {
      case "download": return download?.activeCount ?? 0;
      case "upload": return upload?.activeCount ?? 0;
      case "cloud": return cloud?.activeCount ?? 0;
      case "scrape": return scrape?.activeCount ?? 0;
      case "completed": return 0;
      default: {
        const exhaustive: never = item;
        return exhaustive;
      }
    }
  };

  const emptyTextForTab = (item: Tab): string => {
    switch (item) {
      case "download": return labels.emptyDownload;
      case "upload": return labels.emptyUpload;
      case "cloud": return labels.emptyCloud;
      case "scrape": return labels.emptyScrape;
      case "completed": return labels.emptyCompleted;
      default: {
        const exhaustive: never = item;
        return exhaustive;
      }
    }
  };

  const clearableForTab = (item: Tab): boolean => {
    switch (item) {
      case "download":
      case "upload":
      case "cloud":
        return rowsForTab(item).length > 0;
      case "scrape":
        return false;
      case "completed":
        return completedRows.length > 0
          || (cloud?.completedCount ?? 0) + (cloud?.failedCount ?? 0) > 0;
      default: {
        const exhaustive: never = item;
        return exhaustive;
      }
    }
  };

  const footerTextForTab = (item: Tab): string => {
    switch (item) {
      case "download":
      case "upload":
      case "cloud":
      case "completed":
        return labels.summaryCount(rowsForTab(item).length + hiddenFoldersForTab(item));
      case "scrape":
        return labels.scrape.total(scrape?.total ?? 0);
      default: {
        const exhaustive: never = item;
        return exhaustive;
      }
    }
  };

  const showFooterForTab = (item: Tab): boolean => {
    switch (item) {
      case "download":
      case "upload":
      case "cloud":
      case "completed":
        return rowsForTab(item).length > 0
          || hiddenFoldersForTab(item) > 0
          || (canMutate && clearableForTab(item));
      case "scrape":
        return scrape !== undefined;
      default: {
        const exhaustive: never = item;
        return exhaustive;
      }
    }
  };

  const showCloudCreateForTab = (item: Tab): boolean => {
    switch (item) {
      case "cloud": return true;
      case "download":
      case "upload":
      case "scrape":
      case "completed":
        return false;
      default: {
        const exhaustive: never = item;
        return exhaustive;
      }
    }
  };

  const failedTotal = (download?.failedCount ?? 0) + (upload?.failedCount ?? 0) + (cloud?.failedCount ?? 0);
  const firstFailedKind: FailedKind | null = failedTotal === 0 ? null
    : (download?.failedCount ?? 0) > 0 ? "download"
    : (upload?.failedCount ?? 0) > 0 ? "upload" : "cloud";

  const renderList = (listTab: Exclude<Tab, "scrape">, hiddenFolders = 0) => {
    const rows = rowsForTab(listTab);
    const empty = emptyTextForTab(listTab);
    if (rows.length === 0 && hiddenFolders === 0) {
      return <EmptyState icon="download" title={empty} description="" />;
    }
    const presentation = listPresentationForTab(listTab);
    return (
      <ul className="mp-bubble-list mp-bubble-recent">
        {rows.map((row) => {
          const key = rowKey(row.source, row.taskId);
          const icon = row.isFolder ? "folder" : categoryIcon(row.name);
          const active = ACTIVE_STATES.has(row.state);
          const meta = presentation.metaProgress && row.progressPercent !== undefined
            ? `${row.progressPercent}%`
            : (labels.state as Record<string, string>)[row.state] ?? row.state;
          return (
            <li key={key} className="mp-bubble-recent-row" data-state={row.state}>
              <span className="mp-bubble-row-tile" data-category={tileCategory(icon)} aria-hidden="true">
                <Icon name={icon} size={16} />
              </span>
              <div className="mp-bubble-row-main">
                <div className="mp-bubble-row-top">
                  <Truncate text={row.name} className="mp-bubble-recent-name" />
                  {presentation.sourceBadge ? (
                    <span className="mp-bubble-source" data-source={row.source}>
                      {labels.source[row.source]}
                    </span>
                  ) : null}
                  <small className="mp-bubble-row-meta">{meta}</small>
                </div>
                {presentation.activeProgress && active ? (
                  <ProgressBar
                    value={row.progressPercent !== undefined ? row.progressPercent / 100 : null}
                    label={presentation.progressLabel}
                  />
                ) : null}
              </div>
              {canMutate ? (
                <IconButton
                  size="sm"
                  className="mp-bubble-row-remove"
                  label={labels.removeItem(row.name)}
                  disabled={busy}
                  onClick={() => onRequestRemove(row)}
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

  const renderScrapeSection = () => {
    if (!scrape) return null;
    const copy = scrapePanelCopy(scrape);
    const rows = scrape.recent.slice(0, 50);
    return (
      <div className="mp-bubble-section">
        <div className="mp-bubble-metrics">
          <span>{copy.primary}</span>
          {copy.secondary ? <small>{copy.secondary}</small> : null}
        </div>
        {copy.progress !== undefined ? (
          <ProgressBar value={copy.progress} label={labels.tabs.scrape} />
        ) : null}
        <ul className="mp-bubble-list mp-bubble-recent">
          {rows.map((row) => (
            <li key={row.folderId} className="mp-bubble-recent-row" data-state={row.state}>
              <span className="mp-bubble-row-tile" data-category="video" aria-hidden="true">
                <Icon name="collection" size={16} />
              </span>
              <div className="mp-bubble-row-main">
                <div className="mp-bubble-row-top">
                  <Truncate text={row.name} className="mp-bubble-recent-name" />
                  <small className="mp-bubble-row-meta">{labels.scrape.states[row.state]}</small>
                </div>
              </div>
            </li>
          ))}
          {(scrape.progressHidden ?? 0) > 0 ? <li className="mp-bubble-more-folders">{zhCN.library.scrape.moreWorks(scrape.progressHidden!)}</li> : null}
        </ul>
      </div>
    );
  };

  const renderBody = () => {
    switch (tab) {
      case "cloud":
        return (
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
            {renderList("cloud")}
          </div>
        );
      case "upload":
        return (
          <div className="mp-bubble-section">
            <div className="mp-bubble-metrics">
              <span>{labels.activeCount(upload?.activeCount ?? 0)}</span>
            </div>
            {renderList("upload", upload?.hiddenFolderCount ?? 0)}
          </div>
        );
      case "download":
        return (
          <div className="mp-bubble-section">
            <div className="mp-bubble-metrics">
              <span>{labels.activeCount(download?.activeCount ?? 0)}</span>
            </div>
            {renderList("download")}
          </div>
        );
      case "scrape":
        return renderScrapeSection();
      case "completed":
        return (
          <div className="mp-bubble-section mp-bubble-completed">
            {firstFailedKind ? (
              <ActionButton intent="row" className="mp-bubble-alert mp-press"
                onClick={() => onOpenFailed(firstFailedKind)}>
                <Icon name="alert" size={14} />
                <span className="mp-bubble-alert-text">{labels.failedSummary(failedTotal)}</span>
                <span className="mp-bubble-alert-action">{labels.goView}</span>
              </ActionButton>
            ) : null}
            {renderList("completed", completedHiddenFolderCount)}
          </div>
        );
      default: {
        const exhaustive: never = tab;
        return exhaustive;
      }
    }
  };

  const renderFooterAction = () => {
    switch (tab) {
      case "scrape":
        if (!scrape) return null;
        return (
          <Button variant="ghost" size="sm" onClick={() => onScrapeAction?.(scrape.action)}>
            {labels.scrape.actions[scrape.action]}
          </Button>
        );
      case "download":
      case "upload":
      case "cloud":
      case "completed":
        return canMutate && clearableForTab(tab) ? (
          <Button variant="ghost" size="sm" className="mp-bubble-clear" disabled={busy} onClick={onRequestClear}>
            {labels.clearAction}
          </Button>
        ) : null;
      default: {
        const exhaustive: never = tab;
        return exhaustive;
      }
    }
  };

  return (
    <section
      className="mp-bubble-panel mp-glass"
      aria-label={labels.panelAria}
      style={style}
    >
      <header className="mp-bubble-titlebar">
        <strong>{labels.panelTitle}</strong>
        <div className="mp-bubble-title-actions">
          {showCloudCreateForTab(tab) ? (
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
        options={shown.map((item) => {
          const activeCount = activeCountForTab(item);
          return {
            value: item,
            className: "mp-bubble-tab mp-lit mp-press",
            label: (
              <>
                <span>{labels.tabs[item]}</span>
                {activeCount > 0 ? (
                  <span className="mp-bubble-tab-badge" aria-hidden="true">
                    {activeCount > 99 ? "99+" : activeCount}
                  </span>
                ) : null}
              </>
            ),
          };
        })}
      />
      <div className="mp-bubble-body" role="tabpanel" id={`mp-bubble-panel-${tab}`}
        aria-labelledby={`mp-bubble-tab-${tab}`}>
        {renderBody()}
        {showFooterForTab(tab) ? (
          <footer className="mp-bubble-actions">
            <span className="mp-bubble-actions-count">{footerTextForTab(tab)}</span>
            {renderFooterAction()}
          </footer>
        ) : null}
      </div>
      {confirmOverlay}
    </section>
  );
}

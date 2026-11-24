import { type CSSProperties, type KeyboardEvent, type MutableRefObject } from "react";
import { Button, ProgressBar } from "../../../components";
import { formatByteSize } from "../../../domain/format";
import type { QueueSectionSummary } from "../../../domain/queues";
import { zhCN } from "../../../locales/zh-CN";
import { TAB_ORDER, type FailedKind, type Tab } from "../state/types";

const labels = zhCN.bubble;

export interface BubblePanelProps {
  tab: Tab;
  cloud: QueueSectionSummary | undefined;
  upload: QueueSectionSummary | undefined;
  download: QueueSectionSummary | undefined;
  style: CSSProperties;
  onTabKeyDown: (event: KeyboardEvent<HTMLDivElement>) => void;
  onTabChange: (tab: Tab) => void;
  tabRefs: MutableRefObject<Array<HTMLButtonElement | null>>;
  onOpenFull: (tab: Tab) => void;
  onClose: () => void;
  onOpenFailed: (kind: FailedKind) => void;
}

export function BubblePanel({
  tab,
  cloud,
  upload,
  download,
  style,
  onTabKeyDown,
  onTabChange,
  tabRefs,
  onOpenFull,
  onClose,
  onOpenFailed,
}: BubblePanelProps) {
  const renderRecent = (section: QueueSectionSummary | undefined, empty: string) => {
    if (!section || section.recent.length === 0) {
      return <p className="mp-bubble-empty">{empty}</p>;
    }
    return (
      <ul className="mp-bubble-recent">
        {section.recent.slice(0, 3).map((item) => (
          <li key={item.taskId} className="mp-bubble-recent-row">
            <span className="mp-bubble-dot" data-state={item.state} aria-hidden="true" />
            <span className="mp-bubble-recent-name" title={item.name}>{item.name}</span>
            <small>{(labels.state as Record<string, string>)[item.state] ?? item.state}</small>
          </li>
        ))}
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
            ) : null}
            {(cloud?.unresolvedCount ?? 0) > 0 ? (
              <p className="mp-bubble-unresolved">{labels.unresolvedCount(cloud?.unresolvedCount ?? 0)}</p>
            ) : null}
            {renderRecent(cloud, labels.emptyCloud)}
          </div>
        ) : tab === "upload" ? (
          <div className="mp-bubble-section">
            <div className="mp-bubble-metrics">
              <span>{labels.activeCount(upload?.activeCount ?? 0)}</span>
            </div>
            {renderRecent(upload, labels.emptyUpload)}
          </div>
        ) : (
          <div className="mp-bubble-section mp-bubble-completed">
            {completedRow("cloud", cloud, labels.tabs.cloud)}
            {completedRow("upload", upload, labels.tabs.upload)}
            {completedRow("download", download, labels.downloadHistory)}
            {(cloud?.failedCount ?? 0) + (upload?.failedCount ?? 0) + (download?.failedCount ?? 0) === 0 ? (
              <p className="mp-bubble-empty">{labels.emptyCompleted}</p>
            ) : null}
          </div>
        )}
      </div>
    </section>
  );
}

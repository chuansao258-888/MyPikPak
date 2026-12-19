import { ActionButton, Button, Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { PageStatus } from "../hooks/useArchiveBrowser";
import type { ArchiveEntry } from "../state/types";

const labels = zhCN.archive;

export function ArchiveLocationRow({ segments, navigate, goUp, selected, entries, allLoadedSelected, toggleAll, status }: {
  segments: string[];
  navigate: (path: string | null) => void;
  goUp: () => void;
  selected: Set<string>;
  entries: ArchiveEntry[];
  allLoadedSelected: boolean;
  toggleAll: () => void;
  status: PageStatus;
}) {
  return (
    <div className="mp-archive-location-row">
      <nav className="mp-archive-breadcrumb" aria-label={labels.breadcrumbAria} tabIndex={0}
        onKeyDown={(event) => {
          if (event.key === "Backspace") {
            event.preventDefault();
            goUp();
          }
        }}>
        <ActionButton intent="link" className="mp-archive-crumb mp-press"
          onClick={() => navigate(null)}>{labels.rootCrumb}</ActionButton>
        {segments.map((segment, index) => {
          const path = segments.slice(0, index + 1).join("/");
          return (
            <span key={path} className="mp-archive-crumb-group">
              <Icon name="chevron-right" size={12} />
              <ActionButton intent="link" className="mp-archive-crumb mp-press"
                onClick={() => navigate(path)}>{segment}</ActionButton>
            </span>
          );
        })}
      </nav>
      <div className="mp-archive-selection-tools">
        <span aria-live="polite">{labels.selectionCount(selected.size)}</span>
        <Button variant="secondary" size="sm" disabled={status !== "ready" || entries.length === 0}
          onClick={toggleAll}>{allLoadedSelected ? labels.clearAll : labels.selectAll}</Button>
      </div>
    </div>
  );
}

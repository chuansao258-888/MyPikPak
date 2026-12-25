import type { ReactNode } from "react";
import { Icon } from "./Icon";
import { IconButton } from "./IconButton";
import { Toggle } from "./Toggle";
import { ViewToggle, type ViewToggleMode } from "./ViewToggle";

export interface ContentHeaderToolsProps {
  sortControl?: ReactNode;
  viewMode: CollectionViewMode;
  labels: { gridViewLabel: string; listViewLabel: string };
  onChangeViewMode: (mode: CollectionViewMode) => void;
}

/** Sort and view controls for the PageHeader controls slot. */
export function ContentHeaderTools({ sortControl, viewMode, labels, onChangeViewMode }: ContentHeaderToolsProps) {
  return <>
    {sortControl}
    <ViewToggle viewMode={viewMode} gridLabel={labels.gridViewLabel} listLabel={labels.listViewLabel} onChange={onChangeViewMode} />
  </>;
}

export interface BreadcrumbItem {
  id: string | null;
  name: string;
}

export type CollectionViewMode = ViewToggleMode;

function SelectionCount({ count, text, ariaLabel }: { count: number; text: string; ariaLabel?: string }) {
  const digits = String(count);
  const start = text.indexOf(digits);
  if (start < 0) return <span aria-label={ariaLabel ?? text}>{text}</span>;
  return (
    <span className="mp-selection-caption" aria-label={ariaLabel ?? text}>
      {text.slice(0, start)}
      <span key={count} className="mp-selection-count">{digits}</span>
      {text.slice(start + digits.length)}
    </span>
  );
}

export function SelectionSummary({ count, text, ariaLabel, clearLabel, onClear, selectAll }: {
  count: number;
  text: string;
  ariaLabel?: string;
  clearLabel: string;
  onClear: () => void;
  selectAll?: { checked: boolean; label: string; onToggle: () => void; disabled?: boolean };
}) {
  if (count === 0) return null;
  return <div className="mp-selection-header">
    <SelectionCount count={count} text={text} ariaLabel={ariaLabel} />
    {selectAll ? (
      <Toggle checked={selectAll.checked} ariaLabel={selectAll.label} onChange={selectAll.onToggle}
        disabled={selectAll.disabled} />
    ) : (
      <IconButton size="sm" label={clearLabel} className="mp-selection-toggle mp-press" onClick={onClear}>
        <Icon name="minus-circle" size={20} />
      </IconButton>
    )}
  </div>;
}

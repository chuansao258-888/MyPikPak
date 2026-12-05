import { useEffect, useRef, type ReactNode } from "react";
import { Button } from "./Button";
import { IconButton } from "./IconButton";
import { SelectionCount } from "./ContentHeader";
import { Icon } from "./Icon";

export interface SelectionAction {
  id: string;
  icon: ReactNode;
  label: string;
  onSelect: () => void;
  tone?: "danger";
  disabled?: boolean;
  presentation?: "icon" | "text";
  shortcut?: string;
}

/** Floating, icon-only actions shared by file collections. */
export function SelectionActionBar({ open, groups, selectedCount, selectedCountText, clearSelectionLabel, onClearSelection }: {
  open: boolean;
  groups: readonly (readonly SelectionAction[])[];
  selectedCount?: number;
  selectedCountText?: (count: number) => string;
  clearSelectionLabel?: string;
  onClearSelection?: () => void;
}) {
  const bar = useRef<HTMLDivElement>(null);
  const visibleGroups = groups.filter((group) => group.length > 0);
  const iconGroups = visibleGroups.map((group) => group.filter((action) => action.presentation !== "text")).filter((group) => group.length > 0);
  const textActions = visibleGroups.flatMap((group) => group.filter((action) => action.presentation === "text"));
  useEffect(() => {
    const root = bar.current?.closest(".mp-shell");
    if (!open || !onClearSelection || !root) return;
    const clearOnEscape = (event: Event) => {
      if (!(event instanceof KeyboardEvent)) return;
      const target = event.target;
      const insideDismissable = target instanceof Element && Boolean(target.closest("dialog, [role='dialog'], [role='menu']"));
      if (event.key === "Escape" && !event.defaultPrevented && !insideDismissable) { event.preventDefault(); onClearSelection(); }
    };
    root.addEventListener("keydown", clearOnEscape);
    return () => root.removeEventListener("keydown", clearOnEscape);
  }, [open, onClearSelection]);
  return (
    <div ref={bar} className="mp-selection-bar mp-glass" data-open={open} aria-hidden={!open} inert={!open}>
      {selectedCount !== undefined && selectedCountText && clearSelectionLabel && onClearSelection ? (
        <div className="mp-selection-summary">
          <SelectionCount count={selectedCount} text={selectedCountText(selectedCount)} />
          <IconButton className="mp-detail-action" label={clearSelectionLabel} shortcut="Esc" onClick={onClearSelection}>
            <Icon name="x" size={16} />
          </IconButton>
        </div>
      ) : null}
      {iconGroups.map((group, groupIndex) => (
        <span className="mp-selection-action-group" key={group.map((action) => action.id).join("-")}>
          {groupIndex > 0 || selectedCount !== undefined ? <span className="mp-sel-sep" aria-hidden="true" /> : null}
          {group.map((action) => (
            <IconButton key={action.id} className={`mp-detail-action${action.tone === "danger" ? " mp-detail-action--danger" : ""}`}
              label={action.label} shortcut={action.shortcut} disabled={action.disabled} onClick={action.onSelect}>
              {action.icon}
            </IconButton>
          ))}
        </span>
      ))}
      {textActions.length > 0 ? <>
        <span className="mp-sel-sep" aria-hidden="true" />
        <span className="mp-selection-text-group" role="group" aria-label="常用操作">
          {textActions.slice(0, 2).map((action) => <Button key={action.id} variant="secondary" size="sm"
            aria-label={action.label} title={action.label} disabled={action.disabled} onClick={action.onSelect}>
            <span className="mp-selection-text-icon" aria-hidden="true">{action.icon}</span><span className="mp-selection-text-label">{action.label}</span>
          </Button>)}
        </span>
      </> : null}
    </div>
  );
}

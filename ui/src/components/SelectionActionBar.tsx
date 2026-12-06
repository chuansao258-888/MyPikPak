import type { ReactNode } from "react";
import { IconButton } from "./IconButton";

export interface SelectionAction {
  id: string;
  icon: ReactNode;
  label: string;
  onSelect: () => void;
  tone?: "danger";
  disabled?: boolean;
  shortcut?: string;
}

/** Floating, icon-only actions shared by file collections. */
export function SelectionActionBar({ open, groups }: {
  open: boolean;
  groups: readonly (readonly SelectionAction[])[];
}) {
  const visibleGroups = groups.filter((group) => group.length > 0);
  return (
    <div className="mp-selection-bar mp-glass" data-open={open} aria-hidden={!open} inert={!open}>
      {visibleGroups.map((group, groupIndex) => (
        <span className="mp-selection-action-group" key={group.map((action) => action.id).join("-")}>
          {groupIndex > 0 ? <span className="mp-sel-sep" aria-hidden="true" /> : null}
          {group.map((action) => (
            <IconButton key={action.id} className={`mp-detail-action${action.tone === "danger" ? " mp-detail-action--danger" : ""}`}
              label={action.label} shortcut={action.shortcut} disabled={action.disabled} onClick={action.onSelect}>
              {action.icon}
            </IconButton>
          ))}
        </span>
      ))}
    </div>
  );
}

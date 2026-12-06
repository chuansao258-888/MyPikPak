import { cloneElement, Fragment, type ReactElement, type ReactNode } from "react";
import { IconButton } from "./IconButton";
import { DriveMenuSeparator } from "./DriveMenu";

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

/** Renders the same descriptors used by a selection bar inside a page context menu. */
export function SelectionActionMenuItems({ groups, onSelect }: {
  groups: readonly (readonly SelectionAction[])[];
  onSelect?: (action: SelectionAction) => void;
}) {
  const visibleGroups = groups.filter((group) => group.length > 0);
  return <>
    {visibleGroups.map((group, groupIndex) => <Fragment key={group.map((action) => action.id).join("-")}>
      {groupIndex > 0 ? <DriveMenuSeparator /> : null}
      {group.map((action) => <button key={action.id} type="button" role="menuitem"
        className={action.tone === "danger" ? "mp-menu-danger" : undefined} disabled={action.disabled}
        onClick={() => onSelect ? onSelect(action) : action.onSelect()}>
        {isElement(action.icon) ? cloneElement(action.icon, { size: 16 }) : action.icon}{action.label}
      </button>)}
    </Fragment>)}
  </>;
}

function isElement(value: ReactNode): value is ReactElement<{ size?: number }> {
  return typeof value === "object" && value !== null && "type" in value && "props" in value;
}

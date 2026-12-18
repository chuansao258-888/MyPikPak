import { cloneElement, Fragment, type ReactElement, type ReactNode } from "react";
import { Button } from "./Button";
import { IconButton } from "./IconButton";
import { DriveMenuSeparator } from "./DriveMenu";
import { useSelectionBarPresence } from "./selectionBarPresence";

export interface SelectionAction {
  id: string;
  icon: ReactNode;
  label: string;
  onSelect: () => void;
  tone?: "danger";
  disabled?: boolean;
  shortcut?: string;
}

export interface ActionTrayAction {
  id: string;
  label: string;
  onSelect: () => void;
  tone?: "danger";
  disabled?: boolean;
  pending?: boolean;
  icon?: ReactNode;
}

interface SelectionActionBarProps {
  open: boolean;
  groups: readonly (readonly SelectionAction[])[];
}

interface ActionTrayProps {
  open: boolean;
  summary?: ReactNode;
  progress?: ReactNode;
  actions: readonly ActionTrayAction[];
  className?: string;
}

/** UIF-R33: the one bottom tray — icon-only selection actions or a summary/progress/actions tray —
 *  sharing the selection-bar geometry, glass surface, `data-open` motion and FB-06 presence. */
export function SelectionActionBar(props: SelectionActionBarProps | ActionTrayProps) {
  useSelectionBarPresence(props.open);
  const tray = !("groups" in props);
  const visibleActions = tray ? props.actions.filter((action) => action.label) : [];
  const className = tray ? `mp-action-tray${props.className ? ` ${props.className}` : ""}` : "";
  return (
    <div className={`mp-selection-bar mp-glass${className ? ` ${className}` : ""}`}
      data-open={props.open} aria-hidden={!props.open} inert={!props.open}>
      {"groups" in props ? (
        props.groups.filter((group) => group.length > 0).map((group, groupIndex) => (
          <span className="mp-selection-action-group" key={group.map((action) => action.id).join("-")}>
            {groupIndex > 0 ? <span className="mp-sel-sep" aria-hidden="true" /> : null}
            {group.map((action) => (
              <IconButton key={action.id} className={`mp-detail-action${action.tone === "danger" ? " mp-detail-action--danger" : ""}`}
                label={action.label} shortcut={action.shortcut} disabled={action.disabled} onClick={action.onSelect}>
                {action.icon}
              </IconButton>
            ))}
          </span>
        ))
      ) : (
        <>
          <div className="mp-action-tray-summary">
            {props.summary ? <span className="mp-action-tray-text">{props.summary}</span> : null}
            {props.progress ? <div className="mp-action-tray-progress">{props.progress}</div> : null}
          </div>
          {visibleActions.length > 0 ? (
            <div className="mp-action-tray-actions">
              {visibleActions.map((action) => (
                <Button key={action.id} variant="secondary" tone={action.tone ?? "default"}
                  disabled={action.disabled} pending={action.pending} onClick={action.onSelect}>
                  {action.icon}{action.label}
                </Button>
              ))}
            </div>
          ) : null}
        </>
      )}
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

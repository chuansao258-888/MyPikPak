import { cloneElement, createContext, Fragment, useContext, useEffect, useLayoutEffect, useState, type ReactElement, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Button } from "./Button";
import { IconButton } from "./IconButton";
import { DriveMenu, DriveMenuSeparator } from "./DriveMenu";
import { MenuItem } from "./MenuItem";
import { useSelectionBarPresence } from "./selectionBarPresence";

export const KeepAliveActiveContext = createContext(true);

export interface SelectionAction {
  id: string;
  icon: ReactNode;
  label: string;
  onSelect: () => void;
  tone?: "danger";
  disabled?: boolean;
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

interface SelectionBarBaseProps {
  open: boolean;
  /** RCM-1: a right click on the bar opens the menu of the selection; its accessible name. */
  menuLabel: string;
}

interface SelectionActionBarProps extends SelectionBarBaseProps {
  groups: readonly (readonly SelectionAction[])[];
  /** UI-86: names stand beside the icons; for a bar with few actions. */
  showLabels?: boolean;
}

interface ActionTrayProps extends SelectionBarBaseProps {
  summary?: ReactNode;
  progress?: ReactNode;
  actions: readonly ActionTrayAction[];
  className?: string;
}

/** UIF-R33 / UI-11: the one bottom tray — icon-only selection actions or a summary/progress/actions tray —
 *  sharing the selection-bar geometry, glass surface, `data-open` motion and FB-06 presence,
 *  portaled to `.mp-shell` so glass content panels never trap `position: fixed`. */
export function SelectionActionBar(props: SelectionActionBarProps | ActionTrayProps) {
  const keepAliveActive = useContext(KeepAliveActiveContext);
  const isOpen = props.open && keepAliveActive;
  useSelectionBarPresence(isOpen);
  // `undefined` until the first layout effect resolves the host: the shell element does not
  // exist yet during the initial render, and mounting the bar inline first then re-portalling
  // it would create it twice (losing focus on the first open frame). `null` means "no shell
  // in this tree" (isolated unit renders) and falls back to an inline bar.
  const [portalHost, setPortalHost] = useState<Element | null | undefined>(undefined);
  useLayoutEffect(() => {
    setPortalHost(document.querySelector(".mp-shell"));
  }, []);
  const [menu, setMenu] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  // A menu that leaves with its bar never reports its own closing, and would come back with the bar.
  useEffect(() => {
    if (!isOpen) setMenu(null);
  }, [isOpen]);
  const tray = !("groups" in props);
  const visibleActions = tray ? props.actions.filter((action) => action.label) : [];
  const menuGroups: readonly (readonly SelectionAction[])[] = tray
    ? [visibleActions.map(({ pending, icon, disabled, ...action }) => ({ ...action, icon, disabled: disabled || pending }))]
    : props.groups;
  const className = tray ? `mp-action-tray${props.className ? ` ${props.className}` : ""}` : "";
  const bar = (
    <div className={`mp-selection-bar mp-glass${className ? ` ${className}` : ""}`}
      data-open={isOpen} aria-hidden={!isOpen} inert={!isOpen}
      onContextMenu={(event) => {
        event.preventDefault();
        setMenu({ anchor: event.currentTarget, x: event.clientX, y: event.clientY });
      }}>
      {"groups" in props ? (
        props.groups.filter((group) => group.length > 0).map((group, groupIndex) => (
          <span className="mp-selection-action-group" key={group.map((action) => action.id).join("-")}>
            {groupIndex > 0 ? <span className="mp-sel-sep" aria-hidden="true" /> : null}
            {group.map((action) => props.showLabels ? (
              <Button key={action.id} variant="ghost" tone={action.tone ?? "default"} disabled={action.disabled} onClick={action.onSelect}>
                {action.icon}{action.label}
              </Button>
            ) : (
              <IconButton key={action.id} className={`mp-detail-action${action.tone === "danger" ? " mp-detail-action--danger" : ""}`}
                label={action.label} disabled={action.disabled} onClick={action.onSelect}>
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
  if (portalHost === undefined) return null;
  return <>
    {portalHost ? createPortal(bar, portalHost) : bar}
    {menu && isOpen && menuGroups.some((group) => group.length > 0) ? (
      <DriveMenu label={props.menuLabel} anchor={menu.anchor} point={{ x: menu.x, y: menu.y }}
        dismissOnAnchorClick onClose={() => setMenu(null)}>
        <SelectionActionMenuItems groups={menuGroups} onSelect={(action) => { setMenu(null); action.onSelect(); }} />
      </DriveMenu>
    ) : null}
  </>;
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
      {group.map((action) => <MenuItem key={action.id}
        className={action.tone === "danger" ? "mp-menu-danger" : undefined} disabled={action.disabled}
        onClick={() => onSelect ? onSelect(action) : action.onSelect()}>
        {isElement(action.icon) ? cloneElement(action.icon, { size: 16 }) : action.icon}{action.label}
      </MenuItem>)}
    </Fragment>)}
  </>;
}

function isElement(value: ReactNode): value is ReactElement<{ size?: number }> {
  return typeof value === "object" && value !== null && "type" in value && "props" in value;
}

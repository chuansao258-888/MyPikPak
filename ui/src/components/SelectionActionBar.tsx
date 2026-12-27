import { cloneElement, createContext, Fragment, useContext, useEffect, useLayoutEffect, useRef, useState, type ReactElement, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { DriveMenu, DriveMenuSeparator } from "./DriveMenu";
import { MenuItem } from "./MenuItem";
import { useSelectionBarPresence } from "./selectionBarPresence";
import { TrayAction, TrayCaption } from "./TrayAction";
import { useDismissOnOutsideClick } from "./useDismissOnOutsideClick";

export const KeepAliveActiveContext = createContext(true);

export interface SelectionAction {
  id: string;
  /** LC-81: a tray shows the icon alone, so it cannot be left out. */
  icon: ReactElement<{ size?: number }>;
  label: string;
  onSelect: () => void;
  tone?: "danger";
  disabled?: boolean;
}

export interface ActionTrayAction extends SelectionAction {
  pending?: boolean;
}

interface SelectionBarBaseProps {
  open: boolean;
  /** RCM-1: a right click on the bar opens the menu of the selection; its accessible name. */
  menuLabel: string;
}

interface SelectionActionBarProps extends SelectionBarBaseProps {
  groups: readonly (readonly SelectionAction[])[];
}

interface ActionTrayProps extends SelectionBarBaseProps {
  summary?: ReactNode;
  progress?: ReactNode;
  actions: readonly ActionTrayAction[];
  className?: string;
}

/** UIF-R33 / UI-11 / LC-81: the one bottom tray — selection actions or a summary/progress/actions tray, icons only —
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
  const bar = useRef<HTMLDivElement>(null);
  const [namedId, setNamedId] = useState<string | null>(null);
  const hideName = () => setNamedId(null);
  // Without refs a press anywhere takes the name away. Esc keeps its other effects.
  useDismissOnOutsideClick({ open: namedId !== null, refs: [], onDismiss: hideName, onEscape: hideName, capture: true });
  const tray = !("groups" in props);
  const visibleActions = tray ? props.actions.filter((action) => action.label) : [];
  const menuGroups: readonly (readonly SelectionAction[])[] = tray
    ? [visibleActions.map(({ pending, disabled, ...action }) => ({ ...action, disabled: disabled || pending }))]
    : props.groups;
  const namedAction = isOpen && !menu ? menuGroups.flat().find((action) => action.id === namedId) : undefined;
  // A name that lost its bar or its action, or gave way to the menu, does not come back with them.
  if (namedId !== null && !namedAction) setNamedId(null);
  const renderAction = (action: ActionTrayAction) => (
    <TrayAction key={action.id} action={action} named={action.id === namedAction?.id}
      onNamedChange={(named) => setNamedId((current) => (named ? action.id : current === action.id ? null : current))} />
  );
  const className = tray ? `mp-action-tray${props.className ? ` ${props.className}` : ""}` : "";
  const content = <>
    <div ref={bar} className={`mp-selection-bar mp-glass${className ? ` ${className}` : ""}`}
      data-open={isOpen} aria-hidden={!isOpen} inert={!isOpen}
      onContextMenu={(event) => {
        event.preventDefault();
        setMenu({ anchor: event.currentTarget, x: event.clientX, y: event.clientY });
      }}>
      {"groups" in props ? (
        props.groups.filter((group) => group.length > 0).map((group, groupIndex) => (
          <span className="mp-selection-action-group" key={groupIndex}>
            {groupIndex > 0 ? <span className="mp-sel-sep" aria-hidden="true" /> : null}
            {group.map(renderAction)}
          </span>
        ))
      ) : (
        <>
          <div className="mp-action-tray-summary">
            {props.summary ? <span className="mp-action-tray-text">{props.summary}</span> : null}
            {props.progress ? <div className="mp-action-tray-progress">{props.progress}</div> : null}
          </div>
          {visibleActions.length > 0 ? (
            <div className="mp-action-tray-actions">{visibleActions.map(renderAction)}</div>
          ) : null}
        </>
      )}
    </div>
    {namedAction ? <TrayCaption label={namedAction.label} bar={bar} /> : null}
  </>;
  if (portalHost === undefined) return null;
  return <>
    {portalHost ? createPortal(content, portalHost) : content}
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
        {cloneElement(action.icon, { size: 16 })}{action.label}
      </MenuItem>)}
    </Fragment>)}
  </>;
}

// Compile-time contract: an action of a tray cannot leave its icon out.
// @ts-expect-error icon is required
const missingIcon: ActionTrayAction = { id: "stop", label: "stop", onSelect: () => undefined };
void missingIcon;

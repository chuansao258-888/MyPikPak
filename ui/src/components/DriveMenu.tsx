import { Children, createContext, isValidElement, useEffect, useRef, type ReactElement, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { DURATION, EASE, isReducedMotionActive, runInterruptibleAnimation } from "./motion";
import { isKeyboardInUse } from "./shortcuts/keyPress";
import { useDismissOnOutsideClick } from "./useDismissOnOutsideClick";
import { useFloatingPlacement, type FloatingPlacement, type FloatingPoint } from "./floating";

/** A submenu sits beside its menu in the body and still belongs to it: it puts its node here. */
export const DriveSubmenuContext = createContext<RefObject<HTMLDivElement | null> | null>(null);

interface DriveMenuProps {
  /** The shared context-menu surface unless the caller owns another one. */
  className?: string;
  label: string;
  anchor?: HTMLElement;
  /** Legacy caller-computed coordinates; kept until Phase 2 migrates call sites. */
  position?: { left: number; top: number };
  placement?: FloatingPlacement;
  point?: FloatingPoint | null;
  offset?: number;
  margin?: number;
  matchWidth?: boolean;
  strategy?: "fixed" | "absolute";
  container?: HTMLElement | null;
  minSpace?: number;
  transformOrigin?: string;
  /** Changes whenever the owner opens a new menu, so a reopen during the exit
   * animation cancels that exit instead of being torn down by it. */
  reopenToken?: unknown;
  /** Context menus anchored to a canvas/row should close when clicking the anchor itself. */
  dismissOnAnchorClick?: boolean;
  onClose: (restoreFocus: boolean) => void;
  children: ReactNode;
}

const SECONDARY_BUTTON = 2;

/** A disabled entry cannot take the focus, so opening and the arrow keys pass over it. */
const ENABLED_ITEM = "button:not(:disabled)";

/** Shared visual grouping marker for contextual file actions. */
export function DriveMenuSeparator() {
  return <div className="mp-menu-separator" role="separator" />;
}

/** Keep conditional action groups from leaving visual separators at menu edges. */
function visibleMenuChildren(children: ReactNode) {
  const items = Children.toArray(children).filter((child): child is ReactElement => isValidElement(child));
  return items.filter((child, index) => {
    if (child.type !== DriveMenuSeparator) return true;
    return index > 0 && index < items.length - 1 && items[index - 1]?.type !== DriveMenuSeparator;
  });
}

export function DriveMenu({
  className = "mp-context-menu",
  label,
  anchor,
  position,
  placement = "bottom-start",
  point = null,
  offset,
  margin,
  matchWidth,
  strategy,
  container,
  minSpace,
  transformOrigin,
  reopenToken,
  dismissOnAnchorClick = false,
  onClose,
  children,
}: DriveMenuProps) {
  const menu = useRef<HTMLDivElement>(null);
  const submenu = useRef<HTMLDivElement>(null);
  const motion = useRef<Animation | null>(null);
  const exitMotion = useRef<Animation | null>(null);
  const floating = useFloatingPlacement({
    anchor: position ? null : anchor ?? null,
    point: position ? null : point,
    floatingRef: menu,
    placement,
    offset,
    margin,
    matchWidth,
    strategy,
    container,
    minSpace,
  });
  const style = position
    ? { ...position, transformOrigin: transformOrigin ?? "top left" }
    : { ...floating.style, ...(transformOrigin ? { transformOrigin } : {}) };
  const close = useRef(onClose);
  close.current = onClose;
  // Updated during render (like the close ref) so a pending exit can tell synchronously
  // that a newer menu has opened and must not be closed by it.
  const token = useRef(reopenToken);
  token.current = reopenToken;
  const closeMenu = () => {
    if (!menu.current?.animate) {
      close.current(true);
      return;
    }
    if (menu.current.dataset.closing === "true") return;
    menu.current.dataset.closing = "true";
    const closingToken = token.current;
    motion.current?.commitStyles?.();
    motion.current?.cancel();
    const exit = menu.current.animate([{ opacity: getComputedStyle(menu.current).opacity }, { opacity: 0 }], {
      duration: isReducedMotionActive() ? DURATION.reduced : DURATION.popoverExit, easing: EASE.standard, fill: "forwards",
    });
    exitMotion.current = exit;
    exit.finished.then(() => {
      if (token.current !== closingToken) return;
      // Restore focus to the anchor only if it is still ours: another menu opened during
      // the exit animation owns focus now and must keep it (Escape has to reach it).
      const active = document.activeElement;
      close.current(!active || active === document.body || Boolean(menu.current?.contains(active) || submenu.current?.contains(active)));
    }).catch(() => undefined);
  };
  const dismiss = useRef(closeMenu);
  dismiss.current = closeMenu;

  useEffect(() => {
    // A changed token means this node was reopened before its exit finished.
    if (menu.current) delete menu.current.dataset.closing;
    runInterruptibleAnimation(menu.current, motion,
      [{ transform: "scale(0.96)", opacity: 0 }, { transform: "scale(1)", opacity: 1 }],
      [{ opacity: 0 }, { opacity: 1 }],
      { duration: DURATION.fast, easing: EASE.standard });
    if (menu.current) {
      menu.current.scrollTop = 0;
      // UI-45: opened with the pointer, the focused item shows no ring before the first key.
      if (isKeyboardInUse()) delete menu.current.dataset.openedBy;
      else menu.current.dataset.openedBy = "pointer";
    }
    // A search field comes before the entries, or the first letters would be lost (F1, G1). Without an entry
    // that can run the menu itself holds the focus, so Esc and the arrows reach it.
    const target = menu.current?.querySelector<HTMLElement>("input") ?? menu.current?.querySelector<HTMLElement>(ENABLED_ITEM);
    (target ?? menu.current)?.focus({ preventScroll: true });
    const resize = () => close.current(true);
    window.addEventListener("resize", resize);
    return () => {
      window.removeEventListener("resize", resize);
      exitMotion.current?.cancel();
      exitMotion.current = null;
    };
  }, [anchor, className, label, reopenToken]);

  useDismissOnOutsideClick({
    open: true,
    refs: [menu, submenu],
    isDismissIgnored: (target, event) => !dismissOnAnchorClick && event.button !== SECONDARY_BUTTON
      && Boolean(anchor?.contains(target)),
    onDismiss: (event) => {
      if (event?.button !== SECONDARY_BUTTON) {
        dismiss.current();
        return;
      }
      // RCM-3: the same right click opens the next menu, so this one is gone before it does and
      // no exit animation closes the new one later.
      exitMotion.current?.cancel();
      close.current(false);
    },
    closeOnEscape: false,
  });

  return createPortal(<DriveSubmenuContext value={submenu}>
    <div ref={menu} role="menu" aria-label={label} tabIndex={-1} data-focus-sink data-over-dialog={anchor?.closest(".mp-dialog-mask") ? "true" : undefined} className={`mp-drive-menu mp-glass mp-glass-menu ${className}`}
      style={style}
      onKeyDown={(event) => {
        delete event.currentTarget.dataset.openedBy;
        if (event.key === "Escape" || event.key === "Tab") {
          if (event.key === "Escape") event.preventDefault();
          dismiss.current();
          return;
        }
        // React passes the keys of the submenu on to its menu; they move inside the submenu.
        const list = submenu.current?.contains(document.activeElement) ? submenu.current : event.currentTarget;
        const buttons = Array.from(list.querySelectorAll<HTMLButtonElement>(ENABLED_ITEM));
        const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
        const n = buttons.length;
        const target = event.key === "Home" ? 0 : event.key === "End" ? n - 1
          : event.key === "ArrowDown" ? (index + 1) % n
          : event.key === "ArrowUp" ? (Math.max(index, 0) - 1 + n) % n : null;
        if (target !== null) {
          event.preventDefault();
          buttons[target]?.focus({ preventScroll: true });
        }
      }}>
      {visibleMenuChildren(children)}
    </div>
  </DriveSubmenuContext>, document.body);
}

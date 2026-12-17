import { Children, isValidElement, useEffect, useRef, type ReactElement, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { DURATION, EASE, isReducedMotionActive, runInterruptibleAnimation } from "./motion";
import { useDismissOnOutsideClick } from "./useDismissOnOutsideClick";
import { useFloatingPlacement, type FloatingPlacement, type FloatingPoint } from "./floating";

interface DriveMenuProps {
  className: string;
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
  className,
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
      close.current(!active || active === document.body || Boolean(menu.current?.contains(active)));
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
    menu.current?.querySelector("button")?.focus({ preventScroll: true });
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
    refs: dismissOnAnchorClick ? [menu] : [menu, { current: anchor ?? null }],
    onDismiss: () => dismiss.current(),
    closeOnEscape: false,
  });

  return createPortal(<>
    <div ref={menu} role="menu" aria-label={label} className={`mp-drive-menu mp-glass mp-glass-menu ${className}`}
      style={style}
      onKeyDown={(event) => {
        if (event.key === "Escape" || event.key === "Tab") {
          if (event.key === "Escape") event.preventDefault();
          dismiss.current();
          return;
        }
        const buttons = Array.from(event.currentTarget.querySelectorAll("button"));
        const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
        const n = buttons.length;
        const target = event.key === "Home" ? 0 : event.key === "End" ? n - 1
          : event.key === "ArrowDown" ? (index + 1) % n
          : event.key === "ArrowUp" ? (index - 1 + n) % n : null;
        if (target !== null) {
          event.preventDefault();
          buttons[target]?.focus({ preventScroll: true });
        }
      }}>
      {visibleMenuChildren(children)}
    </div>
  </>, document.body);
}

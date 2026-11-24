import { useEffect, useRef, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { isReducedMotionActive, runInterruptibleAnimation } from "../../components/motion";

interface DriveMenuProps {
  className: string;
  label: string;
  anchor: HTMLElement;
  position: { left: number; top: number };
  cutout?: DOMRect;
  transformOrigin?: string;
  onClose: (restoreFocus: boolean) => void;
  children: ReactNode;
}

export function DriveMenu({ className, label, anchor, position, cutout, transformOrigin = "top left", onClose, children }: DriveMenuProps) {
  const menu = useRef<HTMLDivElement>(null);
  const motion = useRef<Animation | null>(null);
  const close = useRef(onClose);
  close.current = onClose;
  const closeMenu = () => {
    if (!menu.current?.animate) {
      close.current(true);
      return;
    }
    if (menu.current.dataset.closing === "true") return;
    menu.current.dataset.closing = "true";
    motion.current?.commitStyles?.();
    motion.current?.cancel();
    const exit = menu.current.animate([{ opacity: getComputedStyle(menu.current).opacity }, { opacity: 0 }], {
      duration: isReducedMotionActive() ? 120 : 100, easing: "cubic-bezier(0.2, 0, 0, 1)", fill: "forwards",
    });
    exit.finished.then(() => close.current(true)).catch(() => undefined);
  };
  const dismiss = useRef(closeMenu);
  dismiss.current = closeMenu;

  useEffect(() => {
    runInterruptibleAnimation(menu.current, motion,
      [{ transform: "scale(0.96)", opacity: 0 }, { transform: "scale(1)", opacity: 1 }],
      [{ opacity: 0 }, { opacity: 1 }],
      { duration: 140, easing: "cubic-bezier(0.2, 0, 0, 1)" });
    menu.current?.querySelector("button")?.focus({ preventScroll: true });
    const pointerDown = (event: PointerEvent) => {
      if (event.target instanceof Node && !menu.current?.contains(event.target) && !anchor.contains(event.target)) {
        dismiss.current();
      }
    };
    const resize = () => close.current(true);
    document.addEventListener("pointerdown", pointerDown);
    window.addEventListener("resize", resize);
    return () => {
      document.removeEventListener("pointerdown", pointerDown);
      window.removeEventListener("resize", resize);
    };
  }, [anchor, className, label]);

  const masks: CSSProperties[] = cutout ? [
    { left: 0, width: cutout.left, top: 0, bottom: 0 },
    { left: cutout.right, right: 0, top: 0, bottom: 0 },
    { left: cutout.left, width: cutout.width, top: 0, height: cutout.top },
    { left: cutout.left, width: cutout.width, top: cutout.bottom, bottom: 0 },
  ] : [];

  return createPortal(<>
    {masks.map((style, index) => <div key={index} className="mp-backdrop-cutout" style={style} aria-hidden="true" />)}
    <div ref={menu} role="menu" aria-label={label} className={`mp-drive-menu mp-glass mp-glass-menu ${className}`}
      style={{ ...position, transformOrigin }}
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
      {children}
    </div>
  </>, document.body);
}

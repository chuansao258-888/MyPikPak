import { useEffect, useRef, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";

interface DriveMenuProps {
  className: string;
  label: string;
  anchor: HTMLElement;
  position: { left: number; top: number };
  cutout?: DOMRect;
  onClose: (restoreFocus: boolean) => void;
  children: ReactNode;
}

export function DriveMenu({ className, label, anchor, position, cutout, onClose, children }: DriveMenuProps) {
  const menu = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;

  useEffect(() => {
    menu.current?.querySelector("button")?.focus({ preventScroll: true });
    const pointerDown = (event: PointerEvent) => {
      if (event.target instanceof Node && !menu.current?.contains(event.target) && !anchor.contains(event.target)) {
        close.current(true);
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
      style={position}
      onKeyDown={(event) => {
        if (event.key === "Escape" || event.key === "Tab") {
          if (event.key === "Escape") event.preventDefault();
          close.current(true);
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

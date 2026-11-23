import { useCallback, useEffect, useRef, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { isReducedMotionActive, runInterruptibleAnimation, SPRING_GLASS_EASING } from "./motion";

export interface DialogProps {
  open: boolean;
  closeDisabled?: boolean;
  labelledBy?: string;
  className?: string;
  dismissOnMask?: boolean;
  onClose: () => void;
  children: ReactNode;
}

const MASK_EASING = "cubic-bezier(0.2, 0, 0, 1)";
const EXIT_EASING = "cubic-bezier(0.3, 0, 1, 1)";

const FOCUSABLE =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * Shared modal shell (M-02): 220 ms mask fade, panel scale 0.94→1 + translateY 10→0
 * on a spring/glass curve, 160 ms exit, focus trap, Escape and focus restore.
 */
export function Dialog({
  open,
  closeDisabled = false,
  labelledBy,
  className = "",
  dismissOnMask = false,
  onClose,
  children,
}: DialogProps) {
  const maskRef = useRef<HTMLDivElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const maskAnim = useRef<Animation | null>(null);
  const inAnim = useRef<Animation | null>(null);
  const outAnim = useRef<Animation | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const closeDisabledRef = useRef(closeDisabled);
  closeDisabledRef.current = closeDisabled;
  const closedRef = useRef(false);

  const requestClose = useCallback(() => {
    if (closeDisabledRef.current || closedRef.current) {
      return;
    }
    closedRef.current = true;
    const reduced = isReducedMotionActive();
    const duration = reduced ? 120 : 160;
    maskRef.current?.animate?.([{ opacity: 1 }, { opacity: 0 }], {
      duration: reduced ? 120 : 200,
      easing: MASK_EASING,
      fill: "both",
    });
    const anim = panelRef.current?.animate?.(
      reduced
        ? [{ opacity: 0 }]
        : [
            { opacity: 1, transform: "scale(1) translateY(0)" },
            { opacity: 0, transform: "scale(0.97)" },
          ],
      { duration, easing: EXIT_EASING, fill: "both" },
    );
    if (!anim) {
      onCloseRef.current();
      return;
    }
    outAnim.current = anim;
    anim.finished?.then(() => onCloseRef.current()).catch(() => undefined);
  }, []);

  useEffect(() => {
    if (!open) {
      return;
    }
    const origin = document.activeElement;
    closedRef.current = false;
    outAnim.current?.cancel();
    const reduced = isReducedMotionActive();
    // M-02: the panel grows from the control that opened it (the focused trigger); centre when unknown.
    const panelEl = panelRef.current;
    if (panelEl) {
      const box = origin instanceof HTMLElement && origin !== document.body && origin.isConnected
        ? origin.getBoundingClientRect() : null;
      const own = panelEl.getBoundingClientRect();
      panelEl.style.transformOrigin = box && box.width > 0 && box.height > 0
        ? `${Math.round(box.left + box.width / 2 - own.left)}px ${Math.round(box.top + box.height / 2 - own.top)}px`
        : "50% 50%";
    }
    runInterruptibleAnimation(
      maskRef.current,
      maskAnim,
      [{ opacity: 0 }, { opacity: 1 }],
      [{ opacity: 0.85 }, { opacity: 1 }],
      { duration: 220, easing: MASK_EASING },
    );
    runInterruptibleAnimation(
      panelRef.current,
      inAnim,
      [
        { opacity: 0, transform: "scale(0.94) translateY(10px)" },
        { opacity: 1, transform: "scale(1) translateY(0)" },
      ],
      [{ opacity: 0.8 }, { opacity: 1 }],
      { duration: reduced ? 120 : 220, easing: SPRING_GLASS_EASING },
    );
    const first = panelRef.current?.querySelector<HTMLElement>(FOCUSABLE);
    first?.focus({ preventScroll: true });
    return () => {
      maskAnim.current?.cancel();
      inAnim.current?.cancel();
      outAnim.current?.cancel();
      if (origin instanceof HTMLElement && origin.isConnected) origin.focus({ preventScroll: true });
    };
  }, [open, requestClose]);

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      requestClose();
      return;
    }
    if (event.key !== "Tab") {
      return;
    }
    const panel = panelRef.current;
    if (!panel) {
      return;
    }
    const focusables = Array.from(panel.querySelectorAll<HTMLElement>(FOCUSABLE));
    if (focusables.length === 0) {
      event.preventDefault();
      panel.focus({ preventScroll: true });
      return;
    }
    const first = focusables[0]!;
    const last = focusables.at(-1)!;
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  };

  if (!open) return null;

  return createPortal(
    <div
      ref={maskRef}
      className="mp-dialog-mask"
      onPointerDown={(event) => {
        if (dismissOnMask && event.target === event.currentTarget) {
          requestClose();
        }
      }}
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={labelledBy}
        tabIndex={-1}
        className={`mp-dialog-panel mp-glass ${className}`.trim()}
        onKeyDown={handleKeyDown}
        onClickCapture={(event) => {
          if (event.target instanceof Element && event.target.closest("[data-dialog-cancel]")) {
            event.preventDefault();
            event.stopPropagation();
            requestClose();
          }
        }}
      >
        {children}
      </div>
    </div>,
    document.body,
  );
}

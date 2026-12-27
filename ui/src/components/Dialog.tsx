import { useCallback, useEffect, useId, useRef, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { confirmButton, firstDialogFocus, handleDialogEnter, handleDialogKeyCapture, openingPresses } from "./dialogKeyboard";
import { Icon } from "./Icon";
import { DURATION, isReducedMotionActive, runInterruptibleAnimation, SPRING_GLASS_EASING } from "./motion";

export interface DialogProps {
  open: boolean;
  closeDisabled?: boolean;
  /** A primary action is in flight: outside dismissal is ignored. */
  pending?: boolean;
  /** Choice controls can keep Enter from submitting a dialog with several independent edits. */
  ignoreChoiceEnter?: boolean;
  /** The form has unsaved input: outside dismissal keeps the dialog open and nudges it. */
  dirty?: boolean;
  title?: ReactNode;
  description?: ReactNode;
  /** Body slot rendered inside `.mp-dialog-body` (details and picker dialogs host their content here). */
  body?: ReactNode;
  bodyClassName?: string;
  /** When set (even to an empty string), wraps the dialog slots in `.mp-dialog-surface`. */
  surfaceClassName?: string;
  /** Extra `data-*` attributes forwarded to the dialog panel (e.g. `data-dialog="file-detail"`). */
  panelData?: Readonly<Partial<Record<`data-${string}`, string>>>;
  footer?: ReactNode;
  labelledBy?: string;
  /** Accessible name of the header ✕ button when `title` is set (caller locale copy). */
  closeLabel?: string;
  className?: string;
  headerClassName?: string;
  footerClassName?: string;
  /** @deprecated Dialogs light-dismiss by default; retained for compatibility with older callers. */
  dismissOnMask?: boolean;
  /**
   * §2.5 M-02 origin: a real element wins, explicit `null` centres without reading the
   * active element, and only `undefined` allows the validated active-element fallback.
   */
  originElement?: HTMLElement | null;
  /** Keys the dialog itself has no use for (arrows, Home, End), wherever the focus stands in it. */
  onOtherKey?: (event: KeyboardEvent<HTMLDivElement>) => void;
  onClose: () => void;
  children?: ReactNode;
}

const MASK_EASING = "cubic-bezier(0.2, 0, 0, 1)";
const EXIT_EASING = "cubic-bezier(0.3, 0, 1, 1)";

const FOCUSABLE =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function isHiddenSubtree(element: HTMLElement): boolean {
  let node: HTMLElement | null = element;
  while (node) {
    if (node.hidden) return true;
    const style = window.getComputedStyle(node);
    if (style.display === "none" || style.visibility === "hidden") return true;
    node = node.parentElement;
  }
  return false;
}

function viewportSize() {
  return {
    width: window.innerWidth || document.documentElement.clientWidth,
    height: window.innerHeight || document.documentElement.clientHeight,
  };
}

/** Valid origin: connected, painted, non-zero and at least partially inside the viewport. */
function isValidOrigin(element: HTMLElement | null): element is HTMLElement {
  if (!element || !element.isConnected) return false;
  const rect = element.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return false;
  if (isHiddenSubtree(element)) return false;
  const { width, height } = viewportSize();
  return rect.right > 0 && rect.bottom > 0 && rect.left < width && rect.top < height;
}

function focusFallback(closing: HTMLElement | null): void {
  if ([...document.querySelectorAll('[aria-modal="true"], dialog[open]')]
    .some((modal) => modal !== closing)) return;
  const candidates = Array.from(document.querySelectorAll<HTMLElement>("[data-dialog-focus-fallback], main, [role='main']"));
  const target = candidates.find((candidate) => !candidate.hasAttribute("disabled")
    && candidate.getAttribute("aria-disabled") !== "true" && !isHiddenSubtree(candidate));
  if (!target) return;
  if (!target.hasAttribute("tabindex")) target.setAttribute("tabindex", "-1");
  // UI-49: the container only keeps the focus from getting lost; a ring around the whole page says nothing.
  if (target.tabIndex < 0) target.setAttribute("data-focus-sink", "");
  target.focus({ preventScroll: true });
}

/**
 * Shared modal shell (M-02): 220 ms mask fade, panel scale 0.94→1 + translateY 10→0
 * on a spring/glass curve, 160 ms exit, focus trap, Escape and focus restore.
 */
export function Dialog({
  open,
  closeDisabled = false,
  labelledBy,
  className = "",
  pending = false,
  ignoreChoiceEnter = false,
  dirty = false,
  closeLabel,
  title,
  description,
  body,
  bodyClassName = "",
  surfaceClassName,
  panelData,
  footer,
  headerClassName = "",
  footerClassName = "",
  dismissOnMask = true,
  originElement,
  onOtherKey,
  onClose,
  children,
}: DialogProps) {
  const generatedTitleId = useId();
  const generatedDescriptionId = useId();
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
  const openingPress = useRef(openingPresses());
  const originElementRef = useRef(originElement);
  originElementRef.current = originElement;
  const maskPointerDown = useRef(false);
  const pendingRef = useRef(pending);
  pendingRef.current = pending;
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;

  const requestClose = useCallback(() => {
    if (closeDisabledRef.current || closedRef.current || pendingRef.current) {
      return;
    }
    closedRef.current = true;
    const reduced = isReducedMotionActive();
    const duration = reduced ? DURATION.reduced : DURATION.coverCrossfade;
    maskRef.current?.animate?.([{ opacity: 1 }, { opacity: 0 }], {
      duration,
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

  const requestMaskDismiss = useCallback(() => {
    if (pendingRef.current) return;
    if (dirtyRef.current) {
      if (!isReducedMotionActive()) {
        panelRef.current?.animate?.(
          [{ transform: "scale(1)" }, { transform: "scale(1.015)" }, { transform: "scale(1)" }],
          { duration: DURATION.reduced, easing: MASK_EASING },
        );
      }
      panelRef.current?.focus({ preventScroll: true });
      return;
    }
    requestClose();
  }, [requestClose]);

  useEffect(() => {
    if (!open) {
      return;
    }
    const previousActive = document.activeElement;
    const previousActiveElement = previousActive instanceof HTMLElement && previousActive !== document.body
      ? previousActive : null;
    const explicitElement = originElementRef.current instanceof HTMLElement ? originElementRef.current : null;
    const inferredOrigin = originElementRef.current === undefined ? previousActiveElement : null;
    // Explicit null means "centre and do not infer focus": restore goes to the caller's safe owner.
    const restoreTarget = explicitElement ?? inferredOrigin;
    closedRef.current = false;
    outAnim.current?.cancel();
    const reduced = isReducedMotionActive();
    const panelEl = panelRef.current;
    if (panelEl) {
      // Animation and return-focus share the same three-level origin contract:
      // explicit element, explicit null (centre), then active-element fallback.
      const animationOrigin = explicitElement ?? inferredOrigin;
      const box = isValidOrigin(animationOrigin) ? animationOrigin.getBoundingClientRect() : null;
      const own = panelEl.getBoundingClientRect();
      panelEl.style.transformOrigin = box
        ? `${Math.round(box.left + box.width / 2 - own.left)}px ${Math.round(box.top + box.height / 2 - own.top)}px`
        : "50% 50%";
    }
    runInterruptibleAnimation(
      maskRef.current,
      maskAnim,
      [{ opacity: 0 }, { opacity: 1 }],
      [{ opacity: 0.85 }, { opacity: 1 }],
      { duration: DURATION.normal, easing: MASK_EASING },
    );
    runInterruptibleAnimation(
      panelRef.current,
      inAnim,
      [
        { opacity: 0, transform: "scale(0.94) translateY(10px)" },
        { opacity: 1, transform: "scale(1) translateY(0)" },
      ],
      [{ opacity: 0.8 }, { opacity: 1 }],
      { duration: reduced ? DURATION.reduced : DURATION.normal, easing: SPRING_GLASS_EASING },
    );
    // KBD-2: the field to fill in, else the confirming button; the panel holds the focus while
    // that button cannot run yet. KBD-3: the press that opened the dialog runs nothing in it.
    openingPress.current = openingPresses();
    let awaitsConfirm = false;
    if (panelEl) {
      const first = firstDialogFocus(panelEl, FOCUSABLE, isHiddenSubtree);
      awaitsConfirm = first.awaitsConfirm;
      first.target.focus({ preventScroll: true });
    }
    // LC-37: when the focused control leaves the dialog or turns disabled, focus
    // returns to the panel so Esc and Tab keep working (menus, result states).
    const keepFocusInside = () => {
      const panel = panelRef.current;
      if (!panel || !panel.isConnected) return;
      const active = document.activeElement;
      const readyConfirm = awaitsConfirm && active === panel ? confirmButton(panel) : null;
      if (readyConfirm) {
        awaitsConfirm = false;
        readyConfirm.focus({ preventScroll: true });
        return;
      }
      if (active instanceof HTMLElement && active !== document.body) {
        if (panel.contains(active)) {
          if (!active.matches(":disabled") && active.getAttribute("aria-disabled") !== "true"
            && !isHiddenSubtree(active)) return;
        } else if (active.isConnected && !isHiddenSubtree(active) && !active.matches(":disabled")) {
          // A portalled control owned by the dialog (Select listbox, date picker, menu) keeps focus.
          return;
        }
      }
      const otherModal = [...document.querySelectorAll<HTMLElement>('[aria-modal="true"], dialog[open]')]
        .some((modal) => modal !== panel);
      if (otherModal) return;
      panel.focus({ preventScroll: true });
    };
    const observer = panelEl && typeof MutationObserver !== "undefined"
      ? new MutationObserver(keepFocusInside)
      : null;
    if (observer && panelEl) {
      observer.observe(panelEl, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ["disabled", "hidden", "aria-disabled"],
      });
    }
    const onFocusOut = (event: FocusEvent) => {
      const next = event.relatedTarget;
      if (next instanceof Node && panelEl?.contains(next)) return;
      // Moving to a portalled control (Select listbox, date picker, another dialog) keeps its focus.
      if (next instanceof HTMLElement && next !== document.body && next.isConnected) return;
      // A removed or disabled control blurs to body; check once the browser has settled focus.
      queueMicrotask(keepFocusInside);
    };
    panelEl?.addEventListener("focusout", onFocusOut);
    return () => {
      maskAnim.current?.cancel();
      inAnim.current?.cancel();
      outAnim.current?.cancel();
      observer?.disconnect();
      panelEl?.removeEventListener("focusout", onFocusOut);
      if (isValidOrigin(restoreTarget)) restoreTarget.focus({ preventScroll: true });
      else focusFallback(panelEl);
    };
  }, [open, requestClose]);

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      requestClose();
      return;
    }
    if (event.key === "Delete" || event.key === "Backspace") {
      // Portaled modals still bubble through the React tree; keep destructive
      // file shortcuts on the page from firing while a dialog is open.
      event.stopPropagation();
      return;
    }
    const panel = panelRef.current;
    if (!panel) {
      return;
    }
    if (event.key === "Enter") {
      handleDialogEnter(event, panel);
      return;
    }
    if (event.key !== "Tab") {
      onOtherKey?.(event);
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
    if (event.shiftKey && (document.activeElement === first || document.activeElement === panel)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  };

  if (!open) return null;

  // reuse-ignore: local JSX variable, not a function (gate regex false positive, follow-up G11-JSX)
  const slots = (
    <>
      {title ? (
        <header className={`mp-dialog-header mp-dialog-header--slots ${headerClassName}`.trim()}>
          <div className="mp-dialog-heading">
            <div id={labelledBy ? undefined : generatedTitleId} className="mp-dialog-title">{title}</div>
          </div>
          <button type="button" className="mp-detail-close" aria-label={closeLabel} disabled={closeDisabled}
            onClick={requestClose}>
            <Icon name="x" size={16} />
          </button>
        </header>
      ) : null}
      {description ? <div id={generatedDescriptionId} className="mp-dialog-description">{description}</div> : null}
      {body !== undefined ? (
        <div className={["mp-dialog-body", bodyClassName].filter(Boolean).join(" ")}>{body}</div>
      ) : null}
      {children}
      {footer ? <footer className={`mp-dialog-footer ${footerClassName}`.trim()}>{footer}</footer> : null}
    </>
  );

  return createPortal(
    <div
      ref={maskRef}
      className="mp-dialog-mask"
      onPointerDown={(event) => {
        maskPointerDown.current = dismissOnMask && event.button === 0 && event.target === event.currentTarget;
      }}
      onPointerUp={(event) => {
        const dismiss = maskPointerDown.current && event.button === 0 && event.target === event.currentTarget;
        maskPointerDown.current = false;
        if (dismiss) requestMaskDismiss();
      }}
      onPointerCancel={() => { maskPointerDown.current = false; }}
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={labelledBy ?? (title ? generatedTitleId : undefined)}
        aria-describedby={description ? generatedDescriptionId : undefined}
        tabIndex={-1}
        className={`mp-dialog-panel mp-glass ${className}`.trim()}
        {...panelData}
        onKeyDownCapture={(event) => {
          if (panelRef.current) handleDialogKeyCapture(event, panelRef.current, openingPress.current, closedRef.current, ignoreChoiceEnter);
        }}
        onKeyDown={handleKeyDown}
        onClickCapture={(event) => {
          if (event.target instanceof Element && event.target.closest("[data-dialog-cancel]")) {
            event.preventDefault();
            event.stopPropagation();
            requestClose();
          }
        }}
      >
        {surfaceClassName !== undefined ? (
          <div className={`mp-dialog-surface ${surfaceClassName}`.trim()}>{slots}</div>
        ) : slots}
      </div>
    </div>,
    document.body,
  );
}

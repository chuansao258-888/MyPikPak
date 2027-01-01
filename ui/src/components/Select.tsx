import { Children, isValidElement, useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type ReactElement, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Icon } from "./Icon";
import { DURATION, EASE, isReducedMotionActive, runInterruptibleAnimation } from "./motion";
import { useDismissOnOutsideClick } from "./useDismissOnOutsideClick";
import { useFloatingPlacement } from "./floating";
import { Truncate } from "./Truncate";

interface OptionData {
  value: string;
  label: string;
  disabled: boolean;
}

/**
 * Custom glass dropdown replacing the native <select> (UI restyle, AD-06 / UIRS-PR-04).
 * Same API as before: <Select id value onChange><option value>label</option>…</Select>.
 * - Trigger: role="combobox" button, labelled by an external <label htmlFor={id}>.
 * - Popup: role="listbox" in a body portal (never clipped by the dialog), positioned under the trigger.
 * - Keyboard: ↑/↓/Home/End move, Enter/Space choose, Escape closes ONLY the listbox (does not close the dialog),
 *   Tab closes and continues the normal tab order; focus returns to the trigger after choosing or closing.
 */
export function Select({ id, value, onChange, size = "md", children }: {
  id: string;
  value: string;
  onChange: (value: string) => void;
  /** CONS-R16: "xs" is the 28 px / 12 px scale of small panels, "sm" the 36 px / 13 px toolbar scale; "md" stays the 40 px form field. */
  size?: "md" | "sm" | "xs";
  children: ReactNode;
}) {
  const options: OptionData[] = [];
  Children.forEach(children, (child) => {
    if (!isValidElement(child)) return;
    const element = child as ReactElement<{ value?: string; children?: ReactNode; disabled?: boolean }>;
    const label = Children.toArray(element.props.children).join("");
    options.push({ value: String(element.props.value ?? label), label, disabled: Boolean(element.props.disabled) });
  });
  const listId = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const [open, setOpen] = useState(false);
  const [mounted, setMounted] = useState(false);
  const [active, setActive] = useState(-1);
  const placement = useFloatingPlacement({
    anchor: trigger.current,
    floatingRef: list,
    placement: "bottom-start",
    offset: 6,
    margin: 8,
    matchWidth: true,
    minSpace: 160,
    open: open && mounted,
  });
  const typeahead = useRef({ value: "", timer: 0 });
  const motion = useRef<Animation | null>(null);
  const refocusOnClose = useRef(false);
  const selectedIndex = Math.max(0, options.findIndex((option) => option.value === value));
  const current = options[selectedIndex];

  const close = useCallback((refocus: boolean) => {
    refocusOnClose.current = refocus;
    setOpen(false);
  }, []);

  const nextEnabled = useCallback((from: number, direction: 1 | -1) => {
    for (let offset = 1; offset <= options.length; offset += 1) {
      const index = (from + direction * offset + options.length) % options.length;
      if (!options[index]?.disabled) return index;
    }
    return from;
  }, [options]);

  const openList = () => {
    const first = options.findIndex((option) => !option.disabled);
    setActive(first < 0 ? -1 : (options[selectedIndex]?.disabled ? nextEnabled(selectedIndex, 1) : selectedIndex));
    setMounted(true);
    setOpen(true);
  };

  useLayoutEffect(() => {
    if (!open) return;
    list.current?.focus();
  }, [open]);

  useEffect(() => {
    const panel = list.current;
    if (!panel || !mounted) return;
    if (open) {
      if (!placement.measured) return;
      runInterruptibleAnimation(panel, motion,
        [{ transform: "scale(0.96)", opacity: 0 }, { transform: "scale(1)", opacity: 1 }],
        [{ opacity: 0 }, { opacity: 1 }],
        { duration: DURATION.fast, easing: EASE.standard });
      return;
    }
    if (typeof panel.animate !== "function") {
      setMounted(false);
      if (refocusOnClose.current) trigger.current?.focus();
      return;
    }
    motion.current?.commitStyles?.();
    motion.current?.cancel();
    const exit = panel.animate([{ opacity: getComputedStyle(panel).opacity }, { opacity: 0 }], {
      duration: isReducedMotionActive() ? DURATION.reduced : DURATION.popoverExit,
      easing: EASE.standard, fill: "forwards",
    });
    exit.finished.then(() => {
      setMounted(false);
      if (refocusOnClose.current) trigger.current?.focus();
    }).catch(() => undefined);
    return () => exit.cancel();
  }, [mounted, open, placement.measured]);

  useDismissOnOutsideClick({
    open,
    refs: [list, trigger],
    onDismiss: () => close(false),
    capture: true,
    closeOnEscape: false,
  });

  useEffect(() => {
    if (!open) return undefined;
    const onScrollOrResize = () => close(true);
    window.addEventListener("resize", onScrollOrResize);
    window.addEventListener("scroll", onScrollOrResize, true);
    return () => {
      window.removeEventListener("resize", onScrollOrResize);
      window.removeEventListener("scroll", onScrollOrResize, true);
    };
  }, [open, close]);

  const choose = (index: number) => {
    const option = options[index];
    close(true);
    if (option && !option.disabled && option.value !== value) onChange(option.value);
  };

  return <>
    <button ref={trigger} type="button" id={id} className={`mp-select-trigger${size === "md" ? "" : ` mp-select-trigger--${size}`}`} role="combobox"
      aria-haspopup="listbox" aria-expanded={open} aria-controls={open ? listId : undefined}
      onClick={() => (open ? close(true) : openList())}
      onKeyDown={(event) => {
        if (["ArrowDown", "ArrowUp", "Enter", " "].includes(event.key)) {
          event.preventDefault();
          openList();
        }
      }}>
      <Truncate className="mp-select-value" text={current?.label ?? ""} />
      <Icon name="chevron-down" size={size === "xs" ? 14 : 16} />
    </button>
    {mounted ? createPortal(
      <ul ref={list} id={listId} role="listbox" tabIndex={-1} className="mp-select-list"
        aria-activedescendant={active >= 0 ? `${listId}-${active}` : undefined}
        style={{ ...placement.style, maxHeight: Math.max(120, placement.availableSpace), overflowY: "auto" }}
        onKeyDown={(event) => {
          // Owned by the dialog logically: stop keys here so Escape does not also close the dialog.
          event.stopPropagation();
          if (event.key === "Escape") { event.preventDefault(); close(true); return; }
          if (event.key === "Tab") { close(false); trigger.current?.focus(); return; }
          if (event.key === "Enter" || event.key === " ") { event.preventDefault(); choose(active); return; }
          const first = options.findIndex((option) => !option.disabled);
          const last = options.map((option, index) => option.disabled ? -1 : index).filter((index) => index >= 0).at(-1) ?? -1;
          const next = event.key === "ArrowDown" ? nextEnabled(active, 1)
            : event.key === "ArrowUp" ? nextEnabled(active, -1)
            : event.key === "Home" ? first : event.key === "End" ? last : null;
          if (next !== null) { event.preventDefault(); setActive(next); }
          if (event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) {
            const nextValue = `${typeahead.current.value}${event.key}`.toLocaleLowerCase();
            window.clearTimeout(typeahead.current.timer);
            typeahead.current = {
              value: nextValue,
              timer: window.setTimeout(() => { typeahead.current.value = ""; }, 700),
            };
            // Repeated characters advance through matches instead of accumulating an unmatchable string.
            const repeated = nextValue.split("").every((char) => char === nextValue[0]);
            const query = repeated ? nextValue[0]! : nextValue;
            const order = [
              ...options.map((_, index) => index).filter((index) => index > active),
              ...options.map((_, index) => index).filter((index) => index <= active),
            ];
            const matched = order.find((index) => {
              const option = options[index];
              return option !== undefined && !option.disabled
                && option.label.toLocaleLowerCase().startsWith(query);
            }) ?? -1;
            if (matched >= 0) { event.preventDefault(); setActive(matched); }
          }
        }}
        onClick={(event) => event.stopPropagation()}>
        {options.map((option, index) => (
          <li key={option.value} id={`${listId}-${index}`} role="option" aria-selected={option.value === value} aria-disabled={option.disabled || undefined}
            className="mp-select-option" data-active={index === active ? "true" : undefined}
            onPointerEnter={() => { if (!option.disabled) setActive(index); }} onClick={() => choose(index)}>
            <Truncate lines={2} text={option.label} />
            {option.value === value ? <Icon name="check" size={14} /> : null}
          </li>
        ))}
      </ul>,
      document.body,
    ) : null}
  </>;
}

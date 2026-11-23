import { Children, isValidElement, useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type ReactElement, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Icon } from "./Icon";

interface OptionData {
  value: string;
  label: string;
}

/**
 * Custom glass dropdown replacing the native <select> (UI restyle, AD-06 / UIRS-PR-04).
 * Same API as before: <Select id value onChange><option value>label</option>…</Select>.
 * - Trigger: role="combobox" button, labelled by an external <label htmlFor={id}>.
 * - Popup: role="listbox" in a body portal (never clipped by the dialog), positioned under the trigger.
 * - Keyboard: ↑/↓/Home/End move, Enter/Space choose, Escape closes ONLY the listbox (does not close the dialog),
 *   Tab closes and continues the normal tab order; focus returns to the trigger after choosing or closing.
 */
export function Select({ id, value, onChange, children }: {
  id: string;
  value: string;
  onChange: (value: string) => void;
  children: ReactNode;
}) {
  const options: OptionData[] = [];
  Children.forEach(children, (child) => {
    if (!isValidElement(child)) return;
    const element = child as ReactElement<{ value?: string; children?: ReactNode }>;
    const label = Children.toArray(element.props.children).join("");
    options.push({ value: String(element.props.value ?? label), label });
  });
  const listId = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const [rect, setRect] = useState<{ left: number; top: number; width: number } | null>(null);
  const selectedIndex = Math.max(0, options.findIndex((option) => option.value === value));
  const current = options[selectedIndex];

  const close = useCallback((refocus: boolean) => {
    setOpen(false);
    if (refocus) trigger.current?.focus();
  }, []);

  const openList = () => {
    setActive(selectedIndex);
    setOpen(true);
  };

  useLayoutEffect(() => {
    if (!open || !trigger.current) return;
    const box = trigger.current.getBoundingClientRect();
    setRect({ left: box.left, top: box.bottom + 6, width: box.width });
    list.current?.focus();
  }, [open]);

  useEffect(() => {
    if (!open) return undefined;
    const onPointer = (event: PointerEvent) => {
      const target = event.target as Node;
      if (!list.current?.contains(target) && !trigger.current?.contains(target)) close(false);
    };
    const onScrollOrResize = () => close(false);
    document.addEventListener("pointerdown", onPointer, true);
    window.addEventListener("resize", onScrollOrResize);
    return () => {
      document.removeEventListener("pointerdown", onPointer, true);
      window.removeEventListener("resize", onScrollOrResize);
    };
  }, [open, close]);

  const choose = (index: number) => {
    const option = options[index];
    close(true);
    if (option && option.value !== value) onChange(option.value);
  };

  return <>
    <button ref={trigger} type="button" id={id} className="mp-select-trigger" role="combobox"
      aria-haspopup="listbox" aria-expanded={open} aria-controls={open ? listId : undefined}
      onClick={() => (open ? close(true) : openList())}
      onKeyDown={(event) => {
        if (["ArrowDown", "ArrowUp", "Enter", " "].includes(event.key)) {
          event.preventDefault();
          openList();
        }
      }}>
      <span className="mp-select-value">{current?.label ?? ""}</span>
      <Icon name="chevron-down" size={16} />
    </button>
    {open && rect ? createPortal(
      <ul ref={list} id={listId} role="listbox" tabIndex={-1} className="mp-select-list"
        aria-activedescendant={`${listId}-${active}`}
        style={{ left: rect.left, top: rect.top, minWidth: rect.width }}
        onKeyDown={(event) => {
          // Owned by the dialog logically: stop keys here so Escape does not also close the dialog.
          event.stopPropagation();
          const n = options.length;
          if (event.key === "Escape") { event.preventDefault(); close(true); return; }
          if (event.key === "Tab") { close(false); trigger.current?.focus(); return; }
          if (event.key === "Enter" || event.key === " ") { event.preventDefault(); choose(active); return; }
          const next = event.key === "ArrowDown" ? (active + 1) % n
            : event.key === "ArrowUp" ? (active - 1 + n) % n
            : event.key === "Home" ? 0 : event.key === "End" ? n - 1 : null;
          if (next !== null) { event.preventDefault(); setActive(next); }
        }}
        onClick={(event) => event.stopPropagation()}>
        {options.map((option, index) => (
          <li key={option.value} id={`${listId}-${index}`} role="option" aria-selected={option.value === value}
            className="mp-select-option" data-active={index === active ? "true" : undefined}
            onPointerEnter={() => setActive(index)} onClick={() => choose(index)}>
            <span>{option.label}</span>
            {option.value === value ? <Icon name="check" size={14} /> : null}
          </li>
        ))}
      </ul>,
      document.body,
    ) : null}
  </>;
}

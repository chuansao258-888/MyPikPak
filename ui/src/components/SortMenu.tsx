import { useState, type MouseEvent, type ReactNode } from "react";
import { DriveMenu } from "./DriveMenu";
import { Icon } from "./Icon";
import { IconButton } from "./IconButton";

export interface SortMenuOption<T extends string = string> {
  value: T;
  label: string;
}

export interface SortMenuProps<T extends string = string> {
  /** Accessible name for the trigger and the popover heading. */
  label: string;
  value: T;
  options: ReadonlyArray<SortMenuOption<T>>;
  /** CONS-R9: below 1120 px the control collapses to a 32 px icon button. */
  compact: boolean;
  onChange: (value: T) => void;
  /** Extra menu content (DriveSort's 文件夹优先 toggle); receives the close helper. */
  menuExtra?: (close: (restoreFocus: boolean) => void) => ReactNode;
}

/** Shared sort control (LIB-B28): triggered text/icon button plus a DriveMenu of
 *  role=menuitemradio options; focus returns to the trigger when the menu closes. */
export function SortMenu<T extends string = string>({ label, value, options, compact, onChange, menuExtra }: SortMenuProps<T>) {
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const anchorBox = anchor?.getBoundingClientRect();
  const title = options.find((option) => option.value === value)?.label;
  const close = (restoreFocus: boolean) => {
    if (restoreFocus) anchor?.focus({ preventScroll: true });
    setAnchor(null);
  };
  const toggle = (event: MouseEvent<HTMLButtonElement>) => {
    if (anchor) close(true);
    else setAnchor(event.currentTarget);
  };
  return <>
    {compact
      ? <IconButton size="md" label={label} className="mp-sort-icon mp-press"
        aria-haspopup="menu" aria-expanded={Boolean(anchor)} onClick={toggle}><Icon name="sort" size={18} /></IconButton>
      : <button type="button" className="mp-sort-trigger mp-press"
        aria-label={label} aria-haspopup="menu" aria-expanded={Boolean(anchor)} onClick={toggle}>
        <span>{title}</span><Icon name="chevron-right" size={14} />
      </button>}
    {anchor && anchorBox ? (
      <DriveMenu className="mp-sort-popover"
        anchor={anchor}
        label={label}
        position={{
          left: compact
            ? Math.max(8, anchorBox.right - 248)
            : Math.max(8, Math.min(anchorBox.left, ((typeof window !== "undefined" ? window.innerWidth : 0) || anchorBox.left + 248) - 256)),
          top: anchorBox.bottom + 7,
        }} transformOrigin={compact ? "top right" : "top left"} onClose={close}>
        <div className="mp-sort-heading">{label}</div>
        {options.map((option) => (
          <button key={option.value} type="button" role="menuitemradio" aria-checked={value === option.value}
            onClick={() => { close(true); onChange(option.value); }}>
            {option.label}
          </button>
        ))}
        {menuExtra?.(close)}
      </DriveMenu>
    ) : null}
  </>;
}

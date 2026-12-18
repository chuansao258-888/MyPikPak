import { Fragment, useState, type MouseEvent, type ReactNode } from "react";
import { DriveMenu, DriveMenuSeparator } from "./DriveMenu";
import { Icon, type IconName } from "./Icon";
import { IconButton } from "./IconButton";
import { MenuTrigger } from "./MenuTrigger";

export interface SortMenuOption<T extends string = string> {
  value: T;
  label: string;
}

export interface SortMenuGroup {
  key?: string;
  heading: string;
  value: string;
  options: ReadonlyArray<SortMenuOption<string>>;
  onChange: (value: string) => void;
}

export interface SortMenuCompactTrigger {
  icon: IconName;
  iconSize?: number;
  buttonSize: "sm" | "md";
  className: string;
}

interface SortMenuBaseProps {
  /** Accessible name for the trigger and the popover heading. */
  label: string;
  /** CONS-R9: below 1120 px the control collapses to a 32 px icon button. */
  compact: boolean;
  /** Compact icon-button override (e.g. the Duplicates filter button). */
  compactTrigger?: SortMenuCompactTrigger;
  /** Extra menu content (DriveSort's 文件夹优先 toggle); receives the close helper. */
  menuExtra?: (close: (restoreFocus: boolean) => void) => ReactNode;
  popoverClassName?: string;
}

export type SortMenuProps<T extends string = string> =
  | (SortMenuBaseProps & {
    value: T;
    options: ReadonlyArray<SortMenuOption<T>>;
    onChange: (value: T) => void;
    groups?: never;
  })
  | (SortMenuBaseProps & {
    /** Grouped radio sections (compact Duplicates filter menu); replaces the single option group. */
    groups: ReadonlyArray<SortMenuGroup>;
    value?: never;
    options?: never;
    onChange?: never;
  });

/** Shared sort control (LIB-B28): triggered text/icon button plus a DriveMenu of
 *  role=menuitemradio options; focus returns to the trigger when the menu closes. */
export function SortMenu<T extends string = string>({
  label, value, options, groups, compact, onChange, compactTrigger, menuExtra, popoverClassName = "mp-sort-popover",
}: SortMenuProps<T>) {
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const title = options?.find((option) => option.value === value)?.label;
  const close = (restoreFocus: boolean) => {
    if (restoreFocus) anchor?.focus({ preventScroll: true });
    setAnchor(null);
  };
  const toggle = (event: MouseEvent<HTMLButtonElement>) => {
    if (anchor) close(true);
    else setAnchor(event.currentTarget);
  };
  const sections: ReadonlyArray<SortMenuGroup> = groups ?? [{
    heading: label,
    value: value === undefined ? "" : String(value),
    options: options ?? [],
    onChange: (next: string) => onChange?.(next as T),
  }];
  const trigger = compactTrigger ?? { icon: "sort" as const, iconSize: 18, buttonSize: "md" as const, className: "mp-sort-icon mp-press" };
  return <>
    {compact
      ? <IconButton size={trigger.buttonSize} label={label} className={trigger.className}
        aria-haspopup="menu" aria-expanded={Boolean(anchor)} onClick={toggle}>
        <Icon name={trigger.icon} size={trigger.iconSize ?? 18} />
      </IconButton>
      : <MenuTrigger label={label} expanded={Boolean(anchor)} className="mp-sort-trigger mp-press" onClick={toggle}>
        {title}
      </MenuTrigger>}
    {anchor ? (
      <DriveMenu className={popoverClassName}
        anchor={anchor}
        label={label}
        placement={compact ? "bottom-end" : "bottom-start"}
        offset={7}
        margin={8}
        onClose={close}>
        {sections.map((section, index) => (
          <Fragment key={section.key ?? section.heading}>
            {index > 0 ? <DriveMenuSeparator /> : null}
            <div className="mp-sort-heading">{section.heading}</div>
            {section.options.map((option) => (
              <button key={option.value} type="button" role="menuitemradio"
                aria-checked={section.value === option.value}
                onClick={() => { close(true); section.onChange(option.value); }}>
                {option.label}
              </button>
            ))}
          </Fragment>
        ))}
        {menuExtra?.(close)}
      </DriveMenu>
    ) : null}
  </>;
}

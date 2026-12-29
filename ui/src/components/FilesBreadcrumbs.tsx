import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { ActionButton } from "./ActionButton";
import type { BreadcrumbItem } from "./ContentHeader";
import { Icon } from "./Icon";
import { IconButton } from "./IconButton";
import { MenuItem } from "./MenuItem";
import { useDismissOnOutsideClick } from "./useDismissOnOutsideClick";
import { usePathFolded } from "./usePathFolded";

// reuse-ignore: breadcrumb path bar with overflow menu; TaskRow renders a transfer task row
export function FilesBreadcrumbs({ segments, label, foldedLabel, menuLabel, onNavigate }: {
  segments: readonly BreadcrumbItem[];
  label: string;
  foldedLabel: string;
  menuLabel: string;
  onNavigate: (segment: BreadcrumbItem) => void;
}) {
  const [open, setOpen] = useState(false);
  const menuId = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const wasOpen = useRef(false);
  const { row, list, folded } = usePathFolded(segments);
  const hidden = folded ? segments.slice(0, -2) : [];
  const visible = folded ? segments.slice(-2) : segments;

  useEffect(() => {
    if (!folded) setOpen(false);
  }, [folded]);

  useEffect(() => {
    if (open) {
      wasOpen.current = true;
      menu.current?.querySelector<HTMLButtonElement>("button")?.focus();
    } else if (wasOpen.current) {
      wasOpen.current = false;
      trigger.current?.focus({ preventScroll: true });
    }
  }, [open]);

  useDismissOnOutsideClick({
    open,
    refs: [menu, trigger],
    onDismiss: () => setOpen(false),
    capture: true,
  });

  const handleMenuKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const items = [...(menu.current?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
    const index = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "ArrowDown") { event.preventDefault(); items[(index + 1) % items.length]?.focus(); }
    else if (event.key === "ArrowUp") { event.preventDefault(); items[(index - 1 + items.length) % items.length]?.focus(); }
    else if (event.key === "Home") { event.preventDefault(); items[0]?.focus(); }
    else if (event.key === "End") { event.preventDefault(); items.at(-1)?.focus(); }
    else if (event.key === "Tab") setOpen(false);
  };

  return <nav ref={row} className="mp-breadcrumb-row" aria-label={label}>
    <div className="mp-crumb-path">
      {hidden.length > 0 ? <div className="mp-crumb-overflow-wrap">
        <IconButton label={foldedLabel} className="mp-crumb-btn" aria-haspopup="menu"
          aria-expanded={open} aria-controls={open ? menuId : undefined} onClick={(event) => {
            trigger.current = event.currentTarget;
            setOpen((value) => !value);
          }}>
          <Icon name="ellipsis" size={16} />
        </IconButton>
        <span aria-hidden="true">/</span>
        {open ? <div ref={menu} id={menuId} role="menu" aria-label={menuLabel} className="mp-crumb-popover mp-glass mp-glass-menu"
          onKeyDown={handleMenuKeyDown}>
          {hidden.map((segment) => <MenuItem key={segment.id ?? "__root__"} className="mp-crumb-menu-item"
            onClick={() => { setOpen(false); onNavigate(segment); }}>
            <Icon name="folder" size={16} /><span className="mp-text-truncate" title={segment.name}>{segment.name}</span>
          </MenuItem>)}
        </div> : null}
      </div> : null}
      <ol ref={list} className="mp-crumb-list">
        {visible.map((segment, index) => <li key={segment.id ?? "__root__"} className="mp-crumb-item">
          {index > 0 ? <span aria-hidden="true">/</span> : null}
          {index === visible.length - 1 ? <span className="mp-crumb-current mp-text-truncate" aria-current="location" title={segment.name}>{segment.name}</span> : (
            <ActionButton intent="link" className="mp-crumb-btn mp-text-truncate" title={segment.name} onClick={() => onNavigate(segment)}>{segment.name}</ActionButton>
          )}
        </li>)}
      </ol>
    </div>
  </nav>;
}

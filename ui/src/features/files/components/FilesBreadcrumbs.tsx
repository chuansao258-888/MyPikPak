import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { Icon, IconButton, type BreadcrumbItem } from "../../../components";

export function FilesBreadcrumbs({ segments, label, onNavigate }: {
  segments: readonly BreadcrumbItem[];
  label: string;
  onNavigate: (segment: BreadcrumbItem) => void;
}) {
  const [open, setOpen] = useState(false);
  const menuId = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const wasOpen = useRef(false);
  const hidden = segments.length > 3 ? segments.slice(0, -2) : [];
  const visible = hidden.length > 0 ? segments.slice(-2) : segments;

  useEffect(() => {
    if (open) {
      wasOpen.current = true;
      menu.current?.querySelector<HTMLButtonElement>("button")?.focus();
    } else if (wasOpen.current) {
      wasOpen.current = false;
      trigger.current?.focus({ preventScroll: true });
    }
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const pointerDown = (event: PointerEvent) => {
      if (event.target instanceof Node && !menu.current?.contains(event.target) && !trigger.current?.contains(event.target)) setOpen(false);
    };
    const keyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") { event.preventDefault(); setOpen(false); }
    };
    document.addEventListener("pointerdown", pointerDown, true);
    document.addEventListener("keydown", keyDown, true);
    return () => {
      document.removeEventListener("pointerdown", pointerDown, true);
      document.removeEventListener("keydown", keyDown, true);
    };
  }, [open]);

  const handleMenuKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const items = [...(menu.current?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
    const index = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "ArrowDown") { event.preventDefault(); items[(index + 1) % items.length]?.focus(); }
    else if (event.key === "ArrowUp") { event.preventDefault(); items[(index - 1 + items.length) % items.length]?.focus(); }
    else if (event.key === "Home") { event.preventDefault(); items[0]?.focus(); }
    else if (event.key === "End") { event.preventDefault(); items.at(-1)?.focus(); }
    else if (event.key === "Tab") setOpen(false);
  };

  return <nav className="mp-breadcrumb-row" aria-label={label}>
    {hidden.length > 0 ? <div className="mp-crumb-overflow-wrap">
      <IconButton label="展开上级目录" className="mp-crumb-btn" aria-haspopup="menu"
        aria-expanded={open} aria-controls={open ? menuId : undefined} onClick={(event) => {
          trigger.current = event.currentTarget;
          setOpen((value) => !value);
        }}>
        <Icon name="ellipsis" size={16} />
      </IconButton>
      <span aria-hidden="true">/</span>
      {open ? <div ref={menu} id={menuId} role="menu" aria-label="上级目录列表" className="mp-crumb-popover mp-glass mp-glass-menu"
        onKeyDown={handleMenuKeyDown}>
        {hidden.map((segment) => <button key={segment.id ?? "__root__"} type="button" role="menuitem" className="mp-crumb-menu-item"
          onClick={() => { setOpen(false); onNavigate(segment); }}>
          <Icon name="folder" size={16} /><span title={segment.name}>{segment.name}</span>
        </button>)}
      </div> : null}
    </div> : null}
    <ol className="mp-crumb-list">
      {visible.map((segment, index) => <li key={segment.id ?? "__root__"} className="mp-crumb-item">
        {index > 0 ? <span aria-hidden="true">/</span> : null}
        {index === visible.length - 1 ? <span className="mp-crumb-current" aria-current="location" title={segment.name}>{segment.name}</span> : (
          <button type="button" className="mp-crumb-btn" title={segment.name} onClick={() => onNavigate(segment)}>{segment.name}</button>
        )}
      </li>)}
    </ol>
  </nav>;
}

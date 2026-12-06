import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { Icon } from "./Icon";

export interface RecentCollection { id: string; name: string }

export function CollectionRecentSubmenu({ recent, onChoose, onChoosePicker }: {
  recent: RecentCollection[];
  onChoose: (id: string) => void;
  onChoosePicker: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [position, setPosition] = useState<{ left: number; top: number } | null>(null);
  const wrapperRef = useRef<HTMLDivElement>(null);
  const submenuRef = useRef<HTMLDivElement>(null);
  const closeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const cancelClose = useCallback(() => {
    if (closeTimerRef.current !== null) {
      clearTimeout(closeTimerRef.current);
      closeTimerRef.current = null;
    }
  }, []);
  const scheduleClose = useCallback(() => {
    cancelClose();
    closeTimerRef.current = setTimeout(() => {
      closeTimerRef.current = null;
      setOpen(false);
    }, 150);
  }, [cancelClose]);

  useLayoutEffect(() => {
    if (!open) {
      setPosition(null);
      return;
    }
    const wrapper = wrapperRef.current;
    const submenu = submenuRef.current;
    const trigger = wrapper?.querySelector<HTMLElement>("button[role=menuitem]");
    const parentMenu = wrapper?.parentElement?.closest<HTMLElement>("[role=menu]");
    if (!wrapper || !submenu || !trigger || !parentMenu) return;

    const placeSubmenu = () => {
      const parentRect = parentMenu.getBoundingClientRect();
      const wrapperRect = wrapper.getBoundingClientRect();
      const triggerRect = trigger.getBoundingClientRect();
      const submenuRect = submenu.getBoundingClientRect();
      const right = parentRect.right + 4;
      const left = right + submenuRect.width > window.innerWidth - 8
        ? parentRect.left - 4 - submenuRect.width
        : right;
      const top = Math.max(8, Math.min(triggerRect.top, window.innerHeight - 8 - submenuRect.height));
      // The submenu remains inside the menu DOM; convert viewport coordinates to
      // the positioned wrapper's coordinate space.
      setPosition({ left: left - wrapperRect.left, top: top - wrapperRect.top });
    };
    placeSubmenu();
    window.addEventListener("resize", placeSubmenu);
    return () => window.removeEventListener("resize", placeSubmenu);
  }, [open, recent]);

  useLayoutEffect(() => () => cancelClose(), [cancelClose]);

  return <div ref={wrapperRef} className="mp-collection-recent-menu" onMouseLeave={scheduleClose} onMouseEnter={() => { cancelClose(); setOpen(true); }}>
    <button type="button" role="menuitem" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(true)} onKeyDown={(event) => { if (event.key === "ArrowRight") setOpen(true); }}><Icon name="collection" size={16} />{"加入合集"}<Icon className="mp-collection-recent-chevron" name="chevron-right" size={14} /></button>
    {open && <div ref={submenuRef} role="menu" aria-label="最近使用的合集" className="mp-drive-menu mp-glass mp-glass-menu mp-context-menu mp-collection-recent-submenu" style={position ?? undefined} onMouseEnter={cancelClose} onMouseLeave={scheduleClose}>
      {recent.slice(0, 5).map((collection) => <button key={collection.id} type="button" role="menuitem" title={collection.name} onClick={() => onChoose(collection.id)}><Icon name="collection" size={16} /><span>{collection.name}</span></button>)}
      {recent.length > 0 && <div role="separator" className="mp-menu-separator" />}
      <button type="button" role="menuitem" onClick={onChoosePicker}><Icon name="plus" size={16} />选择合集…</button>
    </div>}
  </div>;
}

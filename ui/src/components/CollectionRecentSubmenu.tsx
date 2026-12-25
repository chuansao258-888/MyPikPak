import { useCallback, useContext, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal, flushSync } from "react-dom";
import { DriveSubmenuContext } from "./DriveMenu";
import { Icon } from "./Icon";
import { spanAnchor, useFloatingPlacement } from "./floating";

export interface RecentCollection { id: string; name: string }

export interface CollectionRecentSubmenuLabels {
  add: string;
  recentAria: string;
  choose: string;
}

export function CollectionRecentSubmenu({ recent, onChoose, onChoosePicker, labels }: {
  recent: RecentCollection[];
  onChoose: (id: string) => void;
  onChoosePicker: () => void;
  labels: CollectionRecentSubmenuLabels;
}) {
  const [open, setOpen] = useState(false);
  const wrapperRef = useRef<HTMLDivElement>(null);
  const ownRef = useRef<HTMLDivElement>(null);
  const submenuRef = useContext(DriveSubmenuContext) ?? ownRef;
  const closeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const submenuAnchor = useMemo(() => {
    if (!open) return null;
    return spanAnchor(
      () => wrapperRef.current?.parentElement?.closest<HTMLElement>("[role=menu]") ?? null,
      () => wrapperRef.current?.querySelector<HTMLElement>("button[role=menuitem]") ?? null,
    );
  }, [open, recent]);
  // LC-43: the submenu is portalled beside the parent menu (fixed, window-clamped)
  // so the parent menu keeps its viewport height cap and scrolls on its own.
  const placement = useFloatingPlacement({
    anchor: submenuAnchor,
    floatingRef: submenuRef,
    placement: "right-start",
    offset: 4,
    margin: 8,
    strategy: "fixed",
    open,
  });
  const position = open && placement.measured ? placement.style : null;

  const cancelClose = useCallback(() => {
    if (closeTimerRef.current !== null) {
      clearTimeout(closeTimerRef.current);
      closeTimerRef.current = null;
    }
  }, []);
  /** The focus goes back to the entry of the menu: on the page Esc would no longer reach the menu. */
  const closeSubmenu = useCallback(() => {
    if (submenuRef.current?.contains(document.activeElement)) {
      wrapperRef.current?.querySelector("button")?.focus({ preventScroll: true });
    }
    setOpen(false);
  }, [submenuRef]);
  const scheduleClose = useCallback(() => {
    cancelClose();
    closeTimerRef.current = setTimeout(() => {
      closeTimerRef.current = null;
      closeSubmenu();
    }, 150);
  }, [cancelClose, closeSubmenu]);
  const enterSubmenu = () => {
    cancelClose();
    flushSync(() => setOpen(true));
    submenuRef.current?.querySelector("button")?.focus({ preventScroll: true });
  };

  useLayoutEffect(() => () => cancelClose(), [cancelClose]);

  return <div ref={wrapperRef} className="mp-collection-recent-menu" onMouseLeave={scheduleClose} onMouseEnter={() => { cancelClose(); setOpen(true); }}>
    <button type="button" role="menuitem" aria-haspopup="menu" aria-expanded={open} onClick={(event) => { if (event.detail === 0) enterSubmenu(); else setOpen(true); }} onKeyDown={(event) => { if (event.key === "ArrowRight") { event.preventDefault(); enterSubmenu(); } }}><Icon name="collection" size={16} />{labels.add}<Icon className="mp-collection-recent-chevron" name="chevron-right" size={14} /></button>
    {open ? createPortal(<div ref={submenuRef} role="menu" aria-label={labels.recentAria} className="mp-drive-menu mp-glass mp-glass-menu mp-context-menu mp-collection-recent-submenu" style={position ?? undefined} onMouseEnter={cancelClose} onMouseLeave={scheduleClose}
      onKeyDown={(event) => {
        if (event.key === "ArrowLeft" || event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          closeSubmenu();
        } else if (event.key === "Enter" && event.repeat) {
          event.preventDefault(); // the Enter that opened the submenu is still held
        }
      }}>
      {recent.slice(0, 5).map((collection) => <button key={collection.id} type="button" role="menuitem" title={collection.name} onClick={() => onChoose(collection.id)}><Icon name="collection" size={16} /><span className="mp-text-truncate" title={collection.name}>{collection.name}</span></button>)}
      {recent.length > 0 && <div role="separator" className="mp-menu-separator" />}
      <button type="button" role="menuitem" onClick={onChoosePicker}><Icon name="plus" size={16} />{labels.choose}</button>
    </div>, document.body) : null}
  </div>;
}

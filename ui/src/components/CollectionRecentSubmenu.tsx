import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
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
  const submenuRef = useRef<HTMLDivElement>(null);
  const closeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const submenuAnchor = useMemo(() => {
    if (!open) return null;
    return spanAnchor(
      () => wrapperRef.current?.parentElement?.closest<HTMLElement>("[role=menu]") ?? null,
      () => wrapperRef.current?.querySelector<HTMLElement>("button[role=menuitem]") ?? null,
    );
  }, [open, recent]);
  const placement = useFloatingPlacement({
    anchor: submenuAnchor,
    floatingRef: submenuRef,
    placement: "right-start",
    offset: 4,
    margin: 8,
    strategy: "absolute",
    container: wrapperRef.current,
    open,
  });
  const position = open && placement.measured
    ? { left: Number(placement.style.left ?? 0), top: Number(placement.style.top ?? 0) }
    : null;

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

  useLayoutEffect(() => () => cancelClose(), [cancelClose]);

  return <div ref={wrapperRef} className="mp-collection-recent-menu" onMouseLeave={scheduleClose} onMouseEnter={() => { cancelClose(); setOpen(true); }}>
    <button type="button" role="menuitem" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(true)} onKeyDown={(event) => { if (event.key === "ArrowRight") setOpen(true); }}><Icon name="collection" size={16} />{labels.add}<Icon className="mp-collection-recent-chevron" name="chevron-right" size={14} /></button>
    {open && <div ref={submenuRef} role="menu" aria-label={labels.recentAria} className="mp-drive-menu mp-glass mp-glass-menu mp-context-menu mp-collection-recent-submenu" style={position ?? undefined} onMouseEnter={cancelClose} onMouseLeave={scheduleClose}>
      {recent.slice(0, 5).map((collection) => <button key={collection.id} type="button" role="menuitem" title={collection.name} onClick={() => onChoose(collection.id)}><Icon name="collection" size={16} /><span className="mp-text-truncate" title={collection.name}>{collection.name}</span></button>)}
      {recent.length > 0 && <div role="separator" className="mp-menu-separator" />}
      <button type="button" role="menuitem" onClick={onChoosePicker}><Icon name="plus" size={16} />{labels.choose}</button>
    </div>}
  </div>;
}

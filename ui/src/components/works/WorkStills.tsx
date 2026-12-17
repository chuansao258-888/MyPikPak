import { useState } from "react";
import type { DriveEntry, WorkStillsLabels } from "./types";
import { DriveMenu } from "../DriveMenu";
import { Icon } from "../Icon";
import { Thumb } from "../Thumb";

interface Props { labels: WorkStillsLabels; stills: DriveEntry[]; coverId: string | null; thumbnails: ReadonlyMap<string, string>; onOpen: (entry: DriveEntry) => void; onReveal?: (entry: DriveEntry) => void; onSetCover: (entry: DriveEntry) => void }

/** CONS-R14/R10/R17: a still selects on single click, opens the viewer on
 *  double-click or Enter, and right-click selects it before the menu. One
 *  roving tab stop; arrows move it, Space toggles, Esc clears. */
export function WorkStills({ labels, stills, coverId, thumbnails, onOpen, onReveal = () => {}, onSetCover }: Props) {
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [focusId, setFocusId] = useState<string | null>(null);
  const [menu, setMenu] = useState<{ entry: DriveEntry; anchor: HTMLElement; x: number; y: number } | null>(null);
  const visible = stills.filter((entry) => entry.id !== coverId);
  if (!visible.length) return null;
  const ids = visible.map((entry) => entry.id);
  const activeId = focusId && ids.includes(focusId) ? focusId : ids[0] ?? null;
  const focusStill = (id: string) => {
    document.querySelector<HTMLElement>(`.mp-work-stills [data-work-thumbnail="${id}"]`)?.focus({ preventScroll: true });
  };
  const select = (entry: DriveEntry, additive: boolean) => {
    setSelectedId((current) => current === entry.id && additive ? null : entry.id);
  };
  const open = (entry: DriveEntry) => {
    setSelectedId(null);
    onOpen(entry);
  };
  return <section className="mp-work-section"><h2>{labels.title} <small>{visible.length}</small></h2>
    <div className="mp-work-stills" role="listbox" aria-label={labels.aria}
      onClick={(event) => { if (event.target === event.currentTarget) setSelectedId(null); }}>
      {visible.map((entry) => <button type="button" key={entry.id} role="option" aria-selected={selectedId === entry.id} tabIndex={activeId === entry.id ? 0 : -1}
        aria-label={labels.itemAria(entry.name)} data-work-thumbnail={entry.id}
        onClick={(event) => select(entry, event.ctrlKey || event.metaKey)}
        onDoubleClick={() => open(entry)}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            open(entry);
          } else if (event.key === " " || event.key === "Spacebar") {
            event.preventDefault();
            setSelectedId((current) => current === entry.id ? null : entry.id);
          } else if (event.key === "Escape") {
            setSelectedId(null);
          } else if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
            event.preventDefault();
            const index = ids.indexOf(entry.id);
            const next = visible[Math.min(visible.length - 1, Math.max(0, index + (event.key === "ArrowRight" ? 1 : -1)))];
            if (next) {
              setFocusId(next.id);
              focusStill(next.id);
            }
          }
        }}
        onContextMenu={(event) => {
          event.preventDefault();
          select(entry, false);
          setMenu({ entry, anchor: event.currentTarget, x: event.clientX, y: event.clientY });
        }}>{thumbnails.get(entry.id) ? <Thumb className="mp-thumb-contents" src={thumbnails.get(entry.id)} alt={entry.name} fade={false} loading="eager" style={{ opacity: undefined }} /> : <span className="mp-work-still-placeholder"><Icon name="image" size={20} /></span>}</button>)}
    </div>
    {menu && <DriveMenu className="mp-context-menu" label={labels.menuLabel} anchor={menu.anchor} point={{ x: menu.x, y: menu.y }} onClose={(restore) => { if (restore) menu.anchor.focus({ preventScroll: true }); setMenu(null); }}>
      <button type="button" role="menuitem" onClick={() => { const entry = menu.entry; setMenu(null); open(entry); }}>{labels.open}</button>
      <button type="button" role="menuitem" onClick={() => { onReveal(menu.entry); setMenu(null); }}>{labels.reveal}</button>
      <button type="button" role="menuitem" onClick={() => { onSetCover(menu.entry); setMenu(null); }}>{labels.setCover}</button>
    </DriveMenu>}
  </section>;
}

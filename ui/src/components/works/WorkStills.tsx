import { useState } from "react";
import type { DriveEntry } from "./types";
import { DriveMenu } from "../DriveMenu";
import { Icon } from "../Icon";

interface Props { stills: DriveEntry[]; coverId: string | null; thumbnails: ReadonlyMap<string, string>; onOpen: (entry: DriveEntry) => void; onReveal?: (entry: DriveEntry) => void; onSetCover: (entry: DriveEntry) => void }

/** CONS-R14/R10: a still selects on single click, opens the viewer on
 *  double-click or Enter, and right-click selects it before the menu. */
export function WorkStills({ stills, coverId, thumbnails, onOpen, onReveal = () => {}, onSetCover }: Props) {
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [menu, setMenu] = useState<{ entry: DriveEntry; anchor: HTMLElement; x: number; y: number } | null>(null);
  const visible = stills.filter((entry) => entry.id !== coverId);
  if (!visible.length) return null;
  const select = (entry: DriveEntry, additive: boolean) => {
    setSelectedId((current) => current === entry.id && additive ? null : entry.id);
  };
  const open = (entry: DriveEntry) => {
    setSelectedId(null);
    onOpen(entry);
  };
  return <section className="mp-work-section"><h2>剧照 <small>{visible.length}</small></h2>
    <div className="mp-work-stills" role="listbox" aria-label="剧照"
      onClick={(event) => { if (event.target === event.currentTarget) setSelectedId(null); }}>
      {visible.map((entry) => <button type="button" key={entry.id} role="option" aria-selected={selectedId === entry.id}
        aria-label={`剧照 ${entry.name}`} data-work-thumbnail={entry.id}
        onClick={(event) => select(entry, event.ctrlKey || event.metaKey)}
        onDoubleClick={() => open(entry)}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            open(entry);
          }
        }}
        onContextMenu={(event) => {
          event.preventDefault();
          select(entry, false);
          setMenu({ entry, anchor: event.currentTarget, x: event.clientX, y: event.clientY });
        }}>{thumbnails.get(entry.id) ? <img src={thumbnails.get(entry.id)} alt={entry.name} /> : <span className="mp-work-still-placeholder"><Icon name="image" size={20} /></span>}</button>)}
    </div>
    {menu && <DriveMenu className="mp-context-menu" label="剧照操作" anchor={menu.anchor} position={{ left: Math.max(0, Math.min(menu.x, window.innerWidth - 223)), top: Math.max(0, Math.min(menu.y, window.innerHeight - 160)) }} onClose={(restore) => { if (restore) menu.anchor.focus({ preventScroll: true }); setMenu(null); }}>
      <button type="button" role="menuitem" onClick={() => { const entry = menu.entry; setMenu(null); open(entry); }}>打开</button>
      <button type="button" role="menuitem" onClick={() => { onReveal(menu.entry); setMenu(null); }}>打开所在文件夹</button>
      <button type="button" role="menuitem" onClick={() => { onSetCover(menu.entry); setMenu(null); }}>设为封面</button>
    </DriveMenu>}
  </section>;
}

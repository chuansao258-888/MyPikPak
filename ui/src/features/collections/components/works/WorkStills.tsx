import { useState } from "react";
import type { DriveEntry } from "../../../../domain/drive";
import { DriveMenu } from "../../../../components/DriveMenu";
import { Icon } from "../../../../components/Icon";
interface Props { stills: DriveEntry[]; coverId: string | null; thumbnails: ReadonlyMap<string, string>; onOpen: (entry: DriveEntry) => void; onReveal?: (entry: DriveEntry) => void; onSetCover: (entry: DriveEntry) => void }
export function WorkStills({ stills, coverId, thumbnails, onOpen, onReveal = () => {}, onSetCover }: Props) {
  const [menu, setMenu] = useState<{ entry: DriveEntry; anchor: HTMLElement; x: number; y: number } | null>(null);
  const visible = stills.filter((entry) => entry.id !== coverId);
  if (!visible.length) return null;
  return <section className="mp-work-section"><h2>剧照 <small>{visible.length}</small></h2><div className="mp-work-stills">{visible.map((entry) => <button type="button" key={entry.id} aria-label={`打开剧照 ${entry.name}`} data-work-thumbnail={entry.id} onClick={() => onOpen(entry)} onContextMenu={(event) => { event.preventDefault(); setMenu({ entry, anchor: event.currentTarget, x: event.clientX, y: event.clientY }); }}>{thumbnails.get(entry.id) ? <img src={thumbnails.get(entry.id)} alt={entry.name} /> : <span className="mp-work-still-placeholder"><Icon name="image" size={20} /></span>}</button>)}</div>
    {menu && <DriveMenu className="mp-context-menu" label="剧照操作" anchor={menu.anchor} position={{ left: Math.max(0, Math.min(menu.x, window.innerWidth - 223)), top: Math.max(0, Math.min(menu.y, window.innerHeight - 160)) }} onClose={(restore) => { if (restore) menu.anchor.focus({ preventScroll: true }); setMenu(null); }}><button type="button" role="menuitem" onClick={() => { onReveal(menu.entry); setMenu(null); }}>打开所在文件夹</button><button type="button" role="menuitem" onClick={() => { onSetCover(menu.entry); setMenu(null); }}>设为封面</button></DriveMenu>}
  </section>;
}
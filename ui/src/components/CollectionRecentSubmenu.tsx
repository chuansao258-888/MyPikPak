import { useState } from "react";
import { Icon } from "./Icon";

export interface RecentCollection { id: string; name: string }

export function CollectionRecentSubmenu({ recent, onChoose, onChoosePicker }: {
  recent: RecentCollection[];
  onChoose: (id: string) => void;
  onChoosePicker: () => void;
}) {
  const [open, setOpen] = useState(false);
  return <div className="mp-collection-recent-menu" onMouseLeave={() => setOpen(false)} onMouseEnter={() => setOpen(true)}>
    <button type="button" role="menuitem" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(true)} onKeyDown={(event) => { if (event.key === "ArrowRight") setOpen(true); }}><Icon name="collection" size={16} />{"加入合集"}<Icon className="mp-collection-recent-chevron" name="chevron-right" size={14} /></button>
    {open && <div role="menu" aria-label="最近使用的合集" className="mp-drive-menu mp-glass mp-glass-menu mp-context-menu mp-collection-recent-submenu">
      {recent.slice(0, 5).map((collection) => <button key={collection.id} type="button" role="menuitem" title={collection.name} onClick={() => onChoose(collection.id)}><Icon name="collection" size={16} /><span>{collection.name}</span></button>)}
      {recent.length > 0 && <div role="separator" className="mp-menu-separator" />}
      <button type="button" role="menuitem" onClick={onChoosePicker}><Icon name="plus" size={16} />选择合集…</button>
    </div>}
  </div>;
}

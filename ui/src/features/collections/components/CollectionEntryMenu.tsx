import { DriveMenu } from "../../../components/DriveMenu";
import { Icon } from "../../../components";
import type { DriveEntry } from "../../../domain/drive";

export interface CollectionContextMenu { x: number; y: number; anchor: HTMLElement }
interface Props {
  menu: CollectionContextMenu; chosen: DriveEntry[]; onOpen?: (entry: DriveEntry) => void; onDownload?: (entries: DriveEntry[]) => void;
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void; onReveal?: (entry: DriveEntry) => void;
  onBatchRename?: () => void; onRemove?: () => void; onAdd: () => void; onTrash?: () => void;
  onClose: (restoreFocus: boolean) => void;
}

export function CollectionEntryMenu({ menu, chosen, onOpen, onDownload, onShare, onReveal, onBatchRename, onRemove, onAdd, onTrash, onClose }: Props) {
  const close = () => onClose(false);
  return <DriveMenu className="mp-context-menu" label="条目操作" anchor={menu.anchor} position={{ left: Math.max(0, Math.min(menu.x, window.innerWidth - 223)), top: Math.max(0, Math.min(menu.y, window.innerHeight - 258)) }} onClose={onClose}>
    {chosen.length === 1 && onOpen && <button type="button" role="menuitem" onClick={() => { close(); onOpen(chosen[0]!); }}><Icon name="folder-open" size={16} />打开</button>}
    {onDownload && <button type="button" role="menuitem" onClick={() => { menu.anchor.focus({ preventScroll: true }); close(); onDownload(chosen); }}><Icon name="download" size={16} />下载</button>}
    {onShare && <button type="button" role="menuitem" onClick={() => { close(); onShare(chosen, menu.anchor); }}><Icon name="share" size={16} />分享</button>}
    {chosen.length === 1 && onReveal && <button type="button" role="menuitem" onClick={() => { close(); onReveal(chosen[0]!); }}><Icon name="folder" size={16} />打开所在文件夹</button>}
    {onBatchRename && <button type="button" role="menuitem" onClick={() => { close(); onBatchRename(); }}><Icon name="pencil" size={16} />批量重命名…</button>}
    {onRemove && <button type="button" role="menuitem" onClick={() => { close(); onRemove(); }}><Icon name="minus-circle" size={16} />移出合集</button>}
    <button type="button" role="menuitem" onClick={() => { close(); onAdd(); }}><Icon name="collection" size={16} />加入合集…</button>
    {onTrash && <button type="button" role="menuitem" className="mp-menu-danger" onClick={() => { close(); onTrash(); }}><Icon name="trash" size={16} />删除云盘原文件</button>}
  </DriveMenu>;
}

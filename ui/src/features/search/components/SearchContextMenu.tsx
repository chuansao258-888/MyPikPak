import { CollectionRecentSubmenu, Icon, type RecentCollection } from "../../../components";
import {
  DriveMenu,
  DriveMenuSeparator,
  canOpenMediaEntry,
  type DriveEntry,
  type DrivePort,
} from "../../files";
import { zhCN } from "../../../locales/zh-CN";
import type { SearchContextMenuTarget } from "../hooks/useSearchContextMenu";
import type { SearchHit } from "../state/types";

export interface SearchContextMenuProps {
  target: SearchContextMenuTarget;
  hit: SearchHit;
  drivePort: DrivePort;
  selectedIds: string[];
  selectedEntries: DriveEntry[];
  allSelectedStarred: boolean;
  onAddToCollections?: (entryIds: string[]) => void;
  recentCollections?: RecentCollection[];
  onQuickAddToCollection?: (entryIds: string[], collectionId: string) => void;
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onDownload?: (entries: DriveEntry[]) => void;
  moveToTrash?: unknown;
  onOpenFolder(hit: SearchHit): void;
  onOpenLocation?: (hit: SearchHit) => void;
  onOpenMedia?: (entry: { id: string; name: string; category: string }) => void;
  onDetails(entryId: string, anchor: HTMLElement): void;
  onStar(): void;
  onRename(entry: DriveEntry, origin: HTMLElement): void;
  onBatchRename?: () => void;
  onPicker(mode: "move" | "copy", origin: HTMLElement): void;
  onTrash(): void;
  onDismiss(): void;
  onClose(restoreFocus: boolean): void;
}

/** COL-R09 / SRC-B03: the shared Files context menu over search hits, same
 * capability gates and single/batch scoping, rendered on the DriveMenu primitive. */
export function SearchContextMenu(p: SearchContextMenuProps) {
  const { target, hit, drivePort, selectedIds, selectedEntries, onAddToCollections, onShare, onDownload } = p;
  const anchor = target.anchor;
  const hitAsEntry: DriveEntry = {
    id: hit.id, name: hit.name, kind: hit.kind, category: hit.category,
    sizeBytes: hit.sizeBytes, modifiedAt: hit.modifiedAt, starred: hit.starred,
  };
  const singleContextEntry = selectedIds.length === 1;
  const scopedIds = selectedIds.includes(hit.id) ? selectedIds : [hit.id];
  const scopedEntries = selectedEntries.some((entry) => entry.id === hit.id) ? selectedEntries : [hitAsEntry];
  const firstGroupCount = Number(singleContextEntry && (hit.kind === "folder" || canOpenMediaEntry(hit, p.onOpenMedia)))
    + Number(singleContextEntry && Boolean(p.onOpenLocation)) + Number(singleContextEntry && Boolean(drivePort.getEntry));
  const middleGroupCount = Number(Boolean(drivePort.setStarred)) + Number(Boolean(onAddToCollections));
  const fileActionCount = Number(Boolean(drivePort.renameEntry && selectedIds.length === 1))
    + Number(Boolean(p.onBatchRename && selectedIds.length >= 2))
    + Number(Boolean(drivePort.listFolders && drivePort.moveEntries))
    + Number(Boolean(drivePort.listFolders && drivePort.copyEntries))
    + Number(Boolean(onDownload)) + Number(Boolean(onShare));
  const groupCounts = [firstGroupCount, middleGroupCount, fileActionCount, Number(Boolean(p.moveToTrash))].filter((count) => count > 0);
  const itemCount = groupCounts.reduce((sum, count) => sum + count, 0) + Math.max(0, groupCounts.length - 1);
  const run = (action: () => void) => () => { p.onDismiss(); action(); };
  return (
    <DriveMenu className="mp-context-menu" label="条目操作" anchor={anchor}
      reopenToken={target}
      position={{
        left: Math.min(target.x, window.innerWidth - 223),
        top: Math.max(0, Math.min(target.y, window.innerHeight - (itemCount * 34 + 40))),
      }}
      onClose={p.onClose}>
      {(hit.kind === "folder" || canOpenMediaEntry(hit, p.onOpenMedia)) && singleContextEntry ? (
        <button type="button" role="menuitem" onClick={() => {
          p.onDismiss();
          if (hit.kind === "folder") { p.onOpenFolder(hit); return; }
          anchor.focus({ preventScroll: true });
          p.onOpenMedia?.({ id: hit.id, name: hit.name, category: hit.category });
        }}><Icon name="folder-open" size={16} />打开</button>
      ) : null}
      {p.onOpenLocation && singleContextEntry ? (
        <button type="button" role="menuitem" onClick={run(() => p.onOpenLocation?.(hit))}>
          <Icon name="folder-open" size={16} />打开所在文件夹
        </button>
      ) : null}
      {drivePort.getEntry && singleContextEntry ? (
        <button type="button" role="menuitem" onClick={() => { anchor.focus({ preventScroll: true }); p.onDismiss(); p.onDetails(hit.id, anchor); }}>
          <Icon name="info" size={16} />{zhCN.files.details}
        </button>
      ) : null}
      {firstGroupCount > 0 && middleGroupCount > 0 ? <DriveMenuSeparator /> : null}
      {drivePort.setStarred ? (
        <button type="button" role="menuitem" onClick={run(p.onStar)}>
          <Icon name="star" size={16} />{p.allSelectedStarred ? zhCN.files.unstar : zhCN.files.star}
        </button>
      ) : null}
      {onAddToCollections ? (
        <CollectionRecentSubmenu recent={p.recentCollections ?? []} onChoose={(id) => { p.onQuickAddToCollection?.(scopedIds, id); p.onDismiss(); }} onChoosePicker={run(() => { anchor.focus({ preventScroll: true }); onAddToCollections(scopedIds); })} />
      ) : null}
      {fileActionCount > 0 && firstGroupCount + middleGroupCount > 0 ? <DriveMenuSeparator /> : null}
      {drivePort.renameEntry && selectedIds.length === 1 ? (
        <button type="button" role="menuitem" onClick={run(() => p.onRename(selectedEntries[0] ?? hitAsEntry, anchor))}>
          <Icon name="pencil" size={16} />{zhCN.files.rename}
        </button>
      ) : null}
      {p.onBatchRename && selectedIds.length >= 2 ? (
        <button type="button" role="menuitem" onClick={run(p.onBatchRename)}>
          <Icon name="pencil" size={16} />{zhCN.files.batchRename}
        </button>
      ) : null}
      {drivePort.listFolders && drivePort.moveEntries ? (
        <button type="button" role="menuitem" onClick={run(() => p.onPicker("move", anchor))}>
          <Icon name="move" size={16} />{zhCN.files.moveTo}
        </button>
      ) : null}
      {drivePort.listFolders && drivePort.copyEntries ? (
        <button type="button" role="menuitem" onClick={run(() => p.onPicker("copy", anchor))}>
          <Icon name="copy" size={16} />{zhCN.files.copyTo}
        </button>
      ) : null}
      {onDownload ? (
        <button type="button" role="menuitem" onClick={() => {
          anchor.focus({ preventScroll: true }); p.onDismiss(); onDownload(scopedEntries);
        }}><Icon name="download" size={16} />{zhCN.files.download}</button>
      ) : null}
      {onShare ? (
        <button type="button" role="menuitem" onClick={run(() => onShare(scopedEntries, anchor))}>
          <Icon name="share" size={16} />{zhCN.files.share}
        </button>
      ) : null}
      {p.moveToTrash && firstGroupCount + middleGroupCount + fileActionCount > 0 ? <DriveMenuSeparator /> : null}
      {p.moveToTrash ? (
        <button type="button" role="menuitem" className="mp-menu-danger" onClick={run(p.onTrash)}>
          <Icon name="trash" size={16} />{zhCN.files.moveToTrash}
        </button>
      ) : null}
    </DriveMenu>
  );
}

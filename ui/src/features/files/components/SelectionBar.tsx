import { Icon, SelectionActionBar, type SelectionAction } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { DriveEntry, DrivePort } from "../state/types";

export interface SelectionBarProps {
  open: boolean;
  actionGroups?: readonly (readonly SelectionAction[])[];
  allSelectedPinned?: boolean;
  onTogglePin?: () => void;
  onAddToCollections?: () => void;
  drivePort: DrivePort;
  selectedIds: string[];
  selectedEntries: DriveEntry[];
  items: DriveEntry[];
  allSelectedStarred: boolean;
  hasMoveToTrash: boolean;
  hasCreateTarPack: boolean;
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onRunStar: () => void;
  onRequestDetails: (entryId: string, anchor: HTMLElement) => void;
  onDownload?: (entries: DriveEntry[]) => void;
  onSetWallpaper?: (entryId: string) => void;
  onOpenTarDialog: (origin: HTMLElement | null) => void;
  /** LC-56: set when every selected item is a `.tar` file. */
  onUnpackTar?: () => void;
  onOpenPicker: (mode: "move" | "copy", origin: HTMLElement | null) => void;
  onOpenRename: (entry: DriveEntry | undefined, origin: HTMLElement | null) => void;
  onBatchRename?: () => void;
  onOpenTrashConfirm: () => void;
  onFindDuplicates?: () => void;
}

function activeElement(): HTMLElement | null {
  return document.activeElement instanceof HTMLElement ? document.activeElement : null;
}

export function createWallpaperSelectionAction(
  selectedEntries: readonly Pick<DriveEntry, "id" | "category">[],
  onSetWallpaper?: (entryId: string) => void,
): SelectionAction | null {
  if (!onSetWallpaper || selectedEntries.length !== 1 || selectedEntries[0]?.category !== "image") {
    return null;
  }
  const entryId = selectedEntries[0].id;
  return {
    id: "wallpaper",
    icon: <Icon name="image" />,
    label: zhCN.files.setAsWallpaper,
    onSelect: () => onSetWallpaper(entryId),
  };
}

export function createSelectionActionGroups({
  allSelectedPinned, onTogglePin, onAddToCollections, drivePort, selectedIds, selectedEntries,
  allSelectedStarred, hasMoveToTrash, hasCreateTarPack, onShare, onRunStar, onRequestDetails,
  onDownload, onSetWallpaper, onOpenTarDialog, onUnpackTar, onOpenPicker, onOpenRename, onBatchRename, onOpenTrashConfirm,
  onFindDuplicates,
}: SelectionBarProps): SelectionAction[][] {
  const group1: SelectionAction[] = [];
  if (onAddToCollections) group1.push({ id: "collections", icon: <Icon name="collection" />, label: zhCN.files.addToCollections, onSelect: onAddToCollections });
  if (onTogglePin) group1.push({ id: "pin", icon: <Icon name="pin" />, label: allSelectedPinned ? zhCN.files.unpin : zhCN.files.pin, onSelect: onTogglePin });
  if (onShare) group1.push({ id: "share", icon: <Icon name="share" />, label: zhCN.files.share, onSelect: () => onShare(selectedEntries, activeElement()) });
  if (drivePort.setStarred) group1.push({ id: "star", icon: <Icon name="star" />, label: allSelectedStarred ? zhCN.files.unstar : zhCN.files.star, onSelect: onRunStar });
  if (drivePort.getEntry && selectedIds.length === 1) group1.push({ id: "details", icon: <Icon name="info" />, label: zhCN.files.details, onSelect: () => onRequestDetails(selectedIds[0]!, activeElement() ?? document.body) });
  const group2: SelectionAction[] = [];
  if (onFindDuplicates) group2.push({ id: "duplicates", icon: <Icon name="search" />, label: zhCN.files.findDuplicates, onSelect: onFindDuplicates });
  if (onDownload) group2.push({ id: "download", icon: <Icon name="download" />, label: zhCN.files.download, onSelect: () => onDownload(selectedEntries) });
  const wallpaperAction = selectedIds.length === 1
    ? createWallpaperSelectionAction(selectedEntries, onSetWallpaper)
    : null;
  if (wallpaperAction) group2.push(wallpaperAction);
  if (hasCreateTarPack) group2.push({ id: "archive", icon: <Icon name="archive" />, label: zhCN.files.tarPack, onSelect: () => onOpenTarDialog(activeElement()) });
  if (onUnpackTar) group2.push({ id: "unpack", icon: <Icon name="folder-open" />, label: zhCN.files.unpackTar, onSelect: onUnpackTar });
  if (drivePort.listFolders && drivePort.moveEntries) group2.push({ id: "move", icon: <Icon name="move" />, label: zhCN.files.moveTo, onSelect: () => onOpenPicker("move", activeElement()) });
  if (drivePort.listFolders && drivePort.copyEntries) group2.push({ id: "copy", icon: <Icon name="copy" />, label: zhCN.files.copyTo, onSelect: () => onOpenPicker("copy", activeElement()) });
  if (drivePort.renameEntry && selectedIds.length === 1) group2.push({ id: "rename", icon: <Icon name="pencil" />, label: zhCN.files.rename, onSelect: () => onOpenRename(selectedEntries[0], activeElement()) });
  if (onBatchRename && selectedIds.length >= 2) group2.push({ id: "batch-rename", icon: <Icon name="pencil" />, label: zhCN.files.batchRename, onSelect: onBatchRename });
  const group3: SelectionAction[] = hasMoveToTrash ? [{ id: "trash", icon: <Icon name="trash" />, label: zhCN.files.moveToTrash, tone: "danger", onSelect: onOpenTrashConfirm }] : [];
  return [group1, group2, group3];
}

export function SelectionBar(props: SelectionBarProps) {
  return <SelectionActionBar menuLabel={zhCN.shell.components.selectionMenuLabel} open={props.open} groups={props.actionGroups ?? createSelectionActionGroups(props)} />;
}

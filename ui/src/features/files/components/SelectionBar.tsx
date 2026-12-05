import { Icon, SelectionActionBar, type SelectionAction } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { DriveEntry, DrivePort } from "../state/types";

interface SelectionBarProps {
  open: boolean;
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
  onOpenTarDialog: (origin: HTMLElement | null) => void;
  onOpenPicker: (mode: "move" | "copy", origin: HTMLElement | null) => void;
  onOpenRename: (entry: DriveEntry | undefined, origin: HTMLElement | null) => void;
  onBatchRename?: () => void;
  onOpenTrashConfirm: () => void;
  onFindDuplicates?: (entryIds: string[]) => void;
  onClearSelection: () => void;
}

export function SelectionBar({
  open,
  allSelectedPinned,
  onTogglePin,
  onAddToCollections,
  drivePort,
  selectedIds,
  selectedEntries,
  items,
  allSelectedStarred,
  hasMoveToTrash,
  hasCreateTarPack,
  onShare,
  onRunStar,
  onRequestDetails,
  onDownload,
  onOpenTarDialog,
  onOpenPicker,
  onOpenRename,
  onBatchRename,
  onOpenTrashConfirm,
  onFindDuplicates,
  onClearSelection,
}: SelectionBarProps) {
  const group1: SelectionAction[] = [];
  if (onTogglePin) group1.push({ id: "pin", icon: <Icon name="pin" />, label: allSelectedPinned ? "取消固定" : "固定", onSelect: onTogglePin });
  if (onShare) group1.push({ id: "share", icon: <Icon name="share" />, label: zhCN.files.share, onSelect: () => onShare(selectedEntries, document.activeElement as HTMLElement) });
  if (drivePort.setStarred) group1.push({ id: "star", icon: <Icon name="star" />, label: allSelectedStarred ? zhCN.files.unstar : zhCN.files.star, onSelect: onRunStar });
  if (drivePort.getEntry && selectedIds.length === 1) group1.push({ id: "details", icon: <Icon name="info" />, label: zhCN.files.details, onSelect: () => onRequestDetails(selectedIds[0]!, document.activeElement as HTMLElement) });
  const frequent: SelectionAction[] = [];
  if (onDownload) frequent.push({ id: "download", icon: <Icon name="download" />, label: zhCN.files.download, presentation: "text", onSelect: () => onDownload(items.filter((item) => selectedIds.includes(item.id))) });
  if (onAddToCollections) frequent.push({ id: "collections", icon: <Icon name="collection" />, label: "加入合集…", presentation: "text", onSelect: onAddToCollections });
  const group2: SelectionAction[] = [];
  if (onFindDuplicates) group2.push({ id: "duplicates", icon: <Icon name="search" />, label: "查找重复", onSelect: () => onFindDuplicates(selectedIds) });
  if (hasCreateTarPack) group2.push({ id: "archive", icon: <Icon name="archive" />, label: zhCN.files.tarPack, onSelect: () => onOpenTarDialog(document.activeElement as HTMLElement) });
  if (drivePort.listFolders && drivePort.moveEntries) group2.push({ id: "move", icon: <Icon name="move" />, label: zhCN.files.moveTo, onSelect: () => onOpenPicker("move", document.activeElement as HTMLElement) });
  if (drivePort.listFolders && drivePort.copyEntries) group2.push({ id: "copy", icon: <Icon name="copy" />, label: zhCN.files.copyTo, onSelect: () => onOpenPicker("copy", document.activeElement as HTMLElement) });
  if (drivePort.renameEntry && selectedIds.length === 1) group2.push({ id: "rename", icon: <Icon name="pencil" />, label: zhCN.files.rename, onSelect: () => onOpenRename(selectedEntries[0], document.activeElement as HTMLElement) });
  if (onBatchRename && selectedIds.length >= 2) group2.push({ id: "batch-rename", icon: <Icon name="pencil" />, label: zhCN.files.batchRename, onSelect: onBatchRename });
  const group3: SelectionAction[] = hasMoveToTrash ? [{ id: "trash", icon: <Icon name="trash" />, label: zhCN.files.moveToTrash, tone: "danger", onSelect: onOpenTrashConfirm }] : [];
  return <SelectionActionBar open={open} groups={[group1, group2, group3, frequent]} selectedCount={selectedIds.length}
    selectedCountText={zhCN.files.selectionCountText} clearSelectionLabel={zhCN.bubble.clearSelection} onClearSelection={onClearSelection} />;
}

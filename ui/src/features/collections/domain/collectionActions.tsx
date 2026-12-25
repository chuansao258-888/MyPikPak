import { Icon, type SelectionAction } from "../../../components";
import type { DriveEntry } from "../../../domain/drive";
import { zhCN } from "../../../locales/zh-CN";
import { collectionsCopy } from "../../../locales/zh-CN/collections";

export interface CollectionActionInput {
  hostedInLibrary?: boolean;
  routeFolder: boolean;
  chosen: DriveEntry[];
  onRemove: () => void;
  onAddToCollection: () => void;
  onDownload?: (entries: DriveEntry[]) => void;
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  canTrash: boolean;
  onTrash: () => void;
  batchRename?: () => void;
}

export function buildCollectionActions({
  hostedInLibrary = false,
  routeFolder,
  chosen,
  onRemove,
  onAddToCollection,
  onDownload,
  onShare,
  canTrash,
  onTrash,
  batchRename,
}: CollectionActionInput): SelectionAction[][] {
  const t = collectionsCopy(hostedInLibrary);
  const actions: SelectionAction[] = routeFolder ? [] : [
    { id: "remove", icon: <Icon name="minus-circle" />, label: t.removeAction, onSelect: onRemove },
  ];
  actions.push({ id: "collections", icon: <Icon name="collection" />, label: t.addAction, onSelect: onAddToCollection });
  if (onDownload) actions.push({ id: "download", icon: <Icon name="download" />, label: zhCN.files.download, onSelect: () => onDownload(chosen) });
  if (onShare) actions.push({ id: "share", icon: <Icon name="share" />, label: t.shareAction, onSelect: () => onShare(chosen, document.activeElement as HTMLElement) });
  if (canTrash) actions.push({ id: "trash", icon: <Icon name="trash" />, label: t.moveToTrashAction, tone: "danger", onSelect: onTrash });
  if (batchRename) actions.push({ id: "batch-rename", icon: <Icon name="pencil" />, label: zhCN.files.batchRename, onSelect: batchRename });
  return [actions];
}

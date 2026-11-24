import { Button, Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { DriveEntry, DrivePort } from "../state/types";

interface SelectionBarProps {
  open: boolean;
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
  onOpenTrashConfirm: () => void;
}

export function SelectionBar({
  open,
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
  onOpenTrashConfirm,
}: SelectionBarProps) {
  return (
    <div className="mp-selection-bar mp-glass" data-open={open} aria-hidden={!open} inert={!open}>
      {/* Demo: DEC-047 groups — share | star, details | download, move, copy, rename | trash */}
      {onShare ? (
        <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.share}
          title={zhCN.files.share} onClick={(event) => onShare(selectedEntries, event.currentTarget)}>
          <Icon name="share" />
        </Button>
      ) : null}
      {Boolean(onShare) && ((Boolean(drivePort.setStarred) || (Boolean(drivePort.getEntry) && selectedIds.length === 1)) || (Boolean(onDownload) || Boolean(drivePort.listFolders && (drivePort.moveEntries || drivePort.copyEntries)) || (Boolean(drivePort.renameEntry) && selectedIds.length === 1)) || hasMoveToTrash) ? <span className="mp-sel-sep" aria-hidden="true" /> : null}
      {drivePort.setStarred ? (
        <Button className="mp-detail-action" variant="secondary"
          aria-label={allSelectedStarred ? zhCN.files.unstar : zhCN.files.star}
          title={allSelectedStarred ? zhCN.files.unstar : zhCN.files.star}
          onClick={onRunStar}>
          <Icon name="star" />
        </Button>
      ) : null}
      {drivePort.getEntry && selectedIds.length === 1 ? (
        <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.details}
          title={zhCN.files.details} onClick={(event) => onRequestDetails(selectedIds[0]!, event.currentTarget)}>
          <Icon name="doc" />
        </Button>
      ) : null}
      {(Boolean(drivePort.setStarred) || (Boolean(drivePort.getEntry) && selectedIds.length === 1)) && ((Boolean(onDownload) || Boolean(drivePort.listFolders && (drivePort.moveEntries || drivePort.copyEntries)) || (Boolean(drivePort.renameEntry) && selectedIds.length === 1)) || hasMoveToTrash) ? <span className="mp-sel-sep" aria-hidden="true" /> : null}
      {onDownload ? (
        <Button className="mp-detail-action mp-download-action" variant="secondary" aria-label={zhCN.files.download}
          title={zhCN.files.download}
          onClick={() => onDownload(items.filter((item) => selectedIds.includes(item.id)))}>
          <Icon name="download" />
        </Button>
      ) : null}
      {hasCreateTarPack ? <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.tarPack}
        title={zhCN.files.tarPack} onClick={(event) => onOpenTarDialog(event.currentTarget)}><Icon name="archive" /></Button> : null}
      {drivePort.listFolders && drivePort.moveEntries ? (
        <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.moveTo}
          title={zhCN.files.moveTo} onClick={(event) => onOpenPicker("move", event.currentTarget)}>
          <Icon name="move" />
        </Button>
      ) : null}
      {drivePort.listFolders && drivePort.copyEntries ? (
        <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.copyTo}
          title={zhCN.files.copyTo} onClick={(event) => onOpenPicker("copy", event.currentTarget)}>
          <Icon name="copy" />
        </Button>
      ) : null}
      {drivePort.renameEntry && selectedIds.length === 1 ? (
        <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.rename}
          title={zhCN.files.rename} onClick={(event) => onOpenRename(selectedEntries[0], event.currentTarget)}>
          <Icon name="pencil" />
        </Button>
      ) : null}
      {(Boolean(onDownload) || Boolean(drivePort.listFolders && (drivePort.moveEntries || drivePort.copyEntries)) || (Boolean(drivePort.renameEntry) && selectedIds.length === 1)) && hasMoveToTrash ? <span className="mp-sel-sep" aria-hidden="true" /> : null}
      {hasMoveToTrash ? (
        <Button className="mp-detail-action mp-detail-action--danger" variant="secondary" aria-label={zhCN.files.moveToTrash}
          title={zhCN.files.moveToTrash} onClick={onOpenTrashConfirm}>
          <Icon name="trash" />
        </Button>
      ) : null}
    </div>
  );
}

import type { ComponentProps } from "react";
import { FolderPickerDialog } from "../../../components";
import { folderPickerLabels } from "../../../domain/folderPickerLabels";
import { zhCN } from "../../../locales/zh-CN";

type PickerProps = ComponentProps<typeof FolderPickerDialog>;

interface Props extends Pick<PickerProps, "sessionId" | "listFolders" | "onConfirm"> {
  onClose: () => void;
  /** LNK-3: the popup picker fills the 440×520 window edge to edge. */
  variant?: PickerProps["variant"];
}

/** The target folder picker of the magnet dialog and the clipboard popup. A choice closes it first. */
// reuse-ignore: wraps FolderPickerDialog with the clipboard texts for its two callers
export function ClipboardTargetPicker({ sessionId, listFolders, onClose, onConfirm, variant }: Props) {
  return (
    <FolderPickerDialog open mode="copy" sourceIds={[]} sessionId={sessionId}
      variant={variant}
      labels={folderPickerLabels(zhCN.files, {
        title: zhCN.cloud.chooseTarget,
        confirmLabel: zhCN.cloud.useTarget,
        rootLabel: zhCN.cloud.root,
        cancelLabel: zhCN.cloud.cancel,
      })}
      listFolders={listFolders}
      originElement={null}
      onClose={onClose}
      onConfirm={(picked) => {
        onClose();
        onConfirm(picked);
      }} />
  );
}

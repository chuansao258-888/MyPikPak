import type { Dispatch, RefObject, SetStateAction } from "react";
import { FolderPickerDialog } from "../../../components";
import type { FolderPickerDialogProps } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

const labels = zhCN.archive;

export function ArchiveTargetPickerDialog({ choosing, listFolders, sessionId,
  setChoosing, setTarget, setConfirmOpen, setNotice, extractOperation }: {
  choosing: boolean;
  listFolders?: FolderPickerDialogProps["listFolders"];
  sessionId: string;
  setChoosing: (value: boolean) => void;
  setTarget: Dispatch<SetStateAction<{ id: string; name: string } | null>>;
  setConfirmOpen: (value: boolean) => void;
  setNotice: Dispatch<SetStateAction<{ tone: "info" | "warning" | "error"; message: string } | null>>;
  extractOperation: RefObject<string | null>;
}) {
  const pickerLabels = {
    title: labels.chooseTarget,
    rootLabel: zhCN.cloud.root,
    backLabel: zhCN.files.pickerBackLabel,
    currentLocationLabel: zhCN.files.pickerCurrentLocationLabel,
    loadingLabel: zhCN.files.pickerLoadingLabel,
    emptyLabel: zhCN.files.pickerEmptyLabel,
    retryLabel: zhCN.files.pickerRetryLabel,
    reloadLabel: zhCN.files.pickerReloadLabel,
    confirmLabel: labels.useTarget,
    cancelLabel: labels.cancel,
  };

  if (!choosing || !listFolders) return null;

  return (
    <FolderPickerDialog open mode="copy" sourceIds={[]} allowRoot={false} sessionId={sessionId}
      labels={pickerLabels} listFolders={listFolders}
      originElement={null}
      onClose={() => setChoosing(false)}
      onConfirm={(picked) => {
        setChoosing(false);
        if (picked.id === null) {
          setNotice({ tone: "warning", message: labels.targetUnavailable });
          return;
        }
        extractOperation.current = null;
        setTarget({ id: picked.id, name: picked.name });
        setConfirmOpen(true);
        setNotice(null);
      }} />
  );
}

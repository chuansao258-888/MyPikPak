import { FolderPickerDialog } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { DrivePortError } from "../../../domain/drive";
import { folderPickerLabels } from "../../../domain/folderPickerLabels";
import { parseTrashPortError } from "../state/reducer";

export interface TrashRepickDialogProps {
  sessionId: string;
  listFolders: (input: {
    parentId: string | null;
    cursor?: string | null;
    expectedSessionId: string;
  }) => Promise<{ items: { id: string; name: string }[]; nextCursor: string | null }>;
  onSessionChangedRef: { current: (error: DrivePortError, expectedSessionId: string) => void };
  onClose: () => void;
  onConfirm: (targetFolderId: string | null) => void;
}

export function TrashRepickDialog({
  sessionId,
  listFolders,
  onSessionChangedRef,
  onClose,
  onConfirm,
}: TrashRepickDialogProps) {
  return (
    <FolderPickerDialog
      open
      mode="copy"
      allowRoot={false}
      sourceIds={[]}
      sessionId={sessionId}
      originElement={null}
      labels={folderPickerLabels(zhCN.files, {
        title: zhCN.trash.pickerTitle,
        confirmLabel: zhCN.files.pickerConfirmRestoreLabel,
      })}
      listFolders={listFolders}
      resolveError={(error) => {
        const parsed = parseTrashPortError(error);
        if (parsed.code === "session_changed") {
          onSessionChangedRef.current(parsed, sessionId);
        }
        return parsed.retry === "none" ? { retry: "none" } : { retry: "manual" };
      }}
      onClose={onClose}
      onConfirm={(target) => onConfirm(target.id)}
    />
  );
}

import { BatchResultNotice } from "../../../components";
import { batchNoticeItems } from "../../../domain/batchNotice";
import { batchResultLabels, zhCN } from "../../../locales/zh-CN";
import type { BatchPanelState } from "./BatchDialogs";

/** UI-56, LC-56: a pack or an unpack in which every item succeeded; the shared notice shows that as a toast. */
// reuse-ignore: this is BatchResultNotice with the words of a pack or an unpack
export function TarFinishedToast({ batch, onView, onClose }: {
  batch: BatchPanelState;
  onView: (folderId: string | null) => void;
  onClose: () => void;
}) {
  const packed = batch.kind === "pack";
  return (
    <BatchResultNotice
      {...batchResultLabels}
      results={batchNoticeItems(batch.results)}
      groupSucceededLabel={packed ? () => zhCN.files.tarCompleted : zhCN.files.unpackedToast}
      // An unpacked row stays where it is, so there is nothing to go to.
      action={packed ? { label: zhCN.files.viewAction, onClick: () => onView(batch.targetFolderId) } : null}
      onClose={onClose}
    />
  );
}

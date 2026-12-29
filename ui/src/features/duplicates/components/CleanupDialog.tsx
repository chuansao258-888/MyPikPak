import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.duplicates;

export function CleanupDialog({
  open,
  count,
  bytes,
  membershipCount,
  keepNoneGroups = 0,
  confirmDisabled,
  onCancel,
  onConfirm,
}: {
  open: boolean;
  count: number;
  bytes: number;
  membershipCount: number;
  keepNoneGroups?: number;
  confirmDisabled?: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  return <ConfirmDialog open={open} tier="destructive" title={t.cleanupTitle(count)}
    body={<>
      <p className="mp-dialog-desc">{t.cleanupReclaim(formatByteSize(Math.max(0, bytes), "file", "", { compact: true }))}</p>
      {keepNoneGroups > 0 ? <p className="mp-dialog-desc">{t.cleanupKeepNone(keepNoneGroups)}</p> : null}
      {membershipCount > 0 ? <>
        <p className="mp-dialog-desc">{t.cleanupMembership(membershipCount)}</p>
        <p className="mp-dialog-desc">{t.cleanupMembershipNote}</p>
      </> : null}
    </>}
    confirmLabel={t.moveToTrash} confirmDisabled={confirmDisabled} cancelLabel={t.cancel}
    onConfirm={onConfirm} onClose={onCancel} />;
}
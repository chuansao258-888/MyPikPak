import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.duplicates;

export function CleanupDialog({ open, count, bytes, membershipCount, pending, onCancel, onConfirm }: {
  open: boolean; count: number; bytes: number; membershipCount: number; pending: boolean; onCancel: () => void; onConfirm: () => void;
}) {
  return <ConfirmDialog open={open} tier="destructive" title={t.cleanupTitle(count)}
    body={<>
      <p className="mp-dialog-desc">{t.cleanupReclaim(formatByteSize(Math.max(0, bytes), "file", "", { compact: true }))}</p>
      {membershipCount > 0 ? <p className="mp-dialog-desc">{t.cleanupMembership(membershipCount)}</p> : null}
      <p className="mp-dialog-desc">{t.cleanupMembershipNote}</p>
    </>}
    confirmLabel={t.moveToTrash} cancelLabel={t.cancel} pending={pending} confirmDisabled={count === 0}
    onConfirm={onConfirm} onClose={onCancel} />;
}
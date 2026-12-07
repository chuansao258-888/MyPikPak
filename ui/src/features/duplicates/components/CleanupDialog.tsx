import { Button, Dialog } from "../../../components";
import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.duplicates;

export function CleanupDialog({ open, count, bytes, membershipCount, pending, onCancel, onConfirm }: {
  open: boolean; count: number; bytes: number; membershipCount: number; pending: boolean; onCancel: () => void; onConfirm: () => void;
}) {
  return <Dialog open={open} className="mp-dialog-panel--alert" labelledBy="duplicates-cleanup-title" closeDisabled={pending} onClose={onCancel}>
    <header className="mp-dialog-header"><h2 id="duplicates-cleanup-title">{t.cleanupTitle(count)}</h2></header>
    <div className="mp-dialog-body">
      <p className="mp-dialog-desc">{t.cleanupReclaim(formatByteSize(Math.max(0, bytes), "file", "", { compact: true }))}</p>
      {membershipCount > 0 ? <p className="mp-dialog-desc">{t.cleanupMembership(membershipCount)}</p> : null}
      <p className="mp-dialog-desc">{t.cleanupMembershipNote}</p>
    </div>
    <footer className="mp-dialog-footer"><Button variant="secondary" disabled={pending} onClick={onCancel}>{t.cancel}</Button>
      <Button variant="secondary" className="mp-btn--danger-tint" disabled={pending || count === 0} onClick={onConfirm}>{t.moveToTrash}</Button></footer>
  </Dialog>;
}
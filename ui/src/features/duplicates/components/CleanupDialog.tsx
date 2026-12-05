import { Button, Dialog } from "../../../components";

export function CleanupDialog({ open, count, bytes, membershipCount, pending, onCancel, onConfirm }: {
  open: boolean; count: number; bytes: number; membershipCount: number; pending: boolean; onCancel: () => void; onConfirm: () => void;
}) {
  return <Dialog open={open} labelledBy="duplicates-cleanup-title" closeDisabled={pending} onClose={onCancel}>
    <h2 id="duplicates-cleanup-title">将 {count} 个重复文件移入回收站？</h2>
    <p>可释放 {Math.max(0, bytes)} 字节；可在回收站中恢复。</p>
    {membershipCount > 0 ? <p>将把 {membershipCount} 个文件的合集归属转到保留的文件上。</p> : null}
    <p>撤销时不会恢复被删副本的合集归属（已转到保留的文件上）。</p>
    <footer className="mp-dialog-footer"><Button variant="secondary" disabled={pending} onClick={onCancel}>取消</Button>
      <Button variant="secondary" disabled={pending || count === 0} onClick={onConfirm}>移入回收站</Button></footer>
  </Dialog>;
}

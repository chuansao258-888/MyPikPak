import { Button, Dialog, Icon, InlineNotice } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

export interface WebDavDialogProps {
  open: boolean;
  statusText: string | null;
  originElement?: HTMLElement | null;
  onClose: () => void;
}

export function WebDavDialog({ open, statusText, originElement, onClose }: WebDavDialogProps) {
  const t = zhCN.account.webdavDialog;
  return (
    <Dialog
      open={open}
      labelledBy="mp-webdav-dialog-title"
      className="mp-account-subdialog"
      originElement={originElement}
      onClose={onClose}
    >
      <header className="mp-dialog-header mp-account-subdialog-header">
        <h2 id="mp-webdav-dialog-title">{t.title}</h2>
        <button type="button" className="mp-detail-close" aria-label={t.closeLabel} onClick={onClose}>
          <Icon name="x" size={18} />
        </button>
      </header>
      <div className="mp-dialog-body">
        <dl className="mp-account-dl">
          <dt>{t.statusLabel}</dt>
          <dd>{statusText ?? zhCN.account.unavailableValue}</dd>
        </dl>
        <div style={{ marginTop: 12 }}>
          <InlineNotice tone="info" message={t.note} />
        </div>
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" onClick={onClose}>{t.closeLabel}</Button>
      </footer>
    </Dialog>
  );
}

import { Button, Dialog, Icon, InlineNotice, ProgressBar } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { AccountQuotaSummary, QuotaUsage } from "../state/types";

export interface QuotaDialogProps {
  open: boolean;
  quota: AccountQuotaSummary | null;
  originElement?: HTMLElement | null;
  onClose: () => void;
}

export function formatBytesCompact(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  return `${value.toFixed(value >= 100 ? 0 : 1)} ${units[idx]}`;
}

function usageFraction(usage: QuotaUsage): number {
  if (usage.totalBytes <= 0) return 0;
  return Math.min(1, Math.max(0, usage.usedBytes / usage.totalBytes));
}

export function QuotaDialog({ open, quota, originElement, onClose }: QuotaDialogProps) {
  const t = zhCN.account.quotaDialog;
  const unavailable = zhCN.account.unavailable;

  const cloudText = quota?.cloudDownloadCount
    ? `${quota.cloudDownloadCount.used} / ${quota.cloudDownloadCount.total}`
    : unavailable;

  const renderUsage = (label: string, usage: QuotaUsage | null | undefined) => {
    if (!usage) return <span>{unavailable}</span>;
    return (
      <div className="mp-quota-progress-cell">
        <span>
          {zhCN.account.usedOfTotal(
            formatBytesCompact(usage.usedBytes),
            formatBytesCompact(usage.totalBytes),
          )}
        </span>
        <ProgressBar value={usageFraction(usage)} label={label} />
      </div>
    );
  };

  return (
    <Dialog
      open={open}
      labelledBy="mp-quota-dialog-title"
      className="mp-account-subdialog"
      originElement={originElement}
      onClose={onClose}
    >
      <header className="mp-dialog-header mp-account-subdialog-header">
        <h2 id="mp-quota-dialog-title">{t.title}</h2>
        <button type="button" className="mp-detail-close" aria-label={t.closeLabel} onClick={onClose}>
          <Icon name="x" size={18} />
        </button>
      </header>
      <div className="mp-dialog-body">
        {!quota ? (
          <InlineNotice tone="info" message={t.unavailableHint} />
        ) : null}
        <dl className="mp-account-dl">
          <dt>{t.storageLabel}</dt>
          <dd>{renderUsage(t.storageLabel, quota?.storage)}</dd>
          <dt>{t.cloudDownloadLabel}</dt>
          <dd>{cloudText}</dd>
          <dt>{t.offlineSpaceLabel}</dt>
          <dd>{renderUsage(t.offlineSpaceLabel, quota?.offlineSpace)}</dd>
          <dt>{t.trafficLabel}</dt>
          <dd>{renderUsage(t.trafficLabel, quota?.transfer)}</dd>
        </dl>
        <p className="mp-account-subnote">{t.resetHint}</p>
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" onClick={onClose}>{t.closeLabel}</Button>
      </footer>
    </Dialog>
  );
}

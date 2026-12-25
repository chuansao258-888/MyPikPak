import { Button, Dialog, InlineNotice, ProgressBar } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { AccountQuotaSummary, QuotaUsage } from "../state/types";
import { formatBytesCompact, quotaFraction } from "../format";

export interface QuotaDialogProps {
  open: boolean;
  quota: AccountQuotaSummary | null;
  originElement?: HTMLElement | null;
  onClose: () => void;
  onFindDuplicates?: () => void;
}

function usageFraction(usage: QuotaUsage): number {
  return quotaFraction(usage.usedBytes, usage.totalBytes);
}

export function QuotaDialog({ open, quota, originElement, onClose, onFindDuplicates }: QuotaDialogProps) {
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
      closeLabel={zhCN.common.close}
      title={<h2 id="mp-quota-dialog-title">{t.title}</h2>}
      headerClassName="mp-account-subdialog-header"
      footer={<>
        <Button variant="secondary" onClick={onClose}>{t.closeLabel}</Button>
        {onFindDuplicates ? (
          <Button data-dialog-confirm variant="primary" onClick={onFindDuplicates}>
            {zhCN.duplicates.findAction}
          </Button>
        ) : null}
      </>}
      className="mp-account-subdialog"
      originElement={originElement}
      onClose={onClose}
    >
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
    </Dialog>
  );
}

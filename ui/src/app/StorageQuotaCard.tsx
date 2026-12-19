import { AccountCard } from "../components";
import { formatBytesCompact, type AccountSummaryState } from "../features/account";
import { zhCN } from "../locales/zh-CN";

export function StorageQuotaCard({ summary, accountLabel, restoringStatus, onOpenAccount, onOpenSettings }: {
  summary: AccountSummaryState["summary"];
  accountLabel: string;
  restoringStatus?: string;
  onOpenAccount: (origin: HTMLElement | null) => void;
  onOpenSettings?: (origin: HTMLElement | null) => void;
}) {
  const storage = summary?.quota?.storage ?? null;
  return <AccountCard storage={storage} storageLabel={zhCN.account.storageQuotaLabel}
    usedLabel={storage ? formatBytesCompact(storage.usedBytes) : ""} totalLabel={storage ? formatBytesCompact(storage.totalBytes) : ""}
    usedSuffix={zhCN.account.usedSuffix} settingsLabel={zhCN.account.settingsLabel} placeholderLabel={zhCN.account.quotaPlaceholder}
    displayName={summary?.accountLabel ?? accountLabel} restoringStatus={restoringStatus}
    cardAria={(progressLabel) => `${zhCN.account.accountCardLabel}：${progressLabel}`}
    onOpenAccount={onOpenAccount} onOpenSettings={onOpenSettings} />;
}

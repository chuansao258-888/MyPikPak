import { AccountCard } from "../components";
import { formatBytesCompact, type AccountSummaryState } from "../features/account";
import { zhCN } from "../locales/zh-CN";

export function StorageQuotaCard({ summary, accountLabel, restoringStatus, onOpenAccount, onOpenSettings, onFindDuplicates }: {
  summary: AccountSummaryState["summary"];
  accountLabel: string;
  restoringStatus?: string;
  onOpenAccount: (origin: HTMLElement | null) => void;
  onOpenSettings?: (origin: HTMLElement | null) => void;
  onFindDuplicates?: () => void;
}) {
  const storage = summary?.quota?.storage ?? null;
  return <AccountCard storage={storage} storageLabel={zhCN.account.storageQuotaLabel}
    usedLabel={storage ? formatBytesCompact(storage.usedBytes) : ""} totalLabel={storage ? formatBytesCompact(storage.totalBytes) : ""}
    usedSuffix={zhCN.account.usedSuffix} settingsLabel={zhCN.account.settingsLabel} placeholderLabel={zhCN.account.quotaPlaceholder}
    accountLabel={zhCN.account.accountCardLabel} displayName={summary?.accountLabel ?? accountLabel} restoringStatus={restoringStatus}
    onOpenAccount={onOpenAccount} onOpenSettings={onOpenSettings} onFindDuplicates={onFindDuplicates} />;
}

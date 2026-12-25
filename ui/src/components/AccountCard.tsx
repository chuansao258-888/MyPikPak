import { useCallback, type MouseEvent } from "react";
import { Icon } from "./Icon";
import { useKeyHint, WORKSPACE_KEYS } from "./shortcuts";
import { Avatar } from "./Avatar";

export interface AccountCardProps {
  storage: { usedBytes: number; totalBytes: number } | null;
  storageLabel: string;
  usedLabel: string;
  totalLabel: string;
  usedSuffix: string;
  settingsLabel: string;
  placeholderLabel: string;
  /** components/** carries no copy, so the caller composes the card's accessible name. */
  cardAria: (progressLabel: string) => string;
  displayName: string;
  restoringStatus?: string;
  onOpenAccount: (origin: HTMLElement | null) => void;
  onOpenSettings?: (origin: HTMLElement | null) => void;
}

export function AccountCard({ storage, storageLabel, usedLabel, totalLabel, usedSuffix, settingsLabel, placeholderLabel, cardAria, displayName, restoringStatus, onOpenAccount, onOpenSettings }: AccountCardProps) {
  const value = storage ? Math.min(1, Math.max(0, storage.totalBytes > 0 ? storage.usedBytes / storage.totalBytes : 0)) : 0;
  const openAccount = useCallback((event: MouseEvent<HTMLButtonElement>) => {
    onOpenAccount(event.currentTarget);
  }, [onOpenAccount]);
  const keyHint = useKeyHint();
  const label = storage ? `${usedLabel} / ${totalLabel} ${usedSuffix}` : placeholderLabel;
  const progressLabel = storage ? `${usedSuffix} ${usedLabel} / ${totalLabel}` : label;

  return (
    <section className="mp-sidebar-account" aria-label={storageLabel}>
      <button type="button" className="mp-sidebar-account-card" aria-label={cardAria(progressLabel)} onClick={openAccount}>
        <span className="mp-sidebar-account-top"><Avatar label={displayName} />
          <span className="mp-sidebar-account-name mp-text-truncate" title={displayName}>{displayName}</span></span>
        {restoringStatus ? <span className="mp-sidebar-account-restoring" role="status">{restoringStatus}</span> : null}
        <span className={`mp-sidebar-quota-value${storage ? "" : " mp-sidebar-quota-value--muted"}`}>
          {storage ? <><strong>{usedLabel}</strong>{` / ${totalLabel} ${usedSuffix}`}</> : label}
        </span>
        <span className={`mp-sidebar-quota-track${value >= 0.9 ? " mp-sidebar-quota-track--warning" : ""}`}
          role="progressbar" aria-valuemin={0} aria-valuemax={storage?.totalBytes ?? 0} aria-valuenow={storage?.usedBytes ?? 0} aria-label={progressLabel}>
          <span className="mp-sidebar-quota-fill" style={{ transform: `scaleX(${value})` }} />
        </span>
      </button>
      {onOpenSettings ? <button type="button" className="mp-sidebar-account-settings" data-settings-trigger="" aria-label={settingsLabel} {...keyHint(settingsLabel, WORKSPACE_KEYS.settings)}
        onClick={(event) => { event.stopPropagation(); onOpenSettings(event.currentTarget); }}><Icon name="settings" size={16} /></button> : null}
    </section>
  );
}

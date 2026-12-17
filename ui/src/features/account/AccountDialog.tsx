import { useEffect, useRef, useState } from "react";
import { Button, Dialog, Icon, InlineNotice, type IconName } from "../../components";
import { Avatar } from "../../components/Avatar";
import { zhCN } from "../../locales/zh-CN";
import { QuotaDialog } from "./dialogs/QuotaDialog";
import type { AccountPort, AccountSummaryState } from "./state/types";

export interface AccountDialogProps {
  open: boolean;
  sessionId: string;
  accountLabel: string;
  port: AccountPort;
  summaryState: AccountSummaryState;
  originElement?: HTMLElement | null;
  logoutPending?: boolean;
  onClose: () => void;
  onFindDuplicates?: () => void;
  onRequestLogout: (origin: HTMLElement | null) => void;
}

function StatusRow({ icon, label, value }: { icon: IconName; label: string; value: string }) {
  return (
    <div className="mp-account-status-row">
      <span className="mp-account-row-left">
        <Icon name={icon} size={20} />
        <span className="mp-account-row-label">{label}</span>
      </span>
      <span className="mp-account-row-value mp-text-truncate" title={value}>{value}</span>
    </div>
  );
}

export function AccountDialog({
  open,
  sessionId,
  accountLabel,
  port,
  summaryState,
  originElement,
  logoutPending = false,
  onClose,
  onFindDuplicates,
  onRequestLogout,
}: AccountDialogProps) {
  const [quotaOpen, setQuotaOpen] = useState(false);
  const [webPending, setWebPending] = useState(false);
  const quotaBtnRef = useRef<HTMLButtonElement | null>(null);
  // ACC-Q02: the dialog reads the app-level summary; opening it never re-reads by itself.
  const { summary, loading, error, reload } = summaryState;

  useEffect(() => {
    setQuotaOpen(false);
  }, [sessionId]);

  useEffect(() => {
    if (open && !summary && !loading && !error) void reload();
  }, [open, summary, loading, error, reload]);

  const t = zhCN.account;
  const fallback = t.unavailableValue;
  const displayName = summary?.accountLabel ?? accountLabel;
  const tierText = summary?.tierLabel ?? fallback;
  const passwordText =
    summary?.passwordSet === true
      ? t.passwordSet
      : summary?.passwordSet === false
        ? t.passwordUnset
        : fallback;

  return (
    <>
      <Dialog
        open={open}
        labelledBy="mp-account-title"
        closeLabel={zhCN.common.close}
        title={<h2 id="mp-account-title">{t.title}</h2>}
        headerClassName="mp-account-header"
        footer={<>
          <Button variant="secondary" onClick={(event) => {
            quotaBtnRef.current = event.currentTarget;
            setQuotaOpen(true);
          }}>{t.viewQuotaDetail}</Button>
          {onFindDuplicates ? (
            <Button variant="secondary" onClick={onFindDuplicates}>
              {zhCN.duplicates.findAction}
            </Button>
          ) : null}
          {port.openWebManagement ? <Button variant="secondary" pending={webPending}
            onClick={() => { setWebPending(true); void port.openWebManagement?.({ expectedSessionId: sessionId }).finally(() => setWebPending(false)); }}>
            {t.webManagementAction}
          </Button> : null}
          <Button variant="secondary" disabled={logoutPending}
            onClick={(event) => onRequestLogout(event.currentTarget)}>{t.logoutAction}</Button>
        </>}
        footerClassName="mp-account-footer"
        className="mp-account-dialog"
        originElement={originElement}
        onClose={onClose}
      >
        <div className="mp-account-body">
          <div className="mp-account-profile-row">
            <Avatar label={displayName} size={44} />
            <div className="mp-account-profile-meta">
              <div className="mp-account-name mp-text-truncate" title={displayName}>{displayName}</div>
              <span className="mp-account-badge">{tierText}</span>
            </div>
          </div>
          <section className="mp-account-col" aria-label={t.loginMethodsHeading}>
            <h3 className="mp-account-group-title">{t.loginMethodsHeading}</h3>
            <div className="mp-account-rows">
              <StatusRow icon="lock" label={t.passwordLabel} value={passwordText} />
              <StatusRow icon="phone" label={t.phoneLabel} value={summary?.phoneMasked ?? fallback} />
              <StatusRow icon="mail" label={t.emailLabel} value={summary?.emailMasked ?? fallback} />
              <StatusRow icon="globe" label={t.facebookLabel} value={summary?.facebookLabel ?? fallback} />
            </div>
          </section>

          <section className="mp-account-col" aria-label={t.integrationsHeading}>
            {error ? (
              <InlineNotice
                tone="error"
                message={t.loadError}
                action={
                  <Button variant="secondary" size="sm" pending={loading} onClick={() => void reload()}>
                    {t.retry}
                  </Button>
                }
              />
            ) : loading && !summary ? (
              <p className="mp-account-loading">{t.loading}</p>
            ) : (
              <>
                {summary && !summary.summaryAvailable ? (
                  <div className="mp-account-unavailable-banner">
                    <InlineNotice tone="warning" message={t.summaryUnavailableNotice} />
                  </div>
                ) : null}
                <h3 className="mp-account-group-title">{t.integrationsHeading}</h3>
                <div className="mp-account-rows">
                  <StatusRow icon="settings" label={t.mcpLabel} value={summary?.integrations.mcp ?? fallback} />
                  <StatusRow icon="share" label={t.thirdPartyLabel} value={summary?.integrations.thirdParty ?? fallback} />
                  <StatusRow icon="key" label={t.accessTokensLabel} value={summary?.integrations.accessTokens ?? fallback} />
                </div>
              </>
            )}
          </section>
        </div>

      </Dialog>

      {quotaOpen ? (
        <QuotaDialog
          open
          quota={summary?.quota ?? null}
          originElement={quotaBtnRef.current}
          onClose={() => setQuotaOpen(false)}
          onFindDuplicates={onFindDuplicates ? () => {
            setQuotaOpen(false);
            onFindDuplicates();
          } : undefined}
        />
      ) : null}

    </>
  );
}

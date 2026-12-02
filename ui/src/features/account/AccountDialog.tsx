import { useEffect, useRef, useState } from "react";
import { Button, Dialog, Icon, InlineNotice, type IconName } from "../../components";
import { Avatar } from "../../components/Avatar";
import { zhCN } from "../../locales/zh-CN";
import { QuotaDialog } from "./dialogs/QuotaDialog";
import { WebDavDialog } from "./dialogs/WebDavDialog";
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
  onRequestLogout: (origin: HTMLElement | null) => void;
}

function StatusRow({ icon, label, value }: { icon: IconName; label: string; value: string }) {
  return (
    <div className="mp-account-status-row">
      <span className="mp-account-row-left">
        <Icon name={icon} size={20} />
        <span className="mp-account-row-label">{label}</span>
      </span>
      <span className="mp-account-row-value">{value}</span>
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
  onRequestLogout,
}: AccountDialogProps) {
  const [quotaOpen, setQuotaOpen] = useState(false);
  const [webdavOpen, setWebdavOpen] = useState(false);
  const quotaBtnRef = useRef<HTMLButtonElement | null>(null);
  const webdavBtnRef = useRef<HTMLButtonElement | null>(null);
  // ACC-Q02: the dialog reads the app-level summary; opening it never re-reads by itself.
  const { summary, loading, error, reload } = summaryState;

  useEffect(() => {
    setQuotaOpen(false);
    setWebdavOpen(false);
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
        className="mp-account-dialog"
        originElement={originElement}
        onClose={onClose}
      >
        <header className="mp-dialog-header mp-account-header">
          <h2 id="mp-account-title">{t.title}</h2>
          <button type="button" className="mp-detail-close" aria-label={t.closeLabel} onClick={onClose}>
            <Icon name="x" size={18} />
          </button>
        </header>

        <div className="mp-account-body">
          <section className="mp-account-col" aria-label={t.loginMethodsHeading}>
            <div className="mp-account-profile-row">
              <Avatar label={displayName} size={44} />
              <div className="mp-account-profile-meta">
                <div className="mp-account-name">{displayName}</div>
                <span className="mp-account-badge">{tierText}</span>
              </div>
            </div>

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
                  <Button variant="secondary" size="sm" onClick={() => void reload()}>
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
                  <button
                    type="button"
                    className="mp-account-status-row mp-account-status-row--interactive"
                    onClick={(event) => {
                      webdavBtnRef.current = event.currentTarget;
                      setWebdavOpen(true);
                    }}
                  >
                    <span className="mp-account-row-left">
                      <Icon name="link" size={20} />
                      <span className="mp-account-row-label">{t.webdavLabel}</span>
                    </span>
                    <span className="mp-account-row-right">
                      <span className="mp-account-row-value">{summary?.integrations.webdav ?? fallback}</span>
                      <Icon name="chevron-right" size={16} />
                    </span>
                  </button>
                  <StatusRow icon="settings" label={t.mcpLabel} value={summary?.integrations.mcp ?? fallback} />
                  <StatusRow icon="share" label={t.thirdPartyLabel} value={summary?.integrations.thirdParty ?? fallback} />
                  <StatusRow icon="key" label={t.accessTokensLabel} value={summary?.integrations.accessTokens ?? fallback} />
                </div>
              </>
            )}
          </section>
        </div>

        <footer className="mp-account-footer">
          <Button
            variant="secondary"
            onClick={(event) => {
              quotaBtnRef.current = event.currentTarget;
              setQuotaOpen(true);
            }}
          >
            {t.viewQuotaDetail}
          </Button>
          {port.openWebManagement ? (
            <Button
              variant="secondary"
              onClick={() => void port.openWebManagement?.({ expectedSessionId: sessionId })}
            >
              {t.webManagementAction}
            </Button>
          ) : null}
          <Button
            variant="secondary"
            className="mp-account-logout-btn"
            disabled={logoutPending}
            onClick={(event) => onRequestLogout(event.currentTarget)}
          >
            {t.logoutAction}
          </Button>
        </footer>
      </Dialog>

      {quotaOpen ? (
        <QuotaDialog
          open
          quota={summary?.quota ?? null}
          originElement={quotaBtnRef.current}
          onClose={() => setQuotaOpen(false)}
        />
      ) : null}

      {webdavOpen ? (
        <WebDavDialog
          open
          statusText={summary?.integrations.webdav ?? null}
          originElement={webdavBtnRef.current}
          onClose={() => setWebdavOpen(false)}
        />
      ) : null}
    </>
  );
}

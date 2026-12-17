import { Button, Icon, InlineNotice } from "../../../components";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import brandMarkImg from "../../../assets/mypikpak-mark.png";
import { Thumb } from "../../../components/Thumb";
import type { LoginState, LoginPageId, OAuthProviderName } from "../state/types";

const PROVIDERS: Array<{ name: OAuthProviderName; label: string; icon: "google" | "facebook" | "apple" }> = [
  { name: "google", label: zhCN.login.providerGoogle, icon: "google" },
  { name: "facebook", label: zhCN.login.providerFacebook, icon: "facebook" },
  { name: "apple", label: zhCN.login.providerApple, icon: "apple" },
];

const QUICK_OPS: Array<{ page: Exclude<LoginPageId, "main">; label: string; icon: "phone" | "mail" | "qr-code" }> = [
  { page: "phone", label: zhCN.login.quickPhone, icon: "phone" },
  { page: "email", label: zhCN.login.quickEmail, icon: "mail" },
  { page: "qr", label: zhCN.login.quickQr, icon: "qr-code" },
];

export interface MainLoginProps {
  state: LoginState;
  onStartProvider(provider: OAuthProviderName): void;
  onOpenPage(page: Exclude<LoginPageId, "main">): void;
  onCancel(): void;
}

export function MainLogin({ state, onStartProvider, onOpenPage, onCancel }: MainLoginProps) {
  const providerActive =
    state.method?.kind === "provider" &&
    (state.phase === "launching" || state.phase === "waiting_browser" || state.phase === "verifying");

  if (providerActive) {
    const waiting = state.phase === "launching" || state.phase === "waiting_browser";
    return (
      <>
        <div className="mp-login-card-brand">
          <Thumb className="mp-thumb-contents" src={brandMarkImg} alt="" fade={false} loading="eager" style={{ width: 40, height: 40, borderRadius: 10, opacity: undefined }} />
          <span className="mp-login-brand-mini-title">{zhCN.brandName}</span>
        </div>
        <h1 className="mp-login-title">
          {state.phase === "launching"
            ? zhCN.login.launchingTitle
            : state.phase === "waiting_browser"
              ? zhCN.login.waitingTitle
              : zhCN.login.verifyingTitle}
        </h1>
        <p className="mp-login-subtitle">
          {state.phase === "verifying" ? zhCN.login.verifyingSubtitle : zhCN.login.waitingDesc}
        </p>
        <div className="mp-login-status-box">
          <Icon name="clock" size={20} />
          <div>
            <p className="mp-login-status-title">
              {state.phase === "launching"
                ? zhCN.login.launchingTitle
                : state.phase === "waiting_browser"
                  ? zhCN.login.waitingTitle
                  : zhCN.login.verifyingCardTitle}
            </p>
            <p className="mp-login-status-desc">
              {state.phase === "verifying" ? zhCN.login.verifyingCardDesc : zhCN.login.waitingDesc}
            </p>
          </div>
        </div>
        {waiting ? (
          <div className="mp-login-actions">
            <Button variant="secondary" className="mp-login-cta" onClick={onCancel}>
              {zhCN.login.cancelAuth}
            </Button>
          </div>
        ) : null}
      </>
    );
  }

  const busy = state.phase === "launching";
  const showNotice =
    (state.phase === "failed" || state.phase === "cancelled") && state.error !== null;

  return (
    <>
      <div className="mp-login-card-brand">
        <Thumb className="mp-thumb-contents" src={brandMarkImg} alt="" fade={false} loading="eager" style={{ width: 40, height: 40, borderRadius: 10, opacity: undefined }} />
        <span className="mp-login-brand-mini-title">{zhCN.brandName}</span>
      </div>
      <h1 className="mp-login-title">
        {state.phase === "failed" ? zhCN.login.failedTitle : zhCN.login.title}
      </h1>
      <p className="mp-login-subtitle">{zhCN.login.subtitle}</p>

      {showNotice && state.error ? (
        <div className="mp-login-notice">
          <InlineNotice
            tone={state.phase === "cancelled" ? "info" : "error"}
            message={resolveMessage(state.error.messageKey)}
          />
        </div>
      ) : null}

      <div className="mp-login-provider-list" role="group" aria-label={zhCN.login.providerGroupAria}>
        {PROVIDERS.map((provider) => (
          <Button
            key={provider.name}
            variant="secondary"
            className="mp-login-provider"
            disabled={busy}
            onClick={() => onStartProvider(provider.name)}
          >
            <Icon name={provider.icon} size={20} />
            <span>{provider.label}</span>
          </Button>
        ))}
      </div>

      <div className="mp-login-divider" role="separator" aria-hidden="true">
        <span>{zhCN.login.quickGroupAria}</span>
      </div>

      <div className="mp-login-quick" role="group" aria-label={zhCN.login.quickGroupAria}>
        {QUICK_OPS.map((op) => (
          <Button
            key={op.page}
            variant="ghost"
            className="mp-login-quick-btn"
            disabled={busy}
            onClick={() => onOpenPage(op.page)}
          >
            <Icon name={op.icon} size={22} />
            <span>{op.label}</span>
          </Button>
        ))}
      </div>
    </>
  );
}

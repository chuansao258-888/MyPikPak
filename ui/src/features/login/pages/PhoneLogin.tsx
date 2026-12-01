import { useEffect, useState } from "react";
import { Button, Icon, InlineNotice, Input } from "../../../components";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { LoginState } from "../state/types";
import { PasswordField } from "./PasswordField";

type PhoneTab = "code" | "password";

export interface PhoneLoginProps {
  state: LoginState;
  onSendCode(phone: string): void;
  onResendCode(phone: string): void;
  onSubmitCode(code: string): Promise<void>;
  onPasswordSubmit(username: string, password: string): void;
  onAbandonAttempt(): void;
  onBack(): void;
}

export function PhoneLogin({
  state,
  onSendCode,
  onResendCode,
  onSubmitCode,
  onPasswordSubmit,
  onAbandonAttempt,
  onBack,
}: PhoneLoginProps) {
  const initialTab: PhoneTab = state.method?.kind === "password" ? "password" : "code";
  const [tab, setTab] = useState<PhoneTab>(initialTab);
  const [phone, setPhone] = useState("");
  const [code, setCode] = useState("");
  const [password, setPassword] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (state.phase !== "waiting_code" || state.codeSentAtMs === null) return;
    setNowMs(Date.now());
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [state.phase, state.codeSentAtMs]);

  const codeStage = state.codeSentAtMs !== null && (state.phase === "waiting_code" || state.phase === "verifying");
  const sending = state.phase === "launching" && state.method?.kind === "phoneCode";
  const verifying = state.phase === "verifying";
  const busy = sending || verifying || submitting;
  const resendRemaining =
    state.codeSentAtMs === null
      ? 0
      : Math.max(
          0,
          Math.ceil((state.codeSentAtMs + state.codeResendSecs * 1000 - nowMs) / 1000),
        );

  const showError =
    state.error !== null &&
    (state.phase === "failed" || state.phase === "cancelled" || state.phase === "waiting_code");

  const switchTab = (next: PhoneTab) => {
    if (next === tab) return;
    if (state.activeAttemptId !== null) onAbandonAttempt();
    setTab(next);
  };

  const handleSubmitCode = async () => {
    setSubmitting(true);
    try {
      await onSubmitCode(code.trim());
    } finally {
      setSubmitting(false);
    }
  };

  const onTabKeyDown = (event: React.KeyboardEvent) => {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    switchTab(tab === "code" ? "password" : "code");
  };

  return (
    <>
      <div className="mp-login-subhead">
        <Button variant="ghost" size="sm" className="mp-login-back" onClick={onBack} aria-label={zhCN.login.back}>
          <Icon name="chevron-left" size={18} />
        </Button>
        <h1 className="mp-login-title">{zhCN.login.phoneTitle}</h1>
      </div>
      <p className="mp-login-subtitle">{zhCN.login.phoneSubtitle}</p>

      <div className="mp-login-tabs" role="tablist" aria-label={zhCN.login.phoneTabsAria} onKeyDown={onTabKeyDown}>
        <button
          type="button"
          role="tab"
          id="mp-login-tab-code"
          aria-selected={tab === "code"}
          aria-controls="mp-login-panel-code"
          tabIndex={tab === "code" ? 0 : -1}
          className={`mp-login-tab mp-press${tab === "code" ? " mp-login-tab--on" : ""}`}
          disabled={sending}
          onClick={() => switchTab("code")}
        >
          {zhCN.login.codeTab}
        </button>
        <button
          type="button"
          role="tab"
          id="mp-login-tab-password"
          aria-selected={tab === "password"}
          aria-controls="mp-login-panel-password"
          tabIndex={tab === "password" ? 0 : -1}
          className={`mp-login-tab mp-press${tab === "password" ? " mp-login-tab--on" : ""}`}
          disabled={sending}
          onClick={() => switchTab("password")}
        >
          {zhCN.login.passwordTab}
        </button>
      </div>

      {showError && state.error ? (
        <div className="mp-login-notice">
          <InlineNotice
            tone={state.phase === "cancelled" ? "info" : "error"}
            message={resolveMessage(state.error.messageKey)}
          />
        </div>
      ) : null}

      {tab === "code" ? (
        <div className="mp-login-panel" role="tabpanel" id="mp-login-panel-code" aria-labelledby="mp-login-tab-code">
          {sending ? (
            <div className="mp-login-status-box">
              <Icon name="clock" size={20} />
              <div>
                <p className="mp-login-status-title">{zhCN.login.getCode}</p>
                <p className="mp-login-status-desc">{phone}</p>
              </div>
            </div>
          ) : verifying ? (
            <div className="mp-login-status-box">
              <Icon name="clock" size={20} />
              <div>
                <p className="mp-login-status-title">{zhCN.login.verifyingCardTitle}</p>
                <p className="mp-login-status-desc">{zhCN.login.verifyingCardDesc}</p>
              </div>
            </div>
          ) : (
            <form
              className="mp-login-form"
              onSubmit={(event) => {
                event.preventDefault();
                if (codeStage) void handleSubmitCode();
                else if (phone.trim()) onSendCode(phone.trim());
              }}
            >
              <div className="mp-form-field">
                <label className="mp-form-field-label" htmlFor="mp-login-phone">
                  {zhCN.login.phoneLabel}
                </label>
                <Input
                  id="mp-login-phone"
                  value={phone}
                  onChange={(event) => setPhone(event.currentTarget.value)}
                  placeholder={zhCN.login.phonePlaceholder}
                  autoComplete="off"
                  disabled={codeStage}
                  readOnly={codeStage}
                />
              </div>

              {codeStage ? (
                <>
                  <div className="mp-form-field">
                    <label className="mp-form-field-label" htmlFor="mp-login-code">
                      {zhCN.login.codeLabel}
                    </label>
                    <Input
                      id="mp-login-code"
                      value={code}
                      onChange={(event) => setCode(event.currentTarget.value)}
                      placeholder={zhCN.login.codePlaceholder}
                      autoComplete="one-time-code"
                      inputMode="numeric"
                    />
                  </div>
                  <div className="mp-login-resend-row">
                    {resendRemaining > 0 ? (
                      <span className="mp-login-count" role="timer">
                        {zhCN.login.resendCountdown(resendRemaining)}
                      </span>
                    ) : (
                      <Button variant="ghost" size="sm" onClick={() => onResendCode(phone.trim())}>
                        {zhCN.login.resendCode}
                      </Button>
                    )}
                  </div>
                  <Button
                    variant="primary"
                    className="mp-login-cta"
                    type="submit"
                    disabled={submitting || code.trim().length === 0}
                  >
                    {zhCN.login.submitCode}
                  </Button>
                </>
              ) : (
                <Button
                  variant="primary"
                  className="mp-login-cta"
                  type="submit"
                  disabled={phone.trim().length === 0}
                >
                  {zhCN.login.getCode}
                </Button>
              )}
            </form>
          )}
        </div>
      ) : (
        <div className="mp-login-panel" role="tabpanel" id="mp-login-panel-password" aria-labelledby="mp-login-tab-password">
          {verifying ? (
            <div className="mp-login-status-box">
              <Icon name="clock" size={20} />
              <div>
                <p className="mp-login-status-title">{zhCN.login.verifyingCardTitle}</p>
                <p className="mp-login-status-desc">{zhCN.login.verifyingCardDesc}</p>
              </div>
            </div>
          ) : (
            <form
              className="mp-login-form"
              onSubmit={(event) => {
                event.preventDefault();
                if (!busy && phone.trim() && password) onPasswordSubmit(phone.trim(), password);
              }}
            >
              <div className="mp-form-field">
                <label className="mp-form-field-label" htmlFor="mp-login-pw-phone">
                  {zhCN.login.phoneLabel}
                </label>
                <Input
                  id="mp-login-pw-phone"
                  value={phone}
                  onChange={(event) => setPhone(event.currentTarget.value)}
                  placeholder={zhCN.login.phonePlaceholder}
                  autoComplete="off"
                />
              </div>
              <PasswordField
                label={zhCN.login.passwordLabel}
                value={password}
                onChange={setPassword}
                placeholder={zhCN.login.passwordPlaceholder}
                autoComplete="current-password"
              />
              <Button
                variant="primary"
                className="mp-login-cta"
                type="submit"
                disabled={state.phase === "launching" || phone.trim().length === 0 || password.length === 0}
              >
                {zhCN.login.submitLogin}
              </Button>
            </form>
          )}
        </div>
      )}
    </>
  );
}

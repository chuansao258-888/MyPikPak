import { useState } from "react";
import { Button, Icon, InlineNotice, Input } from "../../../components";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { LoginState } from "../state/types";
import { PasswordField } from "./PasswordField";

export interface EmailLoginProps {
  state: LoginState;
  onPasswordSubmit(email: string, password: string): void;
  onBack(): void;
}

export function EmailLogin({ state, onPasswordSubmit, onBack }: EmailLoginProps) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");

  const verifying = state.phase === "verifying";
  const submitting = state.phase === "launching" && state.method?.kind === "password";
  const showError = state.error !== null && (state.phase === "failed" || state.phase === "cancelled");

  return (
    <>
      <div className="mp-login-subhead">
        <Button variant="ghost" size="sm" className="mp-login-back" onClick={onBack} aria-label={zhCN.login.back}>
          <Icon name="chevron-left" size={18} />
        </Button>
        <h1 className="mp-login-title">{zhCN.login.emailTitle}</h1>
      </div>
      <p className="mp-login-subtitle">{zhCN.login.emailSubtitle}</p>

      {showError && state.error ? (
        <div className="mp-login-notice">
          <InlineNotice tone="error" message={resolveMessage(state.error.messageKey)} />
        </div>
      ) : null}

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
            if (!submitting && email.trim() && password) onPasswordSubmit(email.trim(), password);
          }}
        >
          <div className="mp-form-field">
            <label className="mp-form-field-label" htmlFor="mp-login-email">
              {zhCN.login.emailLabel}
            </label>
            <Input
              id="mp-login-email"
              type="email"
              value={email}
              onChange={(event) => setEmail(event.currentTarget.value)}
              placeholder={zhCN.login.emailPlaceholder}
              autoComplete="username"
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
            disabled={submitting || email.trim().length === 0 || password.length === 0}
          >
            {zhCN.login.submitLogin}
          </Button>
        </form>
      )}
    </>
  );
}

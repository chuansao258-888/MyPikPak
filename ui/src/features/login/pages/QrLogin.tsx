import { useEffect, useState } from "react";
import { Button, Icon, InlineNotice } from "../../../components";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { LoginState } from "../state/types";

export interface QrLoginProps {
  state: LoginState;
  onRefresh(): void;
  onBack(): void;
}

export function QrLogin({ state, onRefresh, onBack }: QrLoginProps) {
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (state.qr === null) return;
    setNowMs(Date.now());
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [state.qr]);

  const expired = state.qr !== null && state.phase !== "verifying" && nowMs >= state.qr.expiresAtMs;
  const loading = state.phase === "launching" && state.method?.kind === "qrCode";
  const failed = state.phase === "failed" || state.phase === "cancelled";
  const verifying = state.phase === "verifying";

  return (
    <>
      <div className="mp-login-subhead">
        <Button variant="ghost" size="sm" className="mp-login-back" onClick={onBack} aria-label={zhCN.login.back}>
          <Icon name="chevron-left" size={18} />
        </Button>
        <h1 className="mp-login-title">{zhCN.login.qrTitle}</h1>
      </div>
      <p className="mp-login-subtitle">{zhCN.login.qrSubtitle}</p>

      {state.error && failed ? (
        <div className="mp-login-notice">
          <InlineNotice
            tone={state.phase === "cancelled" ? "info" : "error"}
            message={resolveMessage(state.error.messageKey)}
          />
        </div>
      ) : null}

      {loading ? (
        <div className="mp-login-status-box">
          <Icon name="clock" size={20} />
          <div>
            <p className="mp-login-status-title">{zhCN.login.qrLoading}</p>
            <p className="mp-login-status-desc">{zhCN.login.qrLoadingDesc}</p>
          </div>
        </div>
      ) : state.qr ? (
        <div className="mp-login-qr-wrap">
          <div className="mp-login-qr-box" aria-label={zhCN.login.qrTitle} role="img">
            <div className="mp-login-qr-svg" dangerouslySetInnerHTML={{ __html: state.qr.svg }} />
            {expired ? (
              <div className="mp-login-qr-expired">
                <p>{zhCN.login.qrExpired}</p>
                <Button variant="secondary" size="sm" onClick={onRefresh}>
                  <Icon name="refresh" size={16} />
                  <span>{zhCN.login.qrRefresh}</span>
                </Button>
              </div>
            ) : null}
          </div>
          {!verifying && !expired ? (
            <>
              <p className="mp-login-qr-hint">{zhCN.login.qrWaitingScan}</p>
              <p className="mp-login-qr-desc">{zhCN.login.qrScanHint}</p>
              <p className="mp-login-qr-desc">{zhCN.login.qrScanDesc}</p>
            </>
          ) : null}
        </div>
      ) : (
        <div className="mp-login-actions">
          <Button variant="secondary" className="mp-login-cta" onClick={onRefresh}>
            {zhCN.login.qrRefresh}
          </Button>
        </div>
      )}
    </>
  );
}

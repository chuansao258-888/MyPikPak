import { useEffect, useState } from "react";
import { Button, Icon, IconButton, InlineNotice, NoticeCard } from "../../../components";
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

  const failed = state.phase === "failed" || state.phase === "cancelled";
  const verifying = state.phase === "verifying";
  // R12: expired / access_denied / ticket-deadline keep the QR rendered, dimmed
  // under an overlay whose text distinguishes expiry from denial, with the
  // refresh control and the subhead back control both present.
  const deadlinePassed =
    state.qr !== null && state.phase !== "verifying" && nowMs >= state.qr.expiresAtMs;
  const invalid = failed || deadlinePassed;
  const scanned = state.qrScanned && !invalid && !verifying;
  const showOverlay = state.qr !== null && (invalid || scanned) && !verifying;
  const overlayMessage =
    deadlinePassed || (failed && state.error?.code === "auth_expired")
      ? zhCN.login.qrExpired
      : state.error
        ? resolveMessage(state.error.messageKey)
        : zhCN.login.qrExpired;

  return (
    <>
      <div className="mp-login-subhead">
        <IconButton size="sm" className="mp-login-back" onClick={onBack} label={zhCN.login.back}>
          <Icon name="chevron-left" size={18} />
        </IconButton>
        <h1 className="mp-login-title">{zhCN.login.qrTitle}</h1>
      </div>
      <p className="mp-login-subtitle">{zhCN.login.qrSubtitle}</p>

      {state.error && failed && !showOverlay ? (
        <InlineNotice
          className="mp-login-notice"
          tone={state.phase === "cancelled" ? "info" : "error"}
          message={state.qr === null && state.error.code === "launch_failed" ? zhCN.login.qrLoadFailed : resolveMessage(state.error.messageKey)}
        />
      ) : null}

      {state.qr ? (
        <div className="mp-login-qr-wrap">
          <div
            className={`mp-login-qr-box${scanned ? " mp-login-qr-box--scanned" : showOverlay ? " mp-login-qr-box--dim" : ""}`}
            aria-label={zhCN.login.qrTitle}
            role="img"
          >
            <div className="mp-login-qr-svg" dangerouslySetInnerHTML={{ __html: state.qr.svg }} />
            {showOverlay ? (
              <NoticeCard
                className={`mp-login-qr-expired${scanned ? " mp-login-qr-expired--scanned" : ""}`}
                tone={scanned ? "success" : "error"}
                icon={scanned ? null : undefined}
                role="alert"
                fullWidth
                message={scanned ? (
                  <>
                    <svg className="mp-login-qr-scanned-icon" width="48" height="48" viewBox="0 0 48 48" fill="none" aria-hidden="true">
                      <circle cx="24" cy="24" r="22" stroke="currentColor" strokeWidth="3" />
                      <path d="M14 24l7 7 13-14" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round" />
                    </svg>
                    <p>{zhCN.login.qrScannedTitle}</p>
                    <p>{zhCN.login.qrScannedDesc}</p>
                  </>
                ) : <p>{overlayMessage}</p>}
                action={!scanned ? <Button variant="secondary" size="sm" onClick={onRefresh}>
                  <Icon name="refresh" size={16} />
                  <span>{zhCN.login.qrRefresh}</span>
                </Button> : undefined}
              />
            ) : null}
          </div>
          {!invalid && !verifying ? (
            <>
              {!scanned ? <p className="mp-login-qr-hint">{zhCN.login.qrWaitingScan}</p> : null}
              <p className="mp-login-qr-desc">{zhCN.login.qrScanHint}</p>
              {!scanned ? <p className="mp-login-qr-desc">{zhCN.login.qrScanDesc}</p> : null}
            </>
          ) : null}
        </div>
      ) : failed ? (
        <div className="mp-login-actions">
          <Button variant="secondary" className="mp-login-cta" onClick={onRefresh}>
            {zhCN.login.qrRefresh}
          </Button>
        </div>
      ) : (
        // R13: first paint reserves the ready-state geometry (208px box + hidden hints)
        // so the page-switch height morph lands on the final height and qr_ready swaps in place.
        <div className="mp-login-qr-wrap">
          <div className="mp-login-qr-box mp-login-qr-box--loading" role="status" aria-label={zhCN.login.qrLoading}>
            <Icon name="clock" size={20} />
            <p className="mp-login-qr-loading-text">{zhCN.login.qrLoading}</p>
          </div>
          <p className="mp-login-qr-hint mp-login-qr-reserved">{zhCN.login.qrWaitingScan}</p>
          <p className="mp-login-qr-desc mp-login-qr-reserved">{zhCN.login.qrScanHint}</p>
          <p className="mp-login-qr-desc mp-login-qr-reserved">{zhCN.login.qrScanDesc}</p>
        </div>
      )}
    </>
  );
}

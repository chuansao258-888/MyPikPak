import { useEffect, useReducer, useRef, useState } from "react";
import { Button, Icon, InlineNotice } from "../../components";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import brandMarkImg from "../../assets/mypikpak-mark.png";
import wallpaperImg from "../../assets/wallpaper";
import { initialLoginState, loginReducer, parseAuthPortError } from "./state/reducer";
import type { AuthPortError, SessionPort, SessionSnapshot } from "./state/types";
import "./LoginPage.css";

export interface LoginPageProps {
  sessionPort: SessionPort;
  initialNotice?: AuthPortError | null;
  signedOutReason?: "explicit_logout" | null;
  onAcknowledgeSignedOut?: () => void;
  onAuthenticated: (session: SessionSnapshot) => void;
}

export function LoginPage({
  sessionPort,
  initialNotice = null,
  signedOutReason = null,
  onAcknowledgeSignedOut,
  onAuthenticated,
}: LoginPageProps) {
  const [ackSignedOut, setAckSignedOut] = useState(false);
  const [state, dispatch] = useReducer(loginReducer, {
    ...initialLoginState,
    phase: initialNotice ? "failed" : "signed_out",
    error: initialNotice,
  });

  const mountedRef = useRef(true);
  const launchSeqRef = useRef(state.launchSeq);
  launchSeqRef.current = state.launchSeq;
  const activeAttemptRef = useRef<string | null>(state.activeAttemptId);
  activeAttemptRef.current = state.activeAttemptId;
  const onAuthenticatedRef = useRef(onAuthenticated);
  onAuthenticatedRef.current = onAuthenticated;
  const notifiedSessionRef = useRef<string | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (
      state.phase === "authenticated" &&
      state.session &&
      notifiedSessionRef.current !== state.session.sessionId
    ) {
      notifiedSessionRef.current = state.session.sessionId;
      onAuthenticatedRef.current(state.session);
    }
  }, [state.phase, state.session]);

  const handleStartLogin = async () => {
    if (
      state.phase === "launching" ||
      state.phase === "waiting_browser" ||
      state.phase === "verifying"
    ) {
      return;
    }

    const nextSeq = launchSeqRef.current + 1;
    dispatch({ type: "START_REQUESTED" });

    try {
      const { attemptId } = await sessionPort.startLogin({
        onWaitingBrowser: (id) => {
          if (mountedRef.current) {
            dispatch({ type: "WAITING_BROWSER", attemptId: id });
          }
        },
        onReturnedToApp: (id) => {
          if (mountedRef.current) {
            dispatch({ type: "RETURNED_TO_APP", attemptId: id });
          }
        },
        onResult: (outcome) => {
          if (mountedRef.current) {
            dispatch({ type: "ATTEMPT_SETTLED", outcome });
          }
        },
      });

      if (!mountedRef.current) {
        return;
      }

      if (launchSeqRef.current !== nextSeq) {
        // User cancelled while startLogin was resolving
        void sessionPort.cancelLogin(attemptId).catch(() => undefined);
        return;
      }

      dispatch({ type: "LAUNCH_SUCCEEDED", launchSeq: nextSeq, attemptId });
    } catch (err) {
      if (!mountedRef.current) {
        return;
      }
      dispatch({
        type: "LAUNCH_FAILED",
        launchSeq: nextSeq,
        error: parseAuthPortError(err),
      });
    }
  };

  const handleCancelLogin = () => {
    const attemptId = activeAttemptRef.current;
    dispatch({ type: "CANCEL_REQUESTED" });
    if (attemptId) {
      void sessionPort.cancelLogin(attemptId).catch(() => undefined);
    }
  };

  const isBusy =
    state.phase === "launching" ||
    state.phase === "waiting_browser" ||
    state.phase === "verifying";

  return (
    <div className="mp-login-screen">
      <div className="mp-wallpaper" aria-hidden="true">
        <img className="mp-wallpaper-img" src={wallpaperImg} alt="" />
      </div>

      <header className="mp-login-topbar">
        <div className="mp-login-brand-mini">
          <img src={brandMarkImg} alt="" width={32} height={32} style={{ borderRadius: 8 }} />
          <p className="mp-login-brand-mini-title">{zhCN.brandName}</p>
        </div>
        <span className="mp-login-lang">{zhCN.languageLabel}</span>
      </header>

      <main className={`mp-login-card mp-glass ${signedOutReason === "explicit_logout" && !ackSignedOut && state.phase === "signed_out" ? "mp-signed-out-card" : ""}`.trim()} aria-live="polite">
        {signedOutReason === "explicit_logout" && !ackSignedOut && state.phase === "signed_out" ? (
          <>
            <img src={brandMarkImg} alt="" width={56} height={56} style={{ borderRadius: 14 }} />
            <h1 className="mp-login-title">{zhCN.login.signedOutTitle}</h1>
            <p className="mp-login-subtitle">{zhCN.login.signedOutSubtitle}</p>
            <div className="mp-login-actions">
              <Button
                variant="primary"
                className="mp-login-cta"
                onClick={() => {
                  setAckSignedOut(true);
                  onAcknowledgeSignedOut?.();
                }}
              >
                {zhCN.login.relogin}
              </Button>
            </div>
          </>
        ) : (
          <>
        <div className="mp-login-card-brand">
          <img src={brandMarkImg} alt="" width={40} height={40} style={{ borderRadius: 10 }} />
          <span className="mp-login-brand-mini-title">{zhCN.brandName}</span>
        </div>

        {state.phase === "launching" || state.phase === "waiting_browser" ? (
          <>
            <h1 className="mp-login-title">
              {state.phase === "launching" ? zhCN.login.launchingTitle : zhCN.login.waitingTitle}
            </h1>
            <p className="mp-login-subtitle">
              {state.phase === "launching" ? zhCN.login.launchingDesc : zhCN.login.waitingDesc}
            </p>
            <div className="mp-login-status-box">
              <Icon name="clock" size={20} />
              <div>
                <p className="mp-login-status-title">
                  {state.phase === "launching"
                    ? zhCN.login.launchingTitle
                    : zhCN.login.waitingTitle}
                </p>
                <p className="mp-login-status-desc">{zhCN.login.waitingDesc}</p>
              </div>
            </div>
            <div className="mp-login-actions">
              <Button variant="secondary" className="mp-login-cta" onClick={handleCancelLogin}>
                {zhCN.login.cancelAuth}
              </Button>
            </div>
          </>
        ) : state.phase === "verifying" ? (
          <>
            <h1 className="mp-login-title">{zhCN.login.verifyingTitle}</h1>
            <p className="mp-login-subtitle">{zhCN.login.verifyingSubtitle}</p>
            <div className="mp-login-status-box">
              <Icon name="clock" size={20} />
              <div>
                <p className="mp-login-status-title">{zhCN.login.verifyingCardTitle}</p>
                <p className="mp-login-status-desc">{zhCN.login.verifyingCardDesc}</p>
              </div>
            </div>
          </>
        ) : (
          <>
            <h1 className="mp-login-title">
              {state.phase === "failed" ? zhCN.login.failedTitle : zhCN.login.title}
            </h1>
            <p className="mp-login-subtitle">{zhCN.login.subtitle}</p>

            {state.error ? (
              <div style={{ width: "100%", textAlign: "left" }}>
                <InlineNotice
                  tone={state.phase === "cancelled" ? "info" : "error"}
                  message={resolveMessage(state.error.messageKey)}
                />
              </div>
            ) : null}

            <div className="mp-login-actions">
              <Button
                variant="secondary"
                className="mp-login-cta"
                disabled={isBusy}
                onClick={handleStartLogin}
              >
                {state.phase === "failed" ? zhCN.login.retryAuth : zhCN.login.startAuth}
              </Button>
            </div>
          </>
        )}
          </>
        )}
      </main>
    </div>
  );
}

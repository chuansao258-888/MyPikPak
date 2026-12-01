import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { Button } from "../../components";
import { zhCN } from "../../locales/zh-CN";
import brandMarkImg from "../../assets/mypikpak-mark.png";
import wallpaperImg from "../../assets/wallpaper";
import {
  ACTIVE_ATTEMPT_PHASES,
  initialLoginState,
  loginReducer,
  parseAuthPortError,
} from "./state/reducer";
import type {
  AuthPortError,
  LoginPageId,
  LoginMethod,
  OAuthProviderName,
  SessionPort,
  SessionSnapshot,
  SessionStartCallbacks,
} from "./state/types";
import { MainLogin } from "./pages/MainLogin";
import { PhoneLogin } from "./pages/PhoneLogin";
import { EmailLogin } from "./pages/EmailLogin";
import { QrLogin } from "./pages/QrLogin";
import { useLoginMotion } from "./motion/useLoginMotion";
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
  // Synchronous invalidation counter: every start/cancel bumps it, so a startLogin
  // that resolves after its attempt was already cancelled can still be revoked
  // without depending on React render timing.
  const epochRef = useRef(0);
  const launchSeqRef = useRef(initialLoginState.launchSeq);
  const stateRef = useRef(state);
  stateRef.current = state;
  const onAuthenticatedRef = useRef(onAuthenticated);
  onAuthenticatedRef.current = onAuthenticated;
  const notifiedSessionRef = useRef<string | null>(null);
  const qrAutoStartedRef = useRef(false);
  const motion = useLoginMotion(state);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    // R10: only a stale `authenticated` phase needs the reset. The live shell
    // re-publishes signedOutReason on every projection while it is still
    // explicit_logout (R12: core keeps it until the next session), so an
    // unguarded reset would kick an in-flight QR/phone attempt back to main
    // and orphan the core attempt (every later start then RequestConflicts).
    if (signedOutReason === "explicit_logout" && stateRef.current.phase === "authenticated") {
      dispatch({ type: "SESSION_RESET" });
    }
  }, [signedOutReason]);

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

  const makeCallbacks = (): SessionStartCallbacks => ({
    onWaitingBrowser: (attemptId) => {
      if (mountedRef.current) dispatch({ type: "WAITING_BROWSER", attemptId });
    },
    onCodeSent: (attemptId, resendSecs) => {
      if (mountedRef.current) {
        dispatch({ type: "CODE_SENT", attemptId, sentAtMs: Date.now(), resendSecs });
      }
    },
    onQrReady: (attemptId, svg, expiresInSecs) => {
      if (mountedRef.current) {
        dispatch({
          type: "QR_READY",
          attemptId,
          svg,
          expiresAtMs: Date.now() + expiresInSecs * 1000,
        });
      }
    },
    onQrScanned: (attemptId) => {
      if (mountedRef.current) dispatch({ type: "QR_SCANNED", attemptId });
    },
    onWaitingScan: (attemptId) => {
      if (mountedRef.current) dispatch({ type: "WAITING_SCAN", attemptId });
    },
    onReturnedToApp: (attemptId) => {
      if (mountedRef.current) dispatch({ type: "RETURNED_TO_APP", attemptId });
    },
    onResult: (outcome) => {
      if (mountedRef.current) dispatch({ type: "ATTEMPT_SETTLED", outcome });
    },
  });

  const startAttempt = useCallback(
    async (method: LoginMethod, opts?: { restart?: boolean }) => {
      const current = stateRef.current;
      if (ACTIVE_ATTEMPT_PHASES.has(current.phase)) {
        if (!opts?.restart) return;
        if (current.activeAttemptId) {
          // R12: the core is single-flight (start while an attempt lives fails with
          // request_conflict), so the old attempt must be gone before starting.
          await sessionPort.cancelLogin(current.activeAttemptId).catch(() => undefined);
        }
      }

      const myEpoch = epochRef.current + 1;
      epochRef.current = myEpoch;
      const nextSeq = launchSeqRef.current + 1;
      launchSeqRef.current = nextSeq;
      dispatch({ type: "START_REQUESTED", method, restart: opts?.restart });

      try {
        const { attemptId } = await sessionPort.startLogin(method, makeCallbacks());

        if (!mountedRef.current) return;

        if (epochRef.current !== myEpoch) {
          // User cancelled while startLogin was resolving
          void sessionPort.cancelLogin(attemptId).catch(() => undefined);
          return;
        }

        dispatch({ type: "LAUNCH_SUCCEEDED", launchSeq: nextSeq, attemptId });
      } catch (err) {
        if (!mountedRef.current) return;
        dispatch({
          type: "LAUNCH_FAILED",
          launchSeq: nextSeq,
          error: parseAuthPortError(err),
        });
      }
    },
    [sessionPort],
  );

  const cancelAttempt = () => {
    epochRef.current += 1;
    const attemptId = stateRef.current.activeAttemptId;
    dispatch({ type: "CANCEL_REQUESTED" });
    if (attemptId) {
      void sessionPort.cancelLogin(attemptId).catch(() => undefined);
    }
  };

  const abandonAttempt = () => {
    epochRef.current += 1;
    const attemptId = stateRef.current.activeAttemptId;
    dispatch({ type: "ABANDON_ATTEMPT" });
    if (attemptId) {
      void sessionPort.cancelLogin(attemptId).catch(() => undefined);
    }
  };

  const backToMain = () => {
    epochRef.current += 1;
    const current = stateRef.current;
    if (ACTIVE_ATTEMPT_PHASES.has(current.phase) && current.activeAttemptId) {
      void sessionPort.cancelLogin(current.activeAttemptId).catch(() => undefined);
    }
    dispatch({ type: "BACK_TO_MAIN" });
  };

  const openPage = (page: Exclude<LoginPageId, "main">) => {
    dispatch({ type: "OPEN_PAGE", page });
  };

  const submitCode = async (code: string) => {
    const current = stateRef.current;
    if (current.phase !== "waiting_code" || !current.activeAttemptId) return;
    const attemptId = current.activeAttemptId;
    try {
      await sessionPort.submitLoginCode(attemptId, code);
    } catch (err) {
      if (mountedRef.current) {
        dispatch({ type: "CODE_SUBMIT_FAILED", attemptId, error: parseAuthPortError(err) });
      }
    }
  };

  useEffect(() => {
    if (state.page !== "qr") {
      qrAutoStartedRef.current = false;
      return;
    }
    if (!qrAutoStartedRef.current && !ACTIVE_ATTEMPT_PHASES.has(state.phase)) {
      qrAutoStartedRef.current = true;
      void startAttempt({ kind: "qrCode" });
    }
  }, [state.page, state.phase, startAttempt]);

  return (
    <div className="mp-login-screen" data-login-motion={motion.entrance}>
      <div className="mp-wallpaper" aria-hidden="true">
        <img className="mp-wallpaper-img" src={wallpaperImg} alt="" />
      </div>

      <header className="mp-login-topbar" ref={motion.topbarRef}>
        <div className="mp-login-brand-mini">
          <img src={brandMarkImg} alt="" width={32} height={32} style={{ borderRadius: 8 }} />
          <p className="mp-login-brand-mini-title">{zhCN.brandName}</p>
        </div>
      </header>

      <main ref={motion.cardRef} className={`mp-login-card mp-glass${signedOutReason === "explicit_logout" && !ackSignedOut && state.phase === "signed_out" && state.page === "main" ? " mp-signed-out-card" : ""}${state.page !== "main" ? " mp-login-card--sub" : ""}`} aria-live="polite">
        <div ref={motion.contentRef} className="mp-login-content">
        {signedOutReason === "explicit_logout" && !ackSignedOut && state.phase === "signed_out" && state.page === "main" ? (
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
        ) : state.page === "phone" ? (
          <PhoneLogin
            state={state}
            onSendCode={(phone) => void startAttempt({ kind: "phoneCode", phone })}
            onResendCode={(phone) => void startAttempt({ kind: "phoneCode", phone }, { restart: true })}
            onSubmitCode={submitCode}
            onPasswordSubmit={(username, password) =>
              void startAttempt({ kind: "password", username, password })
            }
            onAbandonAttempt={abandonAttempt}
            onBack={backToMain}
          />
        ) : state.page === "email" ? (
          <EmailLogin
            state={state}
            onPasswordSubmit={(username, password) =>
              void startAttempt({ kind: "password", username, password })
            }
            onBack={backToMain}
          />
        ) : state.page === "qr" ? (
          <QrLogin
            state={state}
            onRefresh={() => void startAttempt({ kind: "qrCode" }, { restart: true })}
            onBack={backToMain}
          />
        ) : (
          <MainLogin
            state={state}
            onStartProvider={(provider: OAuthProviderName) =>
              void startAttempt({ kind: "provider", provider })
            }
            onOpenPage={openPage}
            onCancel={cancelAttempt}
          />
        )}
        </div>
      </main>
    </div>
  );
}

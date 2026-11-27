import { useCallback, useEffect, useRef, useState } from "react";
import type { DrivePortError } from "../../features/files";
import type { AuthPortError, SessionPort, SessionSnapshot } from "../../features/login";

export interface SessionProjection {
  phase?: string;
  session: SessionSnapshot | null;
  restoreRetrying?: boolean;
  signedOutReason?: "explicit_logout" | null;
  logoutFailure?: { revision: number; error: AuthPortError } | null;
}

export interface SessionControl {
  attach(
    onProjection: (projection: SessionProjection) => void,
    onError: (error: AuthPortError) => void,
  ): () => void;
  resync?(expectedSessionId: string): Promise<void>;
  retryLogout(revision: number): Promise<void>;
}

interface UseSessionLifecycleOptions {
  sessionPort: SessionPort;
  sessionControl?: SessionControl;
  windowLabel?: string;
  enableSignedOutCard?: boolean;
  showLoginToast: (id: string) => void;
  onAuthenticatedSession: (sessionId: string) => void;
  onProjectionSessionChanged: (sessionId: string) => void;
  onBeforeLogout: () => void;
}

export function useSessionLifecycle({
  sessionPort,
  sessionControl,
  windowLabel,
  enableSignedOutCard = false,
  showLoginToast,
  onAuthenticatedSession,
  onProjectionSessionChanged,
  onBeforeLogout,
}: UseSessionLifecycleOptions) {
  const [session, setSession] = useState<SessionSnapshot | null>(null);
  const [phase, setPhase] = useState<string | undefined>(undefined);
  const [restoreRetrying, setRestoreRetrying] = useState(false);
  const [loginNotice, setLoginNotice] = useState<AuthPortError | null>(null);
  const [logoutFailure, setLogoutFailure] = useState<SessionProjection["logoutFailure"]>();
  const [restoreFailed, setRestoreFailed] = useState(false);
  const [retryingLogout, setRetryingLogout] = useState(false);
  const [signedOutReason, setSignedOutReason] = useState<"explicit_logout" | null>(null);

  const activeSessionIdRef = useRef<string | null>(null);
  activeSessionIdRef.current = session?.sessionId ?? null;
  const sessionId = session?.sessionId;
  const workspace = !sessionControl || windowLabel === "workspace";

  // §2.8 once guard: a repeated click must not start a second logout for the same session.
  const logoutInFlight = useRef(false);
  useEffect(() => {
    logoutInFlight.current = false;
  }, [sessionId]);

  const onAuthenticatedSessionRef = useRef(onAuthenticatedSession);
  onAuthenticatedSessionRef.current = onAuthenticatedSession;
  const onProjectionSessionChangedRef = useRef(onProjectionSessionChanged);
  onProjectionSessionChangedRef.current = onProjectionSessionChanged;
  const onBeforeLogoutRef = useRef(onBeforeLogout);
  onBeforeLogoutRef.current = onBeforeLogout;

  const handleAuthenticated = useCallback((nextSession: SessionSnapshot) => {
    if (sessionControl) return;
    setLoginNotice(null);
    setSignedOutReason(null);
    setSession(nextSession);
    onAuthenticatedSessionRef.current(nextSession.sessionId);
    showLoginToast(nextSession.sessionId);
  }, [sessionControl, showLoginToast]);

  useEffect(() => {
    let observedAttempt = false;
    return sessionControl?.attach((projection) => {
      const next = projection.session;
      if (next && activeSessionIdRef.current !== next.sessionId) {
        onProjectionSessionChangedRef.current(next.sessionId);
      }
      if (next && observedAttempt && workspace) showLoginToast(next.sessionId);
      observedAttempt = ["launching", "waiting_browser", "verifying"].includes(projection.phase ?? "");
      activeSessionIdRef.current = next?.sessionId ?? null;
      setSession(next);
      setPhase(projection.phase);
      setRestoreRetrying(Boolean(projection.restoreRetrying));
      setSignedOutReason(next ? null : (projection.signedOutReason ?? null));
      setLogoutFailure(projection.logoutFailure);
      setRestoreFailed(false);
    }, () => setRestoreFailed(true));
  }, [sessionControl, showLoginToast, workspace]);

  const handleLogout = useCallback(() => {
    const prevId = activeSessionIdRef.current;
    if (!prevId || logoutInFlight.current) return;
    logoutInFlight.current = true;
    onBeforeLogoutRef.current();
    if (sessionControl) {
      void sessionPort.logout(prevId).catch(() => undefined);
      return;
    }
    setSession(null);
    setLoginNotice(null);
    if (enableSignedOutCard) {
      setSignedOutReason("explicit_logout");
    }
    void sessionPort.logout(prevId).catch(() => undefined);
  }, [sessionPort, sessionControl, enableSignedOutCard]);

  const handleSessionChanged = useCallback((error: DrivePortError, expectedSessionId: string) => {
    if (activeSessionIdRef.current !== expectedSessionId) return;
    if (sessionControl) {
      setRestoreFailed(false);
      void sessionControl.resync?.(expectedSessionId).catch(() => {
        if (activeSessionIdRef.current === expectedSessionId) setRestoreFailed(true);
      });
      return;
    }
    setSession(null);
    setLoginNotice({
      code: error.code,
      messageKey: error.messageKey,
      retry: error.retry,
      operationId: error.operationId,
    });
  }, [sessionControl]);

  const retryLogout = useCallback((revision: number) => {
    if (!sessionControl) return;
    setRetryingLogout(true);
    void sessionControl.retryLogout(revision)
      .catch(() => undefined).finally(() => setRetryingLogout(false));
  }, [sessionControl]);

  return {
    session,
    sessionId,
    phase,
    isRestoring: phase === "restoring",
    restoreRetrying,
    workspace,
    activeSessionIdRef,
    loginNotice,
    logoutFailure,
    restoreFailed,
    retryingLogout,
    logoutInFlight,
    signedOutReason,
    clearSignedOutReason: useCallback(() => setSignedOutReason(null), []),
    handleAuthenticated,
    handleLogout,
    handleSessionChanged,
    retryLogout,
  };
}

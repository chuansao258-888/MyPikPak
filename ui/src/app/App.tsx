import { useCallback, useEffect, useRef, useState } from "react";
import { AppShell, Button, Icon, InlineNotice } from "../components";
import {
  LoginPage,
  type AuthPortError,
  type SessionPort,
  type SessionSnapshot,
} from "../features/login";
import { FilesPage, type DrivePort, type DrivePortError } from "../features/files";
import { zhCN } from "../locales/zh-CN";
import brandMarkImg from "../assets/mypikpak-mark.png";
import wallpaperImg from "../assets/wallpaper";

export interface AppProps {
  sessionPort: SessionPort;
  drivePort: DrivePort;
  now?: () => Date;
  windowLabel?: string;
  canListDrive?: boolean;
  sessionControl?: {
    attach(
      onProjection: (projection: SessionProjection) => void,
      onError: (error: AuthPortError) => void,
    ): () => void;
    resync?(expectedSessionId: string): Promise<void>;
    retryLogout(revision: number): Promise<void>;
  };
}

interface SessionProjection {
  phase?: string;
  session: SessionSnapshot | null;
  logoutFailure?: { revision: number; error: AuthPortError } | null;
}

export function App({ sessionPort, drivePort, now, sessionControl, windowLabel, canListDrive = true }: AppProps) {
  const [session, setSession] = useState<SessionSnapshot | null>(null);
  const [loginNotice, setLoginNotice] = useState<AuthPortError | null>(null);
  const [transitionKey, setTransitionKey] = useState<string>("root");
  const [rootResetSignal, setRootResetSignal] = useState<number>(0);
  const [logoutFailure, setLogoutFailure] = useState<SessionProjection["logoutFailure"]>();
  const [restoreFailed, setRestoreFailed] = useState(false);
  const [retryingLogout, setRetryingLogout] = useState(false);
  const [toastSession, setToastSession] = useState<string | null>(null);
  const [compactToolbar, setCompactToolbar] = useState<HTMLDivElement | null>(null);
  const toasted = useRef<string | null>(null);
  const workspace = !sessionControl || windowLabel === "workspace";

  const showLoginToast = useCallback((id: string) => {
    if (toasted.current === id) return;
    toasted.current = id;
    setToastSession(id);
  }, []);

  useEffect(() => {
    if (!toastSession) return;
    const timer = setTimeout(() => setToastSession(null), 2500);
    return () => clearTimeout(timer);
  }, [toastSession]);

  const activeSessionIdRef = useRef<string | null>(null);
  activeSessionIdRef.current = session?.sessionId ?? null;

  const handleAuthenticated = useCallback((nextSession: SessionSnapshot) => {
    if (sessionControl) return;
    setLoginNotice(null);
    setSession(nextSession);
    setTransitionKey(`${nextSession.sessionId}:__root__`);
    showLoginToast(nextSession.sessionId);
  }, [sessionControl, showLoginToast]);

  useEffect(() => {
    let observedAttempt = false;
    return sessionControl?.attach((projection) => {
      const next = projection.session;
      if (next && activeSessionIdRef.current !== next.sessionId) {
        setTransitionKey(`${next.sessionId}:__root__`);
      }
      if (next && observedAttempt && workspace) showLoginToast(next.sessionId);
      observedAttempt = ["launching", "waiting_browser", "verifying"].includes(projection.phase ?? "");
      activeSessionIdRef.current = next?.sessionId ?? null;
      setSession(next);
      setLogoutFailure(projection.logoutFailure);
      setRestoreFailed(false);
    }, () => setRestoreFailed(true));
  }, [sessionControl, showLoginToast, workspace]);

  const handleLogout = useCallback(() => {
    const prevId = activeSessionIdRef.current;
    if (sessionControl) {
      if (prevId) void sessionPort.logout(prevId).catch(() => undefined);
      return;
    }
    setSession(null);
    setLoginNotice(null);
    if (prevId) {
      void sessionPort.logout(prevId).catch(() => undefined);
    }
  }, [sessionPort, sessionControl]);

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

  if (workspace && windowLabel === "workspace" && !session) return null;

  if (!session || !workspace) {
    return (
      <>
        <LoginPage
          key={`login:${loginNotice?.code ?? "clean"}`}
          sessionPort={sessionPort}
          initialNotice={loginNotice}
          onAuthenticated={handleAuthenticated}
        />
        {sessionControl && (logoutFailure || restoreFailed) ? (
          <div style={{ position: "fixed", bottom: 24, right: 24, zIndex: 2 }}>
            <InlineNotice
              tone="error"
              message={logoutFailure ? "退出未完成，请重试" : "无法恢复上次会话，请重新登录。"}
              action={logoutFailure ? (
                <Button variant="secondary" disabled={retryingLogout} onClick={() => {
                  setRetryingLogout(true);
                  void sessionControl.retryLogout(logoutFailure.revision)
                    .catch(() => undefined).finally(() => setRetryingLogout(false));
                }}>重试退出</Button>
              ) : undefined}
            />
          </div>
        ) : null}
      </>
    );
  }

  return (
    <AppShell
      wallpaperSrc={wallpaperImg}
      brandName={zhCN.brandName}
      brandLogoSrc={brandMarkImg}
      navAriaLabel={zhCN.shell.navAriaLabel}
      toolbarAriaLabel={zhCN.shell.toolbarAriaLabel}
      navItems={[
        {
          id: "all-files",
          label: zhCN.shell.navAllFiles,
          icon: "grid",
          active: true,
          onSelect: () => setRootResetSignal((n) => n + 1),
        },
      ]}
      toolbarLeading={
        <span className="mp-toolbar-account" title={session.accountLabel}>{session.accountLabel}</span>
      }
      toolbarTrailing={<>
        <div className="mp-compact-sort-host" ref={setCompactToolbar} />
        <Button variant="secondary" className="mp-toolbar-action" onClick={handleLogout}>
          <Icon name="logout" size={20} />
          <span>{zhCN.shell.logout}</span>
        </Button>
      </>}
      transitionKey={transitionKey}
    >
      {toastSession === session.sessionId ? <div className="mp-login-toast mp-glass" role="status"><Icon name="check" size={18} />{zhCN.files.loginSuccess}</div> : null}
      {restoreFailed ? <InlineNotice tone="error" message={zhCN.files.restoreFailed} /> : null}
      <FilesPage
        key={session.sessionId}
        sessionId={session.sessionId}
        drivePort={drivePort}
        canList={canListDrive}
        compactToolbar={compactToolbar}
        now={now}
        rootResetSignal={rootResetSignal}
        onSessionChanged={handleSessionChanged}
        onDirectoryKeyChange={setTransitionKey}
      />
    </AppShell>
  );
}

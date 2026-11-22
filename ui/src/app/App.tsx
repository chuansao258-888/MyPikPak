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
  sessionControl?: {
    attach(
      onProjection: (projection: SessionProjection) => void,
      onError: (error: AuthPortError) => void,
    ): () => void;
    retryLogout(revision: number): Promise<void>;
  };
}

interface SessionProjection {
  session: SessionSnapshot | null;
  logoutFailure?: { revision: number; error: AuthPortError } | null;
}

export function App({ sessionPort, drivePort, now, sessionControl }: AppProps) {
  const [session, setSession] = useState<SessionSnapshot | null>(null);
  const [loginNotice, setLoginNotice] = useState<AuthPortError | null>(null);
  const [transitionKey, setTransitionKey] = useState<string>("root");
  const [rootResetSignal, setRootResetSignal] = useState<number>(0);
  const [logoutFailure, setLogoutFailure] = useState<SessionProjection["logoutFailure"]>();
  const [restoreFailed, setRestoreFailed] = useState(false);
  const [retryingLogout, setRetryingLogout] = useState(false);

  const activeSessionIdRef = useRef<string | null>(null);
  activeSessionIdRef.current = session?.sessionId ?? null;

  const handleAuthenticated = useCallback((nextSession: SessionSnapshot) => {
    if (sessionControl) return;
    setLoginNotice(null);
    setSession(nextSession);
    setTransitionKey(`${nextSession.sessionId}:__root__`);
  }, [sessionControl]);

  useEffect(() => sessionControl?.attach((projection) => {
    const next = projection.session;
    if (next && activeSessionIdRef.current !== next.sessionId) {
      setTransitionKey(`${next.sessionId}:__root__`);
    }
    setSession(next);
    setLogoutFailure(projection.logoutFailure);
    setRestoreFailed(false);
  }, () => setRestoreFailed(true)), [sessionControl]);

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

  const handleSessionChanged = useCallback((error: DrivePortError) => {
    setSession(null);
    setLoginNotice({
      code: error.code,
      messageKey: error.messageKey,
      retry: error.retry,
      operationId: error.operationId,
    });
  }, []);

  if (!session) {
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
      toolbarTrailing={
        <Button variant="secondary" className="mp-toolbar-action" onClick={handleLogout}>
          <Icon name="logout" size={20} />
          <span>{zhCN.shell.logout}</span>
        </Button>
      }
      transitionKey={transitionKey}
    >
      <FilesPage
        key={session.sessionId}
        sessionId={session.sessionId}
        drivePort={drivePort}
        now={now}
        rootResetSignal={rootResetSignal}
        onSessionChanged={handleSessionChanged}
        onDirectoryKeyChange={setTransitionKey}
      />
    </AppShell>
  );
}

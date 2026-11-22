import { useCallback, useRef, useState } from "react";
import { AppShell, Button, Icon } from "../components";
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
}

export function App({ sessionPort, drivePort, now }: AppProps) {
  const [session, setSession] = useState<SessionSnapshot | null>(null);
  const [loginNotice, setLoginNotice] = useState<AuthPortError | null>(null);
  const [transitionKey, setTransitionKey] = useState<string>("root");
  const [rootResetSignal, setRootResetSignal] = useState<number>(0);

  const activeSessionIdRef = useRef<string | null>(null);
  activeSessionIdRef.current = session?.sessionId ?? null;

  const handleAuthenticated = useCallback((nextSession: SessionSnapshot) => {
    setLoginNotice(null);
    setSession(nextSession);
    setTransitionKey(`${nextSession.sessionId}:__root__`);
  }, []);

  const handleLogout = useCallback(() => {
    const prevId = activeSessionIdRef.current;
    setSession(null);
    setLoginNotice(null);
    if (prevId) {
      void sessionPort.logout(prevId).catch(() => undefined);
    }
  }, [sessionPort]);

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
      <LoginPage
        key={`login:${loginNotice?.code ?? "clean"}`}
        sessionPort={sessionPort}
        initialNotice={loginNotice}
        onAuthenticated={handleAuthenticated}
      />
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

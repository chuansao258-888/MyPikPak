import { useCallback, useEffect, useRef, useState } from "react";
import { AppShell, Button, Icon, InlineNotice } from "../components";
import {
  LoginPage,
  type AuthPortError,
  type SessionPort,
  type SessionSnapshot,
} from "../features/login";
import { FilesPage, type DriveEntry, type DrivePort, type DrivePortError } from "../features/files";
import {
  DownloadConfirmDialog,
  TransfersPage,
  type EnqueueResult,
  type TransferPort,
} from "../features/transfers";
import { TrashPage, type TrashPort } from "../features/trash";
import { ShareCreateDialog, SharesPage, type SharePort } from "../features/shares";
import { zhCN } from "../locales/zh-CN";
import brandMarkImg from "../assets/mypikpak-mark.png";
import wallpaperImg from "../assets/wallpaper";

export interface AppProps {
  sessionPort: SessionPort;
  drivePort: DrivePort;
  transferPort?: TransferPort;
  canDownload?: boolean;
  trashPort?: TrashPort;
  sharePort?: SharePort;
  now?: () => Date;
  windowLabel?: string;
  canListDrive?: boolean;
  canListTrash?: boolean;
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

export function App({
  sessionPort,
  drivePort,
  transferPort,
  canDownload = false,
  trashPort,
  sharePort,
  now,
  sessionControl,
  windowLabel,
  canListDrive = true,
  canListTrash = false,
}: AppProps) {
  const [session, setSession] = useState<SessionSnapshot | null>(null);
  const [activePage, setActivePage] = useState<"files" | "transfers" | "trash" | "shares">("files");
  const [shareRequest, setShareRequest] = useState<{ sessionId: string; entries: DriveEntry[] } | null>(null);
  const [downloadRequest, setDownloadRequest] = useState<{ entries: DriveEntry[] } | null>(null);
  const [transferNotice, setTransferNotice] = useState<string | null>(null);
  const [loginNotice, setLoginNotice] = useState<AuthPortError | null>(null);
  const [transitionKey, setTransitionKey] = useState<string>("root");
  const [rootResetSignal, setRootResetSignal] = useState<number>(0);
  const [logoutFailure, setLogoutFailure] = useState<SessionProjection["logoutFailure"]>();
  const [restoreFailed, setRestoreFailed] = useState(false);
  const [retryingLogout, setRetryingLogout] = useState(false);
  const [toastSession, setToastSession] = useState<string | null>(null);
  const [compactToolbar, setCompactToolbar] = useState<HTMLDivElement | null>(null);
  const [toolbarActionsHost, setToolbarActionsHost] = useState<HTMLDivElement | null>(null);
  const [trashRevision, setTrashRevision] = useState<number>(0);
  const [contentRevision, setContentRevision] = useState<number>(0);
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
    setActivePage("files");
    setTransferNotice(null);
    setTransitionKey(`${nextSession.sessionId}:__root__`);
    showLoginToast(nextSession.sessionId);
  }, [sessionControl, showLoginToast]);

  useEffect(() => {
    let observedAttempt = false;
    return sessionControl?.attach((projection) => {
      const next = projection.session;
      if (next && activeSessionIdRef.current !== next.sessionId) {
        setTransitionKey(`${next.sessionId}:__root__`);
        setActivePage("files");
        setTransferNotice(null);
        setDownloadRequest(null);
        setShareRequest(null);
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

  const handleDownload = useCallback((entries: DriveEntry[]) => {
    if (!transferPort || !canDownload || entries.length === 0) return;
    setDownloadRequest({ entries });
  }, [transferPort, canDownload]);

  const handleEnqueued = useCallback((result: EnqueueResult) => {
    setDownloadRequest(null);
    setTransferNotice(result.partialFailures.length > 0
      ? zhCN.transfers.partialFailed(result.partialFailures.map((failure) => failure.name).join("、"))
      : null);
    setActivePage("transfers");
  }, []);

  const handleFilesNav = useCallback(() => {
    if (activePage === "files") {
      setRootResetSignal((n) => n + 1);
      return;
    }
    setActivePage("files");
  }, [activePage]);

  const handleTrashNav = useCallback(() => {
    setActivePage("trash");
    setTrashRevision((n) => n + 1);
  }, []);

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

  const showTrashNav = canListTrash && Boolean(trashPort);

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
          active: activePage === "files",
          onSelect: handleFilesNav,
        },
        ...(transferPort ? [{
          id: "transfers",
          label: zhCN.shell.navTransfers,
          subtitle: zhCN.shell.navTransfersSubtitle,
          icon: "download" as const,
          active: activePage === "transfers",
          onSelect: () => setActivePage("transfers"),
        }] : []),
        ...(showTrashNav
          ? [{
              id: "trash",
              label: zhCN.shell.navTrash,
              icon: "trash" as const,
              active: activePage === "trash",
              onSelect: handleTrashNav,
            }]
          : []),
        ...(sharePort?.list ? [{
          id: "shares",
          label: zhCN.shell.navShares,
          icon: "share" as const,
          active: activePage === "shares",
          onSelect: () => setActivePage("shares"),
        }] : []),
      ]}
      toolbarLeading={
        <span className="mp-toolbar-account" title={session.accountLabel}>{session.accountLabel}</span>
      }
      toolbarTrailing={<>
        <div className="mp-toolbar-trailing-group">
          <div ref={setToolbarActionsHost} />
          <div className="mp-compact-sort-host" ref={setCompactToolbar} />
        </div>
        <Button variant="secondary" className="mp-toolbar-action" onClick={handleLogout}>
          <Icon name="logout" size={20} />
          <span>{zhCN.shell.logout}</span>
        </Button>
      </>}
      transitionKey={activePage === "transfers" || activePage === "shares" ? `${session.sessionId}:${activePage}` : transitionKey}
    >
      {toastSession === session.sessionId ? <div className="mp-login-toast mp-glass" role="status"><Icon name="check" size={18} />{zhCN.files.loginSuccess}</div> : null}
      {restoreFailed ? <InlineNotice tone="error" message={zhCN.files.restoreFailed} /> : null}
      {activePage === "transfers" && transferPort ? (
        <>
          {transferNotice ? <InlineNotice tone="warning" message={transferNotice} /> : null}
          <TransfersPage
            key={session.sessionId}
            sessionId={session.sessionId}
            transferPort={transferPort}
            canDownload={canDownload}
            now={now}
            onSessionChanged={handleSessionChanged}
            onBackToFiles={() => {
              setTransferNotice(null);
              setActivePage("files");
            }}
          />
        </>
      ) : (
        <div style={{ display: activePage === "files" ? undefined : "none" }}>
          <FilesPage
            key={session.sessionId}
            sessionId={session.sessionId}
            drivePort={drivePort}
            canList={canListDrive}
            compactToolbar={activePage === "files" ? compactToolbar : null}
            now={now}
            rootResetSignal={rootResetSignal}
            onSessionChanged={handleSessionChanged}
            onDirectoryKeyChange={setTransitionKey}
            onDownload={transferPort && canDownload ? handleDownload : undefined}
            onShare={sharePort?.create ? (entries) => setShareRequest({ sessionId: session.sessionId, entries }) : undefined}
            toolbarActionsHost={activePage === "files" ? toolbarActionsHost : null}
            contentRevision={contentRevision}
            moveToTrash={trashPort?.moveToTrash}
            reconcileTrashMutation={trashPort?.reconcileMutation}
          />
          {activePage === "files" && downloadRequest && transferPort ? (
            <DownloadConfirmDialog
              entries={downloadRequest.entries}
              sessionId={session.sessionId}
              transferPort={transferPort}
              onClose={() => setDownloadRequest(null)}
              onEnqueued={handleEnqueued}
              onSessionChanged={handleSessionChanged}
            />
          ) : null}
        </div>
      )}
      {activePage === "trash" && trashPort && canListTrash ? (
        <TrashPage
          key={`${session.sessionId}:${trashRevision}`}
          sessionId={session.sessionId}
          trashPort={trashPort}
          canList={canListTrash}
          listFolders={drivePort.listFolders}
          now={now}
          onSessionChanged={handleSessionChanged}
          onContentRevision={() => setContentRevision((n) => n + 1)}
        />
      ) : null}
      {activePage === "shares" && sharePort?.list ? (
        <SharesPage key={session.sessionId} sessionId={session.sessionId}
          port={sharePort} now={now} contentRevision={contentRevision} onSessionChanged={handleSessionChanged} />
      ) : null}
      {activePage === "files" && sharePort?.create && shareRequest?.sessionId === session.sessionId ? (
        <ShareCreateDialog key={session.sessionId} entries={shareRequest.entries} sessionId={session.sessionId}
          port={sharePort} now={now} onClose={() => setShareRequest(null)}
          onChanged={() => setContentRevision((n) => n + 1)} onSessionChanged={handleSessionChanged} />
      ) : null}
    </AppShell>
  );
}

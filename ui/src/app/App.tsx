import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AppShell, Button, FolderPickerDialog, Icon, InlineNotice } from "../components";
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
  type TransferTask,
  createQueueHub,
  parseTransferPortError,
} from "../features/transfers";
import {
  UploadAdmissionNotice, UploadConfirmDialog, UploadMenu, mergeUploadCandidates,
  type UploadAdmission, type UploadCandidate, type UploadError, type UploadMode, type UploadPort, type UploadTarget,
} from "../features/uploads";
import { TrashPage, type TrashPort } from "../features/trash";
import { ShareCreateDialog, SharesPage, type SharePort } from "../features/shares";
import { resolveMessage, zhCN } from "../locales/zh-CN";
import { newRequestId } from "../domain/id";
import brandMarkImg from "../assets/mypikpak-mark.png";
import wallpaperImg from "../assets/wallpaper";

export interface AppProps {
  sessionPort: SessionPort;
  drivePort: DrivePort;
  transferPort?: TransferPort;
  canDownload?: boolean;
  uploadPort?: UploadPort;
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

const uploadLabels = zhCN.uploads;
const rootTarget = { id: null, name: uploadLabels.root };
const uploadPickerLabels = {
  title: uploadLabels.chooseTarget,
  rootLabel: uploadLabels.root,
  backLabel: zhCN.files.pickerBackLabel,
  currentLocationLabel: zhCN.files.pickerCurrentLocationLabel,
  loadingLabel: zhCN.files.pickerLoadingLabel,
  emptyLabel: zhCN.files.pickerEmptyLabel,
  retryLabel: zhCN.files.pickerRetryLabel,
  reloadLabel: zhCN.files.pickerReloadLabel,
  confirmLabel: uploadLabels.useTarget,
  cancelLabel: uploadLabels.cancel,
};

interface UploadDraft {
  sessionId: string;
  candidates: UploadCandidate[];
  target: UploadTarget;
  requestId?: string;
}

export function App({
  sessionPort,
  drivePort,
  transferPort,
  canDownload = false,
  uploadPort,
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
  const [queueKind, setQueueKind] = useState<"upload" | "download">("download");
  const [uploadDraft, setUploadDraft] = useState<UploadDraft | null>(null);
  const [uploadAdmission, setUploadAdmission] = useState<UploadAdmission | null>(null);
  const [uploadError, setUploadError] = useState<UploadError | null>(null);
  const [choosingUploadTarget, setChoosingUploadTarget] = useState(false);
  const [uploadBusy, setUploadBusy] = useState(false);
  const uploadPending = useRef<symbol | null>(null);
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
  const sessionId = session?.sessionId;
  const canUpload = Boolean(uploadPort && transferPort);
  const queue = useMemo(() => transferPort && sessionId && canUpload
    ? createQueueHub(transferPort, sessionId) : transferPort, [transferPort, sessionId, canUpload]);
  const draft = uploadDraft?.sessionId === sessionId ? uploadDraft : null;

  useEffect(() => {
    uploadPending.current = null;
    setUploadBusy(false);
    setUploadError(null);
    setUploadDraft(null);
    setUploadAdmission(null);
    setChoosingUploadTarget(false);
    setQueueKind("download");
  }, [sessionId]);

  useEffect(() => {
    if (!queue || !sessionId || !canUpload) return;
    const completed = new Set<string>();
    let initialized = false;
    return queue.subscribe({
      expectedSessionId: sessionId,
      onEvent: (event) => {
        if (activeSessionIdRef.current !== event.sessionId) return;
        const tasks = event.kind === "snapshot" ? event.tasks
          : event.kind === "delta" && event.update.type === "task" ? [event.update.task] : [];
        let changed = false;
        for (const task of tasks) {
          if (task.queueKind !== "upload" || task.state !== "completed" || completed.has(task.transferId)) continue;
          completed.add(task.transferId);
          changed = true;
        }
        if (initialized && changed) setContentRevision((n) => n + 1);
        initialized = true;
      },
    });
  }, [queue, sessionId, canUpload]);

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
    setQueueKind("download");
  }, []);

  const reportUploadError = (raw: unknown, expected: string) => {
    if (activeSessionIdRef.current !== expected) return;
    const error = parseTransferPortError(raw);
    if (error.code === "session_changed") handleSessionChanged(error, expected);
    else setUploadError(error);
  };

  const startUploadAction = () => {
    if (uploadPending.current) return null;
    const token = Symbol();
    uploadPending.current = token;
    setUploadBusy(true);
    setUploadError(null);
    return token;
  };

  const finishUploadAction = (token: symbol) => {
    if (uploadPending.current !== token) return;
    uploadPending.current = null;
    setUploadBusy(false);
  };

  async function pickUpload(mode: UploadMode, reselect?: TransferTask) {
    if (!sessionId || !uploadPort) return;
    const token = startUploadAction();
    if (!token) return;
    try {
      const picked = await uploadPort.pickUploadSources({ mode, expectedSessionId: sessionId });
      if (activeSessionIdRef.current !== sessionId || picked.cancelled || picked.candidates.length === 0) return;
      const currentDir = transitionKey.slice(sessionId.length + 1);
      const folderId = reselect ? reselect.targetFolderId ?? null
        : activePage === "files" && transitionKey.startsWith(`${sessionId}:`) && currentDir !== "__root__"
          ? currentDir : null;
      let target = draft?.target ?? rootTarget;
      if (!draft && folderId && drivePort.getEntry) {
        const folder = await drivePort.getEntry({ expectedSessionId: sessionId, entryId: folderId });
        target = { id: folderId, name: folder.name };
      }
      if (activeSessionIdRef.current !== sessionId) return;
      setUploadDraft({ sessionId, target, candidates: mergeUploadCandidates(draft?.candidates ?? [], picked.candidates) });
      setUploadAdmission(null);
    } catch (error) {
      reportUploadError(error, sessionId);
    } finally {
      finishUploadAction(token);
    }
  }

  async function confirmUpload() {
    if (!draft || !uploadPort || draft.candidates.every((item) => item.fileCount === 0)) return;
    const token = startUploadAction();
    if (!token) return;
    const requestId = draft.requestId ?? newRequestId();
    setUploadDraft({ ...draft, requestId });
    try {
      const result = await uploadPort.enqueueUpload({
        expectedSessionId: draft.sessionId,
        requestId,
        targetFolderId: draft.target.id,
        sourceGrantIds: draft.candidates.map((item) => item.sourceGrantId),
      });
      if (activeSessionIdRef.current !== draft.sessionId) return;
      setUploadAdmission(result);
      if (result.acceptedCount > 0) {
        setUploadDraft(null);
        setTransferNotice(null);
        setActivePage("transfers");
        setQueueKind("upload");
      }
    } catch (error) {
      reportUploadError(error, draft.sessionId);
    } finally {
      finishUploadAction(token);
    }
  }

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
        {canUpload ? <UploadMenu disabled={uploadBusy} onPick={(mode) => void pickUpload(mode)} /> : null}
        <Button variant="secondary" className="mp-toolbar-action" onClick={handleLogout}>
          <Icon name="logout" size={20} />
          <span>{zhCN.shell.logout}</span>
        </Button>
      </>}
      transitionKey={activePage === "transfers" || activePage === "shares" ? `${session.sessionId}:${activePage}` : transitionKey}
    >
      {toastSession === session.sessionId ? <div className="mp-login-toast mp-glass" role="status"><Icon name="check" size={18} />{zhCN.files.loginSuccess}</div> : null}
      {restoreFailed ? <InlineNotice tone="error" message={zhCN.files.restoreFailed} /> : null}
      {uploadError && !draft ? <InlineNotice tone="error" message={resolveMessage(uploadError.messageKey)} /> : null}
      {activePage === "transfers" && queue ? (
        <>
          {transferNotice ? <InlineNotice tone="warning" message={transferNotice} /> : null}
          {queueKind === "upload" && uploadAdmission ? (
            <UploadAdmissionNotice result={uploadAdmission} onClose={() => setUploadAdmission(null)} />
          ) : null}
          <TransfersPage
            key={`${session.sessionId}:${queueKind}`}
            sessionId={session.sessionId}
            transferPort={queue}
            canDownload={canDownload}
            canUpload={canUpload}
            queueKind={queueKind}
            onQueueChange={setQueueKind}
            onReselectUpload={canUpload ? (task) => void pickUpload("files", task) : undefined}
            onReconcileUpload={uploadPort?.reconcileUpload
              ? (id) => uploadPort.reconcileUpload!({ uploadId: id, expectedSessionId: session.sessionId })
              : undefined}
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
            onUpload={canUpload ? (mode) => void pickUpload(mode) : undefined}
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
      {draft ? (
        <UploadConfirmDialog candidates={draft.candidates} target={draft.target}
          busy={uploadBusy} hidden={choosingUploadTarget} error={uploadError} admission={uploadAdmission}
          chooseTarget={drivePort.listFolders ? () => setChoosingUploadTarget(true) : undefined}
          onPick={(mode) => void pickUpload(mode)}
          onRemove={(id) => {
            setUploadDraft({ ...draft, requestId: undefined, candidates: draft.candidates.filter((item) => item.sourceGrantId !== id) });
            setUploadAdmission(null);
          }}
          onClose={() => { setUploadDraft(null); setUploadError(null); setUploadAdmission(null); }}
          onConfirm={() => void confirmUpload()} />
      ) : null}
      {draft && drivePort.listFolders && choosingUploadTarget ? (
        <FolderPickerDialog open mode="copy" sourceIds={[]} sessionId={session.sessionId}
          labels={uploadPickerLabels} listFolders={drivePort.listFolders}
          onClose={() => setChoosingUploadTarget(false)}
          onConfirm={(target) => {
            setUploadDraft({ ...draft, target, requestId: undefined });
            setUploadAdmission(null);
            setChoosingUploadTarget(false);
          }} />
      ) : null}
    </AppShell>
  );
}

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AppShell, BatchResultNotice, Button, Dialog, FolderPickerDialog, Icon, InlineNotice, Toast, type BreadcrumbItem, type IconName } from "../components";
import {
  LoginPage,
  type AuthPortError,
  type SessionPort,
  type SessionSnapshot,
} from "../features/login";
import { FilesPage, type BatchItemResult, type DriveEntry, type DrivePort, type DrivePortError, type TrashUndoResult } from "../features/files";
import type { TarTaskSnapshot } from "../domain/cloud";
import {
  DownloadConfirmDialog,
  TransfersPage,
  type EnqueueResult,
  type TransferFilter,
  type TransferPort,
  type TransferTask,
  parseTransferPortError,
} from "../features/transfers";
import { createQueueHub } from "../ipc/queueHub";
import {
  UploadAdmissionNotice, UploadConfirmDialog, UploadMenu, mergeUploadCandidates,
  type UploadAdmission, type UploadCandidate, type UploadError, type UploadMode, type UploadPort, type UploadTarget,
} from "../features/uploads";
import { TrashPage, type TrashPort } from "../features/trash";
import { ShareCreateDialog, SharesPage, type SharePort } from "../features/shares";
import {
  CloudCreateDialog,
  CloudTasksPage,
  useCloudSnapshot,
  type CloudPort,
  type CloudTarget,
} from "../features/cloud-downloads";
import {
  ArchivePreviewPage,
  isZipFileName,
  type ArchivePort,
} from "../features/archive";
import {
  FloatingBubble,
  type QueueSectionSummary,
  type QueueSummary,
} from "../features/floating-bubble";
import { ExternalSharePage } from "../features/shares";
import { SearchShell, type SearchPort } from "../features/search";
import { createSidebarNavItems, type AppRoute } from "./routes";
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
  cloudPort?: CloudPort;
  canCreateCloud?: boolean;
  canListCloud?: boolean;
  canReconcileCloud?: boolean;
  canRemoveCloud?: boolean;
  archivePort?: ArchivePort;
  canArchive?: boolean;
  canExtractArchive?: boolean;
  searchPort?: SearchPort;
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
const cloudLabels = zhCN.cloud;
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
  cloudPort,
  canCreateCloud = false,
  canListCloud = false,
  canReconcileCloud = false,
  canRemoveCloud = false,
  archivePort,
  canExtractArchive = false,
  searchPort,
  now,
  sessionControl,
  windowLabel,
  canListDrive = true,
  canListTrash = false,
}: AppProps) {
  const [session, setSession] = useState<SessionSnapshot | null>(null);
  const [activePage, setActivePage] = useState<AppRoute>("files");
  const [shareRequest, setShareRequest] = useState<{ sessionId: string; entries: DriveEntry[]; origin: HTMLElement | null } | null>(null);
  const [downloadRequest, setDownloadRequest] = useState<{ entries: DriveEntry[] } | null>(null);
  const [transferNotice, setTransferNotice] = useState<string | null>(null);
  const [loginNotice, setLoginNotice] = useState<AuthPortError | null>(null);
  const [transitionKey, setTransitionKey] = useState<string>("root");
  const [rootResetSignal, setRootResetSignal] = useState<number>(0);
  const [logoutFailure, setLogoutFailure] = useState<SessionProjection["logoutFailure"]>();
  const [restoreFailed, setRestoreFailed] = useState(false);
  const [retryingLogout, setRetryingLogout] = useState(false);
  const [toastSession, setToastSession] = useState<string | null>(null);
  const [appAnnouncement, setAppAnnouncement] = useState<{ key: number; text: string } | null>(null);
  const [appToast, setAppToast] = useState<{ key: number; message: string; icon: IconName; action?: { label: string; onClick: () => void }; onDone?: () => void } | null>(null);
  const appToastSeq = useRef(0);
  const appAnnounceSeq = useRef(0);
  const announceApp = useCallback((text: string) => {
    setAppAnnouncement({ key: ++appAnnounceSeq.current, text });
  }, []);
  const [trashUndo, setTrashUndo] = useState<{
    sessionId: string; ids: string[]; toast: boolean; key: number;
  } | null>(null);
  const trashUndoRef = useRef(trashUndo);
  trashUndoRef.current = trashUndo;
  const trashUndoSeq = useRef(0);
  const [trashRestoreNotice, setTrashRestoreNotice] = useState<
    | { kind: "missing" | "failed"; key: number }
    | { kind: "unknown"; key: number; results: BatchItemResult[]; receipt: string }
    | null
  >(null);
  const trashRestoreSeq = useRef(0);
  const [transferSnapshotReady, setTransferSnapshotReady] = useState(false);
  const [compactToolbar, setCompactToolbar] = useState<HTMLDivElement | null>(null);
  const [toolbarActionsHost, setToolbarActionsHost] = useState<HTMLDivElement | null>(null);
  const [trashRevision, setTrashRevision] = useState<number>(0);
  const [contentRevision, setContentRevision] = useState<number>(0);
  const [queueKind, setQueueKind] = useState<"upload" | "download">("download");
  const [transferFilter, setTransferFilter] = useState<TransferFilter | undefined>();
  const [transferEpoch, setTransferEpoch] = useState(0);
  const [transferTasks, setTransferTasks] = useState<TransferTask[]>([]);
  const [cloudCreateOpen, setCloudCreateOpen] = useState(false);
  const [cloudCreateOrigin, setCloudCreateOrigin] = useState<HTMLElement | null>(null);
  const [cloudTarget, setCloudTarget] = useState<CloudTarget>({ id: null, name: cloudLabels.root });
  const [cloudRefreshToken, setCloudRefreshToken] = useState(0);
  const [cloudInitialFilter, setCloudInitialFilter] = useState<"active" | "completed" | "failed">("active");
  const [cloudPageEpoch, setCloudPageEpoch] = useState(0);
  const [archiveRequest, setArchiveRequest] = useState<{ fileId: string; name: string } | null>(null);
  const [filesNavigate, setFilesNavigate] = useState<{ token: number; path: BreadcrumbItem[] } | null>(null);
  const filesNavToken = useRef(0);
  const [uploadDraft, setUploadDraft] = useState<UploadDraft | null>(null);
  const [uploadAdmission, setUploadAdmission] = useState<UploadAdmission | null>(null);
  const [uploadError, setUploadError] = useState<UploadError | null>(null);
  const [choosingUploadTarget, setChoosingUploadTarget] = useState(false);
  const [uploadTargetOrigin, setUploadTargetOrigin] = useState<HTMLElement | null>(null);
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
    // OQ-01: the login confirmation stays 4 s (the CSS life animation matches).
    const timer = setTimeout(() => setToastSession(null), 4000);
    return () => clearTimeout(timer);
  }, [toastSession]);

  const activeSessionIdRef = useRef<string | null>(null);
  activeSessionIdRef.current = session?.sessionId ?? null;
  const sessionId = session?.sessionId;
  const canUpload = Boolean(uploadPort && transferPort);
  const queue = useMemo(() => transferPort && sessionId
    ? createQueueHub(transferPort, sessionId) : transferPort, [transferPort, sessionId]);
  const draft = uploadDraft?.sessionId === sessionId ? uploadDraft : null;
  const cloudSnapshot = useCloudSnapshot(canListCloud ? cloudPort : undefined, sessionId ?? null);
  const [dismissedTarIds, setDismissedTarIds] = useState<Set<string>>(() => new Set());
  const [tarOverrides, setTarOverrides] = useState<Record<string, TarTaskSnapshot>>({});
  const completedTarIds = useRef<Set<string>>(new Set());


  useEffect(() => {
    uploadPending.current = null;
    setUploadBusy(false);
    setUploadError(null);
    setUploadDraft(null);
    setUploadAdmission(null);
    setChoosingUploadTarget(false);
    setUploadTargetOrigin(null);
    setQueueKind("download");
    setTransferFilter(undefined);
    setTransferEpoch(0);
    setCloudCreateOpen(false);
    setCloudTarget({ id: null, name: cloudLabels.root });
    setCloudInitialFilter("active");
    setCloudPageEpoch(0);
    setArchiveRequest(null);
    setFilesNavigate(null);
    setTrashUndo(null);
    setTrashRestoreNotice(null);
    setTransferSnapshotReady(false);
    setLogoutConfirm(null);
    logoutReadEpoch.current += 1;
    logoutBusy.current = false;
    setLogoutPending(false);
    setLogoutRereading(false);
  }, [sessionId]);

  useEffect(() => {
    if (!queue || !sessionId) {
      setTransferTasks([]);
      setTransferSnapshotReady(false);
      return;
    }
    let tasks = new Map<string, TransferTask>();
    const completed = new Set<string>();
    let initialized = false;
    return queue.subscribe({
      expectedSessionId: sessionId,
      onEvent: (event) => {
        if (activeSessionIdRef.current !== event.sessionId) return;
        if (event.kind === "snapshot") {
          tasks = new Map(event.tasks.map((task) => [task.transferId, task]));
          // §2.8: the hub's revision -1 placeholder is not an authoritative snapshot.
          setTransferSnapshotReady(event.revision >= 0);
        } else if (event.kind === "delta") {
          if (event.update.type === "task") {
            tasks.set(event.update.task.transferId, event.update.task);
          } else {
            tasks.delete(event.update.transferId);
          }
        } else {
          return;
        }
        const observed = event.kind === "delta" && event.update.type === "task"
          ? [event.update.task] : event.kind === "snapshot" ? event.tasks : [];
        let changed = false;
        for (const task of observed) {
          if (task.queueKind !== "upload" || task.state !== "completed" || completed.has(task.transferId)) continue;
          completed.add(task.transferId);
          changed = true;
        }
        if (initialized && changed) setContentRevision((n) => n + 1);
        initialized = true;
        setTransferTasks([...tasks.values()]);
      },
    });
  }, [queue, sessionId]);

  const queueSummary = useMemo<QueueSummary | null>(() => {
    if (!sessionId) return null;
    const sectionFor = (kind: "upload" | "download"): QueueSectionSummary => {
      const scoped = transferTasks.filter((task) => (task.queueKind ?? "download") === kind);
      const active = scoped.filter((task) =>
        task.state === "queued" || task.state === "running" || task.state === "pausing");
      return {
        activeCount: active.length,
        completedCount: scoped.filter((task) => task.state === "completed").length,
        failedCount: scoped.filter((task) => task.state === "failed").length,
        recent: active.slice(0, 3).map((task) => ({ taskId: task.transferId, name: task.name, state: task.state })),
      };
    };
    const snapshot = cloudSnapshot.snapshot;
    const cloud: QueueSectionSummary | undefined = cloudPort && canListCloud && snapshot ? {
      activeCount: snapshot.active.length,
      completedCount: snapshot.completedCount,
      failedCount: snapshot.failedCount,
      unresolvedCount: snapshot.unresolved.length,
      transferredBytes: snapshot.transferredBytes,
      totalBytes: snapshot.totalBytes,
      recent: [...snapshot.active, ...snapshot.unresolved].slice(0, 3)
        .map((task) => ({ taskId: task.taskId, name: task.fileName, state: task.state })),
    } : undefined;
    const upload = canUpload ? sectionFor("upload") : undefined;
    const download = transferPort && canDownload ? sectionFor("download") : undefined;
    return { sessionId, cloud, upload, download };
  }, [sessionId, cloudPort, canListCloud, cloudSnapshot.snapshot, canUpload, transferPort, canDownload, transferTasks]);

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

  // OQ-04/§2.8: confirm only while local transfers are active; cloud tasks keep running.
  type LogoutState = { kind: "confirm" | "unknown"; count: number | null; baseline: number | null };
  const [logoutConfirm, setLogoutConfirm] = useState<LogoutState | null>(null);
  const [logoutPending, setLogoutPending] = useState(false);
  const [logoutRereading, setLogoutRereading] = useState(false);
  const [logoutOrigin, setLogoutOrigin] = useState<HTMLElement | null>(null);
  const logoutReadEpoch = useRef(0);
  const logoutBusy = useRef(false);
  const handleLogoutRef = useRef<() => void>(() => undefined);
  // §2.8 once guard: a repeated click must not start a second logout for the same session.
  const logoutInFlight = useRef(false);
  useEffect(() => {
    logoutInFlight.current = false;
  }, [sessionId]);
  const handleLogout = useCallback(() => {
    const prevId = activeSessionIdRef.current;
    if (!prevId || logoutInFlight.current) return;
    logoutInFlight.current = true;
    setLogoutConfirm(null);
    setLogoutPending(false);
    setLogoutRereading(false);
    setTrashUndo(null);
    setTrashRestoreNotice(null);
    if (sessionControl) {
      void sessionPort.logout(prevId).catch(() => undefined);
      return;
    }
    setSession(null);
    setLoginNotice(null);
    void sessionPort.logout(prevId).catch(() => undefined);
  }, [sessionPort, sessionControl]);
  handleLogoutRef.current = handleLogout;

  const readLocalTransferCount = useCallback((): Promise<
    { kind: "ok"; count: number } | { kind: "timeout" | "error" | "late" }
  > => {
    const expected = activeSessionIdRef.current;
    const getSnapshot = queue?.getSnapshot;
    if (!expected || !getSnapshot) return Promise.resolve({ kind: "ok", count: 0 });
    const epoch = ++logoutReadEpoch.current;
    return new Promise((resolve) => {
      let settled = false;
      const timer = window.setTimeout(() => {
        if (settled) return;
        settled = true;
        // An expired older request must not invalidate a newer session/read.
        if (logoutReadEpoch.current === epoch) logoutReadEpoch.current += 1;
        resolve({ kind: "timeout" });
      }, 1000);
      getSnapshot({ expectedSessionId: expected }).then((snapshot) => {
        if (settled) return;
        settled = true;
        window.clearTimeout(timer);
        if (epoch !== logoutReadEpoch.current || activeSessionIdRef.current !== expected
          || snapshot.sessionId !== expected) {
          resolve({ kind: "late" });
          return;
        }
        resolve({
          kind: "ok",
          count: snapshot.tasks.filter((task) =>
            task.state === "queued" || task.state === "running" || task.state === "pausing").length,
        });
      }, () => {
        if (settled) return;
        settled = true;
        window.clearTimeout(timer);
        resolve(epoch === logoutReadEpoch.current ? { kind: "error" } : { kind: "late" });
      });
    });
  }, [queue]);

  const cancelLogout = useCallback(() => {
    if (logoutBusy.current) return;
    setLogoutConfirm(null);
    setLogoutOrigin(null);
  }, []);

  const requestLogout = useCallback((origin?: HTMLElement | null) => {
    if (logoutInFlight.current || logoutBusy.current) return;
    setLogoutOrigin(origin ?? null);
    if (!transferPort || !queue) {
      handleLogoutRef.current();
      return;
    }
    if (transferSnapshotReady) {
      const active = (queueSummary?.download?.activeCount ?? 0) + (queueSummary?.upload?.activeCount ?? 0);
      if (active > 0) setLogoutConfirm({ kind: "confirm", count: active, baseline: active });
      else handleLogoutRef.current();
      return;
    }
    // Port present without a snapshot: wait ≤1 s for getSnapshot before deciding.
    logoutBusy.current = true;
    setLogoutPending(true);
    const expected = activeSessionIdRef.current;
    void readLocalTransferCount().then((result) => {
      if (activeSessionIdRef.current !== expected) return;
      logoutBusy.current = false;
      setLogoutPending(false);
      if (result.kind === "late") return;
      if (result.kind !== "ok") {
        setLogoutConfirm({ kind: "unknown", count: null, baseline: null });
        return;
      }
      if (result.count > 0) setLogoutConfirm({ kind: "confirm", count: result.count, baseline: result.count });
      else handleLogoutRef.current();
    });
  }, [queue, queueSummary, readLocalTransferCount, transferPort, transferSnapshotReady]);

  const confirmLogout = useCallback(() => {
    const state = logoutConfirm;
    if (!state || state.kind !== "confirm" || logoutBusy.current) return;
    const expected = activeSessionIdRef.current;
    logoutBusy.current = true;
    setLogoutRereading(true);
    void readLocalTransferCount().then((result) => {
      if (activeSessionIdRef.current !== expected) return;
      logoutBusy.current = false;
      setLogoutRereading(false);
      if (result.kind === "late") return;
      if (result.kind !== "ok") {
        setLogoutConfirm({ kind: "unknown", count: null, baseline: null });
        return;
      }
      if (result.count === state.baseline) {
        setLogoutConfirm(null);
        handleLogoutRef.current();
        return;
      }
      // N changed (including 0): update copy and require a fresh explicit confirmation.
      setLogoutConfirm({ kind: "confirm", count: result.count, baseline: result.count });
    });
  }, [logoutConfirm, readLocalTransferCount]);

  const confirmUnknownLogout = useCallback(() => {
    if (logoutBusy.current) return;
    const expected = activeSessionIdRef.current;
    logoutBusy.current = true;
    setLogoutRereading(true);
    void readLocalTransferCount().then((result) => {
      if (activeSessionIdRef.current !== expected) return;
      logoutBusy.current = false;
      setLogoutRereading(false);
      if (result.kind === "late") return;
      if (result.kind === "ok") {
        setLogoutConfirm({ kind: "confirm", count: result.count, baseline: result.count });
        return;
      }
      setLogoutConfirm(null);
      handleLogoutRef.current();
    });
  }, [readLocalTransferCount]);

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
    setTransferFilter(undefined);
    setTransferEpoch((n) => n + 1);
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
        // §9: all/partial acceptance is T0/T1 with a polite count, never a success capsule.
        announceApp(zhCN.uploads.acceptedAnnouncement(result.acceptedCount));
        setUploadDraft(null);
        setTransferNotice(null);
        setActivePage("transfers");
        setQueueKind("upload");
        setTransferFilter(undefined);
        setTransferEpoch((n) => n + 1);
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
    setTrashRestoreNotice(null);
    setActivePage("trash");
    setTrashRevision((n) => n + 1);
  }, []);

  // §2.7: App is the only owner of the undo target; every new T2/session switch/logout clears it.
  const clearTrashUndo = useCallback(() => {
    // Pages can publish a T2 while FilesPage's persistent T3 remains mounted.
    // Consume the ref in the same turn so that stale actions cannot read the old target.
    trashUndoRef.current = null;
    setTrashUndo(null);
  }, []);
  const publishFeedback = useCallback((message: string, icon: IconName = "check", action?: { label: string; onClick: () => void }, onDone?: () => void) => {
    trashUndoRef.current = null;
    setTrashUndo(null);
    setAppToast({ key: ++appToastSeq.current, message, icon, action, onDone });
  }, []);
  const mergedTarTasks = useMemo(
    () => (cloudSnapshot.snapshot?.tarTasks ?? []).map((task) => {
      const override = tarOverrides[task.operationId];
      return override && override.operationId === task.operationId ? override : task;
    }),
    [cloudSnapshot.snapshot?.tarTasks, tarOverrides],
  );
  useEffect(() => {
    if (!sessionId) return;
    for (const task of mergedTarTasks) {
      if (task.state !== "confirmed" || completedTarIds.current.has(task.operationId)) continue;
      completedTarIds.current.add(task.operationId);
      const dismiss = () => setDismissedTarIds((previous) => new Set(previous).add(task.operationId));
      publishFeedback(zhCN.files.tarCompleted, "check", { label: zhCN.files.viewAction, onClick: () => {
        dismiss();
        setContentRevision((value) => value + 1);
      } }, dismiss);
    }
  }, [mergedTarTasks, publishFeedback, sessionId]);
  useEffect(() => { completedTarIds.current = new Set(); setDismissedTarIds(new Set()); setTarOverrides({}); }, [sessionId]);
  const handleTrashSucceeded = useCallback((entryIds: string[], options: { toast: boolean }) => {
    const expected = activeSessionIdRef.current;
    if (!expected || entryIds.length === 0) return;
    setTrashRestoreNotice(null);
    // A trash success is itself a T2. Replace any existing App capsule before
    // exposing the undo capsule so there is never more than one transient owner.
    setAppToast(null);
    setTrashUndo({ sessionId: expected, ids: [...entryIds], toast: options.toast, key: ++trashUndoSeq.current });
  }, []);

  const handleUndoTrash = useCallback(async (): Promise<TrashUndoResult> => {
    const target = trashUndoRef.current;
    const expected = activeSessionIdRef.current;
    const restore = trashPort?.restore;
    if (!target || !restore || !expected || target.sessionId !== expected) return { status: "stale" };
    // Consume synchronously so a second click cannot restore the same subset.
    trashUndoRef.current = null;
    setTrashUndo(null);
    try {
      const result = await restore({
        entryIds: target.ids,
        expectedSessionId: expected,
        requestId: newRequestId(),
      });
      if (activeSessionIdRef.current !== expected) return { status: "stale" };
      if (result.status === "original_parent_missing") {
        setTrashRestoreNotice({ kind: "missing", key: ++trashRestoreSeq.current });
        return { status: "failed" };
      }
      const restored = result.results.filter((item) => item.outcome === "succeeded").length;
      setContentRevision((value) => value + 1);
      if (result.results.every((item) => item.outcome === "succeeded")) {
        announceApp(zhCN.files.restoredAnnouncement(restored));
        return { status: "restored", count: restored };
      }
      const receipt = result.results.find((item) => item.outcome === "unknown" && item.operationId)?.operationId;
      if (receipt) {
        // Unknown restore is retained with its mutation receipt: reconcile, never resend.
        setTrashRestoreNotice({ kind: "unknown", key: ++trashRestoreSeq.current, results: result.results, receipt });
        return { status: "failed" };
      }
      setTrashRestoreNotice({ kind: "failed", key: ++trashRestoreSeq.current });
      return { status: "failed" };
    } catch {
      if (activeSessionIdRef.current !== expected) return { status: "stale" };
      setTrashRestoreNotice({ kind: "failed", key: ++trashRestoreSeq.current });
      return { status: "failed" };
    }
  }, [announceApp, trashPort]);

  const reconcileTrashRestore = useCallback(async () => {
    const notice = trashRestoreNotice;
    const expected = activeSessionIdRef.current;
    if (!notice || notice.kind !== "unknown" || !expected || !trashPort?.reconcileMutation) return;
    try {
      const outcome = await trashPort.reconcileMutation({ mutationReceiptId: notice.receipt, expectedSessionId: expected });
      if (activeSessionIdRef.current !== expected) return;
      const observed = new Map(outcome.results.map((item) => [item.entryId, item]));
      const results = notice.results.map((item) => observed.get(item.entryId) ?? item);
      const receipt = results.find((item) => item.outcome === "unknown" && item.operationId)?.operationId ?? notice.receipt;
      if (results.some((item) => item.outcome === "unknown")) {
        setTrashRestoreNotice({ kind: "unknown", key: ++trashRestoreSeq.current, results, receipt });
        return;
      }
      if (results.some((item) => item.outcome === "failed")) {
        setTrashRestoreNotice({ kind: "failed", key: ++trashRestoreSeq.current });
        return;
      }
      const restored = results.filter((item) => item.outcome === "succeeded").length;
      setContentRevision((value) => value + 1);
      announceApp(zhCN.files.restoredAnnouncement(restored));
      setTrashRestoreNotice(null);
    } catch {
      if (activeSessionIdRef.current === expected) {
        setTrashRestoreNotice({ kind: "unknown", key: ++trashRestoreSeq.current, results: notice.results, receipt: notice.receipt });
      }
    }
  }, [announceApp, trashPort, trashRestoreNotice]);

  const handleTransfersNav = () => {
    setQueueKind("download");
    setTransferFilter(undefined);
    setTransferEpoch((n) => n + 1);
    setActivePage("transfers");
  };

  const openCloudTasks = (filter: "active" | "completed" | "failed" = "active") => {
    if (!cloudPort || !canListCloud) return false;
    setCloudInitialFilter(filter);
    setCloudPageEpoch((n) => n + 1);
    setActivePage("cloud");
    return true;
  };

  const handleBubbleOpenCreate = (origin: HTMLElement | null) => {
    if (cloudPort && canCreateCloud) {
      setCloudCreateOrigin(origin);
      setCloudCreateOpen(true);
      return;
    }
    if (!openCloudTasks()) setActivePage("transfers");
  };

  const handleBubbleOpenFull = (tab: "cloud" | "upload" | "completed") => {
    if (tab === "cloud") {
      if (!openCloudTasks()) setActivePage("transfers");
      return;
    }
    if (tab === "upload") {
      if (canUpload && transferPort) setQueueKind("upload");
      setTransferFilter("active");
      setTransferEpoch((n) => n + 1);
      setActivePage("transfers");
      return;
    }
    if (!transferPort && !cloudPort) return;
    setQueueKind("download");
    setTransferFilter("active");
    setTransferEpoch((n) => n + 1);
    setActivePage("transfers");
  };

  const handleBubbleOpenFailed = (kind: "cloud" | "upload" | "download") => {
    if (kind === "cloud") {
      if (!openCloudTasks("failed")) setActivePage("transfers");
      return;
    }
    if (kind === "upload" && (!canUpload || !transferPort)) return;
    if (kind === "download" && !transferPort) return;
    setQueueKind(kind);
    setTransferFilter("failed");
    setTransferEpoch((n) => n + 1);
    setActivePage("transfers");
  };

  const handleOpenArchive = (entry: { id: string; name: string }) => {
    if (!archivePort || !isZipFileName(entry.name)) return;
    setArchiveRequest({ fileId: entry.id, name: entry.name });
    setActivePage("archive");
  };

  const handleOpenExtractFolder = (folderId: string) => {
    const expected = activeSessionIdRef.current;
    setContentRevision((n) => n + 1);
    const goFiles = () => setActivePage("files");
    if (!expected) {
      goFiles();
      return;
    }
    if (!drivePort.getEntry) {
      setRootResetSignal((n) => n + 1);
      goFiles();
      return;
    }
    void drivePort.getEntry({ entryId: folderId, expectedSessionId: expected }).then((detail) => {
      if (activeSessionIdRef.current !== expected) return;
      filesNavToken.current += 1;
      setFilesNavigate({
        token: filesNavToken.current,
        path: [...detail.locationPath, { id: folderId, name: detail.name }],
      });
      goFiles();
    }, (raw: unknown) => {
      if (activeSessionIdRef.current !== expected) return;
      const parsed = raw as DrivePortError;
      if (parsed.code === "session_changed") {
        handleSessionChanged(parsed, expected);
        return;
      }
      setRootResetSignal((n) => n + 1);
      goFiles();
    });
  };

  const openFolderFromFacet = useCallback((entry: { id: string }) => {
    handleOpenExtractFolder(entry.id);
  }, []);

  const hasCloud = Boolean(cloudPort && (canCreateCloud || canListCloud));
  const showBubble = hasCloud || canUpload || Boolean(transferPort && canDownload);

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
              message={logoutFailure ? zhCN.logout.failure : zhCN.files.restoreSessionFailed}
              action={logoutFailure ? (
                <Button variant="secondary" disabled={retryingLogout} onClick={() => {
                  setRetryingLogout(true);
                  void sessionControl.retryLogout(logoutFailure.revision)
                    .catch(() => undefined).finally(() => setRetryingLogout(false));
                }}>{zhCN.logout.retryAction}</Button>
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
      badgeDescription={zhCN.shell.activeCount}
      navItems={createSidebarNavItems({
        activePage,
        canListFacet: Boolean(drivePort.listFacet),
        hasTransfers: Boolean(transferPort),
        transferBadge: (queueSummary?.download?.activeCount ?? 0) + (queueSummary?.upload?.activeCount ?? 0),
        showTrash: showTrashNav,
        canListShares: Boolean(sharePort?.list),
        onFiles: handleFilesNav,
        onTransfers: handleTransfersNav,
        onTrash: handleTrashNav,
        onNavigate: setActivePage,
      })}
      toolbarLeading={searchPort ? <div id="mp-search-toolbar-slot" /> : (
        <span className="mp-toolbar-account" title={session.accountLabel}>{session.accountLabel}</span>
      )}
      toolbarTrailing={<>
        <div className="mp-toolbar-trailing-group">
          <div ref={setToolbarActionsHost} />
          <div className="mp-compact-sort-host" ref={setCompactToolbar} />
        </div>
        {cloudPort && canCreateCloud ? (
          <Button variant="secondary" className="mp-toolbar-action" onClick={(event) => {
            setCloudCreateOrigin(event.currentTarget);
            setCloudCreateOpen(true);
          }}>
            <Icon name="download" size={20} />
            <span>{cloudLabels.entry}</span>
          </Button>
        ) : null}
        {canUpload ? <UploadMenu disabled={uploadBusy} onPick={(mode) => void pickUpload(mode)} /> : null}
        <Button variant="secondary" className="mp-toolbar-action" disabled={logoutPending}
          title={zhCN.shell.logoutAccount(session.accountLabel)}
          onClick={(event) => requestLogout(event.currentTarget)}>
          <Icon name="logout" size={20} />
          <span>{zhCN.shell.logout}</span>
        </Button>
      </>}
      transitionKey={["transfers", "trash", "shares", "cloud", "archive", "recent", "starred", "search", "external"].includes(activePage)
        ? `${session.sessionId}:${activePage}` : transitionKey}
    >
      <SearchShell
        activePage={activePage}
        sessionId={session.sessionId}
        searchPort={searchPort}
        drivePort={drivePort}
        shareResolve={sharePort?.resolve}
        canDownload={Boolean(transferPort && canDownload)}
        onNavigate={setActivePage}
        onOpenFolder={(folderId) => {
          if (folderId === null) {
            setRootResetSignal((n) => n + 1);
            return;
          }
          handleOpenExtractFolder(folderId);
        }}
        onDownload={handleDownload}
        onSessionChanged={handleSessionChanged}
        now={now}
        renderExternalShare={({ code, token, onBack }) => (
          <ExternalSharePage
            key={`${session.sessionId}:external:${token}`}
            sessionId={session.sessionId}
            shareCode={code}
            port={sharePort!}
            listFolders={drivePort.listFolders}
            onBack={onBack}
            onContentRevision={() => setContentRevision((n) => n + 1)}
            onSessionChanged={handleSessionChanged}
            onPublishFeedback={(message, action) => publishFeedback(message, "check", action)}
          />
        )}
      >
      {toastSession === session.sessionId ? <div className="mp-login-toast mp-glass" role="status"><Icon name="check" size={18} />{zhCN.files.loginSuccess}</div> : null}
      <div className="mp-sr-only" aria-live="polite">
        {appAnnouncement ? <span key={appAnnouncement.key}>{appAnnouncement.text}</span> : null}
      </div>
      {restoreFailed ? <InlineNotice tone="error" message={zhCN.files.restoreFailed} /> : null}
      {trashRestoreNotice?.kind === "unknown" ? (
        <BatchResultNotice key={trashRestoreNotice.key}
          results={trashRestoreNotice.results}
          groupSucceededLabel={zhCN.files.batchSucceededLabel} groupFailedLabel={zhCN.files.batchFailedLabel}
          groupUnknownLabel={zhCN.files.batchUnknownLabel} retryFailedLabel={zhCN.files.retryFailedLabel}
          reconcileLabel={zhCN.files.reconcileLabel} closeLabel={zhCN.files.openTrashAction}
          onReconcile={trashPort?.reconcileMutation ? () => { void reconcileTrashRestore(); } : undefined}
          onClose={handleTrashNav} />
      ) : trashRestoreNotice ? (
        <InlineNotice tone="error"
          message={trashRestoreNotice.kind === "missing" ? zhCN.files.trashUndoMissingParent : zhCN.files.trashUndoFailed}
          action={<Button variant="secondary" size="sm" onClick={handleTrashNav}>{zhCN.files.openTrashAction}</Button>} />
      ) : null}
      {uploadError && !draft ? <InlineNotice tone="error" message={resolveMessage(uploadError.messageKey)} /> : null}
      {activePage === "transfers" && queue ? (
        <>
          {transferNotice ? <InlineNotice tone="warning" message={transferNotice} /> : null}
          {/* §9: a fully accepted upload is T0/T1 (transfers page + badge); only rejections get the T3 card. */}
          {queueKind === "upload" && uploadAdmission && uploadAdmission.items.some((item) => !item.uploadId && !item.emptyDirectory) ? (
            <UploadAdmissionNotice result={uploadAdmission} onClose={() => setUploadAdmission(null)} />
          ) : null}
          <TransfersPage
            key={`${session.sessionId}:${queueKind}:${transferEpoch}`}
            sessionId={session.sessionId}
            transferPort={queue}
            canDownload={canDownload}
            canUpload={canUpload}
            queueKind={queueKind}
            initialFilter={transferFilter}
            onQueueChange={(kind) => {
              setTransferFilter(undefined);
              setQueueKind(kind);
            }}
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
        <div style={{ display: activePage === "files" || activePage === "recent" || activePage === "starred" ? undefined : "none" }}>
          <FilesPage
            key={session.sessionId}
            facet={activePage === "recent" ? "recent" : activePage === "starred" ? "starred" : null}
            onOpenFolderOutsideFacet={openFolderFromFacet}
            sessionId={session.sessionId}
            drivePort={drivePort}
            canList={canListDrive}
            compactToolbar={activePage === "files" || activePage === "recent" || activePage === "starred" ? compactToolbar : null}
            now={now}
            rootResetSignal={rootResetSignal}
            onUpload={canUpload ? (mode) => void pickUpload(mode) : undefined}
            onSessionChanged={handleSessionChanged}
            onDirectoryKeyChange={setTransitionKey}
            onDownload={transferPort && canDownload ? handleDownload : undefined}
            onShare={sharePort?.create ? (entries, origin) => setShareRequest({ sessionId: session.sessionId, entries, origin }) : undefined}
            toolbarActionsHost={activePage === "files" || activePage === "recent" || activePage === "starred" ? toolbarActionsHost : null}
            contentRevision={contentRevision}
            moveToTrash={trashPort?.moveToTrash}
            onTrashSucceeded={trashPort?.restore ? handleTrashSucceeded : undefined}
            onUndoTrash={trashPort?.restore ? handleUndoTrash : undefined}
            canUndoTrash={Boolean(trashUndo)}
            onPublishFeedback={publishFeedback}
            reconcileTrashMutation={trashPort?.reconcileMutation}
            onOpenArchive={archivePort ? handleOpenArchive : undefined}
            navigateRequest={filesNavigate}
            onNavigateConsumed={() => setFilesNavigate(null)}
            tarTasks={mergedTarTasks.filter((task) => !dismissedTarIds.has(task.operationId))}
            createTarPack={cloudPort?.createTarPack && cloudPort?.getTarStatus && canListCloud ? cloudPort.createTarPack : undefined}
            getTarStatus={cloudPort?.getTarStatus}
            onTarStatusResolved={(operationId, snapshot) => {
              if (snapshot.operationId !== operationId) return;
              setTarOverrides((previous) => ({ ...previous, [operationId]: snapshot }));
            }}
            onRemoveTarTask={(operationId) => setDismissedTarIds((previous) => new Set(previous).add(operationId))}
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
          onPublishFeedback={publishFeedback}
        />
      ) : null}
      {activePage === "shares" && sharePort?.list ? (
        <SharesPage key={`${session.sessionId}:shares`} sessionId={session.sessionId}
          port={sharePort} now={now} contentRevision={contentRevision} onSessionChanged={handleSessionChanged}
          onPublishFeedback={publishFeedback} />
      ) : null}
      {activePage === "cloud" && cloudPort && canListCloud ? (
        <CloudTasksPage
          key={`${session.sessionId}:${cloudPageEpoch}`}
          sessionId={session.sessionId}
          port={cloudPort}
          snapshot={cloudSnapshot.snapshot}
          snapshotError={cloudSnapshot.snapshotError}
          canCreate={canCreateCloud}
          canRemove={canRemoveCloud}
          canReconcile={canReconcileCloud}
          initialFilter={cloudInitialFilter}
          refreshToken={cloudRefreshToken}
          onNewTask={(origin) => {
            setCloudCreateOrigin(origin);
            setCloudCreateOpen(true);
          }}
          onSessionChanged={handleSessionChanged}
          onPublishFeedback={publishFeedback}
        />
      ) : null}
      {activePage === "archive" && archiveRequest && archivePort ? (
        <ArchivePreviewPage
          key={`${session.sessionId}:${archiveRequest.fileId}`}
          sessionId={session.sessionId}
          archiveFileId={archiveRequest.fileId}
          archiveName={archiveRequest.name}
          port={archivePort}
          canExtract={canExtractArchive}
          listFolders={drivePort.listFolders}
          onBack={() => {
            setArchiveRequest(null);
            setActivePage("files");
          }}
          onOpenFolder={handleOpenExtractFolder}
          onSessionChanged={handleSessionChanged}
          onPublishFeedback={publishFeedback}
        />
      ) : null}
      {activePage === "files" && sharePort?.create && shareRequest?.sessionId === session.sessionId ? (
        <ShareCreateDialog key={`${session.sessionId}:share-create`} entries={shareRequest.entries} sessionId={session.sessionId}
          port={sharePort} now={now} originElement={shareRequest.origin} onClose={() => setShareRequest(null)}
          onChanged={() => setContentRevision((n) => n + 1)} onSessionChanged={handleSessionChanged} />
      ) : null}
      {draft ? (
        <UploadConfirmDialog candidates={draft.candidates} target={draft.target}
          busy={uploadBusy} hidden={choosingUploadTarget} error={uploadError} admission={uploadAdmission}
          chooseTarget={drivePort.listFolders ? (origin) => {
            setUploadTargetOrigin(origin);
            setChoosingUploadTarget(true);
          } : undefined}
          onPick={(mode) => void pickUpload(mode)}
          onRemove={(id) => {
            setUploadDraft({ ...draft, requestId: undefined, candidates: draft.candidates.filter((item) => item.sourceGrantId !== id) });
            setUploadAdmission(null);
          }}
          originElement={null}
          onClose={() => { setUploadDraft(null); setUploadError(null); setUploadAdmission(null); }}
          onConfirm={() => void confirmUpload()} />
      ) : null}
      {draft && drivePort.listFolders && choosingUploadTarget ? (
        <FolderPickerDialog open mode="copy" sourceIds={[]} sessionId={session.sessionId}
          labels={uploadPickerLabels} listFolders={drivePort.listFolders}
          originElement={uploadTargetOrigin}
          onClose={() => setChoosingUploadTarget(false)}
          onConfirm={(target) => {
            setUploadDraft({ ...draft, target, requestId: undefined });
            setUploadAdmission(null);
            setUploadTargetOrigin(null);
            setChoosingUploadTarget(false);
          }} />
      ) : null}
      {cloudCreateOpen && cloudPort && canCreateCloud ? (
        <CloudCreateDialog
          key={`${session.sessionId}:cloud-create`}
          sessionId={session.sessionId}
          port={cloudPort}
          target={cloudTarget}
          listFolders={drivePort.listFolders}
          canReconcile={canReconcileCloud}
          originElement={cloudCreateOrigin}
          onClose={() => setCloudCreateOpen(false)}
          onCreated={() => setCloudRefreshToken((n) => n + 1)}
          onOpenTasks={() => {
            setCloudCreateOpen(false);
            openCloudTasks();
          }}
          onTargetChange={setCloudTarget}
          onSessionChanged={handleSessionChanged}
        />
      ) : null}
      {logoutConfirm ? (
          <Dialog open labelledBy="mp-logout-confirm-title" className="mp-logout-confirm"
            originElement={logoutOrigin} closeDisabled={logoutRereading} dismissOnMask={!logoutRereading}
            onClose={cancelLogout}>
            <header className="mp-dialog-header">
              <h2 id="mp-logout-confirm-title">
                {logoutConfirm.kind === "unknown" ? zhCN.logout.unknownTitle : zhCN.logout.title}
              </h2>
            </header>
            <div className="mp-dialog-body">
              <p className="mp-dialog-desc">
                {logoutConfirm.kind === "unknown"
                  ? zhCN.logout.unknownBody
                  : (logoutConfirm.count ?? 0) > 0
                    ? zhCN.logout.confirmBody(logoutConfirm.count ?? 0)
                    : zhCN.logout.confirmBodyZero}
              </p>
            </div>
            <footer className="mp-dialog-footer">
              <Button variant="secondary" disabled={logoutRereading} onClick={cancelLogout}>{zhCN.logout.cancel}</Button>
              {logoutConfirm.kind === "unknown" ? (
                <Button variant="primary" disabled={logoutRereading} onClick={confirmUnknownLogout}>{zhCN.logout.exitAnyway}</Button>
              ) : (
                <Button variant="primary" disabled={logoutRereading} onClick={confirmLogout}>{zhCN.logout.confirm}</Button>
              )}
            </footer>
          </Dialog>
        ) : null}
      {trashUndo?.toast ? (
        <Toast key={trashUndo.key} message={zhCN.files.trashedToast(trashUndo.ids.length)}
          action={{ label: zhCN.files.undoAction, onClick: () => { void handleUndoTrash(); } }}
          onDone={clearTrashUndo} />
      ) : null}
      </SearchShell>
      {appToast ? <Toast key={appToast.key} message={appToast.message} icon={appToast.icon} action={appToast.action} onDone={() => { appToast.onDone?.(); setAppToast(null); }} /> : null}
      {showBubble ? (
        <FloatingBubble
          key={`${session.sessionId}:bubble`}
          sessionId={session.sessionId}
          summary={queueSummary}
          onOpenCreate={handleBubbleOpenCreate}
          onOpenFull={handleBubbleOpenFull}
          onOpenFailed={handleBubbleOpenFailed}
        />
      ) : null}
    </AppShell>
  );
}

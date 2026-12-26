import { useCallback, useEffect, useRef, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { DrivePort, DrivePortError } from "../../features/files";
import type { NamesTakenLookup } from "../../domain/namesTaken";
import {
  parseTransferPortError,
  parseUploadFolderJob,
  type TransferFilter,
  type TransferTask,
  type UploadFolderJob,
} from "../../features/transfers";
import {
  isLargeFolderDrop,
  mergeUploadCandidates,
  type DropPort,
  type UploadAdmission,
  type UploadCandidate,
  type UploadDroppedEvent,
  type UploadError,
  type UploadMode,
  type UploadPort,
  type UploadTarget,
} from "../../features/uploads";
import { newRequestId } from "../../domain/id";
import { zhCN } from "../../locales/zh-CN";
import type { AppRoute } from "../routes";

const rootTarget: UploadTarget = { id: null, name: zhCN.uploads.root };

export interface UploadDraft {
  sessionId: string;
  candidates: UploadCandidate[];
  target: UploadTarget;
  requestId?: string;
  large?: boolean;
}

export interface FolderScanUpdate {
  grantId: string;
  files: number;
  bytes: number;
  done: boolean;
}

interface UseUploadFlowOptions {
  sessionId: string | undefined;
  activeSessionIdRef: MutableRefObject<string | null>;
  uploadPort?: UploadPort;
  dropPort?: DropPort;
  drivePort: DrivePort;
  namesTaken?: NamesTakenLookup;
  activePage: AppRoute;
  currentFilesFolderId: string | null;
  announceApp: (text: string) => void;
  publishFeedback?: (message: string, icon?: "check" | "info" | "alert", action?: { label: string; onClick: () => void }) => void;
  setActivePage: Dispatch<SetStateAction<AppRoute>>;
  handleSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  setTransferNotice: Dispatch<SetStateAction<string | null>>;
  setQueueKind: Dispatch<SetStateAction<"upload" | "download">>;
  setTransferFilter: Dispatch<SetStateAction<TransferFilter | undefined>>;
  setTransferEpoch: Dispatch<SetStateAction<number>>;
  onFoldersEnqueued?: (folders: UploadFolderJob[]) => void;
}

export function useUploadFlow({
  sessionId,
  activeSessionIdRef,
  uploadPort,
  dropPort,
  drivePort,
  namesTaken,
  activePage,
  currentFilesFolderId,
  announceApp,
  publishFeedback,
  setActivePage,
  handleSessionChanged,
  setTransferNotice,
  setQueueKind,
  setTransferFilter,
  setTransferEpoch,
  onFoldersEnqueued,
}: UseUploadFlowOptions) {
  const [uploadDraft, setUploadDraft] = useState<UploadDraft | null>(null);
  const [uploadAdmission, setUploadAdmission] = useState<UploadAdmission | null>(null);
  const [uploadError, setUploadError] = useState<UploadError | null>(null);
  const [choosingUploadTarget, setChoosingUploadTarget] = useState(false);
  const [uploadTargetOrigin, setUploadTargetOrigin] = useState<HTMLElement | null>(null);
  const [uploadBusy, setUploadBusy] = useState(false);
  const [uploadConflict, setUploadConflict] = useState<{
    draft: UploadDraft;
    collisions: UploadCandidate[];
  } | null>(null);
  const uploadPending = useRef<symbol | null>(null);
  const uploadOpener = useRef<HTMLElement | null>(null);
  const scanProgressRef = useRef<Map<string, FolderScanUpdate>>(new Map());

  const draft = uploadDraft?.sessionId === sessionId ? uploadDraft : null;
  const confirming = draft !== null;
  const draftRef = useRef<UploadDraft | null>(draft);
  draftRef.current = draft;
  const uploadConflictRef = useRef(uploadConflict);
  uploadConflictRef.current = uploadConflict;

  useEffect(() => {
    uploadPending.current = null;
    uploadOpener.current = null;
    scanProgressRef.current = new Map();
    setUploadBusy(false);
    setUploadError(null);
    setUploadDraft(null);
    setUploadAdmission(null);
    setUploadConflict(null);
    setChoosingUploadTarget(false);
    setUploadTargetOrigin(null);
  }, [sessionId]);

  const applyCachedScans = useCallback((candidates: readonly UploadCandidate[]): UploadCandidate[] => {
    if (scanProgressRef.current.size === 0) return [...candidates];
    return candidates.map((item) => {
      const scan = scanProgressRef.current.get(item.sourceGrantId);
      if (!scan) return item;
      return { ...item, fileCount: scan.files, totalBytes: scan.bytes, scanning: !scan.done };
    });
  }, []);

  /** LUP-B10: live `folder_scan` counts update the open confirm dialog in place. */
  const applyFolderScan = useCallback((event: FolderScanUpdate) => {
    scanProgressRef.current.set(event.grantId, event);
    setUploadDraft((current) => {
      if (!current) return current;
      let changed = false;
      const candidates = current.candidates.map((item) => {
        if (item.sourceGrantId !== event.grantId) return item;
        changed = true;
        return { ...item, fileCount: event.files, totalBytes: event.bytes, scanning: !event.done };
      });
      return changed ? { ...current, candidates } : current;
    });
  }, []);

  // LC-4: the confirm dialog opens centred (`originElement={null}`), so it cannot return the focus
  // itself. This effect runs after the dialog's own cleanup and gives it to the upload's opener.
  useEffect(() => {
    if (confirming) return;
    const opener = uploadOpener.current;
    uploadOpener.current = null;
    if (opener?.isConnected && !document.querySelector('[aria-modal="true"], dialog[open]')) {
      opener.focus({ preventScroll: true });
    }
  }, [confirming]);

  /** Ends the upload before anything is sent: the confirm and the conflict dialog close. */
  const closeUpload = useCallback(() => {
    scanProgressRef.current.clear();
    setUploadConflict(null);
    setUploadDraft(null);
    setUploadError(null);
    setUploadAdmission(null);
  }, []);

  const reportUploadError = useCallback((raw: unknown, expected: string) => {
    if (activeSessionIdRef.current !== expected) return;
    const error = parseTransferPortError(raw);
    if (error.code === "session_changed") handleSessionChanged(error, expected);
    else setUploadError(error);
  }, [activeSessionIdRef, handleSessionChanged]);

  const startUploadAction = useCallback(() => {
    if (uploadPending.current) return null;
    const token = Symbol();
    uploadPending.current = token;
    setUploadBusy(true);
    setUploadError(null);
    return token;
  }, []);

  const finishUploadAction = useCallback((token: symbol) => {
    if (uploadPending.current !== token) return;
    uploadPending.current = null;
    setUploadBusy(false);
  }, []);

  const pickUpload = useCallback(async (mode: UploadMode, reselect?: TransferTask) => {
    if (!sessionId || !uploadPort) return;
    const token = startUploadAction();
    if (!token) return;
    if (!draft) uploadOpener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    try {
      const picked = await uploadPort.pickUploadSources({ mode, expectedSessionId: sessionId });
      if (activeSessionIdRef.current !== sessionId || picked.cancelled || picked.candidates.length === 0) return;
      const folderId = reselect ? reselect.targetFolderId ?? null
        : activePage === "files" ? currentFilesFolderId : null;
      let target = draft?.target ?? rootTarget;
      if (!draft && folderId && drivePort.getEntry) {
        const folder = await drivePort.getEntry({ expectedSessionId: sessionId, entryId: folderId });
        target = { id: folderId, name: folder.name };
      }
      if (activeSessionIdRef.current !== sessionId) return;
      const merged = applyCachedScans(mergeUploadCandidates(draft?.candidates ?? [], picked.candidates));
      setUploadDraft({
        sessionId,
        target,
        candidates: merged,
        large: Boolean(draft?.large) || isLargeFolderDrop(merged),
      });
      setUploadAdmission(null);
    } catch (error) {
      reportUploadError(error, sessionId);
    } finally {
      finishUploadAction(token);
    }
  }, [
    activePage,
    activeSessionIdRef,
    currentFilesFolderId,
    draft,
    drivePort,
    finishUploadAction,
    reportUploadError,
    sessionId,
    startUploadAction,
    uploadPort,
  ]);

  const enqueueDraft = useCallback(async (
    targetDraft: UploadDraft,
    candidates: UploadCandidate[],
    token: symbol,
  ) => {
    if (!uploadPort) {
      finishUploadAction(token);
      return;
    }
    const requestId = targetDraft.requestId ?? newRequestId();
    setUploadDraft({ ...targetDraft, candidates, requestId });
    try {
      const result = await uploadPort.enqueueUpload({
        expectedSessionId: targetDraft.sessionId,
        requestId,
        targetFolderId: targetDraft.target.id,
        sourceGrantIds: candidates.map((item) => item.sourceGrantId),
      });
      if (activeSessionIdRef.current !== targetDraft.sessionId) return;
      setUploadAdmission(result);
      const folders = (result.folders ?? [])
        .map((item) => parseUploadFolderJob(item))
        .filter((job): job is UploadFolderJob => job !== null);
      if (folders.length > 0) onFoldersEnqueued?.(folders);
      const acceptedTotal = result.acceptedCount > 0 ? result.acceptedCount : folders.length;
      if (acceptedTotal > 0) {
        const message = zhCN.uploads.acceptedAnnouncement(acceptedTotal);
        announceApp(message);
        publishFeedback?.(message, "check", {
          label: zhCN.shell.app.view,
          onClick: () => { setQueueKind("upload"); setTransferFilter(undefined); setActivePage("transfers"); },
        });
        scanProgressRef.current.clear();
        setUploadDraft(null);
        setTransferNotice(null);
        setQueueKind("upload");
        setTransferFilter(undefined);
        setTransferEpoch((n) => n + 1);
      }
    } catch (error) {
      reportUploadError(error, targetDraft.sessionId);
    } finally {
      finishUploadAction(token);
    }
  }, [
    activeSessionIdRef,
    announceApp,
    finishUploadAction,
    onFoldersEnqueued,
    publishFeedback,
    reportUploadError,
    setActivePage,
    setQueueKind,
    setTransferEpoch,
    setTransferFilter,
    setTransferNotice,
    uploadPort,
  ]);

  const performEnqueue = useCallback(async (targetDraft: UploadDraft, candidates: UploadCandidate[]) => {
    const token = startUploadAction();
    if (!token) return;
    await enqueueDraft(targetDraft, candidates, token);
  }, [enqueueDraft, startUploadAction]);

  const confirmUpload = useCallback(async () => {
    const isLarge = Boolean(draft?.large) || (draft ? isLargeFolderDrop(draft.candidates) : false);
    if (!draft || !uploadPort || draft.candidates.length === 0 || (!isLarge && draft.candidates.every((item) => item.fileCount === 0))) return;
    const token = startUploadAction();
    if (!token) return;
    // FB-23: compare top-level names with the target's local-index children before enqueueing.
    // NAM-5: the NAM-2 lookup groups 500 names at a time; a failed lookup means no collisions.
    let collisions: UploadCandidate[] = [];
    if (namesTaken) {
      try {
        for (let start = 0; start < draft.candidates.length; start += 500) {
          const chunk = draft.candidates.slice(start, start + 500);
          const result = await namesTaken({
            expectedSessionId: draft.sessionId,
            parentId: draft.target.id,
            renameEntryId: null,
            items: chunk.map((candidate) => ({
              name: candidate.displayName,
              kind: candidate.kind === "directory" ? "folder" as const : "file" as const,
            })),
          });
          chunk.forEach((candidate, index) => {
            if (result.items[index]?.taken) collisions.push(candidate);
          });
        }
      } catch {
        collisions = [];
      }
    } else {
      try {
        const page = await drivePort.listDirectory({
          parentId: draft.target.id,
          expectedSessionId: draft.sessionId,
          localOnly: true,
        });
        const existingNames = new Set(page.items.map((item) => item.name));
        collisions = draft.candidates.filter((candidate) => existingNames.has(candidate.displayName));
      } catch {
        collisions = [];
      }
    }
    if (activeSessionIdRef.current !== draft.sessionId) {
      finishUploadAction(token);
      return;
    }
    if (collisions.length > 0) {
      finishUploadAction(token);
      setUploadConflict({ draft, collisions });
      return;
    }
    await enqueueDraft(draft, draft.candidates, token);
  }, [
    activeSessionIdRef,
    draft,
    drivePort,
    enqueueDraft,
    finishUploadAction,
    namesTaken,
    startUploadAction,
    uploadPort,
  ]);

  const resolveUploadConflict = useCallback((choice: "cancel" | "keepBoth" | "skip") => {
    const conflict = uploadConflict;
    if (!conflict) return;
    if (choice === "cancel") {
      closeUpload();
      return;
    }
    setUploadConflict(null);
    if (choice === "keepBoth") {
      void performEnqueue(conflict.draft, conflict.draft.candidates);
      return;
    }
    const colliding = new Set(conflict.collisions.map((item) => item.sourceGrantId));
    const remaining = conflict.draft.candidates.filter((item) => !colliding.has(item.sourceGrantId));
    const isLarge = Boolean(conflict.draft.large) || isLargeFolderDrop(remaining);
    if (remaining.length === 0 || (!isLarge && remaining.every((item) => item.fileCount === 0))) {
      closeUpload();
      // A toast, not the page region: the region scrolls away with the list the upload started from.
      publishFeedback?.(zhCN.uploads.conflict.allSkipped, "info");
      return;
    }
    setUploadDraft({ ...conflict.draft, candidates: remaining, requestId: undefined });
    void performEnqueue(conflict.draft, remaining);
  }, [closeUpload, performEnqueue, publishFeedback, uploadConflict]);

  // TRF-DD03 + LUP-B10 + F5: a drop during an open confirm dialog merges into the draft;
  // during a conflict dialog or running start it is refused with a notice.
  const dropUpload = useCallback(async (event: UploadDroppedEvent, target: UploadTarget) => {
    if (!sessionId || !uploadPort || !dropPort) return;
    if (event.error) {
      reportUploadError(event.error, sessionId);
      return;
    }
    if (uploadConflictRef.current) {
      const message = zhCN.uploads.drop.busyConflict;
      announceApp(message);
      publishFeedback?.(message, "info");
      return;
    }
    const token = startUploadAction();
    if (!token) {
      const message = zhCN.uploads.drop.busyStarting;
      announceApp(message);
      publishFeedback?.(message, "info");
      return;
    }
    try {
      const taken = await dropPort.takeDroppedSources({ expectedSessionId: sessionId, dropId: event.dropId });
      if (activeSessionIdRef.current !== sessionId || taken.candidates.length === 0) return;
      const candidates = applyCachedScans(taken.candidates);
      const existingDraft = draftRef.current;
      if (existingDraft && existingDraft.sessionId === sessionId) {
        const merged = mergeUploadCandidates(existingDraft.candidates, candidates);
        setUploadDraft({
          ...existingDraft,
          candidates: merged,
          requestId: undefined,
          large: Boolean(existingDraft.large) || isLargeFolderDrop(merged),
        });
        setUploadAdmission(null);
        return;
      }
      if (isLargeFolderDrop(candidates)) {
        uploadOpener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        setUploadDraft({ sessionId, target, candidates, large: true });
        setUploadAdmission(null);
        return;
      }
      const result = await uploadPort.enqueueUpload({
        expectedSessionId: sessionId,
        requestId: newRequestId(),
        targetFolderId: target.id,
        sourceGrantIds: candidates.map((item) => item.sourceGrantId),
      });
      if (activeSessionIdRef.current !== sessionId) return;
      const folders = (result.folders ?? [])
        .map((item) => parseUploadFolderJob(item))
        .filter((job): job is UploadFolderJob => job !== null);
      if (folders.length > 0) onFoldersEnqueued?.(folders);
      const acceptedTotal = result.acceptedCount > 0 ? result.acceptedCount : folders.length;
      if (acceptedTotal > 0) {
        const message = zhCN.uploads.droppedToast(acceptedTotal);
        announceApp(message);
        publishFeedback?.(message, "check", {
          label: zhCN.uploads.drop.view,
          onClick: () => { setQueueKind("upload"); setTransferFilter(undefined); setActivePage("transfers"); },
        });
        setTransferNotice(null);
        setQueueKind("upload");
        setTransferFilter(undefined);
        setTransferEpoch((n) => n + 1);
      }
    } catch (error) {
      reportUploadError(error, sessionId);
    } finally {
      finishUploadAction(token);
    }
  }, [
    activeSessionIdRef,
    announceApp,
    applyCachedScans,
    dropPort,
    finishUploadAction,
    onFoldersEnqueued,
    publishFeedback,
    reportUploadError,
    setActivePage,
    sessionId,
    setQueueKind,
    setTransferEpoch,
    setTransferFilter,
    setTransferNotice,
    startUploadAction,
    uploadPort,
  ]);

  return {
    draft,
    setUploadDraft,
    uploadAdmission,
    setUploadAdmission,
    uploadError,
    choosingUploadTarget,
    setChoosingUploadTarget,
    uploadTargetOrigin,
    setUploadTargetOrigin,
    uploadBusy,
    uploadConflict,
    pickUpload,
    closeUpload,
    confirmUpload,
    resolveUploadConflict,
    dropUpload,
    applyFolderScan,
  };
}

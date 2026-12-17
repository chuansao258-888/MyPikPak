import { useCallback, useEffect, useRef, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { DrivePort, DrivePortError } from "../../features/files";
import { parseTransferPortError, type TransferFilter, type TransferTask } from "../../features/transfers";
import {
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
}

interface UseUploadFlowOptions {
  sessionId: string | undefined;
  activeSessionIdRef: MutableRefObject<string | null>;
  uploadPort?: UploadPort;
  dropPort?: DropPort;
  drivePort: DrivePort;
  activePage: AppRoute;
  currentFilesFolderId: string | null;
  announceApp: (text: string) => void;
  publishFeedback?: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void;
  setActivePage: Dispatch<SetStateAction<AppRoute>>;
  handleSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  setTransferNotice: Dispatch<SetStateAction<string | null>>;
  setQueueKind: Dispatch<SetStateAction<"upload" | "download">>;
  setTransferFilter: Dispatch<SetStateAction<TransferFilter | undefined>>;
  setTransferEpoch: Dispatch<SetStateAction<number>>;
}

export function useUploadFlow({
  sessionId,
  activeSessionIdRef,
  uploadPort,
  dropPort,
  drivePort,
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
}: UseUploadFlowOptions) {
  const [uploadDraft, setUploadDraft] = useState<UploadDraft | null>(null);
  const [uploadAdmission, setUploadAdmission] = useState<UploadAdmission | null>(null);
  const [uploadError, setUploadError] = useState<UploadError | null>(null);
  const [choosingUploadTarget, setChoosingUploadTarget] = useState(false);
  const [uploadTargetOrigin, setUploadTargetOrigin] = useState<HTMLElement | null>(null);
  const [uploadBusy, setUploadBusy] = useState(false);
  const uploadPending = useRef<symbol | null>(null);

  const draft = uploadDraft?.sessionId === sessionId ? uploadDraft : null;

  useEffect(() => {
    uploadPending.current = null;
    setUploadBusy(false);
    setUploadError(null);
    setUploadDraft(null);
    setUploadAdmission(null);
    setChoosingUploadTarget(false);
    setUploadTargetOrigin(null);
  }, [sessionId]);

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
      setUploadDraft({ sessionId, target, candidates: mergeUploadCandidates(draft?.candidates ?? [], picked.candidates) });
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

  const confirmUpload = useCallback(async () => {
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
        const message = zhCN.uploads.acceptedAnnouncement(result.acceptedCount);
        announceApp(message);
        publishFeedback?.(message, "check", {
          label: zhCN.shell.app.view,
          onClick: () => { setQueueKind("upload"); setTransferFilter(undefined); setActivePage("transfers"); },
        });
        setUploadDraft(null);
        setTransferNotice(null);
        setQueueKind("upload");
        setTransferFilter(undefined);
        setTransferEpoch((n) => n + 1);
      }
    } catch (error) {
      reportUploadError(error, draft.sessionId);
    } finally {
      finishUploadAction(token);
    }
  }, [
    activeSessionIdRef,
    announceApp,
    draft,
    finishUploadAction,
    publishFeedback,
    setActivePage,
    reportUploadError,
    setQueueKind,
    setTransferEpoch,
    setTransferFilter,
    setTransferNotice,
    startUploadAction,
    uploadPort,
  ]);

  // TRF-DD03: a native drop claims its candidates and enqueues straight into
  // the current folder (no confirm dialog, official); failures fall back to
  // the existing upload error surface via setUploadError.
  const dropUpload = useCallback(async (event: UploadDroppedEvent, target: UploadTarget) => {
    if (!sessionId || !uploadPort || !dropPort) return;
    if (event.error) {
      reportUploadError(event.error, sessionId);
      return;
    }
    const token = startUploadAction();
    if (!token) return;
    try {
      const taken = await dropPort.takeDroppedSources({ expectedSessionId: sessionId, dropId: event.dropId });
      if (activeSessionIdRef.current !== sessionId || taken.candidates.length === 0) return;
      const result = await uploadPort.enqueueUpload({
        expectedSessionId: sessionId,
        requestId: newRequestId(),
        targetFolderId: target.id,
        sourceGrantIds: taken.candidates.map((item) => item.sourceGrantId),
      });
      if (activeSessionIdRef.current !== sessionId) return;
      if (result.acceptedCount > 0) {
        const message = zhCN.uploads.droppedToast(result.acceptedCount);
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
    dropPort,
    finishUploadAction,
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
    setUploadError,
    choosingUploadTarget,
    setChoosingUploadTarget,
    uploadTargetOrigin,
    setUploadTargetOrigin,
    uploadBusy,
    pickUpload,
    confirmUpload,
    dropUpload,
  };
}

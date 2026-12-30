import { useCallback, useEffect, useRef, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { DrivePort, DrivePortError } from "../../features/files";
import type { NamesTakenLookup } from "../../domain/namesTaken";
import {
  parseTransferPortError,
  parseUploadFolderJob,
  type TransferTask,
  type UploadFolderJob,
} from "../../features/transfers";
import {
  isLargeFolderDrop,
  mergeUploadCandidates,
  useDropQueue,
  type DropHandleResult,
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
import { isSessionChangedError } from "../../domain/portError";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import type { AppRoute } from "../routes";
import type { OpenSegment, TransferSegmentControl } from "./useTransferSegment";
import {
  buildRejectedOnlyDraft,
  createUploadRecord,
  isUnknownUploadError,
  removeGrantScans,
  type FolderScanUpdate,
  type UploadDraft,
  type UploadRecord,
} from "./uploadRecords";
import { useStepAsideNotice, type StepAsidePublish, type StepAsideWithdraw } from "./useStepAsideNotice";

export type UploadFeedbackPublish = (
  message: string,
  icon?: "check" | "info" | "alert",
  action?: { label: string; onClick: () => void },
) => number | void;

export type { FolderScanUpdate, UploadDraft } from "./uploadRecords";

const rootTarget: UploadTarget = { id: null, name: zhCN.uploads.root };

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
  publishFeedback?: UploadFeedbackPublish;
  publishWhenFree?: StepAsidePublish;
  withdrawFeedback?: StepAsideWithdraw;
  openSegment: OpenSegment;
  showSegment: TransferSegmentControl["showSegment"];
  handleSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  setTransferNotice: Dispatch<SetStateAction<string | null>>;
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
  publishWhenFree,
  withdrawFeedback,
  openSegment,
  showSegment,
  handleSessionChanged,
  setTransferNotice,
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
    record?: UploadRecord;
  } | null>(null);

  const uploadPending = useRef<symbol | null>(null);
  const uploadOpener = useRef<HTMLElement | null>(null);
  const scanProgressRef = useRef<Map<string, FolderScanUpdate>>(new Map());
  const runningRecordsRef = useRef<Map<string, UploadRecord>>(new Map());
  const activePageRef = useRef(activePage);
  activePageRef.current = activePage;

  const notices = useStepAsideNotice({
    publishFeedback: publishFeedback
      ? (message, icon, action) => publishFeedback(message, icon, action)
      : undefined,
    publishWhenFree,
    withdrawFeedback,
  });
  const publishFeedbackRef = useRef(publishFeedback);
  publishFeedbackRef.current = publishFeedback;
  const noticesRef = useRef(notices);
  noticesRef.current = notices;
  const startUploadNotice = useCallback((message: string = zhCN.uploads.startingNotice, replaceKey?: number) => {
    if (replaceKey !== undefined) {
      noticesRef.current.withdraw(replaceKey);
    }
    const key = publishFeedbackRef.current?.(message, "info");
    return typeof key === "number" ? key : undefined;
  }, []);
  const dropIdleRef = useRef<() => void>(() => undefined);

  const draft = uploadDraft?.sessionId === sessionId ? uploadDraft : null;
  const confirming = draft !== null;
  const asking = confirming || uploadConflict !== null;
  const draftRef = useRef<UploadDraft | null>(draft);
  draftRef.current = draft;
  const uploadConflictRef = useRef(uploadConflict);
  uploadConflictRef.current = uploadConflict;

  useEffect(() => {
    for (const record of runningRecordsRef.current.values()) {
      noticesRef.current.withdraw(record.startNoticeKey);
      noticesRef.current.dismiss(record.attentionNoticeId);
    }
    runningRecordsRef.current.clear();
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
    if (asking) return;
    const opener = uploadOpener.current;
    uploadOpener.current = null;
    if (opener?.isConnected && !document.querySelector('[aria-modal="true"], dialog[open]')) {
      opener.focus({ preventScroll: true });
    }
  }, [asking]);

  /** Ends the open upload draft before anything is sent: the confirm and the conflict dialog close. */
  const closeUpload = useCallback(() => {
    const current = draftRef.current;
    if (current) {
      removeGrantScans(scanProgressRef.current, current.candidates.map((item) => item.sourceGrantId));
    }
    const conflict = uploadConflictRef.current;
    if (conflict) {
      removeGrantScans(scanProgressRef.current, conflict.draft.candidates.map((item) => item.sourceGrantId));
    }
    setUploadConflict(null);
    setUploadDraft(null);
    draftRef.current = null;
    setUploadError(null);
    setUploadAdmission(null);
    setChoosingUploadTarget(false);
    setUploadTargetOrigin(null);
  }, []);

  const reopenDraft = useCallback((nextDraft: UploadDraft, error: UploadError | null, admission: UploadAdmission | null): boolean => {
    // FT-3: never overwrite an open draft or conflict question.
    if (draftRef.current || uploadConflictRef.current) return false;
    setUploadDraft(nextDraft);
    draftRef.current = nextDraft;
    setUploadError(error);
    setUploadAdmission(admission);
    return true;
  }, []);

  const openConflictSurface = useCallback((conflict: { draft: UploadDraft; collisions: UploadCandidate[]; record?: UploadRecord }): boolean => {
    // FT-3: never replace an open draft or conflict question.
    if (draftRef.current || uploadConflictRef.current) return false;
    uploadConflictRef.current = conflict;
    uploadOpener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setUploadConflict(conflict);
    return true;
  }, []);

  const reportPickerError = useCallback((raw: unknown, expected: string) => {
    if (activeSessionIdRef.current !== expected) return;
    const error = parseTransferPortError(raw);
    if (error.code === "session_changed") handleSessionChanged(error, expected);
    else setUploadError(error);
  }, [activeSessionIdRef, handleSessionChanged]);

  const startPickerAction = useCallback(() => {
    if (uploadPending.current) return null;
    const token = Symbol();
    uploadPending.current = token;
    setUploadBusy(true);
    setUploadError(null);
    return token;
  }, []);

  const finishPickerAction = useCallback((token: symbol) => {
    if (uploadPending.current !== token) return;
    uploadPending.current = null;
    setUploadBusy(false);
    dropIdleRef.current();
  }, []);

  const pickUpload = useCallback(async (mode: UploadMode, reselect?: TransferTask) => {
    if (!sessionId || !uploadPort) return;
    const token = startPickerAction();
    if (!token) return;
    const openBefore = draftRef.current;
    if (!openBefore) uploadOpener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    try {
      const picked = await uploadPort.pickUploadSources({ mode, expectedSessionId: sessionId });
      if (activeSessionIdRef.current !== sessionId || picked.cancelled || picked.candidates.length === 0) return;
      const currentDraft = draftRef.current;
      const folderId = reselect ? reselect.targetFolderId ?? null
        : activePageRef.current === "files" ? currentFilesFolderId : null;
      let target = currentDraft?.target ?? rootTarget;
      if (!currentDraft && folderId && drivePort.getEntry) {
        const folder = await drivePort.getEntry({ expectedSessionId: sessionId, entryId: folderId });
        target = { id: folderId, name: folder.name };
      }
      if (activeSessionIdRef.current !== sessionId) return;
      const latestDraft = draftRef.current;
      const merged = applyCachedScans(mergeUploadCandidates(latestDraft?.candidates ?? [], picked.candidates));
      const nextDraft: UploadDraft = {
        sessionId,
        target,
        candidates: merged,
        large: Boolean(latestDraft?.large) || isLargeFolderDrop(merged),
      };
      setUploadDraft(nextDraft);
      draftRef.current = nextDraft;
      setUploadAdmission(null);
    } catch (error) {
      reportPickerError(error, sessionId);
    } finally {
      finishPickerAction(token);
    }
  }, [
    activeSessionIdRef,
    applyCachedScans,
    currentFilesFolderId,
    drivePort,
    finishPickerAction,
    reportPickerError,
    sessionId,
    startPickerAction,
    uploadPort,
  ]);

  const publishRecordAttention = useCallback((
    record: UploadRecord,
    message: string,
    kind: "error" | "partial",
    tone: "error" | "warning",
    onView: () => boolean,
  ) => {
    const id = noticesRef.current.attention({
      replaceKey: record.key,
      message,
      kind,
      tone,
      startKey: record.startNoticeKey,
      action: {
        label: zhCN.shell.app.view,
        onClick: () => {
          // FT-3: the record and its notice leave only when its surface really opened.
          if (!onView()) return;
          noticesRef.current.dismiss(record.attentionNoticeId);
          runningRecordsRef.current.delete(record.key);
        },
      },
    });
    record.attentionNoticeId = id;
    record.startNoticeKey = undefined;
  }, []);

  const runRecordEnqueue = useCallback(async (record: UploadRecord) => {
    if (!uploadPort) {
      runningRecordsRef.current.delete(record.key);
      return;
    }
    const { draft: submittedDraft, requestId } = record;
    try {
      const result = await uploadPort.enqueueUpload({
        expectedSessionId: submittedDraft.sessionId,
        requestId,
        targetFolderId: submittedDraft.target.id,
        sourceGrantIds: submittedDraft.candidates.map((item) => item.sourceGrantId),
      });
      if (activeSessionIdRef.current !== submittedDraft.sessionId) {
        runningRecordsRef.current.delete(record.key);
        return;
      }
      removeGrantScans(scanProgressRef.current, record.grantIds);
      const folders = (result.folders ?? [])
        .map((item) => parseUploadFolderJob(item))
        .filter((job): job is UploadFolderJob => job !== null);
      if (folders.length > 0) onFoldersEnqueued?.(folders);
      const acceptedTotal = result.acceptedCount + folders.length;
      if (acceptedTotal > 0 && result.rejectedCount === 0) {
        runningRecordsRef.current.delete(record.key);
        const message = zhCN.uploads.acceptedAnnouncement(acceptedTotal);
        announceApp(message);
        noticesRef.current.succeed(message, record.startNoticeKey, {
          label: zhCN.shell.app.view,
          onClick: () => openSegment("upload", "all"),
        });
        setTransferNotice(null);
        if (activePageRef.current === record.originPage) {
          showSegment("upload", "all");
        }
        return;
      }
      if (acceptedTotal > 0 && result.rejectedCount > 0) {
        const followUp = buildRejectedOnlyDraft(submittedDraft, result);
        record.kind = "partial";
        record.admission = result;
        publishRecordAttention(
          record,
          zhCN.uploads.partialNotice(acceptedTotal, result.rejectedCount),
          "partial",
          "warning",
          () => reopenDraft(followUp, null, result),
        );
        return;
      }
      record.kind = "failed";
      record.admission = result;
      const keepDraft: UploadDraft = { ...submittedDraft, requestId, error: null, admission: result };
      publishRecordAttention(
        record,
        zhCN.uploads.rejectedAllNotice(result.rejectedCount || submittedDraft.candidates.length),
        "error",
        "error",
        () => reopenDraft(keepDraft, null, result),
      );
    } catch (raw) {
      if (activeSessionIdRef.current !== submittedDraft.sessionId) {
        runningRecordsRef.current.delete(record.key);
        return;
      }
      removeGrantScans(scanProgressRef.current, record.grantIds);
      const error = parseTransferPortError(raw);
      if (isSessionChangedError(error)) {
        noticesRef.current.withdraw(record.startNoticeKey);
        runningRecordsRef.current.delete(record.key);
        handleSessionChanged(error, submittedDraft.sessionId);
        return;
      }
      const unknown = isUnknownUploadError(error);
      record.kind = unknown ? "unknown" : "failed";
      record.error = error;
      const keepDraft: UploadDraft = { ...submittedDraft, requestId, error, admission: null };
      const reason = resolveMessage(error.messageKey);
      const firstName = submittedDraft.candidates[0]?.displayName ?? "";
      const total = submittedDraft.candidates.length;
      const message = unknown
        ? (total <= 1 ? zhCN.uploads.enqueueUnknownOne(firstName, reason) : zhCN.uploads.enqueueUnknownMany(firstName, total, reason))
        : (total <= 1 ? zhCN.uploads.enqueueFailedOne(firstName, reason) : zhCN.uploads.enqueueFailedMany(firstName, total, reason));
      publishRecordAttention(
        record,
        message,
        unknown ? "partial" : "error",
        unknown ? "warning" : "error",
        () => reopenDraft(keepDraft, error, null),
      );
    }
  }, [
    activeSessionIdRef,
    announceApp,
    handleSessionChanged,
    onFoldersEnqueued,
    openSegment,
    publishRecordAttention,
    reopenDraft,
    setTransferNotice,
    showSegment,
    uploadPort,
  ]);

  const checkCollisions = useCallback(async (submittedDraft: UploadDraft): Promise<UploadCandidate[]> => {
    const collisions: UploadCandidate[] = [];
    if (namesTaken) {
      try {
        for (let start = 0; start < submittedDraft.candidates.length; start += 500) {
          const chunk = submittedDraft.candidates.slice(start, start + 500);
          const result = await namesTaken({
            expectedSessionId: submittedDraft.sessionId,
            parentId: submittedDraft.target.id,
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
        return [];
      }
      return collisions;
    }
    try {
      const page = await drivePort.listDirectory({
        parentId: submittedDraft.target.id,
        expectedSessionId: submittedDraft.sessionId,
        localOnly: true,
      });
      const existingNames = new Set(page.items.map((item) => item.name));
      return submittedDraft.candidates.filter((candidate) => existingNames.has(candidate.displayName));
    } catch {
      return [];
    }
  }, [drivePort, namesTaken]);

  const confirmUpload = useCallback(() => {
    const submitted = draftRef.current;
    const isLarge = Boolean(submitted?.large) || (submitted ? isLargeFolderDrop(submitted.candidates) : false);
    if (!submitted || !uploadPort || submitted.candidates.length === 0 || (!isLarge && submitted.candidates.every((item) => item.fileCount === 0))) {
      return;
    }
    const requestId = submitted.requestId ?? newRequestId();
    const record = createUploadRecord(submitted, requestId, activePageRef.current);
    runningRecordsRef.current.set(record.key, record);

    // Clear the open draft synchronously so the dialog closes in this frame and
    // any subsequent pick/drop starts a separate draft.
    draftRef.current = null;
    setUploadDraft(null);
    setUploadError(null);
    setUploadAdmission(null);
    setChoosingUploadTarget(false);
    setUploadTargetOrigin(null);
    record.startNoticeKey = startUploadNotice();

    void (async () => {
      const collisions = await checkCollisions(record.draft);
      if (activeSessionIdRef.current !== record.draft.sessionId) {
        noticesRef.current.withdraw(record.startNoticeKey);
        runningRecordsRef.current.delete(record.key);
        return;
      }
      if (collisions.length > 0) {
        record.kind = "conflict";
        record.collisions = collisions;
        const canOpenNow =
          activePageRef.current === record.originPage &&
          !draftRef.current &&
          !uploadConflictRef.current &&
          !document.querySelector('[aria-modal="true"], dialog[open]');
        if (canOpenNow) {
          noticesRef.current.withdraw(record.startNoticeKey);
          record.startNoticeKey = undefined;
          openConflictSurface({ draft: record.draft, collisions, record });
        } else {
          publishRecordAttention(
            record,
            zhCN.uploads.conflictPendingNotice,
            "partial",
            "warning",
            () => openConflictSurface({ draft: record.draft, collisions, record }),
          );
        }
        return;
      }
      await runRecordEnqueue(record);
    })();
  }, [activeSessionIdRef, checkCollisions, openConflictSurface, publishRecordAttention, runRecordEnqueue, uploadPort]);

  const resolveUploadConflict = useCallback((choice: "cancel" | "keepBoth" | "skip") => {
    const conflict = uploadConflictRef.current;
    if (!conflict) return;
    setUploadConflict(null);
    uploadConflictRef.current = null;
    if (conflict.record) {
      runningRecordsRef.current.delete(conflict.record.key);
    }
    if (choice === "cancel") {
      removeGrantScans(scanProgressRef.current, conflict.draft.candidates.map((item) => item.sourceGrantId));
      return;
    }
    if (choice === "keepBoth") {
      const requestId = conflict.draft.requestId ?? newRequestId();
      const record = createUploadRecord(conflict.draft, requestId, activePageRef.current);
      runningRecordsRef.current.set(record.key, record);
      record.startNoticeKey = startUploadNotice();
      void runRecordEnqueue(record);
      return;
    }
    const colliding = new Set(conflict.collisions.map((item) => item.sourceGrantId));
    const remaining = conflict.draft.candidates.filter((item) => !colliding.has(item.sourceGrantId));
    const isLarge = Boolean(conflict.draft.large) || isLargeFolderDrop(remaining);
    if (remaining.length === 0 || (!isLarge && remaining.every((item) => item.fileCount === 0))) {
      removeGrantScans(scanProgressRef.current, conflict.draft.candidates.map((item) => item.sourceGrantId));
      publishFeedback?.(zhCN.uploads.conflict.allSkipped, "info");
      return;
    }
    removeGrantScans(scanProgressRef.current, [...colliding]);
    const nextDraft: UploadDraft = { ...conflict.draft, candidates: remaining, requestId: newRequestId() };
    const record = createUploadRecord(nextDraft, nextDraft.requestId!, activePageRef.current);
    runningRecordsRef.current.set(record.key, record);
    record.startNoticeKey = startUploadNotice();
    void runRecordEnqueue(record);
  }, [publishFeedback, runRecordEnqueue]);

  // TRF-DD03 + LUP-B10 + F5 + LC-134: a drop during an open confirm dialog merges into the draft;
  // during a conflict dialog it is refused with a notice. When another start is running, return
  // "busy" so `useDropQueue` holds this answer first-come-first-served until idle.
  const dropUpload = useCallback(async (
    event: UploadDroppedEvent,
    target: UploadTarget,
    startNoticeKey?: number,
  ): Promise<DropHandleResult> => {
    if (!sessionId || !uploadPort || !dropPort) {
      noticesRef.current.withdraw(startNoticeKey);
      return "handled";
    }
    if (event.error) {
      noticesRef.current.withdraw(startNoticeKey);
      reportPickerError(event.error, sessionId);
      return "handled";
    }
    if (uploadConflictRef.current) {
      noticesRef.current.withdraw(startNoticeKey);
      const message = zhCN.uploads.drop.busyConflict;
      announceApp(message);
      publishFeedback?.(message, "info");
      return "handled";
    }
    const token = startPickerAction();
    if (!token) {
      return "busy";
    }
    try {
      const taken = await dropPort.takeDroppedSources({ expectedSessionId: sessionId, dropId: event.dropId });
      if (activeSessionIdRef.current !== sessionId || taken.candidates.length === 0) {
        noticesRef.current.withdraw(startNoticeKey);
        return "handled";
      }
      const candidates = applyCachedScans(taken.candidates);
      const existingDraft = draftRef.current;
      if (existingDraft && existingDraft.sessionId === sessionId) {
        noticesRef.current.withdraw(startNoticeKey);
        const merged = mergeUploadCandidates(existingDraft.candidates, candidates);
        const nextDraft: UploadDraft = {
          ...existingDraft,
          candidates: merged,
          requestId: undefined,
          large: Boolean(existingDraft.large) || isLargeFolderDrop(merged),
        };
        setUploadDraft(nextDraft);
        draftRef.current = nextDraft;
        setUploadAdmission(null);
        return "handled";
      }
      if (isLargeFolderDrop(candidates)) {
        noticesRef.current.withdraw(startNoticeKey);
        uploadOpener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        const nextDraft: UploadDraft = { sessionId, target, candidates, large: true };
        setUploadDraft(nextDraft);
        draftRef.current = nextDraft;
        setUploadAdmission(null);
        return "handled";
      }
      const nextDraft: UploadDraft = { sessionId, target, candidates, requestId: newRequestId() };
      const record = createUploadRecord(nextDraft, nextDraft.requestId!, activePageRef.current);
      runningRecordsRef.current.set(record.key, record);
      record.startNoticeKey = startUploadNotice(zhCN.uploads.startingNotice, startNoticeKey);
      void runRecordEnqueue(record);
      return "handled";
    } catch (error) {
      noticesRef.current.withdraw(startNoticeKey);
      reportPickerError(error, sessionId);
      return "handled";
    } finally {
      finishPickerAction(token);
    }
  }, [
    activeSessionIdRef,
    announceApp,
    applyCachedScans,
    dropPort,
    finishPickerAction,
    publishFeedback,
    reportPickerError,
    runRecordEnqueue,
    sessionId,
    startPickerAction,
    startUploadNotice,
    uploadPort,
  ]);

  const startReadingNotice = useCallback(
    () => startUploadNotice(zhCN.uploads.drop.readingNotice),
    [startUploadNotice],
  );
  const withdrawDropNotice = useCallback((key: number | undefined) => {
    noticesRef.current.withdraw(key);
  }, []);
  const { claimDrop, notifyIdle } = useDropQueue({
    sessionId,
    dropPort,
    onStartNotice: startReadingNotice,
    onWithdrawNotice: withdrawDropNotice,
    onHandleDrop: dropUpload,
  });
  dropIdleRef.current = notifyIdle;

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
    claimDrop,
    dropUpload,
    applyFolderScan,
  };
}

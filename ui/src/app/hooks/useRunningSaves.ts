import { useCallback, useEffect, useRef, useState } from "react";
import { useOptionalFeedback, type IconName } from "../../components";
import type { CloudAdmissionItem, CloudTarget } from "../../domain/cloud";
import { newRequestId } from "../../domain/id";
import type { ClipShareCardPort } from "../../features/clipboard";
import type { CloudPort } from "../../features/cloud-downloads";
import type { DrivePort } from "../../features/files";
import type { SharePort } from "../../features/shares";
import { zhCN } from "../../locales/zh-CN";
import {
  classifyLinksError,
  classifyLinksResult,
  classifyShareError,
  classifyShareGrantResult,
  classifySharePageResult,
  describeActionError,
  isSuccessOutcome,
  linksNoticeMessage,
  mergeShareSaveOutcomes,
  nextIdsForAttempt,
  sameSharePageSave,
  saveAnnouncementCounts,
  shareNoticeMessage,
  shareSaveFailureText,
  type LinkSaveLine,
  type LinksSaveOutcome,
  type PendingShareMove,
  type PendingSharePageSave,
  type RunningSaveRecord,
  type SaveOutcome,
  type ShareSaveOutcome,
} from "./runningSaveState";

const SAVE_VIEW_ACTION = zhCN.clipboard.saveViewAction;
const SHARE_SAVING_TOAST = zhCN.clipboard.shareSavingToast;
const LINKS_SAVING_TOAST = zhCN.clipboard.linksSavingToast;
const OPEN_FOLDER_ACTION = zhCN.clipboard.shareOpenFolder;
const VIEW_CLOUD_TASKS_ACTION = zhCN.clipboard.viewCloudTasks;

export interface UseRunningSavesOptions {
  sessionId: string | null;
  clipSharePort?: ClipShareCardPort;
  sharePort?: SharePort;
  cloudPort?: CloudPort;
  moveEntries?: DrivePort["moveEntries"];
  activeShareCode?: string | null;
  publishToast: (
    message: string,
    icon?: IconName,
    action?: { label: string; onClick: () => void },
    onDone?: () => void,
  ) => number;
  /** SR-2: FIFO success toast owned by `useAppFeedback`. */
  publishWhenFree?: (
    message: string,
    icon?: IconName,
    action?: { label: string; onClick: () => void },
  ) => number;
  withdrawToast: (key: number) => void;
  onOpenFolder: (folderId: string | null, folderName: string) => void;
  onOpenCloudTasks: (taskIds: (string | null)[]) => void;
  onOpenShareCode?: (input: { shareCode: string; passcode: string | null }) => void;
  onContentRevision: () => void;
  onCloudCreated: (items: CloudAdmissionItem[]) => void;
  announceSave?: (input: { topic: "share_save" | "cloud_add"; done: number; failed: number }) => void;
}

// reuse-ignore: owns the running saves above the pages; BatchResultNotice only draws the rows of one result.
export function useRunningSaves({
  sessionId,
  clipSharePort,
  sharePort,
  cloudPort,
  moveEntries,
  activeShareCode = null,
  publishToast,
  publishWhenFree,
  withdrawToast,
  onOpenFolder,
  onOpenCloudTasks,
  onOpenShareCode,
  onContentRevision,
  onCloudCreated,
  announceSave,
}: UseRunningSavesOptions) {
  const feedback = useOptionalFeedback();
  const [records, setRecords] = useState<RunningSaveRecord[]>([]);
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const recordsRef = useRef<RunningSaveRecord[]>([]);
  recordsRef.current = records;
  const epochRef = useRef(0);
  const sessionRef = useRef<string | null>(sessionId);
  const inFlightRef = useRef<Set<string>>(new Set());
  const toastKeysRef = useRef<Map<string, number>>(new Map());
  const activeShareCodeRef = useRef<string | null>(activeShareCode);
  activeShareCodeRef.current = activeShareCode;

  const lastingIdsRef = useRef<Map<string, number>>(new Map());

  const updateRecords = useCallback((updater: (prev: RunningSaveRecord[]) => RunningSaveRecord[]) => {
    recordsRef.current = updater(recordsRef.current);
    setRecords(updater);
  }, []);

  const publishLastingTracked = useCallback((record: RunningSaveRecord, outcome: SaveOutcome) => {
    if (!feedback) return;
    if (record.surface === "share-page" && record.shareInput?.mode === "code"
      && activeShareCodeRef.current === record.shareInput.shareCode) {
      return;
    }
    const targetName = record.shareInput?.target.name ?? "";
    // The surface is gone by now: a bare reason would not say what it is about.
    const title = record.shareInput?.mode === "grant" ? record.shareInput.title : null;
    const nothingSaved = outcome.status === "failed" || outcome.status === "passcode" || outcome.status === "unavailable";
    const shareText = outcome.kind === "share" ? shareNoticeMessage(outcome, targetName) : "";
    const baseMessage = outcome.kind === "share"
      ? nothingSaved ? zhCN.clipboard.shareNotSaved(title, shareText) : shareText
      : linksNoticeMessage(outcome);
    const message = ((outcome.kind === "share"
      && (outcome.status === "move_failed" || outcome.status === "unknown"))
      || (outcome.kind === "links" && outcome.status === "unknown"))
      && outcome.errorMessage
      ? `${baseMessage}（${outcome.errorMessage}）`
      : baseMessage;
    const kind = outcome.status === "partial" || outcome.status === "unknown" || outcome.status === "move_failed"
      ? "partial"
      : "error";
    const tone = kind === "partial" ? "warning" : "error";
    const id = feedback.publish({
      kind,
      tone,
      message,
      region: "app",
      replaceKey: record.key,
      action: {
        label: SAVE_VIEW_ACTION,
        onClick: () => {
          if (record.surface === "share-page" && record.shareInput?.mode === "code" && onOpenShareCode) {
            onOpenShareCode({ shareCode: record.shareInput.shareCode, passcode: record.shareInput.passcode });
            return;
          }
          setActiveKey(record.key);
        },
      },
    });
    lastingIdsRef.current.set(record.key, id);
  }, [feedback, onOpenShareCode]);

  const clearLasting = useCallback((key: string) => {
    const id = lastingIdsRef.current.get(key);
    if (id !== undefined) {
      lastingIdsRef.current.delete(key);
      feedback?.dismiss(id);
    }
  }, [feedback]);

  const withdrawStartToast = useCallback((key: string) => {
    const startKey = toastKeysRef.current.get(key);
    if (startKey !== undefined) {
      toastKeysRef.current.delete(key);
      withdrawToast(startKey);
    }
  }, [withdrawToast]);

  const showSuccess = useCallback((
    key: string,
    message: string,
    action?: { label: string; onClick: () => void },
  ) => {
    withdrawStartToast(key);
    if (publishWhenFree) publishWhenFree(message, "check", action);
    else publishToast(message, "check", action);
  }, [publishToast, publishWhenFree, withdrawStartToast]);

  // SR-7: shared start path across all three save entry points.
  const beginRecord = useCallback((
    record: RunningSaveRecord,
    toastMessage: string,
    clearActive: boolean,
  ) => {
    clearLasting(record.key);
    if (clearActive) {
      setActiveKey((prev) => (prev === record.key ? null : prev));
    }
    updateRecords((prev) => [...prev.filter((r) => r.key !== record.key), record]);
    const toastKey = publishToast(toastMessage, "download");
    toastKeysRef.current.set(record.key, toastKey);
  }, [clearLasting, publishToast, updateRecords]);

  // R5: sync lasting notice when entering/leaving a share page.
  useEffect(() => {
    for (const record of recordsRef.current) {
      if (record.surface !== "share-page" || record.shareInput?.mode !== "code" || !record.result) continue;
      if (isSuccessOutcome(record.result)) continue;
      if (activeShareCode === record.shareInput.shareCode) {
        clearLasting(record.key);
      } else if (!lastingIdsRef.current.has(record.key)) {
        publishLastingTracked(record, record.result);
      }
    }
  }, [activeShareCode, clearLasting, publishLastingTracked]);

  // R1: session change drops all records (including queued share saves) and ignores late answers.
  useEffect(() => {
    if (sessionRef.current === sessionId) return;
    sessionRef.current = sessionId;
    epochRef.current += 1;
    inFlightRef.current.clear();
    for (const toastKey of toastKeysRef.current.values()) withdrawToast(toastKey);
    toastKeysRef.current.clear();
    for (const id of lastingIdsRef.current.values()) feedback?.dismiss(id);
    lastingIdsRef.current.clear();
    recordsRef.current = [];
    setRecords([]);
    setActiveKey(null);
  }, [sessionId, withdrawToast, feedback]);

  const dispatchSharePageRef = useRef<(
    key: string,
    epoch: number,
    input: PendingSharePageSave,
    ids: { requestId: string; operationIds: Record<number, string> },
    existingResult: ShareSaveOutcome | null,
    remainingQueue: PendingSharePageSave[],
  ) => void>(() => undefined);

  const finishRecord = useCallback((
    key: string,
    epoch: number,
    outcome: SaveOutcome,
    options?: { whole?: boolean; announceCounts?: { done: number; failed: number } },
  ) => {
    if (epochRef.current !== epoch) return;
    const current = recordsRef.current.find((r) => r.key === key);
    if (!current) {
      inFlightRef.current.delete(key);
      return;
    }

    const whole = options?.whole === true;
    const counts = options?.announceCounts ?? saveAnnouncementCounts(outcome);
    if (counts.done > 0 || counts.failed > 0) {
      announceSave?.({
        topic: outcome.kind === "share" ? "share_save" : "cloud_add",
        done: counts.done,
        failed: counts.failed,
      });
    }

    if (outcome.kind === "share" && outcome.savedCount > 0 && !whole) {
      onContentRevision();
    }
    if (outcome.kind === "links" && outcome.items.some((item) => item.outcome === "confirmed")) {
      onCloudCreated(outcome.items);
    }

    // SR-1: if more share-page orders are waiting for this share, merge results and run the next one.
    const nextQueued = current.surface === "share-page" ? current.queuedShareSaves?.[0] : undefined;
    if (nextQueued && outcome.kind === "share") {
      const remainingQueue = current.queuedShareSaves?.slice(1) ?? [];
      const merged = whole
        ? outcome
        : mergeShareSaveOutcomes(
            current.result?.kind === "share" ? current.result : null,
            outcome,
          );
      if (isSuccessOutcome(outcome)) {
        const targetName = current.shareInput?.target.name ?? "";
        const landed = outcome.landedFolder ?? current.shareInput?.target ?? null;
        showSuccess(
          key,
          shareNoticeMessage(outcome, targetName),
          landed ? { label: OPEN_FOLDER_ACTION, onClick: () => onOpenFolder(landed.id, landed.name) } : undefined,
        );
      } else {
        withdrawStartToast(key);
      }
      dispatchSharePageRef.current(
        key,
        epoch,
        nextQueued,
        nextIdsForAttempt(null, null, newRequestId, [0]),
        merged.status === "saved" ? null : merged,
        remainingQueue,
      );
      return;
    }

    inFlightRef.current.delete(key);

    const finalOutcome: SaveOutcome = !whole && outcome.kind === "share" && current.result?.kind === "share"
      ? mergeShareSaveOutcomes(current.result, outcome)
      : outcome;

    if (isSuccessOutcome(finalOutcome)) {
      clearLasting(key);
      const targetName = current.shareInput?.target.name ?? "";
      if (finalOutcome.kind === "share") {
        const landed = finalOutcome.landedFolder ?? current.shareInput?.target ?? null;
        showSuccess(
          key,
          shareNoticeMessage(finalOutcome, targetName),
          landed ? { label: OPEN_FOLDER_ACTION, onClick: () => onOpenFolder(landed.id, landed.name) } : undefined,
        );
      } else {
        const ids = finalOutcome.items.filter((item) => item.outcome === "confirmed").map((item) => item.taskId);
        showSuccess(
          key,
          zhCN.clipboard.addedTitle,
          { label: VIEW_CLOUD_TASKS_ACTION, onClick: () => onOpenCloudTasks(ids) },
        );
      }
      updateRecords((prev) => prev.filter((r) => r.key !== key));
      setActiveKey((prev) => (prev === key ? null : prev));
      return;
    }

    if (isSuccessOutcome(outcome) && outcome.kind === "share") {
      const targetName = current.shareInput?.target.name ?? "";
      const landed = outcome.landedFolder ?? current.shareInput?.target ?? null;
      showSuccess(
        key,
        shareNoticeMessage(outcome, targetName),
        landed ? { label: OPEN_FOLDER_ACTION, onClick: () => onOpenFolder(landed.id, landed.name) } : undefined,
      );
    } else {
      withdrawStartToast(key);
    }

    const updated: RunningSaveRecord = {
      ...current,
      state: "attention",
      result: finalOutcome,
      queuedShareSaves: undefined,
    };
    updateRecords((prev) => prev.map((r) => (r.key === key ? updated : r)));
    publishLastingTracked(updated, finalOutcome);
  }, [
    announceSave,
    clearLasting,
    onCloudCreated,
    onContentRevision,
    onOpenCloudTasks,
    onOpenFolder,
    publishLastingTracked,
    showSuccess,
    updateRecords,
    withdrawStartToast,
  ]);

  const dispatchSharePage = useCallback((
    key: string,
    epoch: number,
    input: PendingSharePageSave,
    ids: { requestId: string; operationIds: Record<number, string> },
    existingResult: ShareSaveOutcome | null,
    remainingQueue: PendingSharePageSave[],
  ) => {
    if (!sessionId || !sharePort?.save) {
      inFlightRef.current.delete(key);
      return;
    }
    const previous = input.previous ?? [];
    const record: RunningSaveRecord = {
      key,
      kind: "share",
      surface: "share-page",
      sessionId,
      state: "running",
      requestId: ids.requestId,
      operationIds: ids.operationIds,
      shareInput: {
        mode: "code",
        shareCode: input.shareCode,
        passcode: input.passcode,
        itemIds: input.itemIds,
        itemNames: input.itemNames,
        target: input.target,
        previous,
      },
      queuedShareSaves: remainingQueue,
      result: existingResult,
      createdAt: Date.now(),
    };
    beginRecord(record, SHARE_SAVING_TOAST, false);
    void sharePort
      .save({
        expectedSessionId: sessionId,
        requestId: ids.requestId,
        shareCode: input.shareCode,
        passcode: input.passcode,
        itemIds: input.itemIds,
        itemNames: input.itemNames,
        targetFolderId: input.target.id,
      })
      .then(
        (res) => {
          const done = res.results.filter((item) => item.outcome === "succeeded").length;
          const failedRows = res.results.filter((item) => item.outcome !== "succeeded").length;
          const failed = res.moveFailed && failedRows === 0 ? 1 : failedRows;
          finishRecord(
            key,
            epoch,
            classifySharePageResult(res, previous, input.itemIds, input.target),
            { announceCounts: { done, failed } },
          );
        },
        (err) => finishRecord(
          key,
          epoch,
          classifyShareError(err, input.itemIds, input.itemNames, previous),
          { announceCounts: { done: 0, failed: Math.max(1, input.itemIds.length) } },
        ),
      );
  }, [beginRecord, finishRecord, sessionId, sharePort]);
  dispatchSharePageRef.current = dispatchSharePage;

  const startShareGrantSave = useCallback((input: {
    key?: string;
    grantId: string;
    title: string | null;
    itemCount: number | null;
    sizeBytes: number | null;
    passcode: string | null;
    target: CloudTarget;
    stayInShared: boolean;
  }): string | null => {
    if (!sessionId || !clipSharePort) return null;
    const key = input.key ?? `share-grant:${input.grantId}`;
    if (inFlightRef.current.has(key)) return key;
    inFlightRef.current.add(key);

    const existing = recordsRef.current.find((r) => r.key === key);
    const ids = nextIdsForAttempt(
      existing ? { requestId: existing.requestId, operationIds: existing.operationIds } : null,
      existing?.result?.status ?? null,
      newRequestId,
      [0],
    );
    const record: RunningSaveRecord = {
      key,
      kind: "share",
      surface: "clipboard-share",
      sessionId,
      state: "running",
      requestId: ids.requestId,
      operationIds: ids.operationIds,
      shareInput: {
        mode: "grant",
        grantId: input.grantId,
        title: input.title,
        itemCount: input.itemCount,
        sizeBytes: input.sizeBytes,
        passcode: input.passcode,
        target: input.target,
        stayInShared: input.stayInShared,
      },
      result: null,
      createdAt: Date.now(),
    };
    beginRecord(record, SHARE_SAVING_TOAST, true);

    const epoch = epochRef.current;
    void clipSharePort
      .saveShare({
        grantId: input.grantId,
        passcode: input.passcode ?? undefined,
        targetFolderId: input.stayInShared ? null : input.target.id,
        stayInShared: input.stayInShared,
        requestId: ids.requestId,
        expectedSessionId: sessionId,
      })
      .then(
        (res) => finishRecord(key, epoch, classifyShareGrantResult(res)),
        (err) => finishRecord(key, epoch, classifyShareError(err)),
      );
    return key;
  }, [beginRecord, clipSharePort, finishRecord, sessionId]);

  const startSharePageSave = useCallback((input: PendingSharePageSave): string | null => {
    if (!sessionId || !sharePort?.save || input.itemIds.length === 0) return null;
    const key = `share-page:${input.shareCode}`;
    const existing = recordsRef.current.find((r) => r.key === key);
    if (inFlightRef.current.has(key) && existing?.shareInput?.mode === "code") {
      if (sameSharePageSave(existing.shareInput, input)) return key;
      const queued = existing.queuedShareSaves ?? [];
      if (queued.some((item) => sameSharePageSave(item, input))) return key;
      updateRecords((prev) => prev.map((r) => (
        r.key === key
          ? { ...r, queuedShareSaves: [...(r.queuedShareSaves ?? []), input] }
          : r
      )));
      return key;
    }

    inFlightRef.current.add(key);
    const ids = nextIdsForAttempt(
      existing ? { requestId: existing.requestId, operationIds: existing.operationIds } : null,
      existing?.result?.status ?? null,
      newRequestId,
      [0],
    );
    const preservedResult = existing?.result?.kind === "share" ? existing.result : null;
    dispatchSharePage(key, epochRef.current, input, ids, preservedResult, []);
    return key;
  }, [dispatchSharePage, sessionId, sharePort, updateRecords]);

  const startLinksSave = useCallback((input: {
    key?: string;
    surface: "magnet-card" | "cloud-create";
    target: CloudTarget;
    lines: Omit<LinkSaveLine, "operationId">[];
    hit?: { kind: "magnet" | "ed2k" | "thunder" | "ftp"; grantId: string; fingerprint: string; displayName: string };
  }): string | null => {
    if (!sessionId || !cloudPort || input.lines.length === 0) return null;
    const key = input.key ?? (input.hit ? `link:${input.hit.grantId}` : `links:${newRequestId()}`);
    if (inFlightRef.current.has(key)) return key;
    inFlightRef.current.add(key);

    const existing = recordsRef.current.find((r) => r.key === key);
    const indexes = input.lines.map((l) => l.index);
    const ids = nextIdsForAttempt(
      existing ? { requestId: existing.requestId, operationIds: existing.operationIds } : null,
      existing?.result?.status ?? null,
      newRequestId,
      indexes,
    );
    const lines: LinkSaveLine[] = input.lines.map((line) => ({
      ...line,
      operationId: ids.operationIds[line.index] ?? `${ids.requestId}-${line.index}`,
    }));
    const record: RunningSaveRecord = {
      key,
      kind: "links",
      surface: input.surface,
      sessionId,
      state: "running",
      requestId: ids.requestId,
      operationIds: ids.operationIds,
      linksInput: {
        target: input.target,
        lines,
        hit: input.hit,
      },
      result: null,
      createdAt: Date.now(),
    };
    beginRecord(record, LINKS_SAVING_TOAST, true);

    const epoch = epochRef.current;
    void cloudPort
      .createTasks({
        expectedSessionId: sessionId,
        requestId: ids.requestId,
        targetFolderId: input.target.id,
        lines: lines.map((line) => ({
          index: line.index,
          kind: line.kind,
          ...(line.grantId ? { grantId: line.grantId } : { text: line.text }),
          operationId: line.operationId,
        })),
      })
      .then(
        (items) => finishRecord(key, epoch, classifyLinksResult(items)),
        (err) => finishRecord(key, epoch, classifyLinksError(err, lines)),
      );
    return key;
  }, [beginRecord, cloudPort, finishRecord, sessionId]);

  const recordShareFailureReason = useCallback((
    key: string,
    epoch: number,
    code: string | null,
    message: string,
    overrideOutcome?: Partial<ShareSaveOutcome>,
  ) => {
    if (epochRef.current !== epoch) return;
    const current = recordsRef.current.find((r) => r.key === key);
    if (!current || current.result?.kind !== "share") {
      inFlightRef.current.delete(key);
      return;
    }
    const updatedOutcome: ShareSaveOutcome = {
      ...current.result,
      ...overrideOutcome,
      errorCode: code,
      errorMessage: message,
    };
    const nextQueued = current.surface === "share-page" ? current.queuedShareSaves?.[0] : undefined;
    if (nextQueued) {
      const remainingQueue = current.queuedShareSaves?.slice(1) ?? [];
      inFlightRef.current.add(key);
      dispatchSharePageRef.current(
        key,
        epoch,
        nextQueued,
        nextIdsForAttempt(null, null, newRequestId, [0]),
        updatedOutcome,
        remainingQueue,
      );
      return;
    }
    inFlightRef.current.delete(key);
    const updated: RunningSaveRecord = {
      ...current,
      state: "attention",
      result: updatedOutcome,
      queuedShareSaves: undefined,
    };
    updateRecords((prev) => prev.map((r) => (r.key === key ? updated : r)));
    publishLastingTracked(updated, updatedOutcome);
  }, [publishLastingTracked, updateRecords]);

  const retryShareMove = useCallback(async (key: string) => {
    const current = recordsRef.current.find((r) => r.key === key);
    if (!current || !sessionId || !moveEntries || current.result?.kind !== "share" || !current.shareInput) return;
    const moves: PendingShareMove[] = current.result.pendingMoves && current.result.pendingMoves.length > 0
      ? current.result.pendingMoves
      : current.result.createdIds.length > 0
        ? [{ ids: current.result.createdIds, target: current.shareInput.target }]
        : [];
    if (moves.length === 0) return;
    if (inFlightRef.current.has(key)) return;
    inFlightRef.current.add(key);
    const epoch = epochRef.current;

    const remainingMoves: PendingShareMove[] = [];
    let lastTarget = current.shareInput.target;
    let firstCode: string | null = null;
    let firstMessage: string | null = null;
    let movedAny = false;

    for (const move of moves) {
      try {
        const result = await moveEntries({
          expectedSessionId: sessionId,
          requestId: newRequestId(),
          entryIds: move.ids,
          targetFolderId: move.target.id,
        });
        if (epochRef.current !== epoch) return;
        const moved = result.results.length === move.ids.length
          && move.ids.every((id) => result.results.filter((item) => (
            item.entryId === id && item.outcome === "succeeded"
          )).length === 1);
        if (moved) {
          movedAny = true;
          lastTarget = move.target;
        } else {
          remainingMoves.push(move);
          if (firstMessage === null) {
            firstCode = result.results.find((item) => item.outcome !== "succeeded" && item.code)?.code ?? null;
            firstMessage = shareSaveFailureText(firstCode);
          }
        }
      } catch (err) {
        if (epochRef.current !== epoch) return;
        remainingMoves.push(move);
        if (firstMessage === null) {
          const described = describeActionError(err, zhCN.clipboard.shareSaveFailed);
          firstCode = described.code;
          firstMessage = described.message;
        }
      }
    }

    if (epochRef.current !== epoch) return;
    if (movedAny) onContentRevision();

    if (remainingMoves.length === 0) {
      const { failedCount, unknownCount, savedCount } = current.result;
      const nextStatus: ShareSaveOutcome["status"] = unknownCount > 0
        ? "unknown"
        : failedCount > 0 && savedCount === 0
          ? "failed"
          : failedCount > 0
            ? "partial"
            : "saved";
      finishRecord(
        key,
        epoch,
        {
          ...current.result,
          status: nextStatus,
          moveFailed: false,
          createdIds: [],
          pendingMoves: [],
          landedFolder: lastTarget,
          errorMessage: nextStatus === "saved" ? null : current.result.errorMessage,
        },
        { whole: true, announceCounts: { done: 0, failed: 0 } },
      );
      return;
    }

    recordShareFailureReason(
      key,
      epoch,
      firstCode,
      firstMessage ?? zhCN.clipboard.shareSaveFailed,
      {
        pendingMoves: remainingMoves,
        createdIds: remainingMoves.flatMap((move) => move.ids),
        moveFailed: true,
      },
    );
  }, [finishRecord, moveEntries, onContentRevision, recordShareFailureReason, sessionId]);

  const reconcileSharePage = useCallback(async (key: string) => {
    const current = recordsRef.current.find((r) => r.key === key);
    if (!current || !sessionId || !sharePort?.reconcile || current.result?.kind !== "share") return;
    const receipt = current.result.receipt;
    if (!receipt || inFlightRef.current.has(key)) return;
    inFlightRef.current.add(key);
    const epoch = epochRef.current;
    try {
      const outcome = await sharePort.reconcile({ expectedSessionId: sessionId, mutationReceiptId: receipt });
      if (epochRef.current !== epoch) return;
      const prevResults = current.result.results ?? [];
      const observed = new Map(outcome.results.map((item) => [item.entryId, item]));
      const merged = prevResults.map((item) => observed.get(item.entryId) ?? item);
      let newlyDone = 0;
      let newlyFailed = 0;
      for (const prevItem of prevResults) {
        if (prevItem.outcome !== "unknown") continue;
        const nextItem = observed.get(prevItem.entryId);
        if (nextItem?.outcome === "succeeded") newlyDone += 1;
        else if (nextItem?.outcome === "failed") newlyFailed += 1;
      }
      const savedCount = merged.filter((item) => item.outcome === "succeeded").length;
      const failedCount = merged.filter((item) => item.outcome === "failed").length;
      const unknownCount = merged.filter((item) => item.outcome === "unknown").length;
      const firstFailureCode = merged.find((item) => item.outcome === "failed" && item.code)?.code ?? null;
      const next: ShareSaveOutcome = {
        ...current.result,
        results: merged,
        savedCount,
        failedCount,
        unknownCount,
        firstFailureCode,
        receipt: unknownCount > 0 ? receipt : null,
        errorMessage: firstFailureCode ? shareSaveFailureText(firstFailureCode) : null,
        status: unknownCount > 0
          ? "unknown"
          : failedCount > 0 && savedCount === 0
            ? "failed"
            : failedCount > 0
              ? "partial"
              : current.result.moveFailed
                ? "move_failed"
                : "saved",
      };
      if (newlyDone > 0) onContentRevision();
      finishRecord(key, epoch, next, { whole: true, announceCounts: { done: newlyDone, failed: newlyFailed } });
    } catch (err) {
      if (epochRef.current !== epoch) return;
      const described = describeActionError(err, zhCN.clipboard.shareSaveFailed);
      recordShareFailureReason(key, epoch, described.code, described.message);
    }
  }, [finishRecord, onContentRevision, recordShareFailureReason, sessionId, sharePort]);

  const reconcileLink = useCallback(async (key: string, operationId: string) => {
    const current = recordsRef.current.find((r) => r.key === key);
    if (!current || !sessionId || !cloudPort || current.result?.kind !== "links") return;
    if (inFlightRef.current.has(key)) return;
    inFlightRef.current.add(key);
    const epoch = epochRef.current;
    try {
      const result = await cloudPort.reconcileSubmission({ expectedSessionId: sessionId, operationId });
      if (epochRef.current !== epoch) return;
      let newlyDone = 0;
      let newlyFailed = 0;
      const updatedItems = current.result.items.map((entry) => {
        if (entry.operationId !== operationId) return entry;
        const mapped = (result.outcome === "unknown" ? "outcome_unknown" : result.outcome) as CloudAdmissionItem["outcome"];
        if (entry.outcome === "outcome_unknown") {
          if (mapped === "confirmed") newlyDone += 1;
          else if (mapped === "failed") newlyFailed += 1;
        }
        return {
          ...entry,
          outcome: mapped,
          taskId: result.taskId ?? entry.taskId,
          errorCode: result.outcome === "unknown" ? entry.errorCode : null,
        };
      });
      const next: LinksSaveOutcome = classifyLinksResult(updatedItems);
      finishRecord(key, epoch, next, { whole: true, announceCounts: { done: newlyDone, failed: newlyFailed } });
    } catch (err) {
      if (epochRef.current !== epoch) return;
      inFlightRef.current.delete(key);
      const described = describeActionError(err, zhCN.clipboard.failedGeneric);
      const latest = recordsRef.current.find((r) => r.key === key);
      if (!latest || latest.result?.kind !== "links") return;
      const updatedOutcome: LinksSaveOutcome = {
        ...latest.result,
        errorCode: described.code ?? latest.result.errorCode,
        errorMessage: described.message,
      };
      const updated: RunningSaveRecord = { ...latest, state: "attention", result: updatedOutcome };
      updateRecords((prev) => prev.map((r) => (r.key === key ? updated : r)));
      publishLastingTracked(updated, updatedOutcome);
    }
  }, [cloudPort, finishRecord, publishLastingTracked, sessionId, updateRecords]);

  const dismiss = useCallback((key: string) => {
    clearLasting(key);
    updateRecords((prev) => prev.filter((r) => r.key !== key));
    setActiveKey((prev) => (prev === key ? null : prev));
  }, [clearLasting, updateRecords]);

  const restore = useCallback((key: string) => {
    setActiveKey(key);
  }, []);

  const closeActiveRecord = useCallback(() => {
    if (activeKey !== null) {
      dismiss(activeKey);
    }
  }, [activeKey, dismiss]);

  const sharePageRecordFor = useCallback((shareCode: string) => (
    records.find((r) => r.surface === "share-page" && r.shareInput?.mode === "code" && r.shareInput.shareCode === shareCode) ?? null
  ), [records]);

  const activeRecord = activeKey ? records.find((r) => r.key === activeKey) ?? null : null;

  return {
    records,
    activeRecord,
    startShareGrantSave,
    startSharePageSave,
    startLinksSave,
    retryShareMove,
    reconcileSharePage,
    reconcileLink,
    restore,
    dismiss,
    closeActiveRecord,
    sharePageRecordFor,
  };
}

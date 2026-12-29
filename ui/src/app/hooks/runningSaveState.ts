import type { ClipShareSaveResult } from "../../domain/clipboard";
import { PACK_FROM_SHARED_NAME } from "../../domain/clipboard";
import type { CloudAdmissionItem, CloudTarget } from "../../domain/cloud";
import { parsePortError, portErrorCode, passcodeRefusal, shareUnavailableReason } from "../../domain/portError";
import type { BatchItemResult } from "../../features/files";
import type { ShareSaved } from "../../features/shares";
import { shares } from "../../locales/zh-CN/shares";
import { resolveMessage, zhCN } from "../../locales/zh-CN";

const clipLabels = zhCN.clipboard;
const shareLabels = shares.external;
const cloudLabels = zhCN.cloud;

export type SaveKind = "share" | "links";
export type SaveSurface = "clipboard-share" | "share-page" | "magnet-card" | "cloud-create";
export type SaveState = "running" | "attention";

export interface LinkSaveLine {
  index: number;
  kind: "magnet" | "url" | "torrent";
  grantId?: string;
  text?: string;
  displayName: string;
  operationId: string;
}

export type ShareSaveInput =
  | {
      mode: "grant";
      grantId: string;
      title: string | null;
      itemCount: number | null;
      sizeBytes: number | null;
      passcode: string | null;
      target: CloudTarget;
      stayInShared: boolean;
    }
  | {
      mode: "code";
      shareCode: string;
      passcode: string | null;
      itemIds: string[];
      itemNames?: string[];
      target: CloudTarget;
      previous: BatchItemResult[];
    };

export interface LinksSaveInput {
  target: CloudTarget;
  lines: LinkSaveLine[];
  /** Present for single-link magnet card restore. */
  hit?: {
    kind: "magnet" | "ed2k" | "thunder" | "ftp";
    grantId: string;
    fingerprint: string;
    displayName: string;
  };
}

export interface PendingShareMove {
  ids: string[];
  target: CloudTarget;
}

export interface ShareSaveOutcome {
  kind: "share";
  status: "saved" | "move_failed" | "partial" | "unknown" | "failed" | "passcode" | "unavailable";
  savedCount: number;
  failedCount: number;
  unknownCount: number;
  firstFailureCode: string | null;
  landedFolder: { id: string | null; name: string } | null;
  moveFailed: boolean;
  createdIds: string[];
  pendingMoves?: PendingShareMove[];
  results?: BatchItemResult[];
  receipt?: string | null;
  passcodeError?: "required" | "invalid" | null;
  unavailableReason?: "expired" | "revoked" | "not_found" | null;
  errorCode?: string | null;
  errorMessage?: string | null;
}

export interface LinksSaveOutcome {
  kind: "links";
  status: "saved" | "partial" | "unknown" | "failed";
  items: CloudAdmissionItem[];
  confirmedCount: number;
  failedCount: number;
  unknownCount: number;
  errorCode: string | null;
  errorMessage?: string | null;
}

export type SaveOutcome = ShareSaveOutcome | LinksSaveOutcome;

export interface PendingSharePageSave {
  shareCode: string;
  passcode: string | null;
  itemIds: string[];
  itemNames?: string[];
  target: CloudTarget;
  previous?: BatchItemResult[];
}

export interface RunningSaveRecord {
  key: string;
  kind: SaveKind;
  surface: SaveSurface;
  sessionId: string;
  state: SaveState;
  requestId: string;
  operationIds: Record<number, string>;
  shareInput?: ShareSaveInput;
  linksInput?: LinksSaveInput;
  /** Additional share-page saves waiting for the running save of the same share. */
  queuedShareSaves?: PendingSharePageSave[];
  result: SaveOutcome | null;
  createdAt: number;
}

export function sameSharePageSave(
  a: { itemIds: readonly string[]; target: CloudTarget },
  b: { itemIds: readonly string[]; target: CloudTarget },
): boolean {
  if (a.target.id !== b.target.id || a.itemIds.length !== b.itemIds.length) return false;
  const setA = new Set(a.itemIds);
  return b.itemIds.every((id) => setA.has(id));
}

function mergePendingMoves(
  existing: readonly PendingShareMove[] = [],
  incoming: readonly PendingShareMove[] = [],
): PendingShareMove[] {
  const result: PendingShareMove[] = existing
    .filter((move) => move.ids.length > 0)
    .map((move) => ({ ids: [...move.ids], target: move.target }));
  for (const move of incoming) {
    if (move.ids.length === 0) continue;
    const match = result.find((entry) => entry.target.id === move.target.id);
    if (match) {
      match.ids = Array.from(new Set([...match.ids, ...move.ids]));
    } else {
      result.push({ ids: [...move.ids], target: move.target });
    }
  }
  return result;
}

function failedItemRows(
  itemIds: readonly string[],
  itemNames: readonly string[],
  previous: BatchItemResult[],
  code: string | null,
): BatchItemResult[] | undefined {
  if (itemIds.length === 0) return undefined;
  return [
    ...previous.filter((item) => !itemIds.includes(item.entryId)),
    ...itemIds.map((entryId, index) => ({
      entryId,
      name: itemNames[index] ?? entryId,
      outcome: "failed" as const,
      ...(code ? { code } : {}),
    })),
  ];
}

function countBatchRows(results: readonly BatchItemResult[]) {
  return {
    savedCount: results.filter((item) => item.outcome === "succeeded").length,
    failedCount: results.filter((item) => item.outcome === "failed").length,
    unknownCount: results.filter((item) => item.outcome === "unknown").length,
  };
}

export function mergeShareSaveOutcomes(
  existing: ShareSaveOutcome | null,
  incoming: ShareSaveOutcome,
): ShareSaveOutcome {
  if (!existing) return incoming;
  const prevRows = existing.results ?? [];
  const nextRows = incoming.results ?? [];
  if (prevRows.length === 0 && nextRows.length === 0) {
    return incoming;
  }
  const incomingIds = new Set(nextRows.map((row) => row.entryId));
  const results = [...prevRows.filter((row) => !incomingIds.has(row.entryId)), ...nextRows];
  const { savedCount, failedCount, unknownCount } = countBatchRows(results);
  const receipt = results.find((item) => item.outcome === "unknown" && item.operationId)?.operationId ?? null;
  const firstFailureCode = results.find((item) => item.outcome === "failed" && item.code)?.code ?? null;
  const hasMoveTracking = existing.pendingMoves !== undefined || incoming.pendingMoves !== undefined;
  const pendingMoves = hasMoveTracking
    ? mergePendingMoves(existing.pendingMoves, incoming.pendingMoves)
    : undefined;
  const moveFailed = pendingMoves !== undefined
    ? pendingMoves.length > 0
    : (existing.moveFailed || incoming.moveFailed);
  const createdIds = pendingMoves !== undefined
    ? pendingMoves.flatMap((move) => move.ids)
    : Array.from(new Set([...existing.createdIds, ...incoming.createdIds]));
  const status: ShareSaveOutcome["status"] = unknownCount > 0
    ? "unknown"
    : failedCount > 0 && savedCount === 0
      ? "failed"
      : failedCount > 0
        ? "partial"
        : moveFailed
          ? "move_failed"
          : "saved";
  return {
    kind: "share",
    status,
    savedCount,
    failedCount,
    unknownCount,
    firstFailureCode,
    landedFolder: incoming.landedFolder ?? existing.landedFolder,
    moveFailed,
    createdIds,
    ...(pendingMoves !== undefined ? { pendingMoves } : {}),
    results,
    receipt,
    errorCode: incoming.errorCode ?? existing.errorCode ?? null,
    errorMessage: firstFailureCode
      ? shareSaveFailureText(firstFailureCode)
      : incoming.errorMessage ?? existing.errorMessage ?? null,
  };
}

export function describeActionError(error: unknown, fallback: string): { code: string | null; message: string } {
  const parsed = parsePortError(error, { code: "", messageKey: "" });
  const code = portErrorCode(error);
  const message = code ? shareSaveFailureText(code) : resolveMessage(parsed.messageKey, fallback);
  return { code, message };
}

export function shareSaveFailureText(code: string | null): string {
  if (!code) return clipLabels.shareSaveFailed;
  return clipLabels.shareSaveFailureReasons[code] ?? clipLabels.shareSaveFailed;
}

/** Single place for the words of a saved share across notices and dialogs. */
export function savedShareText(
  landedName: string | null,
  targetName?: string,
  moveFailed?: boolean,
  moveTargetCount?: number,
): string {
  if (moveFailed) {
    const landing = landedName ?? PACK_FROM_SHARED_NAME;
    if (moveTargetCount && moveTargetCount > 1) {
      return clipLabels.shareMoveFailedMany(landing, moveTargetCount);
    }
    return clipLabels.shareMoveFailed(landing, targetName ?? PACK_FROM_SHARED_NAME);
  }
  return landedName ? clipLabels.shareSavedAt(landedName) : shareLabels.savedFeedback;
}

export function isSuccessOutcome(outcome: SaveOutcome): boolean {
  return outcome.status === "saved";
}

export function classifyShareGrantResult(result: ClipShareSaveResult): ShareSaveOutcome {
  const failedCount = result.failedCount ?? 0;
  const unknownCount = result.unknownCount ?? 0;
  if (unknownCount > 0) {
    return {
      kind: "share",
      status: "unknown",
      savedCount: result.savedCount,
      failedCount,
      unknownCount,
      firstFailureCode: result.firstFailureCode ?? null,
      landedFolder: result.landedFolder,
      moveFailed: result.moveFailed,
      createdIds: [],
    };
  }
  if (failedCount > 0 && result.savedCount === 0) {
    return {
      kind: "share",
      status: "failed",
      savedCount: 0,
      failedCount,
      unknownCount: 0,
      firstFailureCode: result.firstFailureCode ?? null,
      landedFolder: null,
      moveFailed: false,
      createdIds: [],
      errorMessage: shareSaveFailureText(result.firstFailureCode ?? null),
    };
  }
  if (failedCount > 0) {
    return {
      kind: "share",
      status: "partial",
      savedCount: result.savedCount,
      failedCount,
      unknownCount: 0,
      firstFailureCode: result.firstFailureCode ?? null,
      landedFolder: result.landedFolder,
      moveFailed: result.moveFailed,
      createdIds: [],
      errorMessage: shareSaveFailureText(result.firstFailureCode ?? null),
    };
  }
  if (result.moveFailed) {
    return {
      kind: "share",
      status: "move_failed",
      savedCount: result.savedCount,
      failedCount: 0,
      unknownCount: 0,
      firstFailureCode: null,
      landedFolder: result.landedFolder,
      moveFailed: true,
      createdIds: [],
    };
  }
  return {
    kind: "share",
    status: "saved",
    savedCount: result.savedCount,
    failedCount: 0,
    unknownCount: 0,
    firstFailureCode: null,
    landedFolder: result.landedFolder,
    moveFailed: false,
    createdIds: [],
  };
}

export function classifySharePageResult(
  result: ShareSaved,
  previous: BatchItemResult[],
  itemIds: string[],
  target?: CloudTarget,
): ShareSaveOutcome {
  const results = [...previous.filter((item) => !itemIds.includes(item.entryId)), ...result.results];
  const { savedCount, failedCount, unknownCount } = countBatchRows(results);
  const receipt = results.find((item) => item.outcome === "unknown" && item.operationId)?.operationId ?? null;
  const firstFailureCode = results.find((item) => item.outcome === "failed" && item.code)?.code ?? null;
  const pendingMoves: PendingShareMove[] = result.moveFailed && result.createdIds.length > 0 && target
    ? [{ ids: [...result.createdIds], target }]
    : [];

  const status: ShareSaveOutcome["status"] = unknownCount > 0
    ? "unknown"
    : failedCount > 0 && savedCount === 0
      ? "failed"
      : failedCount > 0
        ? "partial"
        : result.moveFailed
          ? "move_failed"
          : "saved";

  return {
    kind: "share",
    status,
    savedCount,
    failedCount,
    unknownCount,
    firstFailureCode,
    landedFolder: result.landedFolder,
    moveFailed: result.moveFailed,
    createdIds: pendingMoves.flatMap((move) => move.ids),
    pendingMoves,
    results,
    receipt,
    errorMessage: firstFailureCode ? shareSaveFailureText(firstFailureCode) : null,
  };
}

// reuse-ignore: turns a refused request into an outcome; ClipShareSaveResult is the answer of a request that worked.
export function classifyShareError(
  error: unknown,
  itemIds: readonly string[] = [],
  itemNames: readonly string[] = [],
  previous: BatchItemResult[] = [],
): ShareSaveOutcome {
  const parsed = parsePortError(error, { code: "", messageKey: "" });
  if (parsed.retry === "reconcile") {
    const results: BatchItemResult[] | undefined = itemIds.length > 0
      ? [
          ...previous.filter((item) => !itemIds.includes(item.entryId)),
          ...itemIds.map((entryId, index) => ({
            entryId,
            name: itemNames[index] ?? entryId,
            outcome: "unknown" as const,
            operationId: parsed.operationId,
          })),
        ]
      : undefined;
    const counts = results ? countBatchRows(results) : { savedCount: 0, failedCount: 0, unknownCount: 1 };
    return {
      kind: "share",
      status: "unknown",
      ...counts,
      firstFailureCode: null,
      landedFolder: null,
      moveFailed: false,
      createdIds: [],
      results,
      receipt: parsed.operationId ?? null,
    };
  }
  const refusal = passcodeRefusal(error);
  if (refusal) {
    const firstFailureCode = refusal === "invalid" ? "passcode_invalid" : "passcode_required";
    const results = failedItemRows(itemIds, itemNames, previous, firstFailureCode);
    const counts = results ? countBatchRows(results) : { savedCount: 0, failedCount: 1, unknownCount: 0 };
    return {
      kind: "share",
      status: "passcode",
      ...counts,
      firstFailureCode,
      landedFolder: null,
      moveFailed: false,
      createdIds: [],
      results,
      passcodeError: refusal,
      errorMessage: refusal === "invalid" ? clipLabels.sharePasscodeInvalid : clipLabels.sharePasscodeRequired,
    };
  }
  const gone = shareUnavailableReason(error);
  if (gone) {
    const firstFailureCode = `share_${gone}`;
    const results = failedItemRows(itemIds, itemNames, previous, firstFailureCode);
    const counts = results ? countBatchRows(results) : { savedCount: 0, failedCount: 1, unknownCount: 0 };
    return {
      kind: "share",
      status: "unavailable",
      ...counts,
      firstFailureCode,
      landedFolder: null,
      moveFailed: false,
      createdIds: [],
      results,
      unavailableReason: gone,
      errorMessage: clipLabels.shareUnavailableReasons[gone] ?? clipLabels.shareUnavailableTitle,
    };
  }
  const code = portErrorCode(error);
  const results = failedItemRows(itemIds, itemNames, previous, code);
  const counts = results ? countBatchRows(results) : { savedCount: 0, failedCount: 1, unknownCount: 0 };
  return {
    kind: "share",
    status: "failed",
    ...counts,
    firstFailureCode: code,
    landedFolder: null,
    moveFailed: false,
    createdIds: [],
    results,
    errorCode: code,
    errorMessage: code ? shareSaveFailureText(code) : resolveMessage(parsed.messageKey, clipLabels.shareSaveFailed),
  };
}

export function classifyLinksResult(items: CloudAdmissionItem[]): LinksSaveOutcome {
  if (items.length === 0) {
    return {
      kind: "links",
      status: "failed",
      items,
      confirmedCount: 0,
      failedCount: 1,
      unknownCount: 0,
      errorCode: null,
    };
  }
  const confirmedCount = items.filter((item) => item.outcome === "confirmed").length;
  const failedCount = items.filter((item) => item.outcome === "failed").length;
  const unknownCount = items.filter((item) => item.outcome === "outcome_unknown").length;
  const errorCode = items.find((item) => item.outcome === "failed" && item.errorCode)?.errorCode ?? null;
  const status: LinksSaveOutcome["status"] = unknownCount > 0
    ? "unknown"
    : failedCount > 0 && confirmedCount === 0
      ? "failed"
      : failedCount > 0
        ? "partial"
        : "saved";
  return {
    kind: "links",
    status,
    items,
    confirmedCount,
    failedCount,
    unknownCount,
    errorCode,
  };
}

export function classifyLinksError(
  error: unknown,
  submittedLines: readonly LinkSaveLine[],
): LinksSaveOutcome {
  const parsed = parsePortError(error, { code: "", messageKey: "" });
  const isUnknown = parsed.retry === "reconcile";
  if (isUnknown) {
    const items: CloudAdmissionItem[] = submittedLines.map((line) => ({
      index: line.index,
      operationId: line.operationId,
      taskId: null,
      errorCode: "outcome_unknown",
      outcome: "outcome_unknown",
      fileName: line.displayName,
      fileSize: null,
      thumbnailPreviewUrl: null,
    }));
    return {
      kind: "links",
      status: "unknown",
      items,
      confirmedCount: 0,
      failedCount: 0,
      unknownCount: Math.max(1, items.length),
      errorCode: "outcome_unknown",
    };
  }
  const code = portErrorCode(error);
  const items: CloudAdmissionItem[] = submittedLines.map((line) => ({
    index: line.index,
    operationId: line.operationId,
    taskId: null,
    errorCode: code,
    outcome: "failed",
    fileName: line.displayName,
    fileSize: null,
    thumbnailPreviewUrl: null,
  }));
  return {
    kind: "links",
    status: "failed",
    items,
    confirmedCount: 0,
    failedCount: Math.max(1, items.length),
    unknownCount: 0,
    errorCode: code,
  };
}

/**
 * R8: keeps request and operation ids for unknown/timeout reconciliation;
 * mints fresh ids when retrying after a confirmed failure.
 */
export function nextIdsForAttempt(
  previous: { requestId: string; operationIds: Record<number, string> } | null,
  lastStatus: SaveOutcome["status"] | null,
  mintId: () => string,
  indexes: readonly number[],
): { requestId: string; operationIds: Record<number, string> } {
  if (previous && lastStatus === "unknown") {
    return { requestId: previous.requestId, operationIds: { ...previous.operationIds } };
  }
  const requestId = mintId();
  const operationIds: Record<number, string> = {};
  for (const index of indexes) {
    operationIds[index] = `${requestId}-${index}`;
  }
  return { requestId, operationIds };
}

export function saveAnnouncementCounts(outcome: SaveOutcome): { done: number; failed: number } {
  if (outcome.kind === "share") {
    const failed = outcome.status === "move_failed" ? 1 : outcome.failedCount + outcome.unknownCount;
    return { done: outcome.savedCount, failed };
  }
  return { done: outcome.confirmedCount, failed: outcome.failedCount + outcome.unknownCount };
}

export function shareNoticeMessage(outcome: ShareSaveOutcome, targetName: string): string {
  switch (outcome.status) {
    case "saved":
      return savedShareText(outcome.landedFolder?.name ?? targetName);
    case "move_failed": {
      const moveTargetCount = outcome.pendingMoves?.length ?? 0;
      const singleTarget = moveTargetCount === 1 ? outcome.pendingMoves![0]!.target.name : targetName;
      return savedShareText(outcome.landedFolder?.name ?? null, singleTarget, true, moveTargetCount);
    }
    case "partial":
      return clipLabels.sharePartialSaved(outcome.savedCount, outcome.failedCount);
    case "unknown":
      return clipLabels.shareUnknownTitle;
    case "passcode":
      return outcome.passcodeError === "invalid"
        ? clipLabels.sharePasscodeInvalid
        : clipLabels.sharePasscodeRequired;
    case "unavailable":
      return outcome.errorMessage ?? clipLabels.shareUnavailableTitle;
    case "failed":
      return outcome.errorMessage ?? clipLabels.shareSaveFailed;
  }
}

export function linksNoticeMessage(outcome: LinksSaveOutcome): string {
  switch (outcome.status) {
    case "saved":
      return clipLabels.addedTitle;
    case "partial":
      return clipLabels.linksPartialAdded(outcome.confirmedCount, outcome.failedCount);
    case "unknown":
      return cloudLabels.unknownNotice;
    case "failed": {
      const reason = outcome.errorCode
        ? clipLabels.popupFailureReasons[outcome.errorCode] ?? resolveMessage(cloudLabels.errorKey(outcome.errorCode))
        : clipLabels.failedGeneric;
      return clipLabels.popupFailedWithReason(reason);
    }
  }
}

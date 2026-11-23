import type { DriveListInput, DriveListOutput, DrivePort } from "../src/features/files";
import type { SessionPort, SessionStartCallbacks } from "../src/features/login";
import type { TransferPort } from "../src/features/transfers";
import { directoryEntries, driveFixtures, entryDetails } from "./fixtures";
import { createSyntheticTransferPort } from "./syntheticTransfers";
import type { TrashPort } from "../src/features/trash";
import { attachSyntheticWrites } from "./syntheticWrites";

export type PreviewScenarioId =
  | "normal"
  | "pagination"
  | "auth-slow"
  | "auth-launch-fail"
  | "auth-storage-fail"
  | "root-fail-once"
  | "append-fail-once"
  | "slow-travel-race"
  | "details-fail-once"
  | "pagination-evicted"
  | "transfer-fail-once"
  | "transfer-capability-off"
  | "transfer-dest-unavailable"
  | "transfer-pick-cancel"
  | "transfer-missing-file"
  | "transfer-delete-fail"
  | "transfer-mixed"
  | "m4-writes"
  | "m4-scope-change"
  | "m4-create-load-fail";

export interface PreviewPortsOptions {
  scenario: PreviewScenarioId;
  baseDelayMs?: number;
  geometry?: boolean;
  driveTest?: { beforeList: (input: DriveListInput) => Promise<void> };
}

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export function createSyntheticPorts(options: PreviewPortsOptions): {
  sessionPort: SessionPort;
  drivePort: DrivePort;
  transferPort: TransferPort;
  canDownload: boolean;
  trashPort?: TrashPort;
} {
  let attemptCounter = 0;
  let activeTimers = new Map<string, number[]>();
  let authAttempts = 0;
  let rootFailedOnce = false;
  let appendFailedOnce = false;
  let errorDirFailedOnce = false;
  let detailFailedOnce = false;
  let evictedOnce = false;
  let activeSessionId: string | null = null;
  const records = driveFixtures.map((row) => ({ ...row, entry: { ...row.entry } }));
  let newDirectoryFailed = false;

  const baseDelay = options.baseDelayMs ?? 60;

  const clearTimers = (attemptId: string) => {
    const ids = activeTimers.get(attemptId) ?? [];
    for (const id of ids) {
      window.clearTimeout(id);
    }
    activeTimers.delete(attemptId);
  };

  const sessionPort: SessionPort = {
    async startLogin(callbacks: SessionStartCallbacks) {
      authAttempts += 1;
      if (options.scenario === "auth-launch-fail" && authAttempts === 1) {
        throw {
          code: "launch_failed",
          messageKey: "auth.launch_failed",
          retry: "manual",
        };
      }

      attemptCounter += 1;
      const attemptId = `preview-attempt-${attemptCounter}`;
      const waitMs = options.scenario === "auth-slow" ? 900 : baseDelay;
      const verifyMs = options.scenario === "auth-slow" ? 250 : baseDelay;

      callbacks.onWaitingBrowser(attemptId);

      const t1 = window.setTimeout(() => {
        callbacks.onReturnedToApp(attemptId);
      }, waitMs);

      const t2 = window.setTimeout(() => {
        if (options.scenario === "auth-storage-fail" && authAttempts === 1) {
          callbacks.onResult({
            ok: false,
            attemptId,
            error: {
              code: "storage_failed",
              messageKey: "auth.storage_failed",
              retry: "manual",
            },
          });
          return;
        }
        const sessionId = `fixture-session-${attemptCounter}`;
        activeSessionId = sessionId;
        callbacks.onResult({
          ok: true,
          attemptId,
          session: {
            sessionId,
            accountLabel: attemptCounter % 2 === 1 ? "演示账号 A" : "演示账号 B",
          },
        });
      }, waitMs + verifyMs);

      activeTimers.set(attemptId, [t1, t2]);
      return { attemptId };
    },

    async cancelLogin(attemptId: string) {
      clearTimers(attemptId);
    },

    async logout(sessionId: string) {
      if (activeSessionId === sessionId) {
        activeSessionId = null;
      }
    },
  };

  function accountFor(expectedSessionId: string) {
    if (expectedSessionId !== activeSessionId) {
      throw { code: "session_changed", messageKey: "session.changed", retry: "none" };
    }
    return attemptCounter % 2 === 1 ? "synthetic-a" : "synthetic-b";
  }

  const notFound = { code: "drive_not_found", messageKey: "drive.not_found", retry: "none" };
  const drivePort: DrivePort = {
    async listDirectory(input: DriveListInput): Promise<DriveListOutput> {
      await options.driveTest?.beforeList(input);
      const delay =
        options.scenario === "slow-travel-race" && input.parentId === "fixture-folder-travel"
          ? 700
          : baseDelay;

      await wait(delay);

      const account = accountFor(input.expectedSessionId);

      if (
        options.scenario === "root-fail-once" &&
        input.parentId === null &&
        !input.cursor &&
        !rootFailedOnce
      ) {
        rootFailedOnce = true;
        throw {
          code: "network_failed",
          messageKey: "drive.load_failed",
          retry: "manual",
        };
      }

      if (
        options.scenario === "append-fail-once" &&
        input.parentId === null &&
        input.cursor != null &&
        !appendFailedOnce
      ) {
        appendFailedOnce = true;
        throw {
          code: "network_failed",
          messageKey: "drive.append_failed",
          retry: "manual",
        };
      }

      if (input.parentId === "fixture-folder-error" && !errorDirFailedOnce) {
        errorDirFailedOnce = true;
        throw {
          code: "network_failed",
          messageKey: "drive.load_failed",
          retry: "manual",
        };
      }

      if (options.scenario === "pagination-evicted" && input.cursor && !evictedOnce) {
        evictedOnce = true;
        throw { code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" };
      }
      if (options.scenario === "m4-create-load-fail" && input.parentId?.startsWith("preview-new-") && !newDirectoryFailed) {
        newDirectoryFailed = true;
        throw { code: "network_failed", messageKey: "drive.load_failed", retry: "manual" };
      }
      const entries = directoryEntries(account, input, Boolean(options.geometry), records);
      if (!entries) throw notFound;
      const width = input.parentId === "fixture-folder-travel" ? 4 : input.parentId === "fixture-folder-dup" ? 1 : 8;
      const start = input.cursor ? Number(input.cursor) : 0;
      const end = start + width;
      const repeated = input.parentId === "fixture-folder-dup" && start > 0;
      return {
        items: entries.slice(start, end).map((entry) => ({ ...entry })),
        nextCursor: repeated ? input.cursor! : end < entries.length ? String(end) : null,
      };
    },
    async getEntry(input) {
      await wait(baseDelay);
      const account = accountFor(input.expectedSessionId);
      if (options.scenario === "details-fail-once" && !detailFailedOnce) {
        detailFailedOnce = true;
        throw { code: "network_failed", messageKey: "drive.details_failed", retry: "manual" };
      }
      const detail = entryDetails(account, input.entryId, records);
      if (!detail) throw notFound;
      return detail;
    },
  };

  const { transferPort, canDownload } = createSyntheticTransferPort({
    scenario: options.scenario,
    baseDelayMs: options.baseDelayMs,
    accountFor,
  });

  const trashPort = options.scenario.startsWith("m4-")
    ? attachSyntheticWrites(drivePort, records, accountFor, options.scenario === "m4-scope-change")
    : undefined;
  return { sessionPort, drivePort, transferPort, canDownload, trashPort };
}

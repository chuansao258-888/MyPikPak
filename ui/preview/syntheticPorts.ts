import type { DriveListInput, DriveListOutput, DrivePort } from "../src/features/files";
import type { SessionPort, SessionStartCallbacks } from "../src/features/login";
import { ROOT_PAGE_1, TRAVEL_PAGE_1, SYNTHETIC_DIRECTORY_PAGES } from "./fixtures";

export type PreviewScenarioId =
  | "normal"
  | "pagination"
  | "auth-slow"
  | "auth-launch-fail"
  | "auth-storage-fail"
  | "root-fail-once"
  | "append-fail-once"
  | "slow-travel-race";

export interface PreviewPortsOptions {
  scenario: PreviewScenarioId;
  baseDelayMs?: number;
  geometry?: boolean;
}

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export function createSyntheticPorts(options: PreviewPortsOptions): {
  sessionPort: SessionPort;
  drivePort: DrivePort;
} {
  let attemptCounter = 0;
  let activeTimers = new Map<string, number[]>();
  let authAttempts = 0;
  let rootFailedOnce = false;
  let appendFailedOnce = false;
  let errorDirFailedOnce = false;
  let activeSessionId: string | null = null;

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

  const drivePort: DrivePort = {
    async listDirectory(input: DriveListInput): Promise<DriveListOutput> {
      const delay =
        options.scenario === "slow-travel-race" && input.parentId === "fixture-folder-travel"
          ? 700
          : baseDelay;

      await wait(delay);

      if (activeSessionId && input.expectedSessionId !== activeSessionId) {
        throw {
          code: "session_changed",
          messageKey: "session.changed",
          retry: "none",
        };
      }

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
        input.cursor === "root-p2" &&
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

      if (options.geometry && !input.cursor) {
        if (input.parentId === null) {
          return { items: ROOT_PAGE_1.slice(0, 4).map((item) => ({ ...item })), nextCursor: null };
        }
        if (input.parentId === "fixture-folder-travel") {
          return { items: TRAVEL_PAGE_1.map((item) => ({ ...item })), nextCursor: null };
        }
      }

      const dirKey = input.parentId ?? "__root__";
      const pageKey = input.cursor ?? "__first__";
      const page = SYNTHETIC_DIRECTORY_PAGES[dirKey]?.[pageKey];
      if (!page) {
        return { items: [], nextCursor: null };
      }

      return {
        items: page.items.map((item) => ({ ...item })),
        nextCursor: page.nextCursor,
      };
    },
  };

  return { sessionPort, drivePort };
}

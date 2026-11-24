import type {
  AuthAttemptOutcome,
  AuthPortError,
  LoginPhase,
  LoginState,
  SessionSnapshot,
} from "./types";

export const initialLoginState: LoginState = {
  phase: "signed_out",
  launchSeq: 0,
  activeAttemptId: null,
  error: null,
  session: null,
};

export type LoginAction =
  | { type: "START_REQUESTED" }
  | { type: "LAUNCH_SUCCEEDED"; launchSeq: number; attemptId: string }
  | { type: "LAUNCH_FAILED"; launchSeq: number; error: AuthPortError }
  | { type: "WAITING_BROWSER"; attemptId: string }
  | { type: "RETURNED_TO_APP"; attemptId: string }
  | { type: "CANCEL_REQUESTED" }
  | { type: "ATTEMPT_SETTLED"; outcome: unknown }
  | { type: "RESET_SESSION"; noticeError?: AuthPortError };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function parseAuthPortError(raw: unknown): AuthPortError {
  if (!isRecord(raw)) {
    return {
      code: "invalid_error",
      messageKey: "auth.network_failed",
      retry: "manual",
    };
  }
  const code = typeof raw.code === "string" && raw.code.length > 0 ? raw.code : "unknown_error";
  const messageKey =
    typeof raw.messageKey === "string" && raw.messageKey.length > 0
      ? raw.messageKey
      : "auth.network_failed";
  const retry =
    raw.retry === "none" || raw.retry === "manual" || raw.retry === "reconcile"
      ? raw.retry
      : "manual";
  const operationId = typeof raw.operationId === "string" ? raw.operationId : undefined;
  return operationId ? { code, messageKey, retry, operationId } : { code, messageKey, retry };
}

function parseSessionSnapshot(raw: unknown): SessionSnapshot | null {
  if (!isRecord(raw)) {
    return null;
  }
  if (
    typeof raw.sessionId !== "string" ||
    raw.sessionId.trim().length === 0 ||
    typeof raw.accountLabel !== "string" ||
    raw.accountLabel.trim().length === 0
  ) {
    return null;
  }
  return {
    sessionId: raw.sessionId,
    accountLabel: raw.accountLabel,
  };
}

export function parseAuthOutcome(raw: unknown): AuthAttemptOutcome | null {
  if (!isRecord(raw) || typeof raw.attemptId !== "string" || raw.attemptId.length === 0) {
    return null;
  }
  if (raw.ok === true) {
    const session = parseSessionSnapshot(raw.session);
    if (!session) {
      return {
        ok: false,
        attemptId: raw.attemptId,
        error: {
          code: "invalid_session",
          messageKey: "auth.network_failed",
          retry: "manual",
        },
      };
    }
    return {
      ok: true,
      attemptId: raw.attemptId,
      session,
    };
  }
  if (raw.ok === false) {
    return {
      ok: false,
      attemptId: raw.attemptId,
      error: parseAuthPortError(raw.error),
    };
  }
  return null;
}

const ACTIVE_ATTEMPT_PHASES = new Set<LoginPhase>([
  "launching",
  "waiting_browser",
  "verifying",
]);

export function loginReducer(state: LoginState, action: LoginAction): LoginState {
  switch (action.type) {
    case "START_REQUESTED": {
      if (ACTIVE_ATTEMPT_PHASES.has(state.phase)) {
        return state;
      }
      return {
        phase: "launching",
        launchSeq: state.launchSeq + 1,
        activeAttemptId: null,
        error: null,
        session: null,
      };
    }

    case "LAUNCH_SUCCEEDED": {
      if (state.phase !== "launching" || state.launchSeq !== action.launchSeq) {
        return state;
      }
      return {
        ...state,
        phase: "waiting_browser",
        activeAttemptId: action.attemptId,
      };
    }

    case "LAUNCH_FAILED": {
      if (state.phase !== "launching" || state.launchSeq !== action.launchSeq) {
        return state;
      }
      return {
        ...state,
        phase: "failed",
        activeAttemptId: null,
        error: action.error,
        session: null,
      };
    }

    case "WAITING_BROWSER": {
      if (
        state.launchSeq === 0 ||
        state.phase === "cancelled" ||
        state.phase === "failed" ||
        state.phase === "authenticated" ||
        state.phase === "signed_out"
      ) {
        return state;
      }
      if (state.activeAttemptId !== null && state.activeAttemptId !== action.attemptId) {
        return state;
      }
      if (state.phase === "verifying") {
        return state;
      }
      return {
        ...state,
        phase: "waiting_browser",
        activeAttemptId: action.attemptId,
      };
    }

    case "RETURNED_TO_APP": {
      if (
        state.activeAttemptId !== action.attemptId ||
        (state.phase !== "waiting_browser" && state.phase !== "launching")
      ) {
        // Ignore stale attempts or duplicate return callbacks while already verifying
        return state;
      }
      return {
        ...state,
        phase: "verifying",
      };
    }

    case "CANCEL_REQUESTED": {
      if (!ACTIVE_ATTEMPT_PHASES.has(state.phase)) {
        return state;
      }
      return {
        ...state,
        phase: "cancelled",
        activeAttemptId: null,
        error: {
          code: "cancelled",
          messageKey: "auth.cancelled",
          retry: "manual",
        },
        session: null,
      };
    }

    case "ATTEMPT_SETTLED": {
      const outcome = parseAuthOutcome(action.outcome);
      if (!outcome) {
        return state;
      }
      if (!ACTIVE_ATTEMPT_PHASES.has(state.phase) || state.activeAttemptId !== outcome.attemptId) {
        // Fence: stale/cancelled/duplicate attempt results never replace current state
        return state;
      }
      if (outcome.ok) {
        return {
          ...state,
          phase: "authenticated",
          activeAttemptId: null,
          error: null,
          session: outcome.session,
        };
      }
      const nextPhase: LoginPhase = outcome.error.code === "cancelled" ? "cancelled" : "failed";
      return {
        ...state,
        phase: nextPhase,
        activeAttemptId: null,
        error: outcome.error,
        session: null,
      };
    }

    case "RESET_SESSION": {
      return {
        phase: action.noticeError ? "failed" : "signed_out",
        launchSeq: state.launchSeq + 1,
        activeAttemptId: null,
        error: action.noticeError ?? null,
        session: null,
      };
    }
  }
}

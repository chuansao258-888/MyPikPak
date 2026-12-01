import {
  CODE_RESEND_DEFAULT_SECS,
  type AuthAttemptOutcome,
  type AuthPortError,
  type LoginPageId,
  type LoginMethod,
  type LoginPhase,
  type LoginState,
  type SessionSnapshot,
} from "./types";

export const initialLoginState: LoginState = {
  phase: "signed_out",
  page: "main",
  method: null,
  launchSeq: 0,
  activeAttemptId: null,
  error: null,
  session: null,
  qr: null,
  qrScanned: false,
  codeSentAtMs: null,
  codeResendSecs: CODE_RESEND_DEFAULT_SECS,
};

export type LoginAction =
  | { type: "OPEN_PAGE"; page: Exclude<LoginPageId, "main"> }
  | { type: "BACK_TO_MAIN" }
  | { type: "ABANDON_ATTEMPT" }
  | { type: "START_REQUESTED"; method: LoginMethod; restart?: boolean }
  | { type: "LAUNCH_SUCCEEDED"; launchSeq: number; attemptId: string }
  | { type: "LAUNCH_FAILED"; launchSeq: number; error: AuthPortError }
  | { type: "WAITING_BROWSER"; attemptId: string }
  | { type: "CODE_SENT"; attemptId: string; sentAtMs: number; resendSecs?: number }
  | { type: "QR_READY"; attemptId: string; svg: string; expiresAtMs: number }
  | { type: "QR_SCANNED"; attemptId: string }
  | { type: "WAITING_SCAN"; attemptId: string }
  | { type: "CODE_SUBMIT_FAILED"; attemptId: string; error: AuthPortError }
  | { type: "RETURNED_TO_APP"; attemptId: string }
  | { type: "CANCEL_REQUESTED" }
  | { type: "ATTEMPT_SETTLED"; outcome: unknown }
  | { type: "SESSION_RESET" };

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

export const ACTIVE_ATTEMPT_PHASES: ReadonlySet<LoginPhase> = new Set<LoginPhase>([
  "launching",
  "waiting_browser",
  "waiting_code",
  "waiting_scan",
  "verifying",
]);

function clearAttemptFields(state: LoginState): LoginState {
  return {
    ...state,
    activeAttemptId: null,
    qr: null,
    qrScanned: false,
    codeSentAtMs: null,
    codeResendSecs: CODE_RESEND_DEFAULT_SECS,
  };
}

// Events for a fenced attempt may only attach to the attempt the UI is tracking:
// either it is already known, or it is the one launched by the current launchSeq.
function acceptsAttemptEvent(state: LoginState, attemptId: string): boolean {
  if (state.activeAttemptId === attemptId) {
    return true;
  }
  return state.activeAttemptId === null && state.phase === "launching";
}

export function loginReducer(state: LoginState, action: LoginAction): LoginState {
  switch (action.type) {
    case "OPEN_PAGE": {
      if (ACTIVE_ATTEMPT_PHASES.has(state.phase)) {
        return state;
      }
      return {
        ...clearAttemptFields(state),
        phase: "signed_out",
        page: action.page,
        method: null,
        error: null,
      };
    }

    case "BACK_TO_MAIN": {
      return {
        ...clearAttemptFields(state),
        phase: "signed_out",
        page: "main",
        method: null,
        error: null,
      };
    }

    case "ABANDON_ATTEMPT": {
      if (!ACTIVE_ATTEMPT_PHASES.has(state.phase)) {
        return state;
      }
      return {
        ...clearAttemptFields(state),
        phase: "signed_out",
        error: null,
      };
    }

    case "START_REQUESTED": {
      // R12: a restart (refresh/resend) replaces the tracked attempt; the caller
      // has cancelled the old one, so the UI must move to launching and bump
      // launchSeq in lockstep with LoginPage's launchSeqRef or every later
      // LAUNCH_SUCCEEDED/LAUNCH_FAILED stays fenced.
      if (ACTIVE_ATTEMPT_PHASES.has(state.phase) && !action.restart) {
        return state;
      }
      return {
        ...clearAttemptFields(state),
        phase: "launching",
        page:
          action.method.kind === "phoneCode"
            ? "phone"
            : action.method.kind === "qrCode"
              ? "qr"
              : action.method.kind === "password"
                ? state.page === "phone" || state.page === "email"
                  ? state.page
                  : "main"
                : "main",
        method: action.method,
        launchSeq: state.launchSeq + 1,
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
        phase: state.method?.kind === "provider" ? "waiting_browser" : "launching",
        activeAttemptId: action.attemptId,
      };
    }

    case "LAUNCH_FAILED": {
      if (state.phase !== "launching" || state.launchSeq !== action.launchSeq) {
        return state;
      }
      return {
        ...clearAttemptFields(state),
        phase: "failed",
        activeAttemptId: null,
        error: action.error,
        session: null,
      };
    }

    case "WAITING_BROWSER": {
      if (state.launchSeq === 0 || !acceptsAttemptEvent(state, action.attemptId)) {
        return state;
      }
      if (state.phase === "verifying") {
        return state;
      }
      if (state.method?.kind !== "provider") {
        return state;
      }
      return {
        ...state,
        phase: "waiting_browser",
        activeAttemptId: action.attemptId,
      };
    }

    case "CODE_SENT": {
      if (
        (state.phase !== "launching" && state.phase !== "waiting_code") ||
        !acceptsAttemptEvent(state, action.attemptId)
      ) {
        return state;
      }
      return {
        ...state,
        phase: "waiting_code",
        activeAttemptId: action.attemptId,
        error: null,
        codeSentAtMs: action.sentAtMs,
        codeResendSecs:
          typeof action.resendSecs === "number" && action.resendSecs > 0
            ? action.resendSecs
            : CODE_RESEND_DEFAULT_SECS,
      };
    }

    case "QR_READY": {
      if (
        (state.phase !== "launching" && state.phase !== "waiting_scan") ||
        !acceptsAttemptEvent(state, action.attemptId)
      ) {
        return state;
      }
      return {
        ...state,
        phase: "waiting_scan",
        activeAttemptId: action.attemptId,
        error: null,
        qr: { svg: action.svg, expiresAtMs: action.expiresAtMs },
      };
    }

    case "QR_SCANNED": {
      if (state.phase !== "waiting_scan" || state.activeAttemptId !== action.attemptId) return state;
      return { ...state, qrScanned: true };
    }

    case "WAITING_SCAN": {
      if (!acceptsAttemptEvent(state, action.attemptId)) {
        return state;
      }
      if (state.phase === "waiting_scan") {
        return state;
      }
      if (state.phase !== "launching" || state.method?.kind !== "qrCode") {
        return state;
      }
      return { ...state, phase: "waiting_scan", activeAttemptId: action.attemptId };
    }

    case "CODE_SUBMIT_FAILED": {
      // R8: a retryable code error keeps the attempt in waiting_code; only the
      // inline notice changes so the resend countdown is not reset.
      if (
        state.phase !== "waiting_code" ||
        state.activeAttemptId !== action.attemptId
      ) {
        return state;
      }
      return { ...state, error: action.error };
    }

    case "RETURNED_TO_APP": {
      if (
        state.activeAttemptId !== action.attemptId ||
        !ACTIVE_ATTEMPT_PHASES.has(state.phase) ||
        state.phase === "verifying"
      ) {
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
        ...clearAttemptFields(state),
        phase: "cancelled",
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
          ...clearAttemptFields(state),
          phase: "authenticated",
          error: null,
          session: outcome.session,
        };
      }
      const nextPhase: LoginPhase = outcome.error.code === "cancelled" ? "cancelled" : "failed";
      // R12a: keep the QR whenever the QR page still holds one, regardless of
      // the phase at settle time — live timing can settle while launching or
      // verifying, and dropping the QR there produced the dead notice-only state.
      const keepFormState =
        state.phase === "waiting_code" ||
        state.phase === "waiting_scan" ||
        (state.page === "qr" && state.qr !== null);
      return {
        ...clearAttemptFields(state),
        phase: nextPhase,
        // R8: phone_not_registered is terminal for the attempt and R2 routes the
        // user back to the main page with the notice; other terminal failures
        // stay on the page that started the attempt.
        page:
          outcome.error.code === "phone_not_registered"
            ? "main"
            : state.page,
        error: outcome.error,
        session: null,
        qr: keepFormState ? state.qr : null,
      };
    }

    case "SESSION_RESET": {
      // R10: explicit logout returns to the signed-out main page. launchSeq is
      // deliberately untouched: the shell's synchronous launchSeqRef must keep
      // matching the reducer side or the LAUNCH_SUCCEEDED/LAUNCH_FAILED fence desyncs.
      return {
        ...clearAttemptFields(state),
        phase: "signed_out",
        page: "main",
        method: null,
        error: null,
        session: null,
      };
    }
  }
}

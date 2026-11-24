export type LoginRetryMode = "none" | "manual" | "reconcile";

export interface AuthPortError {
  code: string;
  messageKey: string;
  retry: LoginRetryMode;
  operationId?: string;
}

export interface SessionSnapshot {
  sessionId: string;
  accountLabel: string;
}

export type AuthAttemptOutcome =
  | {
      ok: true;
      attemptId: string;
      session: SessionSnapshot;
    }
  | {
      ok: false;
      attemptId: string;
      error: AuthPortError;
    };

export interface SessionStartCallbacks {
  onWaitingBrowser: (attemptId: string) => void;
  onReturnedToApp: (attemptId: string) => void;
  onResult: (outcome: AuthAttemptOutcome) => void;
}

export interface SessionPort {
  startLogin(callbacks: SessionStartCallbacks): Promise<{ attemptId: string }>;
  cancelLogin(attemptId: string): Promise<void>;
  logout(sessionId: string): Promise<void>;
}

export type LoginPhase =
  | "signed_out"
  | "launching"
  | "waiting_browser"
  | "verifying"
  | "authenticated"
  | "cancelled"
  | "failed";

export interface LoginState {
  phase: LoginPhase;
  launchSeq: number;
  activeAttemptId: string | null;
  error: AuthPortError | null;
  session: SessionSnapshot | null;
}

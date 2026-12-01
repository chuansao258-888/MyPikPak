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

export type OAuthProviderName = "google" | "facebook" | "apple";

export type LoginMethod =
  | { kind: "provider"; provider: OAuthProviderName }
  | { kind: "password"; username: string; password: string }
  | { kind: "phoneCode"; phone: string }
  | { kind: "qrCode" };

export const CODE_RESEND_DEFAULT_SECS = 60;

export interface SessionStartCallbacks {
  onWaitingBrowser: (attemptId: string) => void;
  onCodeSent: (attemptId: string, resendSecs?: number) => void;
  onQrReady: (attemptId: string, svg: string, expiresInSecs: number) => void;
  onQrScanned: (attemptId: string) => void;
  onWaitingScan: (attemptId: string) => void;
  onReturnedToApp: (attemptId: string) => void;
  onResult: (outcome: AuthAttemptOutcome) => void;
}

export interface SessionPort {
  startLogin(
    method: LoginMethod,
    callbacks: SessionStartCallbacks,
  ): Promise<{ attemptId: string }>;
  submitLoginCode(attemptId: string, code: string): Promise<void>;
  cancelLogin(attemptId: string): Promise<void>;
  logout(sessionId: string): Promise<void>;
}

export type LoginPageId = "main" | "phone" | "email" | "qr";

export type LoginPhase =
  | "signed_out"
  | "launching"
  | "waiting_browser"
  | "waiting_code"
  | "waiting_scan"
  | "verifying"
  | "authenticated"
  | "cancelled"
  | "failed";

export interface QrAttemptView {
  svg: string;
  expiresAtMs: number;
}

export interface LoginState {
  phase: LoginPhase;
  page: LoginPageId;
  method: LoginMethod | null;
  launchSeq: number;
  activeAttemptId: string | null;
  error: AuthPortError | null;
  session: SessionSnapshot | null;
  qr: QrAttemptView | null;
  qrScanned: boolean;
  codeSentAtMs: number | null;
  codeResendSecs: number;
}

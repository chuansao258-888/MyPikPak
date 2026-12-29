/** Normalized shape for port/IPC failures crossing the domain boundary. */
export type PortErrorRetry = "none" | "manual" | "reconcile";

export interface PortErrorShape {
  code: string;
  messageKey: string;
  retry: PortErrorRetry;
  operationId?: string;
}

export interface PortErrorFallback<TCode extends string = string> {
  code: TCode;
  messageKey: string;
  retry?: PortErrorRetry;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Parse an unknown IPC failure into the shared port-error shape, applying per-port fallbacks. */
export function parsePortError<TCode extends string = string>(
  raw: unknown,
  fallback: PortErrorFallback<TCode>,
): PortErrorShape {
  const retryFallback = fallback.retry ?? "manual";
  if (!isRecord(raw)) {
    return { code: fallback.code, messageKey: fallback.messageKey, retry: retryFallback };
  }
  const code = typeof raw.code === "string" && raw.code.length > 0 ? raw.code : fallback.code;
  const messageKey =
    typeof raw.messageKey === "string" && raw.messageKey.length > 0
      ? raw.messageKey
      : fallback.messageKey;
  const retry =
    raw.retry === "none" || raw.retry === "manual" || raw.retry === "reconcile"
      ? raw.retry
      : retryFallback;
  const operationId =
    typeof raw.operationId === "string" && raw.operationId.length > 0 ? raw.operationId : undefined;
  return operationId ? { code, messageKey, retry, operationId } : { code, messageKey, retry };
}

/** The normalized error code carried by a port failure, or null when absent. */
export function portErrorCode(raw: unknown): string | null {
  const parsed = parsePortError(raw, { code: "", messageKey: "" });
  return parsed.code.length > 0 ? parsed.code : null;
}

const MISSING_ENTRY_CODES = new Set(["drive_not_found", "not_found"]);
const SESSION_CHANGED_CODES = new Set(["session_changed"]);
const REFUSED_INPUT_CODES = new Set(["invalid_input"]);
const OPERATION_GONE_CODES = new Set(["operation_not_found"]);
const SHARE_GONE_CODES = new Set(["share_not_found"]);
const CANCELLED_CODES = new Set(["cancelled"]);

/** True when a port failure says the drive entry no longer exists. */
export function isMissingEntryError(raw: unknown): boolean {
  return MISSING_ENTRY_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

/** True when a port failure says the signed-in session is no longer the current one. */
export function isSessionChangedError(raw: unknown): boolean {
  return SESSION_CHANGED_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

/** True when the host no longer knows the share behind a handle. */
export function isShareGoneError(raw: unknown): boolean {
  return SHARE_GONE_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

/** True when the core no longer knows the job or the write that was asked for. */
export function isOperationGoneError(raw: unknown): boolean {
  return OPERATION_GONE_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

/** True when a port failure says the entered value itself was refused. */
export function isRefusedInputError(raw: unknown): boolean {
  return REFUSED_INPUT_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

/** True when a port failure says the operation was stopped on purpose. */
export function isCancelledError(raw: unknown): boolean {
  return CANCELLED_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

const PASSCODE_REFUSALS = new Map<string, "required" | "invalid">([["passcode_required", "required"], ["passcode_invalid", "invalid"]]);
const SHARE_UNAVAILABLE = new Map<string, "expired" | "revoked" | "not_found">([
  ["share_expired", "expired"], ["share_revoked", "revoked"], ["share_not_found", "not_found"],
]);

/** Why a share asks for its password again, or null when the failure is another one. */
export function passcodeRefusal(raw: unknown): "required" | "invalid" | null {
  return PASSCODE_REFUSALS.get(portErrorCode(raw) ?? "") ?? null;
}

/** Why a share cannot be used any more, or null when the failure is another one. */
export function shareUnavailableReason(raw: unknown): "expired" | "revoked" | "not_found" | null {
  return SHARE_UNAVAILABLE.get(portErrorCode(raw) ?? "") ?? null;
}

const SOURCE_UNREADABLE_CODES = new Set(["source_unreadable"]);
const SOURCE_CHANGED_CODES = new Set(["source_changed"]);
const OUTCOME_UNKNOWN_CODES = new Set(["outcome_unknown"]);
const TIMEOUT_CODES = new Set(["drive_timeout"]);

/** True when the local file of a transfer cannot be read any more. */
export function isSourceUnreadableError(raw: unknown): boolean {
  return SOURCE_UNREADABLE_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

/** True when the local file of a transfer is no longer the one it started with. */
export function isSourceChangedError(raw: unknown): boolean {
  return SOURCE_CHANGED_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

/** True when the server may have taken the request but never said so. */
export function isOutcomeUnknownError(raw: unknown): boolean {
  return OUTCOME_UNKNOWN_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

/** True when a drive request timed out without a confirmed answer. */
export function isTimeoutError(raw: unknown): boolean {
  return TIMEOUT_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

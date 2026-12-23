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

/** True when a port failure says the drive entry no longer exists. */
export function isMissingEntryError(raw: unknown): boolean {
  return MISSING_ENTRY_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

/** True when a port failure says the signed-in session is no longer the current one. */
export function isSessionChangedError(raw: unknown): boolean {
  return SESSION_CHANGED_CODES.has(parsePortError(raw, { code: "", messageKey: "" }).code);
}

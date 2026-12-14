import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { newRequestId as domainNewRequestId } from "../domain/id";
import { logUiDiagnostic } from "./diagnostics";
import { commands, type IpcError_Serialize } from "./generated/bindings";

/** WIN-1a: the label of the webview this document was loaded into (login or workspace). */
export function currentWebviewLabel(): string {
  return getCurrentWebviewWindow().label;
}

export function normalizeIpcError(value: unknown): IpcError_Serialize {
  if (typeof value === "object" && value !== null && "code" in value &&
      "messageKey" in value && "retry" in value &&
      typeof value.code === "string" && typeof value.messageKey === "string" &&
      (value.retry === "none" || value.retry === "manual" || value.retry === "reconcile")) {
    const { code, messageKey, retry } = value;
    if ("operationId" in value && typeof value.operationId === "string") {
      return { code, messageKey, retry, operationId: value.operationId };
    }
    return { code, messageKey, retry };
  }
  if (typeof value === "string" &&
      (/^[\w.-]+ not allowed\b/.test(value) || /^Command [\w.-]+ not allowed by ACL$/.test(value))) {
    return { code: "permission_denied", messageKey: "ipc.permission_denied", retry: "none" };
  }
  if (typeof value === "string" &&
      /^(?:invalid args `input` for command `(?:(?:drive|trash|transfer|share|cloud|archive|search)_[\w.-]+)`:|command (?:(?:drive|trash|transfer|share|cloud|archive|search)_[\w.-]+) missing required key input$)/.test(value)) {
    return { code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" };
  }
  return { code: "ipc_failed", messageKey: "ipc.failed", retry: "manual" };
}

export const newRequestId = domainNewRequestId;

// WIN-1c: a Tauri ACL rejection is a bare string; the leading command token is
// the only attribution available when the caller passes no command name.
function aclCommandName(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  return /^(?:Command )?([\w.-]+) not allowed\b/.exec(value)?.[1];
}

/** True only when the capability exists in the snapshot and is enabled. */
export function hasCapability(
  capabilities: { operations: ReadonlyArray<{ operationId: string; enabled: boolean }> },
  operationId: string,
): boolean {
  return capabilities.operations.some(
    (operation) => operation.operationId === operationId && operation.enabled,
  );
}

export function ipcError(
  code: string,
  messageKey: string,
  retry: "none" | "manual" | "reconcile" = "manual",
  operationId?: string,
): IpcError_Serialize {
  return operationId ? { code, messageKey, retry, operationId } : { code, messageKey, retry };
}

export async function callIpc<T>(invoke: () => Promise<T>, command?: string): Promise<T> {
  try {
    return await invoke();
  } catch (error) {
    const normalized = normalizeIpcError(error);
    // ACL-1: ACL rejections carry no operationId, so callers that are fire-and-
    // forget (subscriptions, forced sync, snapshot reads) pass the command name
    // here; without it the log reads `op=-` and the rejection is unattributable.
    // WIN-1c: when no caller-provided name exists, the raw ACL string still
    // carries the command (`Command X not allowed by ACL` / `X not allowed...`).
    const aclCommand = normalized.code === "permission_denied" ? aclCommandName(error) : undefined;
    logUiDiagnostic(
      "warn",
      "ipc",
      `code=${normalized.code} op=${normalized.operationId ?? command ?? aclCommand ?? "-"} key=${normalized.messageKey}`,
    );
    throw normalized;
  }
}

export function getCapabilities() {
  return callIpc(commands.capabilityGet);
}

import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { newRequestId as domainNewRequestId } from "../domain/id";
import { commands } from "./commands";
import { logUiDiagnostic } from "./diagnostics";
import type { IpcError_Serialize } from "./generated/bindings";
import { IpcPayloadError, runWithIpcCommand } from "./payload";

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

export async function callIpc<T>(command: string, invoke: () => Promise<T>): Promise<T> {
  try {
    return await runWithIpcCommand(command, invoke);
  } catch (error) {
    if (error instanceof IpcPayloadError) {
      logUiDiagnostic(
        "warn",
        "ipc",
        `code=invalid_ipc_payload op=${error.operationId} key=ipc.invalid_payload`,
      );
      throw error;
    }
    const normalized = normalizeIpcError(error);
    // GATE-A1: every call site names its command, so `op=` is never `-`.
    logUiDiagnostic(
      "warn",
      "ipc",
      `code=${normalized.code} op=${normalized.operationId ?? command} key=${normalized.messageKey}`,
    );
    throw normalized;
  }
}

export function getCapabilities() {
  return callIpc("capability_get", () => commands.capabilityGet());
}

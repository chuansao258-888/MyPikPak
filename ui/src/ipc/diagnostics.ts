import { commands } from "./commands";
import { type DiagnosticsLogLevelDto } from "./generated/bindings";

let listenersInstalled = false;

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Fire-and-forget UI diagnostic event bridged into the desktop rolling log. */
export function logUiDiagnostic(
  level: DiagnosticsLogLevelDto,
  source: string,
  message: string,
): void {
  if (!isTauriRuntime()) return;
  void commands.diagnosticsLogUi({ level, source, message }).catch(() => {});
}

function describeUnknownError(value: unknown): string {
  if (value instanceof Error) {
    return `${value.name}: ${value.message}`;
  }
  if (typeof value === "string") {
    return value;
  }
  if (typeof value === "object" && value !== null && "code" in value) {
    const code = String((value as { code?: unknown }).code ?? "");
    const messageKey =
      "messageKey" in value ? String((value as { messageKey?: unknown }).messageKey ?? "") : "";
    return `code=${code} key=${messageKey}`;
  }
  return String(value);
}

/** Captures unhandled JS errors and rejected promises into the local rolling log. */
export function installGlobalDiagnosticsListeners(windowName: string): void {
  if (listenersInstalled || typeof window === "undefined") return;
  listenersInstalled = true;

  window.addEventListener("error", (event) => {
    const detail = event.error
      ? describeUnknownError(event.error)
      : `${event.message || "unknown error"} @ ${event.filename || ""}:${event.lineno ?? 0}`;
    logUiDiagnostic("error", `${windowName}.error`, detail);
  });

  window.addEventListener("unhandledrejection", (event) => {
    logUiDiagnostic("error", `${windowName}.rejection`, describeUnknownError(event.reason));
  });

  window.addEventListener("mypikpak:diag", (event) => {
    const detail = (event as CustomEvent<{
      level?: DiagnosticsLogLevelDto;
      source?: string;
      message?: string;
    }>).detail;
    if (!detail?.message) return;
    logUiDiagnostic(detail.level ?? "warn", detail.source ?? windowName, detail.message);
  });
}

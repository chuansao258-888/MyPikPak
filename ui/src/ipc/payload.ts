import { Channel } from "@tauri-apps/api/core";

/** GATE-A1: IPC input payloads must survive JSON serialization. */
export class IpcPayloadError extends Error {
  readonly code = "invalid_ipc_payload";
  readonly messageKey = "ipc.invalid_payload";
  readonly retry = "none";
  readonly operationId: string;
  readonly reason: string;

  constructor(command: string, reason: string) {
    super(`invalid_ipc_payload (${command}): ${reason}`);
    this.name = "IpcPayloadError";
    this.operationId = command;
    this.reason = reason;
  }
}

const commandStack: string[] = [];

function preflightEnabled(): boolean {
  return Boolean(import.meta.env?.DEV) || import.meta.env?.MODE === "test";
}

export function runWithIpcCommand<T>(command: string, invoke: () => T): T {
  commandStack.push(command);
  try {
    return invoke();
  } finally {
    commandStack.pop();
  }
}

function isTauriChannel(value: object): boolean {
  try {
    if (typeof Channel === "function" && value instanceof (Channel as new (...args: never[]) => object)) {
      return true;
    }
  } catch {
    // A test double may replace the Channel export with a plain function.
  }
  const candidate = value as {
    constructor?: { name?: string };
    __TAURI_TO_IPC_KEY__?: unknown;
    toJSON?: unknown;
  };
  if (candidate.constructor?.name === "Channel") return true;
  if ("__TAURI_TO_IPC_KEY__" in candidate) return true;
  return false;
}

function isDomNode(value: object): boolean {
  const globals = globalThis as {
    Element?: new (...args: never[]) => object;
    Node?: new (...args: never[]) => object;
  };
  try {
    if (typeof globals.Element === "function" && value instanceof globals.Element) return true;
    if (typeof globals.Node === "function" && value instanceof globals.Node) return true;
  } catch {
    // Ignore environments without the DOM constructors.
  }
  const candidate = value as { nodeType?: unknown; nodeName?: unknown };
  return typeof candidate.nodeType === "number" && typeof candidate.nodeName === "string";
}

function findProblem(value: unknown, path: string, seen: Set<object>): string | null {
  if (value === null || value === undefined) return null;
  if (typeof value === "function") return `function at ${path}`;
  if (typeof value !== "object") return null;
  if (isTauriChannel(value)) return null;
  if (isDomNode(value)) return `DOM Node/Element at ${path}`;
  if (seen.has(value)) return `cycle at ${path}`;
  seen.add(value);
  try {
    if (Array.isArray(value)) {
      for (let index = 0; index < value.length; index += 1) {
        const problem = findProblem(value[index], `${path}[${index}]`, seen);
        if (problem) return problem;
      }
      return null;
    }
    for (const key of Object.keys(value)) {
      const problem = findProblem(
        (value as Record<string, unknown>)[key],
        `${path}.${key}`,
        seen,
      );
      if (problem) return problem;
    }
  } finally {
    seen.delete(value);
  }
  return null;
}

export function preflightIpcArguments(args: unknown[], fallbackCommand?: string): void {
  if (!preflightEnabled()) return;
  const command = commandStack[commandStack.length - 1] ?? fallbackCommand ?? "unknown";
  const seen = new Set<object>();
  for (let index = 0; index < args.length; index += 1) {
    const label = index === 0 ? "input" : `arg[${index}]`;
    const problem = findProblem(args[index], label, seen);
    if (problem) throw new IpcPayloadError(command, problem);
  }
}

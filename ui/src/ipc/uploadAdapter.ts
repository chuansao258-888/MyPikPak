import {
  parseUploadFolderFailuresPage,
  parseUploadFolderJob,
  parseUploadFolders,
  type UploadFolderJob,
  type UploadFolderJobsPort,
} from "../features/transfers";
import type { UploadAdmission, UploadPort } from "../features/uploads";
import { callIpc, hasCapability, ipcError } from "./client";
import { commands } from "./commands";
import { type CapabilitySnapshotDto } from "./generated/bindings";
import { preflightIpcArguments } from "./payload";

// LUP-U3 merge seam: `transfer_upload_folders`, `transfer_upload_folder_control`, and
// `transfer_upload_folder_failures` are implemented in the parallel Rust lane and are not
// in `ui/src/ipc/generated/bindings.ts` yet. At merge time, replace this single helper
// with `commands.transferUploadFolders`, `commands.transferUploadFolderControl`, and
// `commands.transferUploadFolderFailures`.
type PendingFolderCommand =
  | "transfer_upload_folders"
  | "transfer_upload_folder_control"
  | "transfer_upload_folder_failures";

const PENDING_BINDING_KEY: Record<PendingFolderCommand, string> = {
  transfer_upload_folders: "transferUploadFolders",
  transfer_upload_folder_control: "transferUploadFolderControl",
  transfer_upload_folder_failures: "transferUploadFolderFailures",
};

async function invokePendingFolderCommand(
  command: PendingFolderCommand,
  input: unknown,
): Promise<unknown> {
  preflightIpcArguments([input], command);
  const generated = (commands as Record<string, unknown>)[PENDING_BINDING_KEY[command]];
  if (typeof generated === "function") {
    return (generated as (arg: unknown) => Promise<unknown>)(input);
  }
  const internals = (globalThis as {
    __TAURI_INTERNALS__?: {
      invoke?: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
    };
  }).__TAURI_INTERNALS__;
  if (typeof internals?.invoke === "function") {
    return internals.invoke(command, { input });
  }
  throw ipcError("unsupported_capability", "ipc.unsupported_capability", "none", command);
}

function invalidResponse(command: string) {
  return ipcError("transfer_invalid_response", "transfer.invalid_response", "manual", command);
}

function parseOptionalFolders(raw: unknown): UploadFolderJob[] | undefined {
  if (!raw || typeof raw !== "object" || !("folders" in raw)) return undefined;
  const candidate = (raw as { folders?: unknown }).folders;
  if (candidate === undefined || candidate === null) return undefined;
  if (!Array.isArray(candidate)) throw invalidResponse("transfer_enqueue_upload");
  const parsed: UploadFolderJob[] = [];
  for (const item of candidate) {
    const job = parseUploadFolderJob(item);
    if (!job) throw invalidResponse("transfer_enqueue_upload");
    parsed.push(job);
  }
  return parsed;
}

export function createUploadAdapter(capabilities: CapabilitySnapshotDto): {
  uploadPort?: UploadPort;
  folderJobsPort?: UploadFolderJobsPort;
} {
  if (!hasCapability(capabilities, "transfer.upload.enqueue")) return {};
  const uploadPort: UploadPort = {
    pickUploadSources: (input) =>
      callIpc("transfer_pick_upload_sources", () => commands.transferPickUploadSources(input)),
    enqueueUpload: (input) =>
      callIpc("transfer_enqueue_upload", () => commands.transferEnqueueUpload(input)).then((raw) => {
        const folders = parseOptionalFolders(raw);
        const admission: UploadAdmission = folders ? { ...raw, folders } : raw;
        return admission;
      }),
    ...(hasCapability(capabilities, "transfer.upload.result") ? {
      reconcileUpload: (input) =>
        callIpc("transfer_reconcile_upload", () => commands.transferReconcileUpload(input)),
    } : {}),
  };

  const folderJobsPort: UploadFolderJobsPort = {
    getUploadFolders: (input) =>
      callIpc("transfer_upload_folders", () =>
        invokePendingFolderCommand("transfer_upload_folders", input),
      ).then((raw) => {
        const parsed = parseUploadFolders(raw);
        if (!parsed) throw invalidResponse("transfer_upload_folders");
        return parsed;
      }),
    controlUploadFolders: (input) =>
      callIpc("transfer_upload_folder_control", () =>
        invokePendingFolderCommand("transfer_upload_folder_control", input),
      ).then((raw) => {
        if (raw === null || raw === undefined) return null;
        const parsed = parseUploadFolders(raw);
        if (!parsed) throw invalidResponse("transfer_upload_folder_control");
        return parsed;
      }),
    listUploadFolderFailures: (input) =>
      callIpc("transfer_upload_folder_failures", () =>
        invokePendingFolderCommand("transfer_upload_folder_failures", input),
      ).then((raw) => {
        const parsed = parseUploadFolderFailuresPage(raw);
        if (!parsed) throw invalidResponse("transfer_upload_folder_failures");
        return parsed;
      }),
  };

  return { uploadPort, folderJobsPort };
}

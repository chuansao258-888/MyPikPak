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
      callIpc("transfer_upload_folders", () => commands.transferUploadFolders(input)).then((raw) => {
        const parsed = parseUploadFolders(raw);
        if (!parsed) throw invalidResponse("transfer_upload_folders");
        return parsed;
      }),
    controlUploadFolders: (input) =>
      callIpc("transfer_upload_folder_control", () => commands.transferUploadFolderControl(input)).then((raw) => {
        const parsed = parseUploadFolders(raw);
        if (!parsed) throw invalidResponse("transfer_upload_folder_control");
        return parsed;
      }),
    listUploadFolderFiles: (input) =>
      callIpc("transfer_upload_folder_files", () => commands.transferUploadFolderFiles(input)).then((page) => {
        const validNumber = (value: unknown) => typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
        if (!page || typeof page.sourceReadable !== "boolean" || !validNumber(page.total) || !page.counts ||
            ![page.counts.sending, page.counts.waiting, page.counts.done, page.counts.failed].every(validNumber) ||
            !Array.isArray(page.items) || !page.items.every((row) => row && typeof row.path === "string" &&
              validNumber(row.sizeBytes) && validNumber(row.bytesDone) && validNumber(row.speedBps) &&
              ["sending", "waiting", "done", "failed"].includes(row.state) &&
              (row.reason === null || typeof row.reason === "string"))) {
          throw invalidResponse("transfer_upload_folder_files");
        }
        return page;
      }),
    listUploadFolderFailures: (input) =>
      callIpc("transfer_upload_folder_failures", () => commands.transferUploadFolderFailures(input)).then((raw) => {
        const parsed = parseUploadFolderFailuresPage(raw);
        if (!parsed) throw invalidResponse("transfer_upload_folder_failures");
        return parsed;
      }),
  };

  return { uploadPort, folderJobsPort };
}

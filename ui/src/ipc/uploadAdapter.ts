import type { UploadPort } from "../features/uploads";
import { callIpc, hasCapability } from "./client";
import { commands } from "./commands";
import { type CapabilitySnapshotDto } from "./generated/bindings";

export function createUploadAdapter(capabilities: CapabilitySnapshotDto): { uploadPort?: UploadPort } {
  if (!hasCapability(capabilities, "transfer.upload.enqueue")) return {};
  return {
    uploadPort: {
      pickUploadSources: (input) => callIpc("transfer_pick_upload_sources", () => commands.transferPickUploadSources(input)),
      enqueueUpload: (input) => callIpc("transfer_enqueue_upload", () => commands.transferEnqueueUpload(input)),
      ...(hasCapability(capabilities, "transfer.upload.result") ? {
        reconcileUpload: (input) => callIpc("transfer_reconcile_upload", () => commands.transferReconcileUpload(input)),
      } : {}),
    },
  };
}

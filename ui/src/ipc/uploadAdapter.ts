import type { UploadPort } from "../features/uploads";
import { callIpc, hasCapability } from "./client";
import { commands, type CapabilitySnapshotDto } from "./generated/bindings";

export function createUploadAdapter(capabilities: CapabilitySnapshotDto): { uploadPort?: UploadPort } {
  if (!hasCapability(capabilities, "transfer.upload.enqueue")) return {};
  return {
    uploadPort: {
      pickUploadSources: (input) => callIpc(() => commands.transferPickUploadSources(input)),
      enqueueUpload: (input) => callIpc(() => commands.transferEnqueueUpload(input)),
      ...(hasCapability(capabilities, "transfer.upload.result") ? {
        reconcileUpload: (input) => callIpc(() => commands.transferReconcileUpload(input)),
      } : {}),
    },
  };
}

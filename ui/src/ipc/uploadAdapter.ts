import type { UploadPort } from "../features/uploads";
import { callIpc } from "./client";
import { commands, type CapabilitySnapshotDto } from "./generated/bindings";

export function createUploadAdapter(capabilities: CapabilitySnapshotDto): { uploadPort?: UploadPort } {
  const enabled = (id: string) => capabilities.operations.some((operation) =>
    operation.operationId === id && operation.enabled);
  if (!enabled("transfer.upload.enqueue")) return {};
  return {
    uploadPort: {
      pickUploadSources: (input) => callIpc(() => commands.transferPickUploadSources(input)),
      enqueueUpload: (input) => callIpc(() => commands.transferEnqueueUpload(input)),
      ...(enabled("transfer.upload.result") ? {
        reconcileUpload: (input) => callIpc(() => commands.transferReconcileUpload(input)),
      } : {}),
    },
  };
}

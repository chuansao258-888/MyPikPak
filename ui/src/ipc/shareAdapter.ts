import { callIpc } from "./client";
import { commands, type CapabilitySnapshotDto } from "./generated/bindings";
import type { SharePort } from "../features/shares";

export function createShareAdapter(capabilities: CapabilitySnapshotDto) {
  const enabled = (id: string) => capabilities.operations.some((operation) =>
    operation.operationId === id && operation.enabled);
  const canRevoke = enabled("share.revoke");
  const sharePort: SharePort = {
    create: enabled("share.create") ? (input) => callIpc(() => commands.shareCreate(input)) : undefined,
    copyLink: (input) => callIpc(() => commands.shareCopyLink(input)),
    list: enabled("share.list") ? (input) => callIpc(() => commands.shareList(input)) : undefined,
    loadSnapshot: enabled("share.list")
      ? (input) => callIpc(() => commands.shareSnapshot({
          expectedSessionId: input.expectedSessionId,
          statusFilter: input.statusFilter,
          sortKey: input.sortKey ?? null,
        }))
      : undefined,
    get: enabled("share.get") ? (input) => callIpc(() => commands.shareGet(input)) : undefined,
    update: enabled("share.update") ? (input) => callIpc(() => commands.shareUpdate(input)) : undefined,
    issueConfirmation: canRevoke ? (input) => callIpc(() => commands.shareIssueRevokeConfirmation(input)) : undefined,
    revoke: canRevoke ? (input) => callIpc(() => commands.shareRevoke(input)) : undefined,
    reconcile: (input) => callIpc(() => commands.shareReconcileMutation(input)),
    resolve: enabled("share.resolve") ? (input) => callIpc(() => commands.shareResolveCode(input)) : undefined,
    save: enabled("share.save") ? (input) => callIpc(() => commands.shareSave(input)) : undefined,
  };
  return { sharePort };
}

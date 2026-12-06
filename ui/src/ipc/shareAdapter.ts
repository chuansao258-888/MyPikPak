import { callIpc, hasCapability } from "./client";
import { commands, type CapabilitySnapshotDto } from "./generated/bindings";
import type { SharePort } from "../features/shares";

export function createShareAdapter(capabilities: CapabilitySnapshotDto) {
  const canRevoke = hasCapability(capabilities, "share.revoke");
  const sharePort: SharePort = {
    create: hasCapability(capabilities, "share.create") ? (input) => callIpc(() => commands.shareCreate(input)) : undefined,
    copyLink: (input) => callIpc(() => commands.shareCopyLink(input)),
    list: hasCapability(capabilities, "share.list") ? (input) => callIpc(() => commands.shareList(input)) : undefined,
    loadSnapshot: hasCapability(capabilities, "share.list")
      ? (input) => callIpc(() => commands.shareSnapshot({
          expectedSessionId: input.expectedSessionId,
          statusFilter: input.statusFilter,
          sortKey: input.sortKey ?? null,
        }))
      : undefined,
    get: hasCapability(capabilities, "share.get") ? (input) => callIpc(() => commands.shareGet(input)) : undefined,
    update: hasCapability(capabilities, "share.update") ? (input) => callIpc(() => commands.shareUpdate(input)) : undefined,
    issueConfirmation: canRevoke ? (input) => callIpc(() => commands.shareIssueRevokeConfirmation(input)) : undefined,
    revoke: canRevoke ? (input) => callIpc(() => commands.shareRevoke(input)) : undefined,
    reconcile: (input) => callIpc(() => commands.shareReconcileMutation(input)),
    resolve: hasCapability(capabilities, "share.resolve") ? (input) => callIpc(() => commands.shareResolveCode(input)) : undefined,
    save: hasCapability(capabilities, "share.save") ? (input) => callIpc(() => commands.shareSave(input)) : undefined,
  };
  return { sharePort };
}

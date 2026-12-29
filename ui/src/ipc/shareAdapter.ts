import { callIpc, hasCapability } from "./client";
import { commands } from "./commands";
import { type CapabilitySnapshotDto } from "./generated/bindings";
import type { SharePort } from "../features/shares";

export function createShareAdapter(capabilities: CapabilitySnapshotDto) {
  const canRevoke = hasCapability(capabilities, "share.revoke");
  const sharePort: SharePort = {
    create: hasCapability(capabilities, "share.create") ? (input) => callIpc("share_create", () => commands.shareCreate(input)) : undefined,
    copyLink: (input) => callIpc("share_copy_link", () => commands.shareCopyLink(input)),
    list: hasCapability(capabilities, "share.list") ? (input) => callIpc("share_list", () => commands.shareList(input)) : undefined,
    loadSnapshot: hasCapability(capabilities, "share.list")
      ? (input) => callIpc("share_snapshot", () => commands.shareSnapshot({
          expectedSessionId: input.expectedSessionId,
          statusFilter: input.statusFilter,
          sortKey: input.sortKey ?? null,
        }))
      : undefined,
    get: hasCapability(capabilities, "share.get") ? (input) => callIpc("share_get", () => commands.shareGet(input)) : undefined,
    update: hasCapability(capabilities, "share.update") ? (input) => callIpc("share_update", () => commands.shareUpdate(input)) : undefined,
    issueConfirmation: canRevoke ? (input) => callIpc("share_issue_revoke_confirmation", () => commands.shareIssueRevokeConfirmation(input)) : undefined,
    revoke: canRevoke ? (input) => callIpc("share_revoke", () => commands.shareRevoke(input)) : undefined,
    reconcile: (input) => callIpc("share_reconcile_mutation", () => commands.shareReconcileMutation(input)),
    resolve: hasCapability(capabilities, "share.resolve") ? (input) => callIpc("share_resolve_code", () => commands.shareResolveCode(input)) : undefined,
    browse: hasCapability(capabilities, "share.browse") ? (input) => callIpc("share_browse", () => commands.shareBrowse(input)) : undefined,
    save: hasCapability(capabilities, "share.save") ? (input) => callIpc("share_save", () => commands.shareSave(input)) : undefined,
  };
  return { sharePort };
}

import { Channel } from "@tauri-apps/api/core";
import { callIpc, hasCapability } from "./client";
import { commands } from "./commands";
import { type CapabilitySnapshotDto, type TrashChangeDto } from "./generated/bindings";
import type { TrashPort } from "../features/trash";

export function createTrashAdapter(capabilities: CapabilitySnapshotDto) {
  const canPurge = hasCapability(capabilities, "trash.entry.purge");
  const canEmpty = hasCapability(capabilities, "trash.empty");
  const trashPort: TrashPort = {
    list: (input) => callIpc("trash_list", () => commands.trashList(input)),
    loadSnapshot: hasCapability(capabilities, "trash.list")
      ? (input) => callIpc("trash_snapshot", () => commands.trashSnapshot({
          expectedSessionId: input.expectedSessionId,
          filterCategory: input.filterCategory ?? null,
          sortDirection: input.sortDirection ?? null,
        }))
      : undefined,
    subscribeChanges: hasCapability(capabilities, "trash.list")
      ? ({ expectedSessionId }, onEvent) => {
          const channel = new Channel<TrashChangeDto>((event) => onEvent(event));
          void callIpc("trash_subscribe_changes", () =>
            commands.trashSubscribeChanges({ expectedSessionId }, channel)).catch(() => {
            channel.onmessage = () => {};
          });
          return () => {
            channel.onmessage = () => {};
          };
        }
      : undefined,
    moveToTrash: hasCapability(capabilities, "trash.entry.remove")
      ? (input) => callIpc("trash_move", () => commands.trashMove(input)).then((out) => out.results) : undefined,
    restore: hasCapability(capabilities, "trash.entry.restore")
      ? (input) => callIpc("trash_restore", () => commands.trashRestore(input)) : undefined,
    issueConfirmation: canPurge || canEmpty
      ? (input) => callIpc("trash_issue_confirmation", () => commands.trashIssueConfirmation(input)) : undefined,
    deletePermanently: canPurge
      ? (input) => callIpc("trash_delete_permanently", () => commands.trashDeletePermanently(input)) : undefined,
    empty: canEmpty
      ? (input) => callIpc("trash_empty", () => commands.trashEmpty(input)) : undefined,
    reconcileMutation: (input) => callIpc("trash_reconcile_mutation", () => commands.trashReconcileMutation(input)),
  };
  return { trashPort, canListTrash: hasCapability(capabilities, "trash.list"), canEmptyTrash: canEmpty };
}

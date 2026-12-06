import { callIpc, hasCapability } from "./client";
import { commands, type CapabilitySnapshotDto } from "./generated/bindings";
import type { TrashPort } from "../features/trash";

export function createTrashAdapter(capabilities: CapabilitySnapshotDto) {
  const canPurge = hasCapability(capabilities, "trash.entry.purge");
  const canEmpty = hasCapability(capabilities, "trash.empty");
  const trashPort: TrashPort = {
    list: (input) => callIpc(() => commands.trashList(input)),
    loadSnapshot: hasCapability(capabilities, "trash.list")
      ? (input) => callIpc(() => commands.trashSnapshot({
          expectedSessionId: input.expectedSessionId,
          filterCategory: input.filterCategory ?? null,
          sortDirection: input.sortDirection ?? null,
        }))
      : undefined,
    moveToTrash: hasCapability(capabilities, "trash.entry.remove")
      ? (input) => callIpc(() => commands.trashMove(input)).then((out) => out.results) : undefined,
    restore: hasCapability(capabilities, "trash.entry.restore")
      ? (input) => callIpc(() => commands.trashRestore(input)) : undefined,
    issueConfirmation: canPurge || canEmpty
      ? (input) => callIpc(() => commands.trashIssueConfirmation(input)) : undefined,
    deletePermanently: canPurge
      ? (input) => callIpc(() => commands.trashDeletePermanently(input)) : undefined,
    empty: canEmpty
      ? (input) => callIpc(() => commands.trashEmpty(input)) : undefined,
    reconcileMutation: (input) => callIpc(() => commands.trashReconcileMutation(input)),
  };
  return { trashPort, canListTrash: hasCapability(capabilities, "trash.list"), canEmptyTrash: canEmpty };
}

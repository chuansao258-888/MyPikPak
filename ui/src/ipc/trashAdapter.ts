import { callIpc } from "./client";
import { commands, type CapabilitySnapshotDto } from "./generated/bindings";
import type { TrashPort } from "../features/trash";

export function createTrashAdapter(capabilities: CapabilitySnapshotDto) {
  const enabled = (id: string) => capabilities.operations.some((operation) =>
    operation.operationId === id && operation.enabled);
  const canPurge = enabled("trash.entry.purge");
  const canEmpty = enabled("trash.empty");
  const trashPort: TrashPort = {
    list: (input) => callIpc(() => commands.trashList(input)),
    loadSnapshot: enabled("trash.list")
      ? (input) => callIpc(() => commands.trashSnapshot({
          expectedSessionId: input.expectedSessionId,
          filterCategory: input.filterCategory ?? null,
          sortDirection: input.sortDirection ?? null,
        }))
      : undefined,
    moveToTrash: enabled("trash.entry.remove")
      ? (input) => callIpc(() => commands.trashMove(input)).then((out) => out.results) : undefined,
    restore: enabled("trash.entry.restore")
      ? (input) => callIpc(() => commands.trashRestore(input)) : undefined,
    issueConfirmation: canPurge || canEmpty
      ? (input) => callIpc(() => commands.trashIssueConfirmation(input)) : undefined,
    deletePermanently: canPurge
      ? (input) => callIpc(() => commands.trashDeletePermanently(input)) : undefined,
    empty: canEmpty
      ? (input) => callIpc(() => commands.trashEmpty(input)) : undefined,
    reconcileMutation: (input) => callIpc(() => commands.trashReconcileMutation(input)),
  };
  return { trashPort, canListTrash: enabled("trash.list"), canEmptyTrash: canEmpty };
}

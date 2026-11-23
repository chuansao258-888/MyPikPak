import { expect, it, vi } from "vitest";
import { createTrashAdapter } from "../../src/ipc/trashAdapter";
import type { CapabilitySnapshotDto } from "../../src/ipc/generated/bindings";

const commands = vi.hoisted(() => ({ trashRestore: vi.fn(), trashIssueConfirmation: vi.fn() }));
vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));

const enabled = (operationId: string): CapabilitySnapshotDto["operations"][number] => ({
  operationId, enabled: true, capabilityFamily: "PK-TRASH", surface: "UNDECIDED",
  evidenceLevel: "SOURCE_CANDIDATE", status: "NOT_RUN", implementedInModule: "M4",
});

it("gates purge and empty independently and forwards nullable restore destination", async () => {
  const { trashPort, canListTrash } = createTrashAdapter({ operations: [enabled("trash.entry.restore"), enabled("trash.entry.purge")] });
  expect(canListTrash).toBe(false);
  expect(trashPort.empty).toBeUndefined();
  expect(trashPort.deletePermanently).toBeDefined();
  const call = { expectedSessionId: "s", entryIds: ["a"], targetFolderId: null, requestId: "r" };
  commands.trashRestore.mockResolvedValue({ status: "restored", results: [], targetLabel: "" });
  await trashPort.restore?.(call);
  expect(commands.trashRestore).toHaveBeenCalledExactlyOnceWith(call);
  commands.trashIssueConfirmation.mockRejectedValue("internal remote exception");
  await expect(trashPort.issueConfirmation?.({ expectedSessionId: "s", scope: { kind: "delete_selected", targetIds: ["a"] } }))
    .rejects.toMatchObject({ code: "ipc_failed", messageKey: "ipc.failed" });
});

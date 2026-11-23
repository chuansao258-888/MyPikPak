import { expect, it, vi } from "vitest";
import { createShareAdapter } from "../../src/ipc/shareAdapter";
import type { CapabilitySnapshotDto } from "../../src/ipc/generated/bindings";

const commands = vi.hoisted(() => ({ shareSave: vi.fn(), shareCopyLink: vi.fn() }));
vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));

const capability = (operationId: string): CapabilitySnapshotDto["operations"][number] => ({
  operationId, enabled: true, capabilityFamily: "PK-SHARE", status: "NOT_RUN",
  evidenceLevel: "SOURCE_CANDIDATE", surface: "UNDECIDED", implementedInModule: "M6",
});
it("gates actions by operation but always exposes local copy and forwards a nullable cloud target", async () => {
  const { sharePort } = createShareAdapter({ operations: [capability("share.save")] });
  expect(sharePort.create).toBeUndefined();
  expect(sharePort.list).toBeUndefined();
  expect(sharePort.revoke).toBeUndefined();
  expect(sharePort.copyLink).toBeTypeOf("function");
  const input = { shareCode: "DEMO-external", targetFolderId: null, itemIds: ["a"], expectedSessionId: "s", requestId: "r" };
  commands.shareSave.mockResolvedValue({ results: [], savedCount: 0, targetPathLabel: "我的云盘" });
  expect(await sharePort.save?.(input)).toMatchObject({ savedCount: 0 });
  expect(commands.shareSave).toHaveBeenCalledExactlyOnceWith(input);
  commands.shareSave.mockRejectedValue("invalid args `input` for command `share_save`: private unstructured payload");
  await expect(sharePort.save?.(input)).rejects.toEqual({ code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" });
});

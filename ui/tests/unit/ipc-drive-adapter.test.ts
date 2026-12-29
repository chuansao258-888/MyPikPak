import { describe, expect, it, vi } from "vitest";
import { createDriveAdapter } from "../../src/ipc/driveAdapter";
import type { CapabilitySnapshotDto, DriveListInputDto_Deserialize } from "../../src/ipc/generated/bindings";

const commands = vi.hoisted(() => ({
  driveList: vi.fn(),
  driveGet: vi.fn(),
  driveCreateFolder: vi.fn(),
  driveApplyDefaultPins: vi.fn(),
}));
vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));
vi.mock("@tauri-apps/api/webviewWindow", () => ({ getCurrentWebviewWindow: () => ({ label: "workspace" }) }));

const enabled = (id: string): CapabilitySnapshotDto["operations"][number] => ({
  operationId: id, enabled: true, capabilityFamily: "PK-DRIVE", surface: "UNDECIDED",
  evidenceLevel: "SOURCE_CANDIDATE", status: "NOT_RUN", implementedInModule: "M2",
});

describe("Drive IPC adapter", () => {
  it("sends a single generated command with a required nullable parent and no channel", async () => {
    const { drivePort, canListDrive, windowLabel } = createDriveAdapter({
      operations: [enabled("drive.list.children"), enabled("drive.item.get")],
    });
    expect({ canListDrive, windowLabel }).toEqual({ canListDrive: true, windowLabel: "workspace" });
    const root = { parentId: null, expectedSessionId: "S" } satisfies DriveListInputDto_Deserialize;
    // @ts-expect-error The generated deserializer requires an explicit parent.
    const missing: DriveListInputDto_Deserialize = { expectedSessionId: "S" };
    // @ts-expect-error Unknown keys are rejected by the generated input.
    const unknown: DriveListInputDto_Deserialize = { ...root, unknown: true };
    commands.driveList.mockReset().mockResolvedValueOnce({
      items: [{ id: "item", name: "item", sizeBytes: Number.MAX_SAFE_INTEGER }], nextCursor: null,
    }).mockRejectedValueOnce("invalid args `input` for command `drive_list`: missing field `parentId`")
      .mockRejectedValueOnce("invalid args `input` for command `drive_list`: unknown field `unknown`");
    await expect(drivePort.listDirectory(root)).resolves.toMatchObject({ items: [{ sizeBytes: Number.MAX_SAFE_INTEGER }] });
    for (const input of [missing, unknown]) {
      await expect(drivePort.listDirectory(input)).rejects.toMatchObject({ code: "invalid_input", retry: "none" });
    }
    expect(commands.driveList.mock.calls).toEqual([[root], [missing], [unknown]]);
    commands.driveGet.mockRejectedValueOnce({ code: "drive_timeout", messageKey: "drive.details_failed", retry: "manual", operationId: "drive.item.get" });
    await expect(drivePort.getEntry?.({ entryId: "item", expectedSessionId: "S" })).rejects.toMatchObject({
      messageKey: "drive.details_failed", operationId: "drive.item.get",
    });
    expect(commands.driveGet).toHaveBeenCalledExactlyOnceWith({ entryId: "item", expectedSessionId: "S" });
    commands.driveApplyDefaultPins.mockResolvedValueOnce({ changed: true, pending: false });
    await expect(drivePort.applyDefaultPins?.({ expectedSessionId: "S" })).resolves.toEqual({ changed: true, pending: false });
    expect(commands.driveApplyDefaultPins).toHaveBeenCalledExactlyOnceWith({ expectedSessionId: "S" });
  });

  it("exposes the capabilities independently and masks unknown framework errors", async () => {
    const { drivePort, canListDrive } = createDriveAdapter({ operations: [] });
    expect(canListDrive).toBe(false);
    expect(drivePort.getEntry).toBeUndefined();
    commands.driveList.mockRejectedValueOnce("provider error with private arguments");
    await expect(drivePort.listDirectory({ parentId: null, expectedSessionId: "S" })).rejects.toEqual({
      code: "ipc_failed", messageKey: "ipc.failed", retry: "manual",
    });
  });

  it("exposes create independently and preserves its required null root", async () => {
    const { drivePort } = createDriveAdapter({ operations: [enabled("drive.folder.create")] });
    expect(drivePort.listFolders).toBeUndefined();
    expect(drivePort.renameEntry).toBeUndefined();
    expect(drivePort.moveEntries).toBeUndefined();
    const input = { parentId: null, expectedSessionId: "S", requestId: "R", name: "album" };
    const conflict = { status: "name_conflict", suggestedName: "album(1)" };
    commands.driveCreateFolder.mockResolvedValue(conflict);
    await expect(drivePort.createFolder?.(input)).resolves.toEqual(conflict);
    expect(commands.driveCreateFolder).toHaveBeenCalledExactlyOnceWith(input);
  });
});

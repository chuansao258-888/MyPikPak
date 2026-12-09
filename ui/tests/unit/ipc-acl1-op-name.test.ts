// ACL-1: an ACL rejection arrives as a bare string with no operationId, so the
// subscription/forced adapters must pass the command name into callIpc or the
// rolling log reads `op=-` and the rejection is unattributable.
import { describe, expect, it, vi } from "vitest";

const logged: string[] = [];
vi.mock("../../src/ipc/diagnostics", () => ({
  logUiDiagnostic: (_level: string, _source: string, message: string) => {
    logged.push(message);
  },
}));

const commands = vi.hoisted(() => ({
  driveForceSync: vi.fn(),
  driveSubscribeChanges: vi.fn(),
  playHistorySnapshot: vi.fn(),
}));
vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));
vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: () => ({ label: "workspace" }),
}));
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class FakeChannel {
    onmessage?: (message: unknown) => void;
    constructor(onmessage?: (message: unknown) => void) {
      this.onmessage = onmessage;
    }
  },
}));

import { createDriveAdapter } from "../../src/ipc/driveAdapter";
import { createHistoryAdapter } from "../../src/ipc/historyAdapter";

type CapabilityDescriptor = import("../../src/ipc/generated/bindings").CapabilityDescriptorDto;

function op(operationId: string, family: CapabilityDescriptor["capabilityFamily"]): CapabilityDescriptor {
  return {
    operationId,
    enabled: true,
    capabilityFamily: family,
    surface: "LOCAL",
    evidenceLevel: "FIXTURE_TESTED",
    status: "CONFIRMED",
    implementedInModule: "M2",
  };
}

const aclDenied = (command: string) => `Command ${command} not allowed by ACL`;

describe("ACL-1 IPC rejections carry the command name", () => {
  it("drive_force_sync and drive_subscribe_changes log op=<command>, never op=-", async () => {
    const { drivePort } = createDriveAdapter({ operations: [op("drive.list.children", "PK-DRIVE")] });
    commands.driveForceSync.mockRejectedValueOnce(aclDenied("drive_force_sync"));
    await expect(
      drivePort.forceSync?.({ expectedSessionId: "S" }),
    ).rejects.toMatchObject({ code: "permission_denied" });

    commands.driveSubscribeChanges.mockRejectedValueOnce(aclDenied("drive_subscribe_changes"));
    drivePort.subscribeChanges?.({ expectedSessionId: "S" } as never, () => {});
    await vi.waitFor(() => {
      expect(logged.some((line) => line.includes("op=drive_subscribe_changes"))).toBe(true);
    });

    expect(logged).toContain(
      "code=permission_denied op=drive_force_sync key=ipc.permission_denied",
    );
    expect(
      logged.some(
        (line) =>
          line.includes("code=permission_denied") &&
          line.includes("op=drive_subscribe_changes") &&
          !line.includes("op=- "),
      ),
    ).toBe(true);
  });

  it("play_history_snapshot logs op=play_history_snapshot on rejection", async () => {
    const { historyPort } = createHistoryAdapter({ operations: [op("media.stream.resolve", "PK-MEDIA")] });
    commands.playHistorySnapshot.mockRejectedValueOnce(aclDenied("play_history_snapshot"));
    await expect(
      historyPort!.snapshot!({ filter: "all", expectedSessionId: "S" }),
    ).rejects.toMatchObject({ code: "permission_denied" });
    expect(logged).toContain(
      "code=permission_denied op=play_history_snapshot key=ipc.permission_denied",
    );
  });
});

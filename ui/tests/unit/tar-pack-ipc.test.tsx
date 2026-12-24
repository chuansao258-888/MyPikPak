import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const commands = vi.hoisted(() => ({
  cloudCreateTarPack: vi.fn(),
}));

vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));
vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: () => ({ label: "workspace" }),
}));
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class Channel {},
}));

import { createCloudAdapter } from "../../src/ipc/cloudAdapter";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";

const entry: DriveEntry = {
  id: "one",
  name: "旅行照片",
  kind: "folder",
  category: "folder",
  sizeBytes: null,
  modifiedAt: null,
  starred: false,
};
const port: DrivePort = { listDirectory: async () => ({ items: [entry], nextCursor: null }) };

const enabled = (id: string): import("../../src/ipc/generated/bindings").CapabilitySnapshotDto["operations"][number] => ({
  operationId: id,
  enabled: true,
  capabilityFamily: "PK-CLOUD",
  surface: "UNDECIDED",
  evidenceLevel: "SOURCE_CANDIDATE",
  status: "NOT_RUN",
  implementedInModule: "M4",
});

describe("FB-19 tar pack IPC payload", () => {
  beforeEach(() => {
    commands.cloudCreateTarPack.mockReset().mockResolvedValue({
      operationId: "tar-1",
      state: "pending",
      replayed: false,
      errorCode: null,
    });
  });

  it("posts an explicit JSON-serializable DTO without origin and calls the command once", async () => {
    const { cloudPort } = createCloudAdapter({
      operations: [enabled("cloud.task.create"), enabled("cloud.tar.create"), enabled("cloud.tar.status")],
    });
    render(
      <FilesPage
        sessionId="s"
        drivePort={port}
        rootResetSignal={0}
        onSessionChanged={vi.fn()}
        createTarPack={cloudPort?.createTarPack}
      />,
    );
    const row = await screen.findByRole("option");
    fireEvent.click(row);
    fireEvent.click(screen.getByRole("button", { name: "打包为 tar" }));
    const dialog = screen.getByRole("dialog", { name: "打包为 tar" });
    fireEvent.change(within(dialog).getByRole("textbox"), { target: { value: "资料" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "打包" }));

    await waitFor(() => expect(commands.cloudCreateTarPack).toHaveBeenCalledTimes(1));
    const payload = commands.cloudCreateTarPack.mock.calls[0]![0] as Record<string, unknown>;
    expect(payload).not.toHaveProperty("origin");
    expect(Object.keys(payload).sort()).toEqual([
      "entryIds",
      "expectedSessionId",
      "fileName",
      "originFolderId",
      "requestId",
    ]);
    expect(payload.entryIds).toEqual(["one"]);
    expect(payload.originFolderId).toBeNull();
    expect(payload.fileName).toBe("资料");
    expect(payload.expectedSessionId).toBe("s");
    expect(typeof payload.requestId).toBe("string");
    expect(() => JSON.stringify(payload)).not.toThrow();
    expect(JSON.parse(JSON.stringify(payload))).toEqual(payload);
  });

  it("LC-5 the release adapter hides the name field and its empty name ends in an accepted request", async () => {
    const { cloudPort, tarNameManagedByServer } = createCloudAdapter({
      operations: [enabled("cloud.task.create"), enabled("cloud.tar.create"), enabled("cloud.tar.status")],
    });
    render(<FilesPage sessionId="s" drivePort={port} rootResetSignal={0} onSessionChanged={vi.fn()}
      createTarPack={cloudPort?.createTarPack} tarNameManagedByServer={tarNameManagedByServer} />);
    fireEvent.click(await screen.findByRole("option"));
    fireEvent.click(screen.getByRole("button", { name: "打包为 tar" }));
    const dialog = screen.getByRole("dialog", { name: "打包为 tar" });
    expect(within(dialog).queryByRole("textbox")).toBeNull();
    fireEvent.click(within(dialog).getByRole("button", { name: "打包" }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "打包为 tar" })).toBeNull());
    expect(commands.cloudCreateTarPack).toHaveBeenCalledOnce();
    expect(commands.cloudCreateTarPack).toHaveBeenCalledWith(expect.objectContaining({ entryIds: ["one"], fileName: "" }));
  });
});

import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { DrivePort } from "../features/files";
import { callIpc } from "./client";
import { commands, type CapabilitySnapshotDto } from "./generated/bindings";

export function createDriveAdapter(capabilities: CapabilitySnapshotDto) {
  const enabled = (id: string) => capabilities.operations.some((operation) =>
    operation.operationId === id && operation.enabled);
  const drivePort: DrivePort = {
    listDirectory: (input) => callIpc(() => commands.driveList(input)),
    getEntry: enabled("drive.item.get") ? (input) => callIpc(() => commands.driveGet(input)) : undefined,
  };
  return { drivePort, canListDrive: enabled("drive.list.children"), windowLabel: getCurrentWebviewWindow().label };
}

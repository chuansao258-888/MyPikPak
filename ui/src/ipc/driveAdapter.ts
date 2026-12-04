import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { Channel } from "@tauri-apps/api/core";
import type { DrivePort } from "../features/files";
import { callIpc } from "./client";
import { commands, type CapabilitySnapshotDto, type DriveChangeDto } from "./generated/bindings";

export function createDriveAdapter(capabilities: CapabilitySnapshotDto) {
  const enabled = (id: string) => capabilities.operations.some((operation) =>
    operation.operationId === id && operation.enabled);
  const drivePort: DrivePort = {
    listPins: (input) => callIpc(() => commands.driveListPins(input)),
    pinEntry: (input) => callIpc(() => commands.drivePinEntry(input)).then(() => undefined),
    unpinEntry: (input) => callIpc(() => commands.driveUnpinEntry(input)).then(() => undefined),
    forceSync: (input) => callIpc(() => commands.driveForceSync(input)).then(() => undefined),
    displayList: (input) => callIpc(() => commands.driveDisplayList(input)),
    displaySet: (input) => callIpc(() => commands.driveDisplaySet(input)),
    listDirectory: (input) => callIpc(() => commands.driveList(input)),
    getEntry: enabled("drive.item.get") ? (input) => callIpc(() => commands.driveGet(input)) : undefined,
    createFolder: enabled("drive.folder.create")
      ? (input) => callIpc(() => commands.driveCreateFolder(input)) : undefined,
    renameEntry: enabled("drive.entry.rename")
      ? (input) => callIpc(() => commands.driveRename(input)) : undefined,
    setStarred: enabled("drive.entry.star")
      ? (input) => callIpc(() => commands.driveSetStarred(input)).then((out) => out.results) : undefined,
    listFolders: enabled("drive.list.children")
      ? (input) => callIpc(() => commands.driveListFolders(input)) : undefined,
    moveEntries: enabled("drive.entry.move")
      ? (input) => callIpc(() => commands.driveMove(input)) : undefined,
    copyEntries: enabled("drive.entry.copy")
      ? (input) => callIpc(() => commands.driveCopy(input)) : undefined,
    listFacet: enabled("drive.list.facet")
      ? (input) => callIpc(() => commands.driveListFacet(input)) : undefined,
    readFacetSnapshot: enabled("drive.list.facet")
      ? (input) => callIpc(() => commands.driveFacetSnapshot(input)) : undefined,
    subscribeChanges: (input, onEvent) => {
      let active = true;
      const channel = new Channel<DriveChangeDto>((event) => {
        if (active) onEvent(event);
      });
      void callIpc(() => commands.driveSubscribeChanges(input, channel));
      return () => { active = false; channel.onmessage = () => {}; };
    },
    folderPreviews: (input) => callIpc(() => commands.driveFolderPreviews(input)),
    requestThumbnailHandles: (input) => callIpc(() => commands.driveThumbnailHandles(input)),
    cancelThumbnails: (input) => callIpc(() => commands.driveCancelThumbnails(input)).then(() => undefined),
    reconcileMutation: (input) => callIpc(() => commands.driveReconcileMutation(input)),
  };
  return { drivePort, canListDrive: enabled("drive.list.children"), windowLabel: getCurrentWebviewWindow().label };
}

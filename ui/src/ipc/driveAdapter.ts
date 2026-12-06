import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { Channel } from "@tauri-apps/api/core";
import type { DrivePort } from "../features/files";
import { callIpc, hasCapability } from "./client";
import { commands, type CapabilitySnapshotDto, type DriveChangeDto } from "./generated/bindings";

export function createDriveAdapter(capabilities: CapabilitySnapshotDto) {
  const drivePort: DrivePort = {
    listPins: (input) => callIpc(() => commands.driveListPins(input)),
    pinEntry: (input) => callIpc(() => commands.drivePinEntry(input)).then(() => undefined),
    unpinEntry: (input) => callIpc(() => commands.driveUnpinEntry(input)).then(() => undefined),
    forceSync: (input) => callIpc(() => commands.driveForceSync(input)).then(() => undefined),
    displayList: (input) => callIpc(() => commands.driveDisplayList(input)),
    displaySet: (input) => callIpc(() => commands.driveDisplaySet(input)),
    listDirectory: (input) => callIpc(() => commands.driveList(input)),
    getEntry: hasCapability(capabilities, "drive.item.get") ? (input) => callIpc(() => commands.driveGet(input)) : undefined,
    createFolder: hasCapability(capabilities, "drive.folder.create")
      ? (input) => callIpc(() => commands.driveCreateFolder(input)) : undefined,
    renameEntry: hasCapability(capabilities, "drive.entry.rename")
      ? (input) => callIpc(() => commands.driveRename(input)) : undefined,
    setStarred: hasCapability(capabilities, "drive.entry.star")
      ? (input) => callIpc(() => commands.driveSetStarred(input)).then((out) => out.results) : undefined,
    listFolders: hasCapability(capabilities, "drive.list.children")
      ? (input) => callIpc(() => commands.driveListFolders(input)) : undefined,
    moveEntries: hasCapability(capabilities, "drive.entry.move")
      ? (input) => callIpc(() => commands.driveMove(input)) : undefined,
    copyEntries: hasCapability(capabilities, "drive.entry.copy")
      ? (input) => callIpc(() => commands.driveCopy(input)) : undefined,
    listFacet: hasCapability(capabilities, "drive.list.facet")
      ? (input) => callIpc(() => commands.driveListFacet(input)) : undefined,
    readFacetSnapshot: hasCapability(capabilities, "drive.list.facet")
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
  return { drivePort, canListDrive: hasCapability(capabilities, "drive.list.children"), windowLabel: getCurrentWebviewWindow().label };
}

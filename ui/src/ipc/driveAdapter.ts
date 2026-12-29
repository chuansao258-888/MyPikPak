import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { DrivePort } from "../features/files";
import { callIpc, hasCapability } from "./client";
import { commands } from "./commands";
import { createDriveChangeHub } from "./driveChangeHub";
import { type CapabilitySnapshotDto } from "./generated/bindings";

export function createDriveAdapter(capabilities: CapabilitySnapshotDto) {
  const drivePort: DrivePort = {
    listPins: (input) => callIpc("drive_list_pins", () => commands.driveListPins(input)),
    applyDefaultPins: (input) => callIpc("drive_apply_default_pins", () => commands.driveApplyDefaultPins(input)),
    pinEntry: (input) => callIpc("drive_pin_entry", () => commands.drivePinEntry(input)).then(() => undefined),
    unpinEntry: (input) => callIpc("drive_unpin_entry", () => commands.driveUnpinEntry(input)).then(() => undefined),
    forceSync: (input) =>
      callIpc("drive_force_sync", () => commands.driveForceSync(input)).then(() => undefined),
    displayList: (input) => callIpc("drive_display_list", () => commands.driveDisplayList(input)),
    displaySet: (input) => callIpc("drive_display_set", () => commands.driveDisplaySet(input)),
    listDirectory: (input) => callIpc("drive_list", () => commands.driveList(input)),
    getEntry: hasCapability(capabilities, "drive.item.get") ? (input) => callIpc("drive_get", () => commands.driveGet(input)) : undefined,
    createFolder: hasCapability(capabilities, "drive.folder.create")
      ? (input) => callIpc("drive_create_folder", () => commands.driveCreateFolder(input)) : undefined,
    renameEntry: hasCapability(capabilities, "drive.entry.rename")
      ? (input) => callIpc("drive_rename", () => commands.driveRename(input)) : undefined,
    setStarred: hasCapability(capabilities, "drive.entry.star")
      ? (input) => callIpc("drive_set_starred", () => commands.driveSetStarred(input)).then((out) => out.results) : undefined,
    listFolders: hasCapability(capabilities, "drive.list.children")
      ? (input) => callIpc("drive_list_folders", () => commands.driveListFolders(input)) : undefined,
    moveEntries: hasCapability(capabilities, "drive.entry.move")
      ? (input) => callIpc("drive_move", () => commands.driveMove(input)) : undefined,
    copyEntries: hasCapability(capabilities, "drive.entry.copy")
      ? (input) => callIpc("drive_copy", () => commands.driveCopy(input)) : undefined,
    listFacet: hasCapability(capabilities, "drive.list.facet")
      ? (input) => callIpc("drive_list_facet", () => commands.driveListFacet(input)) : undefined,
    readFacetSnapshot: hasCapability(capabilities, "drive.list.facet")
      ? (input) => callIpc("drive_facet_snapshot", () => commands.driveFacetSnapshot(input)) : undefined,
    subscribeChanges: createDriveChangeHub(),
    folderPreviews: (input) => callIpc("drive_folder_previews", () => commands.driveFolderPreviews(input)),
    requestThumbnailHandles: (input) => callIpc("drive_thumbnail_handles", () => commands.driveThumbnailHandles(input)),
    cancelThumbnails: (input) => callIpc("drive_cancel_thumbnails", () => commands.driveCancelThumbnails(input)).then(() => undefined),
    reconcileMutation: (input) => callIpc("drive_reconcile_mutation", () => commands.driveReconcileMutation(input)),
  };
  return { drivePort, canListDrive: hasCapability(capabilities, "drive.list.children"), windowLabel: getCurrentWebviewWindow().label };
}

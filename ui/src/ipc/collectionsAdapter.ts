import { callIpc } from "./client";
import { commands } from "./commands";
import type { CollectionsPort } from "../domain/collections";

/** Local collection operations are independent of provider capabilities. */
export function createCollectionsAdapter(): { collectionsPort: CollectionsPort } {
  return {
    collectionsPort: {
      listTree: (input: Parameters<typeof commands.collectionListTree>[0]) => callIpc("collection_list_tree", () => commands.collectionListTree(input)),
      create: (input: Parameters<typeof commands.collectionCreate>[0]) => callIpc("collection_create", () => commands.collectionCreate(input)),
      rename: (input: Parameters<typeof commands.collectionRename>[0]) => callIpc("collection_rename", () => commands.collectionRename(input)),
      move: (input: Parameters<typeof commands.collectionMove>[0]) => callIpc("collection_move", () => commands.collectionMove(input)),
      delete: (input: Parameters<typeof commands.collectionDelete>[0]) => callIpc("collection_delete", () => commands.collectionDelete(input)),
      restore: (input: Parameters<typeof commands.collectionRestore>[0]) => callIpc("collection_restore", () => commands.collectionRestore(input)),
      deletePreview: (input: Parameters<typeof commands.collectionDeletePreview>[0]) => callIpc("collection_delete_preview", () => commands.collectionDeletePreview(input)),
      listItems: (input: Parameters<typeof commands.collectionListItems>[0]) => callIpc("collection_list_items", () => commands.collectionListItems(input)),
      setMemberships: (input: Parameters<typeof commands.collectionSetMemberships>[0]) => callIpc("collection_set_memberships", () => commands.collectionSetMemberships(input)),
      removeItems: (input: Parameters<typeof commands.collectionRemoveItems>[0]) => callIpc("collection_remove_items", () => commands.collectionRemoveItems(input)),
      entryMemberships: (input: Parameters<typeof commands.collectionEntryMemberships>[0]) => callIpc("collection_entry_memberships", () => commands.collectionEntryMemberships(input)),
    },
  };
}


import { callIpc } from "./client";
import { commands } from "./generated/bindings";
import type { CollectionsPort } from "../domain/collections";

/** Local collection operations are independent of provider capabilities. */
export function createCollectionsAdapter(): { collectionsPort: CollectionsPort } {
  return {
    collectionsPort: {
      listTree: (input: Parameters<typeof commands.collectionListTree>[0]) => callIpc(() => commands.collectionListTree(input)),
      create: (input: Parameters<typeof commands.collectionCreate>[0]) => callIpc(() => commands.collectionCreate(input)),
      rename: (input: Parameters<typeof commands.collectionRename>[0]) => callIpc(() => commands.collectionRename(input)),
      move: (input: Parameters<typeof commands.collectionMove>[0]) => callIpc(() => commands.collectionMove(input)),
      delete: (input: Parameters<typeof commands.collectionDelete>[0]) => callIpc(() => commands.collectionDelete(input)),
      restore: (input: Parameters<typeof commands.collectionRestore>[0]) => callIpc(() => commands.collectionRestore(input)),
      deletePreview: (input: Parameters<typeof commands.collectionDeletePreview>[0]) => callIpc(() => commands.collectionDeletePreview(input)),
      listItems: (input: Parameters<typeof commands.collectionListItems>[0]) => callIpc(() => commands.collectionListItems(input)),
      setMemberships: (input: Parameters<typeof commands.collectionSetMemberships>[0]) => callIpc(() => commands.collectionSetMemberships(input)),
      removeItems: (input: Parameters<typeof commands.collectionRemoveItems>[0]) => callIpc(() => commands.collectionRemoveItems(input)),
      entryMemberships: (input: Parameters<typeof commands.collectionEntryMemberships>[0]) => callIpc(() => commands.collectionEntryMemberships(input)),
    },
  };
}


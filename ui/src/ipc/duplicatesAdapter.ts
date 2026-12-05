import type { DuplicatesPort } from "../domain/duplicates";
import { callIpc } from "./client";
import { commands } from "./generated/bindings";

export function createDuplicatesAdapter(): { duplicatesPort: DuplicatesPort } {
  return {
    duplicatesPort: {
      find: (input) => callIpc(() => commands.duplicatesFind(input)),
      verify: (input) => callIpc(() => commands.duplicatesVerify(input)),
      entryMemberships: (input) => callIpc(() => commands.collectionEntryMemberships(input)),
      listCollectionIds: (input) => callIpc(() => commands.collectionListTree(input)).then((nodes) => nodes.map((node) => node.collectionId)),
      setMemberships: (input) => callIpc(() => commands.collectionSetMemberships(input)),
      moveToTrash: (input) => callIpc(() => commands.trashMove(input)).then((result) => result.results),
      restore: (input) => callIpc(() => commands.trashRestore(input)),
      reconcileMutation: (input) => callIpc(() => commands.trashReconcileMutation(input)),
    },
  };
}

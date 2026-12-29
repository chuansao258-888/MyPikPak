import type { DuplicatesPort } from "../domain/duplicates";
import { callIpc } from "./client";
import { commands } from "./commands";

export function createDuplicatesAdapter(): { duplicatesPort: DuplicatesPort } {
  return {
    duplicatesPort: {
      find: (input) => callIpc("duplicates_find", () => commands.duplicatesFind({
        ...input,
        searchId: input.searchId ?? "",
      })),
      cancel: (input) => callIpc("duplicates_cancel", () => commands.duplicatesCancel(input)),
      verify: (input) => callIpc("duplicates_verify", () => commands.duplicatesVerify(input)),
      keepRules: (input) => callIpc("duplicates_keep_rules_get", () => commands.duplicatesKeepRulesGet(input)),
      setKeepRules: (input) => callIpc("duplicates_keep_rules_set", () => commands.duplicatesKeepRulesSet(input)),
      entryMemberships: (input) => callIpc("collection_entry_memberships", () => commands.collectionEntryMemberships(input)),
      listCollectionIds: (input) => callIpc("collection_list_tree", () => commands.collectionListTree(input)).then((nodes) => nodes.map((node) => node.collectionId)),
      setMemberships: (input) => callIpc("collection_set_memberships", () => commands.collectionSetMemberships(input)),
      moveToTrash: (input) => callIpc("trash_move", () => commands.trashMove(input)).then((result) => result.results),
      restore: (input) => callIpc("trash_restore", () => commands.trashRestore(input)),
      reconcileMutation: (input) => callIpc("trash_reconcile_mutation", () => commands.trashReconcileMutation(input)),
    },
  };
}

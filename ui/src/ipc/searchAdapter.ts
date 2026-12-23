import type { SearchPort } from "../features/search";
import { callIpc, hasCapability } from "./client";
import { commands } from "./commands";
import { type CapabilitySnapshotDto } from "./generated/bindings";

export function createSearchAdapter(capabilities: CapabilitySnapshotDto) {
  const searchPort: SearchPort = {
    query: (input) => callIpc("search_query", () => commands.searchQuery(input)),
    historyList: (input) => callIpc("search_history_list", () => commands.searchHistoryList(input)).then((out) => out.keywords),
    historyRemove: (input) => callIpc("search_history_remove", () => commands.searchHistoryRemove(input)).then((out) => out.keywords),
    historyClear: (input) => callIpc("search_history_clear", () => commands.searchHistoryClear(input)).then((out) => out.keywords),
    // Local search is always available; only the server route needs `search.query`.
    indexStatus: (input) => callIpc("search_index_status", () => commands.searchIndexStatus(input)),
    rebuild: hasCapability(capabilities, "drive.list.children")
      ? (input) => callIpc("search_rebuild", () => commands.searchRebuild(input)) : undefined,
    cancelRebuild: (input) => callIpc("search_cancel_rebuild", () => commands.searchCancelRebuild(input)),
    siblingNames: (input) => callIpc("search_sibling_names", () => commands.searchSiblingNames(input)),
    namesTaken: (input) => callIpc("search_names_taken", () => commands.searchNamesTaken(input)),
  };
  return { searchPort };
}

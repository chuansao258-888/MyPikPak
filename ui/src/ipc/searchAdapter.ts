import type { SearchPort } from "../features/search";
import { callIpc } from "./client";
import { commands, type CapabilitySnapshotDto } from "./generated/bindings";

export function createSearchAdapter(capabilities: CapabilitySnapshotDto) {
  const enabled = (id: string) => capabilities.operations.some((operation) =>
    operation.operationId === id && operation.enabled);
  const searchPort: SearchPort = {
    query: (input) => callIpc(() => commands.searchQuery(input)),
    historyList: (input) => callIpc(() => commands.searchHistoryList(input)).then((out) => out.keywords),
    historyRemove: (input) => callIpc(() => commands.searchHistoryRemove(input)).then((out) => out.keywords),
    historyClear: (input) => callIpc(() => commands.searchHistoryClear(input)).then((out) => out.keywords),
    // Local search is always available; only the server route needs `search.query`.
    indexStatus: (input) => callIpc(() => commands.searchIndexStatus(input)),
    rebuild: enabled("drive.list.children")
      ? (input) => callIpc(() => commands.searchRebuild(input)) : undefined,
    cancelRebuild: (input) => callIpc(() => commands.searchCancelRebuild(input)),
    siblingNames: (input) => callIpc(() => commands.searchSiblingNames(input)),
  };
  return { searchPort };
}

# Library IPC commands

All commands are restricted to the `workspace` window and require `expectedSessionId`. The host validates the committed session before accessing the account-scoped SQLite library. DTOs contain local identifiers and metadata only; they never expose CDN URLs.

| Command | Input | Result | Limits / behavior |
|---|---|---|---|
| `library_roots_list` | `expectedSessionId` | `LibraryRootDto[]` | Account-scoped imported roots. |
| `library_roots_import` | `expectedSessionId`, `folderIds`, `contentKind` | `{ added, merged, alreadyIn }` | 1–100 folder IDs; `contentKind` is `jav`; parents merge already imported descendants. |
| `library_root_remove` | `expectedSessionId`, `rootId` | `null` | Removes only the local library root; it does not write to PikPak. |
| `library_roots_contains` | `expectedSessionId`, `entryIds` | `string[]` | At most 500 IDs; returns imported root IDs. |
| `library_works_page` | `expectedSessionId`, `filter`, `sort`, optional `cursor`, `limit` | `{ works, nextCursor, total }` | Page limit 1–96; local index only. |
| `library_facets` | `expectedSessionId`, `filter`, `kind`, optional `query`, `limit` | `LibraryFacetValueDto[]` | Limit 1–200; entity dimensions are present for later phases. |
| `library_sync_now` | `expectedSessionId` | `[discovered, added]` | Recomputes from the active local search generation. |
| `library_set_manual_code` | `expectedSessionId`, `folderId`, nullable `code` | `null` | Stores a local override. |

This phase performs no provider network access and no cloud writes.

Discovery marks a missing work only when the last indexed row for that work had an original parent whose coverage is complete in the active generation. When that prior parent cannot be resolved, the existing library state is retained as unknown. During patch recomputation, parent IDs supplied by the pre-patch observer are used only when the affected work itself is identified; unrelated uncovered siblings do not block a confirmed missing decision.

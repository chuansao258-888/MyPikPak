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

Discovery/sync records each work's current parent folder in `library_works.last_parent_id` (column of migration 0025, edited in place before any release). A work that is absent from the active generation becomes `missing` only when its `last_parent_id` is still present in the active generation AND `search_folder_coverage` reports `complete = 1` for that parent; otherwise the state stays unchanged (unknown — never downgraded). A folder entry that exists but traces to no root — or sits under a root with complete coverage while holding no direct video — becomes `outside`. A sync pass writes only rows whose root, state, visibility, fill-once code or `last_parent_id` actually changed, in ≤ 500-row background transactions (LIB1A-F17/F19 ruling, 2026-12-13).

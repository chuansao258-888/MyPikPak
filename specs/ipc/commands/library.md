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
| `library_scrape_preview` | `expectedSessionId`, `requestId`, `folderIds` | `{ jobId }` | 1–500 folders, one active preview per session. Repeating the active request returns the same job. |
| `library_scrape_choose` | `expectedSessionId`, `jobId`, `folderId`, `candidateId` | `null` | Resolve one ambiguous result in memory. |
| `library_scrape_cancel` | `expectedSessionId`, `jobId` | `null` | Drop pending requests and uncommitted candidates. |
| `library_scrape_commit` | `expectedSessionId`, `jobId`, `folderIds`, `overwriteCover` | `{ opIds }` | 1–500 distinct matched folders. Returns after settlement. A failure leaves resumable operations. |
| `library_write_ops_list` | `expectedSessionId` | `LibraryWriteOpDto[]` | Incomplete operations with opId, folderId, step and nullable error. |
| `library_write_retry` | `expectedSessionId`, `opId` | `null` | Resume the saved step. |
| `library_write_discard` | `expectedSessionId`, `opId` | `null` | Move verified temporary uploads to trash, then discard the incomplete local operation. Final names are left alone. |

The workspace receives `library://scrape-progress` with `{ sessionId, jobId, folderId, outcome }`. Outcomes use `kind` (matched, ambiguous, not_found or failed) plus a candidate, candidate list or error code in `value` when applicable. Candidate fields and counts project additions only. Titles identify choices. Preview performs no cloud writes.

`library://write-progress` carries `{ sessionId, jobId, opId, folderId, step, error }`. A retry uses its opId as jobId. Listeners must filter session and job and subscribe before starting. Root import and changed sync passes schedule a bounded background NFO import.

Discovery/sync records each work's current parent folder in `library_works.last_parent_id` (column of migration 0025, edited in place before any release). A work that is absent from the active generation becomes `missing` only when its `last_parent_id` is still present in the active generation AND `search_folder_coverage` reports `complete = 1` for that parent; otherwise the state stays unchanged (unknown — never downgraded). A folder entry that exists but traces to no root — or sits under a root with complete coverage while holding no direct video — becomes `outside`. A sync pass writes only rows whose root, state, visibility, fill-once code or `last_parent_id` actually changed, in ≤ 500-row background transactions (LIB1A-F17/F19 ruling, 2026-12-13).

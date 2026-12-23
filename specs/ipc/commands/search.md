# Search IPC (M7a)

The search and facet commands accept a single `input` object, are granted only
to the real `workspace` WebView, and every command fences on
`expectedSessionId` (release without a store reports `storage_failed`; the
fake assembly is dev-only, M7-D01/D07).

| Command | Operation | Required input | Capability |
| --- | --- | --- | --- |
| `drive_list_facet` | `drive.list.facet` | `facet` (`"recent"` \| `"starred"`), optional `filterCategory`, `sortField`, `sortDirection`, `cursor`, `expectedSessionId` | `drive.list.facet` (PK-DRIVE) |
| `search_query` | local: always; server route: `search.query` | `keyword` (trimmed, non-empty, ≤128 chars), optional `filter`, `cursor`, `expectedSessionId` | local path never needs a provider operation |
| `search_history_list` | workspace | `expectedSessionId` | none |
| `search_history_remove` | workspace | `keyword`, `expectedSessionId` | none |
| `search_history_clear` | workspace | `expectedSessionId` | none |
| `search_index_status` | workspace | `expectedSessionId` | none |
| `search_rebuild` | workspace | `expectedSessionId` | requires `drive.list.children` |
| `search_cancel_rebuild` | workspace | `expectedSessionId` | none |
| `search_sibling_names` | workspace (local index) | `entryIds` (1–500 non-empty ids), `expectedSessionId` | none |
| `search_names_taken` | workspace (local index) | `items` (1–500 `{name, kind: "file" \| "folder"}`), `parentId`, `renameEntryId`, `expectedSessionId` | none |

`drive_list_facet` returns `{items, nextCursor}` in the drive page shape.
Facet cursor chains bind `sessionId + facet + filter + sort` independently of
directory chains; a foreign or re-issued cursor is rejected with
`invalid_input` and the UI reloads only the first page (FE-D10). Facets are
read-only: they never mirror or mutate remote state (M7-D02).

`search_query` returns `{items, nextCursor, coverage}`. `coverage` is
`{source: "none" | "local" | "server", completeness: "none" | "complete" |
"partial", reason: "limit" | null}`. While the first generation is building or
failed the page is empty with `coverage.source: "none"` — a half-built
generation never answers (M7-D01). A generation that completed at the bounded
directory/entry caps activates with `completeness: "partial"` and
`reason: "limit"`; the tag is shown even for zero hits. `items` expose `id`,
`name`, `kind`, `category`, nullable `sizeBytes` (safe integer), nullable
`modifiedAt` (UTC ISO 8601), `starred`, nullable `parentId`, `locationLabel`
and `matchedRanges` (`{start, end}` in UTF-16 code units for `<mark>` only —
ranges are empty when case folding changed the character count). Matching
folds both sides and escapes `%`, `_` and `\` literally (`LIKE ... ESCAPE
'\'`). The opaque cursor binds the generation and the query digest; a cursor
from another generation, another query, or a malformed one is
`search.cursor_expired` / `invalid_input` and only a first-page reload is
allowed. Ordinary queries never call the share service (M7-D03).

`search_history_*` commands return `{keywords}` — submitted non-empty
keywords, newest first, deduplicated case-insensitively per account, capped at
20 entries. Remove and clear are idempotent; clearing never deletes the index,
files, preferences or credentials. Accepted queries record history
asynchronously; a late write can never resurrect a cleared history.

`search_sibling_names` is a read-only local-index lookup used by batch rename
conflict checks (BRN-05). It returns `[{entryId, parentId, siblingNames}]` in
the requested order; `siblingNames` lists the other children of `entryId`'s
parent in the same generation (the entry itself is excluded). Entries absent
from the index are omitted. It reads through the WAL read pool using
`idx_search_entries_parent`, never calls the provider, and reports
`storage_failed` when no generation exists (the UI then shows the "cannot
check conflicts" warning instead of blocking the batch). An empty list, more
than 500 ids or a blank id is `invalid_input`.

`search_names_taken` is the NAM-2 exact-name lookup for the name cards and the
upload check. It answers `{parentId, items: [{taken, takenBy, suggestedName}]}`
in the requested order. Each item matches an entry with the exact display name, the
same kind and the same folder in the selected generation (`folded_name` is
bound so the lookup rides `search_index_entries_name`); `takenBy` is the
matching entry id. `suggestedName` is filled for every item (`name(1)`, or
`n + 1` when the typed name already ends in `(n)`, before the extension for
files). A taken name skips candidates already present in the same folder and
kind, up to 100 candidates, then reports `null`; a free name carries its first
candidate. With `renameEntryId` the
folder comes from that entry's index row, the entry itself is excluded and
`parentId` is ignored; the output `parentId` is the folder that was checked. No
selected generation or an unknown rename entry is an error (the UI treats it
as "unknown"). An empty list, more than 500 items or a stale session is
`invalid_input` / `session_changed`. It reads through the WAL read pool, never
calls the provider, and probes each requested name with one indexed statement
(candidate suggestions add one probe per skipped numbered name).

`search_index_status`, `search_rebuild` and `search_cancel_rebuild` return
`SearchIndexStatusDto`: `{phase: "not_built" | "building" | "active" |
"failed", generation?, coverage, scannedDirectories, indexedEntries,
supportedFilters, lastError?}`. `supportedFilters` only contains the chips the
current source backs (`shared`/`uploaded` require index facts). The first
status call after login auto-starts exactly one background build when the
account has no generation and the index source is available; failures are
never auto-retried. `search_rebuild` is single-flight (a second call returns
the ongoing status); `search_cancel_rebuild` is idempotent and keeps the
previous active generation serving.

| Code | Message key | Retry |
| --- | --- | --- |
| invalid_input | ipc.invalid_input / search.history_invalid | none |
| search_cursor_expired | search.cursor_expired | none |
| session_changed | session.changed | none |
| unsupported_capability | ipc.unsupported_capability | none |
| storage_failed | search.storage_failed / search.load_failed | manual |
| network_failed, drive_timeout | search.load_failed / search.append_failed / search.remote_failed | manual |

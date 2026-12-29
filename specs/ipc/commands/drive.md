# Drive browse IPC

Both commands accept a single `input` object and require the real `workspace` WebView.
The host checks the window and core checks the operation capability before accessing the fake provider.
Release builds without an adapter report both operations disabled.

| Command | Operation | Required input |
| --- | --- | --- |
| `drive_list` | `drive.list.children` | `parentId` (string or explicit null), `expectedSessionId` |
| `drive_get` | `drive.item.get` | `entryId`, `expectedSessionId` |
| `drive_list_facet` | `drive.list.facet` | `facet` (`"recent"` or `"starred"`), `expectedSessionId`; optional `filterCategory`, `sortField`, `sortDirection`, `cursor` |

List options are nullable and optional. Defaults are `cursor: null`, `sortField: "modifiedAt"`, `sortDirection: "desc"`, `foldersFirst: true`, and `filterCategory: "all"`. Sort fields are `name`, `modifiedAt`, and `sizeBytes`. Root also accepts `folder` and `video`. Directories also accept `folder` and `file`.

List returns `{items, nextCursor}`. Each entry exposes `id`, `name`, `kind`, `category`, nullable `sizeBytes` (bytes), and nullable `modifiedAt` (RFC 3339 with timezone). Details add the root-to-parent `locationPath` (root ID is null), nullable `createdAt`, and nullable `folderStats` containing `folderCount` and `fileCount`. Non-null numeric values are JSON integers in 0..9,007,199,254,740,991.

`drive_list_facet` serves the read-only recent/starred facets (M7-D02). Both
facets reuse the drive page shape and card/list/detail/download surfaces.
Facet cursor chains bind `sessionId + facet + filter + sort` independently of
directory chains; a foreign or re-issued cursor returns `invalid_input` and the
client reloads only the first page. `recent` is ordered by modification time
descending; `starred` contains only starred entries. Facets never mirror or
mutate remote state and real upstream support stays gated behind `P01`.

A null next cursor marks the final page. Continuations bind to the issuing session and normalized query. Retry a transient failure with the same cursor. For an evicted reference or pagination limit, reissue the current query without a cursor. No Drive subscription is needed.

| Code | Message key | Retry |
| --- | --- | --- |
| permission_denied | ipc.permission_denied | none |
| unsupported_capability | ipc.unsupported_capability | none |
| invalid_input | ipc.invalid_input | none |
| session_changed | session.changed | none |
| drive_not_found | drive.not_found | none |
| network_failed, drive_timeout | drive.load_failed / drive.append_failed / drive.details_failed | manual |
| cancelled | drive.cancelled | manual |
| drive_invalid_response | drive.invalid_response | none |
| drive_pagination_limit | drive.pagination_limit | none |
| ipc_failed | ipc.failed | manual |

Example first page: `{"parentId":null,"expectedSessionId":"synthetic-session"}`. A missing parentId, unknown field, invalid enum, or malformed shape is rejected before provider invocation.

# Local pin defaults IPC

`drive_apply_default_pins` requires the real `workspace` WebView and the current
session. Its input is `{"expectedSessionId":"synthetic-session"}` and its answer
contains `changed` and `pending` booleans. `changed` is true only when at
least one default folder pin was added. `pending` is true when at least one
default name is still unmarked.

The host pins the exact root folders `Pack From Shared` and `My Pack`, in that
order, once per account when they exist in the active local search index. The
command is idempotent: a remembered name or a folder the user already pinned
keeps its place, and a remembered name stays unpinned if the user removes it.
The read uses the local read pool; only an unmarked folder hit reaches the
writer, where the pin and its remembered name are committed together. A
failure is safe to retry.

# Drive write IPC

The write commands accept a single `input` object, require the real `workspace` WebView, and carry `requestId` fences. Repeating a request with the same `requestId` and identical parameters replays the recorded outcome without a provider call. The same `requestId` with different parameters is rejected with `request_conflict`.

| Command | Operation | Required input |
| --- | --- | --- |
| `drive_create_folder` | `drive.folder.create` | nullable `parentId`, `name`, `expectedSessionId`, `requestId` |
| `drive_rename` | `drive.entry.rename` | `entryId`, `newName`, `expectedSessionId`, `requestId` |
| `drive_set_starred` | `drive.entry.star` | `entryIds`, `starred`, `expectedSessionId`, `requestId` |
| `drive_list_folders` | `drive.list.children` | nullable `parentId`, optional `cursor`, `expectedSessionId` |
| `drive_move` | `drive.entry.move` | `entryIds`, nullable `targetFolderId`, `expectedSessionId`, `requestId` |
| `drive_copy` | `drive.entry.copy` | `entryIds`, nullable `targetFolderId`, `expectedSessionId`, `requestId` |
| `drive_reconcile_mutation` | shared with the originating operation | `mutationReceiptId`, `expectedSessionId` |

Names reject empty values, `.`, `..`, control characters and path separators. The service trims surrounding whitespace before submission. `entryIds` are deduplicated in input order and capped at 128. Moving or copying an entry into itself or its own subtree fails with `invalid_input` and message key `drive.move_into_subtree` before the provider write. The local index answers the subtree check first; a move also reads the target ancestry from the provider. When the ancestry of a copy target is not known locally, the provider decides.

`drive_create_folder` returns `{status:"created", entry}` or `{status:"name_conflict", suggestedName}`. `drive_rename` returns `{status:"renamed", entry}` or `{status:"name_conflict", suggestedName}`. Conflicts never overwrite; the UI may offer the suggested name as a prefilled value. `drive_list_folders` returns `{items, nextCursor}` with folders only, ordered by name ascending. `drive_move` and `drive_copy` return `{results, targetLabel}` where `targetLabel` is the target folder name (`全部文件` for root). `drive_set_starred` returns `{results}`.

Each batch item is `{entryId, name, outcome, finalName?, code?, operationId?}` with outcome `succeeded`, `failed`, or `unknown`. An unknown outcome carries `operationId` with the mutation receipt. `drive_reconcile_mutation` resolves a receipt by re-observing provider state and returns `{status:"resolved", results}` or `{status:"unresolved", results}`. Resolved items update the recorded replay. Copy reconciliation compares destination IDs against the pre-write snapshot and leaves ambiguous matches unknown.

| Code | Message key | Retry |
| --- | --- | --- |
| request_conflict | ipc.request_conflict | none |
| invalid_input | drive.move_into_subtree or ipc.invalid_input | none |
| network_failed, drive_timeout | drive.mutation_failed | manual |
| outcome_unknown | drive.mutation_unknown | reconcile |
| operation_not_found | drive.operation_not_found | none |
| drive_space_full | drive.space_full | manual |
| traffic_quota_reached | drive.traffic_quota | manual |
| daily_task_limit | drive.daily_limit | manual |

SPC-B01/B03: `drive_space_full`, `traffic_quota_reached` and `daily_task_limit` are the server's quota refusals (`file_space_not_enough`, the four `monthly_*` / `daily_*` size codes, and `task_daily_create_limit*`). They are read before the HTTP status, so 403, 429 and 5xx answers carrying them are definite, and no request repeats by itself. A batch stops at the first one: the refused portion carries the code, every later portion is `failed` with `not_sent`, and earlier successes stay. `upload_limit_exceeded` remains this app's own 5 000-file limit.

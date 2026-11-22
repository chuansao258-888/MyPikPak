# Drive browse IPC

Both commands accept a single `input` object and require the real `workspace` WebView.
The host checks the window and core checks the operation capability before accessing the fake provider.
Release builds without an adapter report both operations disabled.

| Command | Operation | Required input |
| --- | --- | --- |
| `drive_list` | `drive.list.children` | `parentId` (string or explicit null), `expectedSessionId` |
| `drive_get` | `drive.item.get` | `entryId`, `expectedSessionId` |

List options are nullable and optional. Defaults are `cursor: null`, `sortField: "modifiedAt"`, `sortDirection: "desc"`, `foldersFirst: true`, and `filterCategory: "all"`. Sort fields are `name`, `modifiedAt`, and `sizeBytes`. Root also accepts `folder` and `video`. Directories also accept `folder` and `file`.

List returns `{items, nextCursor}`. Each entry exposes `id`, `name`, `kind`, `category`, nullable `sizeBytes` (bytes), and nullable `modifiedAt` (RFC 3339 with timezone). Details add the root-to-parent `locationPath` (root ID is null), nullable `createdAt`, and nullable `folderStats` containing `folderCount` and `fileCount`. Non-null numeric values are JSON integers in 0..9,007,199,254,740,991.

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

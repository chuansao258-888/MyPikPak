# Archive preview and extraction

All four commands accept a single `input` object and require the real `workspace` WebView; the framework ACL and `access::require_window` reject `login` and third windows. Each command checks the committed session against `expectedSessionId` before any ledger or provider access.

| Command | Additional input | Result | Capability |
| --- | --- | --- | --- |
| `archive_list_entries` | `archiveFileId`, optional `innerPath`, `password`, `cursor` | `{archiveName, encrypted, passwordRequired, entries, nextCursor}` | `archive.list` |
| `archive_issue_operation_id` | `archiveFileId`, `targetFolderId`, `selectedPaths` | `{operationId}` | `archive.extract` |
| `archive_start_extract` | `operationId`, `archiveFileId`, `targetFolderId`, `selectedPaths`, optional `password` | `{operationId, extractId:string|null, state}` | `archive.extract` |
| `archive_get_status` | `operationId` | `{state, completedCount, totalCount, extractId, resultFolderId, errorCode}` | `archive.status` |

## Listing entries

`archive_list_entries` reads one provider page. `innerPath` is an optional safe relative folder path; an empty or absent value means the archive root. The cursor is the provider cursor and is passed through unchanged; an invalid or overlong cursor returns `invalid_input`, and `nextCursor:null` ends the collection.

`ArchiveEntry` is `{path, isDirectory, sizeBytes, modifiedAt}`. Every entry path is normalized before it reaches the UI: absolute paths, `.`/`..` segments, empty segments, drive letters/colons, backslashes, control characters, and paths over 1024 characters are dropped. `passwordRequired` mirrors `encrypted`. Encrypted archives require `password`; a missing password returns `archive_password_required` and a rejected password returns `archive_password_incorrect` (both retry `manual`, so the UI can prompt again).

The password is a transient input: it exists only in the call stack and component state, is never written to SQLite, logs, errors, receipts or read DTOs, and is not part of any digest.

## Issuing an operation ID

`archive_issue_operation_id` validates the archive and target IDs, then normalizes the selection: 1–4096 safe relative paths, deduplicated, rejecting any value that is not already in canonical form. It hashes `extract:` + archive ID + target folder ID + sorted paths, inserts a `pending` row of kind `extract` under a fresh `operationId`, and returns `{operationId}`. A playback of an existing operation or an internal conflict returns `request_conflict`; a new selection or target requires a new operation ID.

## Starting extraction

`archive_start_extract` never submits automatically. It requires the ledger row to exist, to be of kind `extract`, and to match both the archive ID and the selection/target digest; otherwise it returns `request_conflict`. Ledger state decides the path:

| Ledger state | Provider call | Result |
| --- | --- | --- |
| `pending` | yes | success records `confirmed` + `extractId` and returns `extracting`; a lost receipt records `outcome_unknown` and returns `outcome_unknown` |
| `confirmed` | no | replays `extracting` with the stored `extractId` |
| `outcome_unknown` | no | replays `outcome_unknown` |
| `failed` | no | replays `failed_corrupted` |

An explicit provider rejection (wrong password, unsupported, corrupted) returns the mapped error and leaves the row `pending`. The same operation ID may then be retried only with a corrected password, because the password is deliberately not part of the digest; no unsubmitted or uncertain call is ever re-sent automatically. Submission decisions are serialized so a duplicate call re-reads the row after the first call records its provider outcome. A reply that arrives after a session switch stays pending for later reconciliation.

## Status and reconciliation

`archive_get_status` is read-only and accepts only the original `operationId`. An unknown or non-extract operation returns `task_not_found`; a provider task-not-found is reported as `outcome_unknown` rather than a failure. States are `extracting`, `completed`, `failed_wrong_password`, `failed_corrupted`, and `outcome_unknown`. Status reads update the ledger from `pending`/`outcome_unknown` to `confirmed` or `failed`; a task that succeeds initially and fails later stays `confirmed` in the ledger and reports its failure in the view. `completedCount`/`totalCount` are display counters only.

The UI polls at 600 ms while `extracting` and watching; stopping observation only stops the local poll and never cancels the remote extraction. A completed result exposes `resultFolderId` (when the provider returns the terminal folder ID) for navigation and triggers a one-time refresh of the archive's folder through the drive-change path. Wrong-password, corrupted and unknown results offer reconciliation only; there is no resubmit control. Tar packing is not part of this contract.

Real PikPak archive endpoints, inner-path cursor semantics and provider state names remain **实施前核验**; the fake provider is the only authority.

| Code | Message key | Retry |
| --- | --- | --- |
| permission_denied | ipc.permission_denied | none |
| unsupported_capability | ipc.unsupported_capability | none |
| invalid_input | ipc.invalid_input | none |
| session_changed | session.changed | none |
| request_conflict | ipc.request_conflict | none |
| task_not_found | cloud.task_not_found | none |
| archive_password_required | archive.password_required | manual |
| archive_password_incorrect | archive.password_incorrect | manual |
| archive_unsupported | archive.unsupported | none |
| archive_corrupted | archive.corrupted | none |
| outcome_unknown | upload.outcome_unknown | reconcile |
| network_failed | cloud.network_failed | manual |
| storage_failed | cloud.storage_failed | manual |
| ipc_failed | ipc.failed | manual |
| drive_space_full | drive.space_full | manual |
| traffic_quota_reached | drive.traffic_quota | manual |
| daily_task_limit | drive.daily_limit | manual |

SPC-B02: `archive_get_status` also returns `errorCode`, null unless the task ended on one of the server's quota codes read from its `error`, `error_code` or `code` field. Such a task reports state `failed` with that code on both routes (ARC-03 and `files:batchCopy`); every other `PHASE_TYPE_ERROR` on the batchCopy route stays `outcome_unknown` (PV4-06). A start refused by the quota returns the mapped error above and leaves the row `pending`.

Example start: `{"expectedSessionId":"synthetic-session","operationId":"extract-1a2b","archiveFileId":"fixture-archive-1","targetFolderId":"target-1","selectedPaths":["a.txt","docs/b.txt"],"password":"<optional>"}`.

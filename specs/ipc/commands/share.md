# Share

All eleven commands accept an `input` object with `expectedSessionId`. Only the workspace window is authorized. The capability catalog gates each remote operation independently. Times in share records use RFC 3339 or null, missing metrics and counts are null, and cursor references are bound to session, status filter and sort key. Root folder selection uses an explicit null.

| Command | Additional input | Result | Capability |
| --- | --- | --- | --- |
| `share_create` | `entryIds`, `expiration`, `requirePassword`, `requestId` | `record`, `shareUrl`, `passcode`, `clipboardCopied` | `share.create` |
| `share_copy_link` | `shareUrl`, optional `passcode` | `copied` | Local |
| `share_list` | `statusFilter`, optional `sortKey`, optional `cursor` | `items`, `nextCursor`, `counts` | `share.list` |
| `share_get` | `shareId` | `record`, `shareUrl`, `passcode` | `share.get` |
| `share_update` | `shareId`, `expiration`, `requestId` | `record` | `share.update` |
| `share_issue_revoke_confirmation` | `shareIds` | `confirmationToken`, sorted unique `shareIds` | Session |
| `share_revoke` | `confirmationToken` | Per-item `results` | `share.revoke` |
| `share_reconcile_mutation` | `mutationReceiptId` | `status` (`resolved` or `unresolved`) and per-item `results` | Uses the observed resource's read capability |
| `share_resolve_code` | `shareCode`, optional `passcode` | `shareCode` plus `status` of `ok` with `snapshot` (`handle`, `titleLabel`, `DriveEntryDto[]` items), `passcode_required`, or `unavailable` with `reason` | `share.resolve` |
| `share_browse` | `handle`, optional `parentId`, optional `cursor` | `items` (`DriveEntryDto[]`), `nextCursor` | `share.browse` |
| `share_save` | `shareCode`, optional `passcode`, `itemIds`, optional `itemNames`, `targetFolderId`, optional `stayInShared` (default false), `requestId` | `results`, `savedCount`, `targetPathLabel`, `createdIds`, `landedFolder`, `moveFailed` | `share.save` |

`shareCode` in `share_resolve_code` and `share_save` accepts a bare code, a whitelisted PikPak share link (with optional query/fragment), or text containing such a link, and normalizes it to the bare code (`share_resolve_code` returns the normalized `shareCode`); foreign hosts return `invalid_input` without a provider request. `expiration` is either `{ "kind": "forever" }` or `{ "kind": "days", "days": 7 }`. Integral days must be in 1–365. Filters are `all`, `active`, or `expired`, and sort is `created` (default, descending) or `modified` (descending). External unavailability reasons are `expired`, `revoked`, and `not_found`. A wrong provided code uses `passcode_invalid`; a missing code needed by a save uses `passcode_required`. A password-only clipboard action uses an empty `shareUrl` and a non-empty `passcode`.

Create, update and save reserve a session-scoped request ID before submission. Same normalized input replays the original settlement and an altered input returns `request_conflict`. An uncertain result returns `outcome_unknown` with `retry: reconcile` and the receipt in `operationId`. A partial result can also carry the receipt on an unknown item. Reconciliation only reads remote share lists or the target cloud directory through Drive. A new save request can retry explicitly failed items. A lost receipt requires rereading the resource.

Revoke consumes an unpredictable token bound to the session and sorted selection before provider access. Changed selection, an old session, and replay return `confirmation_invalidated`. Automatic copy runs once for the confirmed creation and preserves its `clipboardCopied` result on replay. Manual copy only accesses the local clipboard. Links, passcodes, and external snapshots are transient, excluded from logs and persistence. The external preview has a preview-host entry in M6 (M6-R1). Real share protocol values remain pending P01.

Saving one's own share returns `share_restore_own` with message key `share.restore_own` (`retry: none`).

SPC-B01..B03: a save refused by the server's quota returns `drive_space_full` (`drive.space_full`), `traffic_quota_reached` (`drive.traffic_quota`) or `daily_task_limit` (`drive.daily_limit`), all `retry: manual`. When the restore task ends in `PHASE_TYPE_ERROR` with one of those codes in a code field, every item of the portion is `failed` with that code instead of `unknown`; portions after it are not sent.

`stayInShared` selects the shared landing folder and takes precedence over `targetFolderId`; otherwise a null `targetFolderId` selects root. `landedFolder` is null or `{ id: string | null, name: string }` and identifies the actual location. `moveFailed` permits retrying the move of `createdIds`; without `createdIds`, the landing folder is still available through `landedFolder`.

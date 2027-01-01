# Trash IPC

The trash commands accept a single `input` object and require the real `workspace` WebView. The host checks the window and core checks the operation capability before accessing the fake provider. Release builds without an adapter report all operations disabled.

| Command | Operation | Required input |
| --- | --- | --- |
| `trash_move` | `trash.entry.remove` | `entryIds`, `expectedSessionId`, `requestId` |
| `trash_subscribe_changes` | `trash.list` | `expectedSessionId` |
| `trash_list` | `trash.list` | optional `filterCategory`, `sortDirection`, `cursor`, `rediscover`, `expectedSessionId` |
| `trash_restore` | `trash.entry.restore` | `entryIds`, optional `targetFolderId`, `expectedSessionId`, `requestId` |
| `trash_issue_confirmation` | `trash.entry.purge` or `trash.empty` | `scope`, `expectedSessionId` |
| `trash_delete_permanently` | `trash.entry.purge` | `confirmationToken`, `expectedSessionId` |
| `trash_empty` | `trash.empty` | `confirmationToken`, `expectedSessionId` |
| `trash_reconcile_mutation` | shared with the originating operation | `mutationReceiptId`, `expectedSessionId` |

`trash_list` defaults to `filterCategory: "all"` and `sortDirection: "desc"`. Each item exposes `id`, `name`, `kind`, `category`, nullable `sizeBytes`, nullable `purgeAt`, nullable `originalParentId`, `originalPathLabel`, and nullable `retentionLabel`. The page is `{items, nextCursor, discoveredTotalCount, scopeEpoch}`; continuations bind to the issuing session and normalized query like drive pages. `rediscover: true` (TRH-B02, 2026-11-30) makes a page-1 read recount the whole trash before answering, so `discoveredTotalCount` is fresh; the UI sends it on every Trash activation and on the refresh button. It is never bound into cursor chains. An outcome with an unknown delta (timed-out or uncertain move/restore/delete) also invalidates the cached count, so the next page-1 read recounts.

Permanent deletion and emptying use a single-use confirmation token. `trash_issue_confirmation` accepts `{kind:"delete_selected", targetIds}` or `{kind:"empty_all"}` and returns `{confirmationToken, scope}`. The selected scope binds the sorted, deduplicated IDs. Issuing a token for a different selection invalidates earlier selected-scope tokens. The whole-trash scope binds the count, epoch and complete membership observed across all pages. Its public summary contains the count and epoch. `trash_empty` re-reads the scope before deletion and rejects a different set, including same-count replacements. A session change, set change or execution attempt invalidates the corresponding token. `trash_delete_permanently` returns `{results, newScopeEpoch, remainingTotalCount}`. `trash_empty` returns `{deletedTotalCount, newScopeEpoch}`.

`trash_move` returns `{results}` of the batch item shape. `trash_restore` uses a missing or null `targetFolderId` for original-location restore. A destination folder ID selects an explicit directory. It returns `{status:"restored", results, targetLabel}` or `{status:"original_parent_missing", missingEntryIds, originalPathLabel}`. `trash_reconcile_mutation` resolves receipts by re-observing trash and drive state with `{status:"resolved", results}` or `{status:"unresolved", results}`.

| Code | Message key | Retry |
| --- | --- | --- |
| confirmation_invalidated | trash.confirmation_invalidated | none |
| trash_not_found | trash.not_found | none |
| trash_scope_limit | trash.scope_limit | none |
| network_failed, drive_timeout | trash.load_failed / trash.append_failed / trash.mutation_failed | manual |
| outcome_unknown | trash.mutation_unknown | reconcile |
| request_conflict | ipc.request_conflict | none |
| operation_not_found | drive.operation_not_found | none |
| drive_space_full | drive.space_full | manual |
| traffic_quota_reached | drive.traffic_quota | manual |
| daily_task_limit | drive.daily_limit | manual |

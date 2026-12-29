# Cloud download

All commands accept a single `input` object and require the real `workspace` WebView; the framework ACL and `access::require_window` reject `login` and third windows. Every command re-reads the committed session and rejects a mismatched `expectedSessionId` with `session_changed` before touching the ledger or provider. CLD-POP-4 (R-CLD4) adds two popup commands and opens `cloud_create_tasks`, `drive_list_folders`, `cloud_link_preview`, and (LC-115) `clip_share_open`, `clip_share_save`, `clip_share_view` to the `clip-popup-*` label family (plus `session_get`/`capability_get`); no other command accepts a popup label.

Cloud task data is never mirrored locally: the provider is the only authority for task lists, and the `cloud_operation_ledger` in `0002` only records submission receipts. Submissions write a `pending` ledger row before the provider call, and every provider round trip is fenced by the session epoch so a late reply after a session switch commits nothing.

| Command | Additional input | Result | Capability |
| --- | --- | --- | --- |
| `cloud_pick_torrent` | `expectedSessionId` | `{cancelled:true}` or `{cancelled:false, grantId, displayName}` | `cloud.task.create` |
| `cloud_read_clipboard_magnet` | `expectedSessionId` | `{found, grantId, displayHint}`; `found:false` has null fields | `cloud.task.create` |
| `cloud_read_clipboard_share` | `expectedSessionId` | `null` or `{grantId, hasPasscode}` (LC-115 grant reference; code/passcode stay in host memory) | `share.resolve` |
| `cloud_detect_clipboard_magnet` | `expectedSessionId` | `null` or `{kind, grantId, fingerprint, displayName}`; `kind` is `magnet`, `ed2k`, `thunder`, or `ftp` | `cloud.task.create` |
| `cloud_precheck_links` | `lines:[{index,text}]`, `torrents:[{index,grantId}]` | `LineCheck[]` | `cloud.task.create` |
| `cloud_create_tasks` | `requestId`, required nullable `targetFolderId`, `lines` | `CloudAdmission[]` | `cloud.task.create` |
| `cloud_create_tar_pack` | `requestId`, `entryIds`, nullable `originFolderId`, `fileName` | `{operationId, state, replayed, errorCode, convertedIds, stoppedId}` | `cloud.tar.create` |
| `cloud_unpack_tar` | `requestId`, `entryIds`, nullable `originFolderId` | `{operationId, state, replayed, errorCode, convertedIds, stoppedId}` | `cloud.tar.unpack` |
| `cloud_get_tar_status` | `operationId` | `{operationId, state, fileName, originLabel, errorCode}` | `cloud.tar.status` |
| `cloud_reconcile_submission` | `operationId` | `{operationId, outcome, taskId}` | `cloud.task.status` |
| `cloud_list_tasks` | optional `cursor` | `{tasks, nextCursor, pending}` | `cloud.task.list` |
| `cloud_subscribe` | `expectedSessionId` + `Channel<CloudSnapshot>` | `()`; first frame is a snapshot | `cloud.task.list` |
| `cloud_set_polling` | `enabled` | `{enabled}` | `cloud.task.list` |
| `cloud_remove_task` | `taskId` | `{removed:true}` | `cloud.task.remove` |
| `cloud_link_preview` | `expectedSessionId`, `grantId` | `{preview, resourceStatus}`; `preview:null` when off/unavailable | `cloud.resource.status` |
| `clip_popup_payload` | — | `{sessionId, summary, items:[{kind, grantId, fingerprint, displayName}], share:{grantId, hasPasscode}\|null}` | popup label only |
| `clip_popup_open_main` | — | `()`; raises the workspace and emits `clipboard://open-create` | popup label only |
| `clip_popup_open_folder` | `folderId` (nullable), `folderName` | `()`; raises the workspace and emits `clipboard://open-folder` | popup label only |
| `clip_share_open` | `expectedSessionId`, `grantId`, optional `passcode` | `{status:"ok", title, itemCount, sizeBytes}` \| `{status:"passcode_required"}` \| `{status:"unavailable", reason}` | workspace or popup label |
| `clip_share_save` | `expectedSessionId`, `grantId`, optional `passcode`, required nullable `targetFolderId`, `stayInShared`, `requestId` | same `ShareSavedDto` as `share_save` | workspace or popup label |
| `clip_share_view` | `expectedSessionId`, `grantId` | `()`; reissues the grant to `workspace`, raises it, and emits `clipboard://open-share` `{shareCode, passcode}` to `workspace` only | workspace or popup label |

## Link preview before saving (CLD-PV)

`cloud_link_preview` is accepted from `workspace` and the `clip-popup-*` family only. The renderer sends just `{expectedSessionId, grantId}`; the host resolves the grant without consuming it (`CloudGrants::resolve`, bound to the calling window and session), so a grant belonging to another window is `invalid_input` and the raw link never crosses IPC.

Only a single-link card calls it. The host concurrently runs:

1. The third-party preview through the whatslink adapter (HTTPS only, no redirects, no retries, 6 s per request, JSON ≤ 64 KiB, cover ≤ 2 MiB; only `https://whatslink.info/api/v1/link?url=…` and `https://whatslink.link/image/<32 hex>` are allowed). `general.link_preview` is the only switch for this leg: when it is off, **no** whatslink request is sent.
2. CLD-09 `GET /drive/v1/resource/status?url=<link>`. The `cloud.resource.status` capability gates this leg only.

The pair shares one 5 s deadline; each leg's failure is silent. If `cloud.resource.status` is disabled, the CLD-09 leg is skipped and the DTO reports `resourceStatus:"unknown"`; the whatslink leg is unaffected. Only a successful result (a preview or a definite CLD-09 verdict, i.e. not a failure/timeout/unknown) is cached per `(window, grant)` for the grant TTL (≤ 64 entries, LRU) and a repeat call never re-requests; a failed or unknown result is not cached, so the next call retries. The cache is dropped when the session or account changes. `preview` carries a sanitized `name` (≤ 160 chars), `size`, `fileCount`, `isFolder` and a `data:` cover URL (magic-number MIME only); `resourceStatus` is `ok`, `limited`, `error` or `unknown`. `limited`/`error` disable 云下载/高级添加 in the card; `unknown` never blocks — CLD-01 remains the authority. Logs record only `link_preview outcome=<ok|unknown|failed|disabled> elapsed_ms=…`; the raw link, its host and the cover URL never appear.

## Browser magnet clicks (LNK)

A second start with `magnet:` arguments queues them in Rust (`queue_external_magnets`). With a committed session, an enabled `cloud.task.create`, a workspace window and a popup host, each queued link opens its own `clip-popup-*` window under the same cap of five; the main window is not raised and the 12 h clipboard de-dupe does not apply. A popup window that cannot be built puts its link back at the front of the queue. Links that stay queued (no session, no capability, no host) raise the main window and emit `external_magnet_received`; the workspace then takes one link at a time through `cloud_take_pending_magnet` and shows it in the in-page card. It takes nothing while a card or the create form is open. A cold start uses the same path.

The chosen target folder is renderer state (`localStorage`, one key per account) and reaches the host only as `targetFolderId`. Before it is used in a card, `drive_list_folders` checks it once in the background; `drive_not_found` resets it to the default location.

## Torrent and clipboard grants

`cloud_pick_torrent` opens the native `.torrent` file picker on the host main thread, reads up to 10 MiB, parses the top-level bencoded `info` dictionary into a v1 `magnet:?xt=urn:btih:<40 hex>` link, and issues a memory-only grant holding the display name and magnet (cancelling creates no grant and changes no state; files over 10 MiB fail with `torrent_too_large` and unreadable, malformed, non-torrent, or v2-only files fail with `torrent_invalid`; a picker that could not be opened fails with `file_dialog_unavailable`, not with an error about a file). `cloud_read_clipboard_magnet` reads the clipboard only on this explicit call and accepts `magnet:` URIs only. R-CLD1 makes the native `AddClipboardFormatListener` the single download-link detector: on `WM_CLIPBOARDUPDATE` the host reads the clipboard once, recognizes `magnet:`, `ed2k://`, supported `thunder://`, and `ftp://` (not HTTP/HTTPS), de-dupes the group for 12 h, and then either emits `clipboard://link-hit` to a focused `workspace` or opens independent `clip-popup-*` windows (≤5 one per link, >5 one summary). `cloud_detect_clipboard_magnet` stays registered for compatibility but the workspace no longer calls it. Torrent and clipboard grants are held in Rust memory, bound to the issuing window and session (a popup's grants bind to that popup label), and expire after 30 minutes. The raw link, magnet URI, or torrent path never crosses IPC on read; the resolved text is used only transiently by the provider call.

## Precheck and admission

`cloud_precheck_links` is pure and offline: no provider, network, ledger or persistence access. It classifies up to 128 links plus torrents:

| Status | Meaning |
| --- | --- |
| `valid_url` | `http://` or `https://` link with a syntactically valid host |
| `valid_magnet` | Link starting with `magnet:?` |
| `torrent_path` | Native-picker torrent grant resolved from the same window and session |
| `empty` | Whitespace-only line |
| `duplicate` | Same normalized link (trimmed, case-insensitive) already seen |
| `invalid_format` | Over 2048 characters, control characters, or an unparseable host |
| `unsupported` | A different URI scheme such as `ftp://` |

`displayHint` contains only a sanitized host (`example.com`), the constant `磁力链接`, or the sanitized torrent display name; raw text and paths never appear in checks, logs or errors.

`cloud_create_tasks` accepts 1–64 lines with unique indexes and unique operation IDs per line. `requestId` is at most 128 characters. `targetFolderId:null` means the default cloud location. URL and magnet lines carry exactly one of `text` or `grantId`; torrent lines carry only `grantId` and are converted by the host to `magnet` before reaching `CloudService` (`CloudTaskKind::Torrent` never reaches the provider). Each line is admitted independently:

1. A `pending` ledger row keyed by `(account, operationId)` is inserted with digest `cloud:` + FNV-1a-64 of kind, lowercased trimmed text (or torrent display name) and target folder.
2. The provider is called for that line.
3. The same row is updated to `confirmed` (with remote task ID), `outcome_unknown`, or `failed`.

Line outcomes are reported in input order and never share a transaction; one failed line does not roll back its siblings. Reusing an operation ID with the same digest replays without any provider call (a confirmed receipt returns its task ID; failed or unresolved rows replay as `outcome_unknown`). A different digest returns `request_conflict`. A provider receipt loss always yields `outcome_unknown`; it is never retried automatically.

`CloudAdmission` is `{index, operationId, taskId:string|null, errorCode:string|null, outcome}` with outcome `confirmed`, `failed`, or `outcome_unknown`.

SPC-B01/B03: a line refused by the server's quota carries `errorCode` `drive_space_full`, `traffic_quota_reached` or `daily_task_limit` and ends the submission — the lines after it are not sent and get no admission row, so the caller keeps them for another try. Lines before it keep their own outcome.

## Tar packing

`cloud_create_tar_pack` creates a single ledger-backed tar operation. `requestId` is a UUID v4; the same request and intent replays its original `operationId` without a second provider submission. `fileName` is normalized by the host (including a missing `.tar` suffix) before it is persisted. An empty `fileName` means that the server names the archive; the status then carries a null `fileName`. After every answer that is not a replay the parent folders of the entries are listed again. The operation is initially `pending`; a successful submission does not mean the archive is complete.

`cloud_unpack_tar` turns `.tar` files made by a pack back into folders. It shares the ledger, the request rules and the folder refresh with `cloud_create_tar_pack`. The answer is final: `confirmed`, `failed` or `outcome_unknown`; no task follows.

Both commands send one request per entry, in the order of the IDs, and stop at the first entry that is not converted. `convertedIds` are done, `stoppedId` is the entry that ended the run, and every other entry was not sent. `errorCode` of a failure is `tar_folder_empty` (a folder without any file), `tar_unpack_refused` (the server refuses the file), `tar_pack_failed`, `tar_unpack_failed`, or one of the SPC quota codes `drive_space_full`, `traffic_quota_reached`, `daily_task_limit`. A replay carries empty lists.

`cloud_get_tar_status` accepts only the original operation ID for the active account. It reads status without resubmitting and returns one of `pending`, `running`, `confirmed`, `failed`, or `outcome_unknown`. Provider names and labels are sanitized before crossing IPC; error codes are limited to `tar_rejected`, `tar_pack_failed` and the three SPC quota codes.

## Reconciliation

`cloud_reconcile_submission` is the only way to resolve an unknown receipt, and it accepts only the original `operationId`. Confirmed and failed rows answer from the ledger without a provider call. Pending or unknown rows perform a read-only provider lookup: a confirmed result records the remote task ID and returns `confirmed`; an explicit failure or absence returns `failed`; anything unprovable stays `unknown` (a pending row also becomes `outcome_unknown` in the ledger). Unknown or foreign operation IDs and non-cloud ledger rows return `task_not_found`.

## Task list, shared polling and removal

`cloud_list_tasks` returns one provider page per call and passes the provider cursor through unchanged; the host never fabricates, reorders or caches cursors. An invalid or overlong cursor returns `invalid_input`, and `nextCursor:null` ends the collection. Each page also returns `pending` ledger rows (`{operationId, lineIndex}`) so a lost admission stays visible and reconcilable after a page reload or restart.

`cloud_subscribe` keeps one channel per window: a new subscription replaces the previous forwarder generation. The first frame is a snapshot and later frames are snapshots after each shared refresh. The service runs a single polling loop per session at a 15000 ms interval (legacy cadence, minimal-polling ruling; paused while the window is inactive, PERF-F09) and fans out to all subscribers; `CloudSnapshot` is `{sessionId, revision, polling, unavailable, active, unresolved, finished, completedCount, failedCount, transferredBytes, totalBytes}`. `finished` holds the tasks that ended while the session watched them (UI-64), newest first, each with `completedAt`; the refresh already reads them, so they cost no request. A removal, a bulk clear or a retry takes them out, and the service keeps the newest 256. `completedCount` and `failedCount` count the corresponding rows in `finished`. Active tasks are `queued`/`running`/`paused`; tasks whose outcome cannot be proven are projected as `unresolved`. `revision` increases on every publication — shared refreshes, polling changes, task removal and bulk clear alike — so a snapshot with an unchanged revision is never a new state. A subscriber that does not keep up keeps the newest snapshot: when its bounded buffer is full the oldest frame is dropped.

The server keeps a failed task in its running list; a watched task that stands there with an ended state counts as ended in that refresh, once (LC-66). When an active task vanishes from a refresh, the service checks it by ID and then the completed/failed lists; an unconfirmable result becomes `outcome_unknown` and is never inferred as completed. `cloud_set_polling({enabled:false})` is the local “stop watching” action: it stops refresh ticks and notifications for the session and changes nothing remotely. Enabling resumes the shared loop. Snapshots for another session are discarded by the UI.

`cloud_remove_task` removes only the provider task record; it never cancels a running download and never deletes a cloud file. A provider rejection returns the mapped error and keeps the record. The real provider record-removal API and task state names remain **实施前核验**; the fake provider is the only authority.

| Code | Message key | Retry |
| --- | --- | --- |
| permission_denied | ipc.permission_denied | none |
| unsupported_capability | ipc.unsupported_capability | none |
| invalid_input | ipc.invalid_input | none |
| session_changed | session.changed | none |
| request_conflict | ipc.request_conflict | none |
| task_not_found | cloud.task_not_found | none |
| cloud_input_invalid | cloud.input_invalid | none |
| torrent_invalid | cloud.torrent_invalid | none |
| torrent_too_large | cloud.torrent_too_large | none |
| file_dialog_unavailable | ipc.file_dialog_unavailable | manual |
| outcome_unknown | upload.outcome_unknown | reconcile |
| network_failed | cloud.network_failed | manual |
| storage_failed | cloud.storage_failed | manual |
| rate_limited | transfer.rate_limited | manual |
| cloud_polling_unavailable | cloud.polling_unavailable | manual |
| pagination_limit | cloud.pagination_limit | none |
| drive_space_full | drive.space_full | manual |
| traffic_quota_reached | drive.traffic_quota | manual |
| daily_task_limit | drive.daily_limit | manual |
| ipc_failed | ipc.failed | manual |

SPC-B02: a task that ends in `PHASE_TYPE_ERROR` keeps `errorCode` `drive_space_full`, `traffic_quota_reached` or `daily_task_limit` when one of the server's quota codes stands in its `error`, `error_code` or `code` field. Every other reason keeps `task_error`; a prose `message` is never read.

Example create: `{"expectedSessionId":"synthetic-session","requestId":"req-1","targetFolderId":null,"lines":[{"index":0,"kind":"url","text":"https://example.com/a.bin","operationId":"op-1"}]}`. Archive preview and extraction commands are documented in [Archive](archive.md).

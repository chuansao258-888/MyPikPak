# Download & transfers IPC

All ten commands accept a single `input` object (subscribe also takes an `onEvent` channel) and require the real `workspace` WebView. The framework ACL and `access::require_window` both reject `login` and third windows. Paths never appear in inputs, outputs, errors or channel messages; destinations travel as opaque random grants held only in Rust memory.

| Command | Required input | Success output |
| --- | --- | --- |
| `transfer_pick_directory` | `expectedSessionId`, `pick` (boolean) | `{cancelled:true}` or `{cancelled:false, destination:{destinationGrant, destinationLabel}}` |
| `transfer_enqueue_download` | `entryIds` (string[]), `destinationGrant`, `expectedSessionId`, `requestId` | `{acceptedTransferIds, snapshot, partialFailures:[{entryId, name, code}]}` |
| `transfer_get_snapshot` | `expectedSessionId` | `{sessionId, revision, tasks}` |
| `transfer_subscribe` | `expectedSessionId` + `Channel<TransferEvent>` | `()`; first frame is a snapshot |
| `transfer_pause` / `transfer_resume` / `transfer_retry` / `transfer_cancel` | `transferIds` (string[]), `expectedSessionId` | `{snapshot, skippedCount}` |
| `transfer_remove` | `transferIds`, `deleteLocalFiles` (boolean), `expectedSessionId` | `{snapshot, missingLocalFileNames, failedFileDeletes:[{transferId, name, code}]}` |
| `transfer_reveal` | `transferId`, `expectedSessionId` | `{status:"revealed"\|"missing_or_replaced", targetName}` |

`pick:false` grants the platform default directory (Windows "Downloads" known folder, display label `下载`); `pick:true` opens the native folder dialog on the host main thread. Cancelling the dialog creates no task and changes no state. Grants expire after 30 minutes and are bound to the issuing window and session; unknown, expired or foreign grants return `destination_unavailable` before any store or provider access.

`TransferTaskDto` is `{transferId, sourceEntryId, name, category, transferredBytes, totalBytes:number|null, speedBytesPerSec:number|null, state, destinationLabel, completedAt:string|null, canDeleteLocalFile, error?:IpcError}`. States are `queued`, `running`, `pausing`, `paused`, `completed`, `failed` (`removed` records are never projected). Byte counts and revisions are JSON integers in 0..9,007,199,254,740,991; `completedAt` is RFC 3339 with timezone. `canDeleteLocalFile` only states that the record holds a final identity; deletion re-verifies identity per item.

`TransferEvent` is a discriminated union: `{kind:"snapshot", sessionId, revision, tasks}`, `{kind:"delta", sessionId, revision, update:{type:"task", task}|{type:"removed", transferId}}` or `{kind:"resync_required", sessionId, revision}`. Revisions increase strictly by one; after `resync_required` the client refetches `transfer_get_snapshot`. One channel per window; replacing or destroying the window aborts the old forwarder.

Capability `transfer.download.enqueue` gates enqueue, resume and retry (paths that resolve sources or open provider streams). Snapshot, subscribe, pause, cancel, remove, reveal and request replay are local actions and never call the provider. With the capability disabled, resume/retry keep the original state and return `unsupported_capability`; the local queue stays manageable.

`transfer_cancel` accepts only `queued`/`running`/`pausing`; other states count into `skippedCount`. `transfer_remove` accepts only `paused`/`failed`/`completed`; active tasks return `invalid_input`. `deleteLocalFiles:true` requires every selected record to be `completed` with a confirmable final identity. Removal is idempotent by record state and carries no `requestId`.

Enqueue replays the original accepted IDs and per-item outcomes for the same account, `requestId` and digest (sorted entry IDs + normalized destination key) with zero provider calls; a different digest returns `request_conflict`. Accepted tasks are persisted as `queued` before the response.

An empty folder contributes neither an accepted task nor a partial failure. A task restored as `paused` after a restart carries the `restarted` reason in its error field.

| Code | Message key | Retry |
| --- | --- | --- |
| permission_denied | ipc.permission_denied | none |
| unsupported_capability | ipc.unsupported_capability | none |
| invalid_input | ipc.invalid_input | none |
| session_changed | session.changed | none |
| request_conflict | ipc.request_conflict | none |
| destination_unavailable | transfer.destination_unavailable | manual |
| storage_failed | transfer.storage_failed | manual |
| file_failed | transfer.file_failed | manual |
| network_failed | transfer.source_failed | manual |
| transfer_source_expired | transfer.source_expired | manual |
| rate_limited | transfer.rate_limited | manual |
| transfer_source_mismatch | transfer.source_mismatch | manual |
| transfer_folder_limit | transfer.folder_limit | none |
| transfer_not_found | transfer.not_found | none |
| cancelled | transfer.cancelled | none |
| drive_space_full | drive.space_full | manual |
| traffic_quota_reached | drive.traffic_quota | manual |
| daily_task_limit | drive.daily_limit | manual |
| ipc_failed | ipc.failed | manual |

Example enqueue: `{"entryIds":["synthetic-e1"],"destinationGrant":"<random>","expectedSessionId":"synthetic-session","requestId":"req-1"}`. Missing fields, unknown fields, empty IDs or an invalid shape are rejected before store or provider invocation.
# M5a local uploads

Only `workspace` may invoke these three commands. Each input requires
`expectedSessionId`. The host checks the real window and the active session
before touching the picker, store, or provider. The release build has no
upload provider until the relevant P01 operations are verified.

| Command | Additional input | Result | Capability |
|---|---|---|---|
| `transfer_pick_upload_sources` | `mode: "files" \| "folder"` | `{cancelled, candidates}`; each candidate has an opaque grant ID, safe display name, kind, relative directory, file count, empty directory count and total bytes. | `transfer.upload.enqueue` |
| `transfer_enqueue_upload` | `requestId`, `sourceGrantIds`, required nullable `targetFolderId` | `{requestId, items, acceptedCount, rejectedCount, expandedFileCount, emptyDirectoryCount, folders}`. Each item returns an upload ID, a stable rejection, or an explicit empty directory; `folders` carries the folder jobs of a large drop (LUP §9, empty for normal uploads). | `transfer.upload.enqueue` |
| `transfer_reconcile_upload` | `uploadId` | `{uploadId, state, remoteEntryId, outcome}` where outcome is `confirmed`, `unknown`, or `failed`. | `transfer.upload.result` |

The picker stores grants in Rust for the current session. A file or folder
window that could not be opened fails with `file_dialog_unavailable`, not with
an error about a source. Paths and fingerprints never cross IPC. The request digest hashes canonical JSON of the
target ID and sorted unique grant IDs using FNV-1a-64, prefixed with
`upload:`. The same request replays its original admission. A different
digest or transfer direction returns `request_conflict`. Acceptance, the
initial pending ledger entries, and per-item results are one SQLite transaction.
Empty directories never create remote directories.

The existing transfer stream, revision and FIFO activity slots carry both
directions. The task projection includes `queueKind`, nullable
`targetFolderId`, `sourceReverifyRequired`, and `hashing` (`true` only while
hashing an upload source before transfer starts). Uploads cannot reveal or delete
a source file. Pause and cancel wait for the current part call to settle.
Resume in the same process can continue from a validated checkpoint. A
reopened queue pauses unfinished records and resumes by revalidating the source
and probing again. Byte offsets across restarts are display history only.

`source_changed` requires a new selection. `checkpoint_rejected` permits an
explicit retry from the start. `outcome_unknown` includes the original
operation ID and permits only read-only remote reconciliation. A confirmed
result updates the upload and the ledger together. Removing a completed upload
record never touches existing cloud content. Removing an unfinished upload that
still carries a server task reference and no receipt leaves the row at once
and cleans up in the background: it queries the task; a completed task keeps
its file and an unknown answer deletes nothing; a pending or failed task has
the server task removed (files kept) and then its placeholder deleted
permanently by that one id. A failed cleanup is logged and retried once at the
next start, never shown.

# LUP L1 folder jobs (large uploads)

Status: IMPLEMENTED (lane/lup-be, 2026-12-26) — wire contract of
`docs/plans/large-uploads.md` §9; behaviour rules LUP-B10..B1A.

A drop or pick whose folders hold more than 500 files together becomes one
job per top folder (counting stops at 501). Only the top paths are granted;
the background count reports through the existing subscription while the
confirm dialog is open. One drop takes up to 2 000 folders and 500 000 files.

| Command | Input | Result | Capability |
|---|---|---|---|
| `transfer_upload_folders` | `expectedSessionId` | `UploadFolders` = `{revision, jobs, pace, total}` | `transfer.upload.enqueue` (session/local read) |
| `transfer_upload_folder_control` | `expectedSessionId`, `jobIds` (empty = all), `action: "pause"\|"resume"\|"cancel"\|"retry_failed"\|"remove"` | `UploadFolders` after the same-frame change | `transfer.upload.enqueue` |
| `transfer_upload_folder_failures` | `expectedSessionId`, `jobId`, required nullable `cursor` | `{items:[{taskId, relativePath, reason}], nextCursor}` — 100 per page, `nextCursor:null` on the last page | local read |
| `transfer_upload_folder_files` | `expectedSessionId`, `jobId`, `filter:"all"\|"sending"\|"waiting"\|"done"\|"failed"`, `offset`, `limit` (1–200), `fresh` | `{sourceReadable, total, counts:{sending,waiting,done,failed}, items:[{path, sizeBytes, state, bytesDone, speedBps, reason}]}` — paths are relative to the folder; `fresh` rereads the source | local read |

`UploadFolderJob` = `{jobId, position, name, targetFolderId:string|null,
targetLabel, state:"counting"|"waiting"|"running"|"paused"|"stopped"|"done",
reason:string|null, filesTotal:number|null, bytesTotal:number|null, filesDone,
bytesDone, filesFailed, filesSkipped, speedBps, sending:boolean, createdAtMs,
completedAtMs:number|null}`. `sending` is true while a file, a portion or the end
check of the job is under way, also after a pause until the last file has ended.
`filesDone` includes skipped files; `filesFailed`
is counted from the failed rows, never from a second counter. `reason` codes:
`space`, `traffic`, `daily`, `target_deleted`, `target_parent_deleted`,
`source_missing`, `source_unreadable`, `storage_failed`, `folder_too_large`,
`failure_limit:<code>`, `cancelled`; null otherwise. Anything else maps to
`failure_limit:<code>` with the stable code of `transfers/state.rs`. The
`reason` of a failed file is such a stable code too, or `missing_after_retry`:
the file was sent again and is still not in the cloud.

`UploadPace` = `{state:"open"|"closed", reason:"slowed"|"network"|"space"|
"traffic"|"daily"|null, resumesAtMs:number|null}`. Until lane U2 lands the
pace is always `open`.

`UploadFolderTotal` = `{foldersTotal, foldersDone, filesTotal:number|null,
filesDone, filesFailed, bytesTotal:number|null, bytesDone, speedBps,
secondsLeft:number|null}`; speed comes from the last 5 minutes and
`secondsLeft` is null before one minute has passed.

The existing `transfer_subscribe` channel gains three events (task event
revisions keep increasing by one; the folders stream has its own counter per
engine session: `UploadFolders.revision` and the `revision` of every `folders`
and `pace` event increase by one with each change that is sent, so a snapshot
older than the last applied event is dropped and a gap makes the page read
`transfer_upload_folders` once):
`{kind:"folders", sessionId, revision, changed:UploadFolderJob[], removed:string[], total}`
(at most one per 500 ms, plus an immediate flush for user control),
`{kind:"pace", sessionId, revision, pace}` and
`{kind:"folder_scan", sessionId, revision, grantId, files, bytes, done}`
while the dialog of a large drop or pick is open; a count that failed sends no
`done:true`. Job files send no `task`, `removed` or terminal event and never
appear in the snapshot. The whole drop sends one end notification when its last
job has ended: completed, or failed when files failed. When everything left has
stopped and waits for the user it sends one failed notification, and no second
one until the user continues.

A repeated `requestId` returns its original grants and associated jobs with their current counts; the same source
root and target while a job is not done returns the live job with item error
`folder_job_exists` (UI: 「已在上传列表中」). `resume` of a `target_deleted`
job recreates the folder under its recorded parent; when the parent is gone
too the job stops with `target_parent_deleted` and only cancel is left.
The source path never leaves Rust.

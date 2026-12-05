# Duplicate Finder IPC (DEDUP-1)

`duplicates_find` and `duplicates_verify` accept an `input` object, are granted
only to the `workspace` WebView, and fence every request to
`expectedSessionId`. Find is read-only and uses the local search index. Verify
is read-only and asks the provider for current detail over the network.

| Command | Input | Result |
| --- | --- | --- |
| `duplicates_find` | `expectedSessionId`, `scope` (`{kind:"all"}` / `{kind:"folder",id,recursive}` / `{kind:"entries",ids}`), optional `categories`, `minSizeBytes` (defaults to 1 MiB) | `{generation,coverage:{files,filesWithHash,building},groups:[{contentHash,sizeBytes,entries}]}` |
| `duplicates_verify` | `expectedSessionId`, `entryIds` | `[{entryId,exists,trashed,contentHash,sizeBytes}]` |

Groups require an exact non-empty content hash and equal positive size; only
files participate. The active generation is selected when present, otherwise
the building generation. Coverage counts all file rows in that generation.
Duplicate groups are ordered by reclaimable bytes descending and hash
ascending. Entries order by creation time ascending (unknown last), then id.
Collection membership counts come from the local collection index.

Folder recursion is bounded to 64 levels and cycle-safe. All result reads use
SQLite's WAL read pool. `duplicates_verify` checks entries serially in batches
of at most eight through online `drive.get_entry`; 404 and PikPak's
"already in recycler" response become `{exists:false,trashed:true}`. Other
provider errors remain errors. Neither command performs a write.

| Error | Meaning |
| --- | --- |
| `session_changed` | The request belongs to a signed-out or replaced session. |
| `unsupported_capability` | The service/provider is unavailable in this assembly. |
| `storage_failed` | The local read could not complete. |
| `network_failed`, `drive_timeout`, `auth_expired` | Online verification failed; retry only after the corresponding condition is resolved. |

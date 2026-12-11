# Play history commands (M8a)

All play history commands are restricted to `workspace` and fenced by `expectedSessionId` against the committed account. History view preferences (`history.view_mode` and `history.filter`) use `settings_get` and `settings_update`.

| Command | Input | Output |
| --- | --- | --- |
| `play_history_list` | `{ filter, pageToken?, expectedSessionId }` | `{ entries, nextPageToken }` |
| `play_history_issue_clear_token` | `{ scope, expectedSessionId }` | `{ token, scope, affectedCount }` |
| `play_history_clear` | `{ scope, token, expectedSessionId }` | `{ entries, historyClearEpoch }` |
| `play_history_delete` | `{ entryIds, expectedSessionId }` | `{ entries, nextPageToken, historyClearEpoch }` |

- `play_history_issue_clear_token` binds a single-use random token to `(sessionId, account, scope)` and returns `affectedCount` for confirmation UI.
- `play_history_delete` (TOP-1, 2026-12-11) needs no token: the UI confirms with the selected row count. `entryIds` are file ids (1..5 000, non-empty, de-duplicated; otherwise `invalid_input`). The server path scans the account's TYPE_PLAY events once, collects every event of those files, deletes them through EVT-03 `ids` in batches of 100, marks matching playback sessions stale, increments the server-history epoch, reads the first page once and rewrites the three filter snapshots from it. A batch failure stops further batches; the command still tries one refresh and returns the error. Without a remote it returns `unsupported_capability`.
- `play_history_clear` consumes the token once; replay, scope mismatch, or session mismatch returns `confirmation_invalidated` with zero deletions. The local-only compatibility path increments the SQLite history epoch; the server path increments the in-memory server-history epoch and invalidates matching playback sessions.

## Server TYPE_PLAY contract (HS-01..HS-07)

- `play_history_list` reads EVT-01 `TYPE_PLAY` pages from PikPak, filters audio events, and returns server progress. `HistoryEntryDto` includes `eventId`, `playSeconds`, `playDuration`, `updatedTime`, `thumbnail`, and `available`; the existing millisecond fields remain derived display values.
- `pageToken` is the opaque server cursor. `nextPageToken` is null when the first page is complete.
- For a real provider, resume position comes from the account-scoped cache populated by list pages and successful reports. Cache misses perform one first-page read capped at 1.5 s; progress at or above 99% resumes at zero.
- Confirmation count and clear actions read/delete server events. Clearing all sends EVT-03 `types:["TYPE_PLAY"]`; removing an item resolves its event id and sends EVT-03 `ids`.
- Safe first-page snapshots omit `thumbnail` URLs. The UI rehydrates thumbnails through the normal thumbnail port.
- Local `play_history` rows remain for compatibility but are not read or written by the real-provider playback/history flow.

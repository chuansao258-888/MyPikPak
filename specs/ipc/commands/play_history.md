# Play history commands (M8a)

All play history commands are restricted to `workspace` and fenced by `expectedSessionId` against the committed account. History view preferences (`history.view_mode` and `history.filter`) use `settings_get` and `settings_update`.

| Command | Input | Output |
| --- | --- | --- |
| `play_history_list` | `{ filter, expectedSessionId }` | `{ entries }` |
| `play_history_issue_clear_token` | `{ scope, expectedSessionId }` | `{ token, scope, affectedCount }` |
| `play_history_clear` | `{ scope, token, expectedSessionId }` | `{ entries, historyClearEpoch }` |

- `play_history_issue_clear_token` binds a single-use random token to `(sessionId, account, scope)` and returns `affectedCount` for confirmation UI.
- `play_history_clear` consumes the token once; replay, scope mismatch, or session mismatch returns `confirmation_invalidated` with zero deletions. Clearing increments `history_clear_epoch` atomically in the same SQLite transaction.

# Session commands

The login and workspace windows can read, subscribe and log out. The login window can also start and cancel authorization. Login requires the enabled `auth.session.login` operation. Cleanup and cancellation remain local. Every command enters the service’s shared initialization barrier after window authorization.

| Command | Input | Output |
| --- | --- | --- |
| `session_get` | None | Current projection or structured initialization error |
| `session_subscribe` | A separate `onEvent` Channel | Unit. The Channel carries an ordered snapshot and deltas. |
| `session_start_login` | Empty `input` and a separate `onEvent` Channel | `{ attemptId }` |
| `session_cancel_login` | `{ attemptId }` | Unit |
| `session_logout` | `{ expectedSessionId }`, `{ attemptId }`, `{ retryRevision }`, or empty input when signed out and cleanup is idle | Unit |

A projection contains `phase`, `sessionId`, `session`, `revision`, optional `logoutFailure` with `error` and `revision`, and optional `signedOutReason` (`"explicit_logout"` when signed out by an explicit logout, omitted otherwise). The six phases are `signed_out`, `launching`, `waiting_browser`, `verifying`, `authenticated` and `failed`. An authenticated `session` contains `sessionId` and `accountLabel`. Both session fields are null when signed out. The Channel adds `kind` equal to `snapshot` or `delta`. A revision gap requires a fresh `session_get` before applying later deltas.

The login Channel sends `{ kind, attemptId, seq }`. The sequence starts at one. The first event on a successful launch is `waiting_browser`; verification emits `verifying`. The only terminal event is `settled` with `result` equal to `{ ok: true, session }` or `{ ok: false, error }`. Cancellation revokes the attempt and settles with `cancelled`. A new start while the previous attempt is active returns `request_conflict`. Stale identifiers return `session_changed`.

An authenticated cold restore persists the credentials returned by verification before publishing the session.

Logout revokes memory immediately. If credential deletion fails and the revocation marker is persisted, logout succeeds and cleanup remains pending. The marker suppresses cold recovery. The next credential save requires successful cleanup first. If both deletion and marker persistence fail, logout reports `storage_failed` and the signed-out projection carries a retryable `logoutFailure`. Retry must carry its current revision. The DTOs contain no account scope or credentials.

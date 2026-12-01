# Session commands

The login and workspace windows can read, subscribe and log out. The login window can also start and cancel authorization. Login requires the enabled `auth.session.login` operation. Cleanup and cancellation remain local. Every command enters the service’s shared initialization barrier after window authorization.

| Command | Input | Output |
| --- | --- | --- |
| `session_get` | None | Current projection or structured initialization error |
| `session_subscribe` | A separate `onEvent` Channel | Unit. The Channel carries an ordered snapshot and deltas. |
| `session_start_login` | `{ method }` and a separate `onEvent` Channel | `{ attemptId }` |
| `session_submit_login_code` | `{ attemptId, code }` | Unit. A retryable failure returns the error for inline display and keeps the attempt in `waiting_code`; `phone_not_registered` settles the attempt. |
| `session_cancel_login` | `{ attemptId }` | Unit |
| `session_logout` | `{ expectedSessionId }`, `{ attemptId }`, `{ retryRevision }`, or empty input when signed out and cleanup is idle | Unit |

`method` is a tagged union (`kind`, snake_case): `{ kind: "provider", provider: "google" | "facebook" | "apple" }`, `{ kind: "password", username, password }`, `{ kind: "phone_code", phone }`, `{ kind: "qr_code" }`. Passwords and codes exist only for the single attempt; they never appear in events, projections or stored credentials.

A projection contains `phase`, `sessionId`, `session`, `revision`, optional `logoutFailure` with `error` and `revision`, and optional `signedOutReason` (`"explicit_logout"` when signed out by an explicit logout, omitted otherwise). The eight phases are `signed_out`, `launching`, `waiting_browser`, `waiting_code`, `waiting_scan`, `verifying`, `authenticated` and `failed`. An authenticated `session` contains `sessionId` and `accountLabel`. Both session fields are null when signed out. The Channel adds `kind` equal to `snapshot` or `delta`. A revision gap requires a fresh `session_get` before applying later deltas.

The login Channel sends `{ kind, attemptId, seq }` (kinds snake_case, fields camelCase). The sequence starts at one. The first event depends on the method: `waiting_browser` (provider), `verifying` (password), `code_sent` (phone code), `qr_ready { svg, expiresInSecs }` (QR; the SVG is rendered natively, and a render failure settles the attempt with `launch_failed` instead of emitting an empty SVG). While a QR attempt polls, each round emits `waiting_scan`. Verification emits `verifying`. The only terminal event is `settled` with `result` equal to `{ ok: true, session }` or `{ ok: false, error }`. Cancellation revokes the attempt and settles with `cancelled`; a cancelled QR attempt stops polling immediately. A new start while the previous attempt is active returns `request_conflict`. Stale identifiers return `session_changed`. Login errors include `phone_not_registered` (the number has no account; the client never signs up) and `captcha_cancelled` (the interactive challenge window was closed).

An authenticated cold restore persists the credentials returned by verification before publishing the session.

Logout revokes memory immediately. If credential deletion fails and the revocation marker is persisted, logout succeeds and cleanup remains pending. The marker suppresses cold recovery. The next credential save requires successful cleanup first. If both deletion and marker persistence fail, logout reports `storage_failed` and the signed-out projection carries a retryable `logoutFailure`. Retry must carry its current revision. The DTOs contain no account scope or credentials.

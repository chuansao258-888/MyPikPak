# Window Close Guard Commands

The workspace window intercepts `CloseRequested` synchronously using `TransferService::queue_counts()` (`queued + running + pausing` downloads and uploads) and emits `close_requested` (`{ generation, activeCount }`) to the `workspace` window when non-zero. Duplicate close requests while pending re-emit `close_requested` with the same `generation` and current `activeCount`, and re-arm the 2-second UI-unavailability timer. Only the `workspace` window is allowed to call these commands; other windows receive `permission_denied`.

## `window_ack_close_request`

- Input: `{ generation }`
- Behavior: Acknowledges receipt of `close_requested` for the pending `generation`, preventing the current 2-second timer attempt from marking the UI unavailable. Any later successful `acknowledge` restores normal guard behavior.
- Errors: `stale_request` if `generation` does not match the current pending close request; `permission_denied` for non-workspace windows.

## `window_confirm_close`

- Input: `{ generation }`
- Behavior: Grants a one-shot close permit for the matching pending `generation` and closes the `workspace` window. If closing fails, the permit is revoked.
- Errors: `stale_request` if `generation` does not match the current pending close request; `close_failed` if `window.close()` fails; `permission_denied` for non-workspace windows.

## `window_cancel_close`

- Input: `{ generation }`
- Behavior: Clears the pending close request for the matching `generation` without closing the window.
- Errors: `stale_request` if `generation` does not match the current pending close request; `permission_denied` for non-workspace windows.

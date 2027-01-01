# Settings and desktop commands

All settings and update commands are restricted to the `workspace` window and fenced by `expectedSessionId`. Passwords are accepted only on inbound proxy inputs and are never serialized outbound; directory preferences expose only a window-scoped `grantId` and display `label` (never an absolute filesystem path).

| Command | Input | Output |
| --- | --- | --- |
| `settings_get` | `{ expectedSessionId }` | `{ categories, entries, summary, recoveredKeys }` |
| `settings_update` | `{ expectedSessionId, key, value }` | `SettingsApplyStatus` (`applied`, `saved_requires_restart`, `os_denied`, `storage_failed`, `runtime_apply_failed`, or `proxy_test_failed`) |
| `settings_pick_wallpaper` | `{ expectedSessionId }` | `{ cancelled: true }` or `{ cancelled: false, token, displayName, previewUrl }` |
| `settings_wallpaper_from_entry` | `{ expectedSessionId, entryId }` | `{ cancelled: false, token, displayName, previewUrl }` |
| `settings_test_proxy` | `{ expectedSessionId, proxy }` | `{ ok: true, label }` or `{ ok: false, activeConfigLabel, code }` |
| `settings_clear_cache` | `{ expectedSessionId }` | `{ cleared, cacheBytes }` |
| `desktop_check_update` | `{ expectedSessionId }` | `UpdateCheckResult` (`up_to_date`, `available`, or `unavailable`) |

- `settings_update` returns `SettingsApplyStatus` as a normal response for `os_denied`, `saved_requires_restart`, `storage_failed`, `runtime_apply_failed`, and `proxy_test_failed`; `proxy_test_failed` is `{ status: "proxy_test_failed", activeLabel, code }`, with a stable proxy error code. Unknown keys or out-of-range inputs return `invalid_input`.
- CLI-R2: `settings_get` includes the device preference `cliEnabled` (`bool`, default `false`). Turning it on or off writes the HKCU value the command-line client reads; a failed write returns `os_denied` and leaves the stored preference unchanged.
- `settings_pick_wallpaper` accepts `png`, `jpg`, `jpeg`, and `webp` images up to 20 MB after magic-byte verification and returns an origin-mapped `previewUrl` (`http://mypikpak-wallpaper.localhost/<token>` on Windows, `mypikpak-wallpaper://localhost/<token>` on other platforms) without exposing filesystem paths; `settings_get` includes the same `previewUrl` on custom wallpaper entries and `summary.loginItemState` (`enabled`, `disabled`, or `unknown`).
- `settings_wallpaper_from_entry` reads one indexed drive image in the host after fencing the session before and after the read. Small JPG, PNG, and WebP originals are copied as-is; oversized originals and other image formats use the server's large rendition. It returns the same opaque wallpaper result fields as `settings_pick_wallpaper` and never exposes the entry id or filesystem paths.
- `settings_test_proxy` tests connectivity without committing configuration or persisting passwords.
- `settings_clear_cache` clears only the current account's search index generations and entries.
- `desktop_check_update` is always registered; when no update feed is configured or `desktop.update.check` is disabled, it returns `unavailable`.

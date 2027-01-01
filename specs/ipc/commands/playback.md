# Playback and viewer commands (M8a)

`playback_open`, `media_open_default_app`, and `workspace_feedback` are restricted to `workspace`. All viewer commands (`playback_bootstrap`, `playback_control`, `playback_read_image`, `playback_read_thumbnail`, `playback_release_media`, `playback_request_host_action`, `playback_close`, `playback_close_window`, `playback_event`) are restricted to `viewer` / `viewer-<lowercase-hex-or-segments>` windows and fenced by `expectedSessionId` and the ownership triple `(playbackId, windowId, generation)`. No signed URL, local path, grant, or subtitle bytes appear in any DTO.

| Command | Window | Input | Output |
| --- | --- | --- | --- |
| `playback_open` | `workspace` | `{ entryId, expectedSessionId, order? }` | `{ playbackId, windowId, generation, state, film, variants, resumeFromMs? }` |
| `playback_bootstrap` | `viewer` | `{}` (no input) | `{ opened, expectedSessionId, hostActions }` |
| `playback_control` | `viewer` | `{ playbackId, windowId, generation, action, expectedSessionId }` | `{ playbackId, windowId, generation, state, film, variants }` |
| `playback_read_image` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }` | `{ url }` (`mypikpak-media` handle URL) |
| `playback_read_thumbnail` | `viewer` | `{ playbackId, windowId, generation, entryId, expectedSessionId }` | `{ url }` (`mypikpak-media` handle URL) |
| `playback_release_media` | `viewer` | `{ url, expectedSessionId }` | `{ released }` |
| `playback_fit_window` | `viewer` | `{ playbackId, windowId, generation, width, height, expectedSessionId }` | `{ width, height }` |
| `playback_request_host_action` | `viewer` | `{ playbackId, windowId, generation, action, expectedSessionId }` | `{ accepted, route }` |
| `media_open_default_app` | `workspace` | `{ entryId, expectedSessionId }` | `{ opened }` |
| `playback_close` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }` | `{ closed }` |
| `playback_close_window` | `viewer` | `{}` (no input) | `{ closed }` |
| `playback_seek` | `viewer` | `{ playbackId, windowId, generation, targetPositionMs, expectedSessionId }` | `{ playbackId, windowId, generation, state, film, variants }` |
| `playback_set_rate` | `viewer` | `{ playbackId, windowId, generation, rate, expectedSessionId }` | `{ playbackId, windowId, generation, state, film, variants }` |
| `playback_set_volume` | `viewer` | `{ playbackId, windowId, generation, volume, muted, expectedSessionId }` | `{ playbackId, windowId, generation, state, film, variants }` |
| `playback_switch_variant` | `viewer` | `{ playbackId, windowId, generation, variantId, expectedSessionId }` | `{ opened, fellBack: { occurred, toVariantId } }` |
| `playback_select_track` | `viewer` | `{ playbackId, windowId, generation, kind, trackId?, expectedSessionId }` | `{ playbackId, windowId, generation, state, film, variants }` |
| `playback_pick_subtitle` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }` | `{ grantId, fileName, format } \| null`; a window that could not be opened fails with `file_dialog_unavailable` |
| `playback_refresh_stream` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }` | `{ playbackId, windowId, generation, state, film, variants }` |
| `playback_list_external_players` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }` | `{ candidates: [{ appId, displayName }] }` |
| `playback_launch_external` | `viewer` | `{ playbackId, windowId, generation, appId, expectedSessionId }` | `{ launched }` |
| `playback_set_fullscreen` | `viewer` | `{ playbackId, windowId, generation, fullscreen, expectedSessionId }` | `{ fullscreen }` |
| `playback_event` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }`, `onEvent` | `PlaybackEventDto` stream |
| `workspace_feedback` | `workspace` | `{ expectedSessionId }`, `onEvent` | `WorkspaceFeedbackDto` stream |
| `subtitle_ai_subscribe` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }`, `onState` | `SubtitleAiStateDto` stream; first message is the state, then at most 4 per second, and the last state arrives |
| `subtitle_ai_start` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId, sourceLang, targetLang, ignoreBattery }` | `()`; the film comes from the open session. Low battery and missing parts show in the state |
| `subtitle_ai_stop` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }` | `()` |
| `subtitle_ai_retry` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }` | `()`; upload only |
| `subtitle_ai_download` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId, folderGrant, thenStart }` | `()` |
| `subtitle_ai_download_cancel` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }` | `()` |
| `subtitle_ai_pick_file` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }` | `{ picked }` |
| `subtitle_ai_pick_folder` | `viewer` | `{ playbackId, windowId, generation, expectedSessionId }` | `{ folderGrant, folder, freeBytes }` or `null` |
| `subtitle_ai_run_stop` | `workspace` | `{ runId, expectedSessionId }` | `()` |
| `subtitle_ai_parts` | `workspace` | `{ expectedSessionId }` | `{ installedBytes, folder, busy }` |
| `subtitle_ai_parts_delete` | `workspace` | `{ expectedSessionId }` | `()`; ends a run and the engines first |

- `playback_open` opens the session before creating the `viewer-<hex>` window loading `viewer.html`; window creation failure closes the session and returns `window_failed`. `order: "parts"` uses part order for videos in this session; absent or `null` keeps the folder order. Other categories always use the folder order.
- `playback_read_image` and `playback_read_thumbnail` store validated image bytes (max 64 MiB / 1 MiB, magic-byte checked) in `MediaHandleRegistry` (max 512 items / 256 MiB, FIFO eviction) and serve them exclusively to the owning window via `mypikpak-media` (`http://mypikpak-media.localhost/<handle>` on Windows, `mypikpak-media://localhost/<handle>` otherwise) with `Cache-Control: no-store`.
- `playback_request_host_action` routes `keepLongEdge` to the viewer event stream (`PlaybackEventKind::KeepLongEdge`) and forwards all other actions (with `entryId` and `entryName`) to `workspace_feedback`, returning `accepted: false` when no valid workspace subscriber is active; on accepted workspace-routed delivery, Rust unminimizes and focuses the `workspace` window.
- SAI-R12: `workspace_feedback` also carries `subtitleAiContinues`, `subtitleAiDone` and `subtitleAiFailed`. Each message has optional `runId` and the video name in `entryName`; both are left out when empty. A notice with no subscriber, or of a session that is gone, is dropped.
- `playback_close_window` closes the caller's playback session, releases its media handles and active streams, and destroys the caller viewer window without granting `core:window` permissions to `viewer`.
- `playback_fit_window` resizes the owning viewer window preserving its current logical long edge, matching the media aspect ratio, clamped to the monitor work area and minimum `480x480`.

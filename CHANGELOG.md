# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html)
for public release identifiers.

## [Unreleased]

## [0.1.0] - 2026-07-15

First public preview of the active Electron client.

### Added

- Password, Google, Facebook, Apple, and QR/device-code login entry points with
  persisted sessions and bounded captcha/provider flows.
- Cloud file browsing, folder navigation, pagination, sorting, account-wide
  search, recent files, trash, starred files, playback history, and pinned
  folders.
- File and folder create, rename, move, copy, star, trash, restore, permanent
  delete, download, and share operations.
- Owned-share listing/deletion and shared-link open/save support.
- Cloud-download tasks from links, magnet URIs, and Torrent files, including
  bounded batch submission and task management.
- Multi-file upload and complete folder-tree upload with nested and empty
  directory creation.
- Unified cloud-download, local-upload, and completed-transfer center with
  pause, resume, retry, cancel, and clear actions where supported.
- Dedicated image/video viewer with gallery thumbnails, image zoom/pan/rotate,
  fullscreen, bounded adjacent-resource reuse, and native libmpv playback.
- Local and cloud subtitles, subtitle track/position/size/timing controls,
  audio-track and audio-delay controls, hardware acceleration, playback-end
  policies, rendition selection, and playback history.
- Shared dark, light, and system themes, official-inspired navigation, storage
  and VIP status, starred markers, and settings integration.
- Windows x64 NSIS installer and packaged native mpv/SQLite runtime probes.

### Changed

- Made the Electron application the only active product documented by the
  repository; historical Qt notes are no longer current guidance.
- Moved authentication, filesystem paths, API operations, transfers, cloud
  subtitles, and player control behind Main-owned services and constrained IPC.
- Aligned workspace, Settings, media viewer, cloud-download dialog, transfer
  center, context menus, breadcrumbs, sorting, and sidebar behavior with one
  consistent desktop theme and interaction model.
- Fixed the media filmstrip to a theme-independent black surface while using a
  borderless glass counter and an unboxed breadcrumb collapse trigger.

### Fixed

- Hardened token refresh, captcha replay, provider cancellation, session
  replacement, and auth-epoch boundaries against stale asynchronous results.
- Added bounded API failover, malformed-response rejection, pagination-cycle
  protection, request cancellation, and safer public error normalization.
- Protected transfer integrity with partial files, resume validation, CDN
  failover, completion checks, auth-epoch cancellation, and late-event guards.
- Repaired packaged native dependency ABI handling, libmpv asset verification,
  mpv rendering/playback lifecycle, and clean runtime restoration.
- Corrected current share-list parsing/fallback behavior and cloud-task request
  routing.
- Prevented repeated image downloads during adjacent gallery navigation and
  fixed viewer navigation stacking, hit targets, fullscreen filmstrip restore,
  centered thumbnails, zoom/pan interactions, and media control layout.
- Restored folder previews, pinned/default folders, star indicators, collapsible
  breadcrumbs/sorting, batch upload selection, and themed transfer surfaces.

### Security

- Kept credentials, tokens, device identifiers, signed URLs, provider payloads,
  cloud subtitle paths, and local upload paths out of Renderer-facing results.
- Added strict OAuth callback/navigation validation, sandboxed provider windows,
  path-free upload/subtitle IPC, sanitized errors, and account-scoped local data.
- Added regression coverage for retries, cancellation, malformed input,
  timeouts, concurrency, interrupted transfers, stale sessions, and cleanup.

[Unreleased]: https://github.com/chuansao258-888/MyPikPak/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/chuansao258-888/MyPikPak/releases/tag/v0.1.0

# Changelog

All notable changes to MyPikPak (the Rust client) are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions match the [GitHub releases](https://github.com/chuansao258-888/MyPikPak/releases).

简体中文：[CHANGELOG.zh-CN.md](CHANGELOG.zh-CN.md)

## [Unreleased]

## [0.2.0] - 2026-12-03

### Added

- More sign-in methods: email/phone + password, phone verification code, QR code scan, Facebook and Apple — alongside the existing Google sign-in.
- Local multi-level collections (`COL-1`): split-view collections tree, multi-select picker with search & inline creation, and strict separation between removing from a collection (local-only with undo) and moving cloud files to trash.
- Local pins (`PIN-1`): pin any folder or file to the sidebar and top of its folder with automatic rename/move/trash sync.
- Clipboard smart detection & preview dialogs (`CLIP-1/2/3`) for PikPak share links and magnet links, plus optional Windows `magnet:` browser protocol registration (`MAG-1`).
- Enhanced floating bubble (`BUB-2`): full scrollable task lists, live progress percentages, multi-select delete (with optional cloud file deletion) and bulk clear.
- 4 new built-in wave wallpapers (`WALL-1`, `paper-layers` default), all optimized as WebP.

### Changed

- Release builds use an independent Windows credential name, so dev and release logins no longer share credentials.
- Large-folder & full-stack performance (`PERF-R7`, `PERF-R8`, `PERF-R9`): covering preview index, lazy viewport folder covers, local folder paging, thumbnail viewport debounce, `folder_stats` cache, 30 s reconcile cooldown, list virtualization, `WorkspacePages` zero-rerender isolation during background transfers, lazy route splitting, viewer background image pre-decoding, foreground QoS gate for background indexing, and 60 s streaming descriptor caching.

### Fixed

- Enqueueing downloads or uploads stays on the current page with in-place toast feedback instead of jumping to Transfers (`UX-1`).
- Viewer/player download and star actions run silently without stealing main-window focus or switching pages; archive preview returns to its origin page on close.
- Cloud download progress bars now display percentages and animate while queued/resolving at 0%.

## [0.1.0] - 2026-12-01

First release of the Rust rewrite: a lightweight, local-first PikPak client for Windows.

### Added

- Local first: Folders, Recent and Starred open from a local index, then check with the server in the background. Your own changes appear immediately.
- Instant search: a full-text index covers your whole drive (about 175 ms for 1–2 character queries over about 1 M files).
- Built-in player: libmpv with hardware decoding, resume, quality switching, subtitles and a film strip.
- Files: grid/list views, multi-select, star/move/copy/rename.
- Trash; transfers with resume; cloud downloads (magnet/URL); sharing; archive preview and extraction; storage usage in the sidebar.
- Lightweight and private: 38 MB installer, about 130 MB installed; no telemetry or crash reporting.

### Fixed

- Startup no longer fails with "无法加载应用能力" (capability loading).
- Release builds connect to PikPak through the installed official client's parameters.
- Closing the main window quits the app.
- Switching between the sign-in and main windows keeps size, position and maximized state.
- Signing out really signs out: the authorization window no longer keeps a web login (InPrivate).

[Unreleased]: https://github.com/chuansao258-888/MyPikPak/compare/rust-v0.1.0...HEAD
[0.1.0]: https://github.com/chuansao258-888/MyPikPak/releases/tag/rust-v0.1.0
# Changelog

All notable changes to MyPikPak (the Rust client) are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions match the [GitHub releases](https://github.com/chuansao258-888/MyPikPak/releases).

简体中文：[CHANGELOG.zh-CN.md](CHANGELOG.zh-CN.md)

## [Unreleased]

## [0.5.0-beta.1] - 2026-12-06

### Added

- Import into a collection (`COL-4`): inside a collection, "Import…" opens a cloud-drive browser. Pick files and folders across several folders (a folder is added as one item); items already in the collection are marked. An empty collection offers "Import from cloud drive…".
- Every action in the selection bar is also in the right-click menu of the same page (`UX-04-R2`).

### Changed

- Covers are landscape (16:9) on the poster wall, the work page and the collections overview. Wide images fill the frame; portrait, square and very wide images show in full over a blurred copy of themselves. Automatic covers now prefer landscape art (fanart, backdrop, stills).
- The selection bar is back to icon-only buttons, with the "N selected" pill at the top right (`UX-04-R1`).
- Long page titles are cut off at a fixed width, so the sort and view controls stop moving (`HDR-1`).
- "Add to collection" in the context menu: line icon, no ellipsis on the submenu entry, opens on hover, and sits beside the menu instead of overlapping it.
- Pinned and starred badges sit together at the top right of a card.
- The settings dialog header is back to its earlier layout; the selection highlight has no white top edge; the "Free up space" entry on the account card is removed.
- The sidebar and settings selection highlight slides again when you switch (it stopped animating in 0.3.0-beta.1).
- "Loading next page…" no longer appears under lists.
- Trash uses the same grid/list switch as other pages.

### Fixed

- Adding items to a collection from another page now shows up in Collections without reloading.
- Deleting the last item in Trash shows "Trash is empty" at once.
- From a folder opened in search results, "All files" returns to the root.
- Switching quickly to Starred could flash a white circle at the top-left of the window.
- Collection membership badges are looked up in one query per 500 items.

## [0.4.0-beta.1] - 2026-12-06

### Added

- Film library in Collections (`COL-3`): opening a folder stays inside the collection. Folders with videos open as a work page with a blurred-poster backdrop, the poster, facts, "Also in" links to other collections, Continue playing, the episode list with progress and subtitle tags, stills and other files. Collections show a poster wall. Posters are picked automatically from the image in each work folder (name similarity, poster/cover keywords, portrait shape), and you can choose one with "Set as cover". New DB migration 0022.
- Automatic subtitles (`VWR-B19`): every video opened in the app loads a subtitle by itself, in the official client's order: your last choice for that video, a Chinese embedded track or a same-name file, the first embedded track, then Chinese-tagged and other paired files. The subtitle menu groups Embedded / Same folder / Subtitle library / Local file and remembers Off. GBK/GB18030 `.srt` files decode correctly. New DB migration 0021.
- Play history follows the official client (`HIST-SYNC`): history and resume positions come from your PikPak account's play events, so progress is shared with the official client. Opening a video from anywhere resumes where you stopped.

### Changed

- Play history lists videos only; page titles no longer show an item count under them; the settings dialog is 484 px tall; clicking a sidebar entry clears the search (`FB-1`).
- The collection header shows the number of items.

### Fixed

- "Find duplicates in this folder" no longer slows down sharply on large folders.

## [0.3.0-beta.1] - 2026-12-06

### Added

- Duplicate finder (`DEDUP-1`): groups files with identical content from the local index (about 2 s for 1 M files), with a keep policy that never removes starred files or files in a collection; when two or more copies are protected you choose which to keep. Needs a one-time index rebuild (DB migration 0020).
- Batch rename (`RENAME-1`): rename many files at once with a live preview, undo and retry of failed items.
- Proxy for release builds (`PROXY-1`): system proxy, no proxy, HTTP or SOCKS5, configurable in Settings.
- Collections hierarchy (`COL-2`): nested collections with drag to move, manual order, safe delete with undo, quick "Add to collection" from the context menu, membership badges and a collapsible collections sidebar.

### Changed

- Play history is one grouped list (Today / Yesterday / Last 7 days / Earlier) with thumbnails and filters.
- Interface consistency pass (`UI-POLISH-1/2`): one shared page header, icon buttons with tooltips, one date format across lists and details, shared loading indicator, native download-confirm and delete-transfer dialogs, destructive confirmations use the outcome verb instead of a red button.
- Selection bar shows the selected count and clear button in one place; context menus list Open first and use one icon style.
- Row actions on Transfers and My shares appear on hover or keyboard focus; Delete and Revoke move into the row's "…" menu.
- Faster history and folder first paint after start (read pool, keyset paging, persisted first page).

### Fixed

- Failed transfers show the reason under the name without clipping the row.
- The navigation indicator follows window resizes; entry icons are consistent across pages.
- Image viewer captions meet the 4.5:1 contrast minimum.

### Removed

- WebDAV and the Labs settings category.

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
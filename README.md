<div align="center">

# MyPikPak

**A lightweight, local-first PikPak client for Windows**

Local index · Full-text search · Collections & Pins · Built-in player · No telemetry · Open source

![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
![Rust](https://img.shields.io/badge/Rust-Tauri%202-B7410E)
![License](https://img.shields.io/badge/license-GPL--2.0--or--later-blue)

[简体中文](README.zh-CN.md) · [Download](#download-and-install) · [Features](#features) · [vs. official](#compared-with-the-official-client) · [FAQ](#faq) · [Changelog](CHANGELOG.md)

![MyPikPak](assets/readme/files-grid.jpg)

</div>

> MyPikPak is an independent, open-source client. It is not affiliated with or endorsed by PikPak.

## Highlights

**⚡ Local first & large-folder ready**
Your drive is mirrored in a local database. Folders, Recent and Starred show local results right away (about 14 ms), then reconcile with the server in the background (with a 30 s cooldown and foreground QoS so indexing yields to browsing). Large folders use covering preview indexes, viewport lazy folder covers, local paging, and virtualized lists.

**🗂️ Local collections & pins**
Organize files and folders into multi-level local collections or pin favorites to the sidebar and top of each folder — zero cloud writes, with automatic rename/move/trash sync and strict separation between removing from a collection and moving cloud files to trash.

**🧲 Smart clipboard & floating bubble**
Copy a PikPak share link or magnet link (even inside a block of text) and switch back to preview and act immediately; optional Windows `magnet:` browser protocol handler. The floating transfer bubble shows full scrollable queues, live percentages, multi-select delete and bulk clear.

**🔍 Full-text search**
A built-in full-text index answers 1–2 character queries in about 175 ms across roughly 1 million files. Longer queries use a trigram index, and you can filter by category. If index building is interrupted, it resumes instead of starting over.

**🎬 Built-in player**
Based on libmpv, with hardware decoding, resume, quality switching, subtitles, a film strip, 60 s streaming descriptor caching, and background image pre-decoding.

**🪶 Small footprint**
The installer is 38.9 MB (with 5 built-in WebP wallpapers), and the installed app is about 130 MB (98 MB of that is the player library). The official Electron client is about 427 MB installed.

**🔒 No telemetry**
No usage analytics and no crash reporting. Your sign-in is kept in the Windows Credential Manager. All of the source is public, so you can check this yourself.

## Screenshots

| Files (grid) | Files (list) |
|---|---|
| ![Files grid](assets/readme/files-grid.jpg) | ![Files list](assets/readme/files-list.jpg) |
| **Floating bubble & selection bar** | **Context menu** |
| ![Floating bubble](assets/readme/floating-bubble.jpg) | ![Context menu](assets/readme/context-menu.jpg) |
| **Search** | **Transfers** |
| ![Search](assets/readme/search.jpg) | ![Transfers](assets/readme/transfers.jpg) |
| **Trash** | **My shares** |
| ![Trash](assets/readme/trash.jpg) | ![Shares](assets/readme/shares.jpg) |
| **Cloud download** | **Details** |
| ![Cloud download](assets/readme/cloud-create.jpg) | ![Details](assets/readme/details.jpg) |

<sub>Screenshots use demo data, not a real account.</sub>

## Features

| | |
|---|---|
| **Files** | Grid and list views, remembered per folder. Create folders; rename, star, pin, move and copy. Shift/Ctrl multi-select and batch actions. |
| **Collections & Pins** | Multi-level local collections tree with multi-select picker and inline creation; pin folders or files to the sidebar and top of their folder without touching cloud storage. |
| **Search** | Local full-text index with category filters. Open a result directly or jump to its folder. |
| **Transfers** | Upload and download queues with pause, resume, retry and virtualized large lists. Enqueueing stays on your current page with toast feedback and floating bubble progress. |
| **Cloud downloads** | Magnet and URL tasks with live progress percentages, clipboard auto-detect preview dialogs, optional Windows `magnet:` protocol handler, and full scrollable bubble management. |
| **Sharing** | Create links with an optional expiry and password, then update or revoke them. Open other people's links (or auto-detect from clipboard) and save their files to your drive. |
| **Archives** | Preview archive contents (virtualized for large archives) and extract them in the cloud, returning to your origin page on close. |
| **Media** | Video and audio player (libmpv) with resume, quality switching, subtitles, film strip, volume control and 60 s descriptor caching. Image viewer with background pre-decoding and non-intrusive download/star actions, plus a text reader. |
| **Trash** | Restore, delete permanently, empty. |
| **Account & Appearance** | Multiple sign-in methods (Google, password, phone code, QR, Apple, Facebook), storage usage in the sidebar, 5 built-in WebP wallpapers (plus custom wallpaper), and settings. |

## Compared with the official client

The comparison is against the official Windows client 2.16.1. Each official behaviour was read from its installed package or measured live.

| | Official 2.16.1 | MyPikPak |
|---|---|---|
| Stack | Electron (bundled Chromium + Node.js) | Rust + the system's WebView2 |
| Installed size | about 427 MB | about 130 MB (38.9 MB installer) |
| Search | Scans a local IndexedDB | SQLite FTS5 full-text index, about 175 ms over about 1 M files |
| Building the local index | Restarts from scratch after an interruption | Resumes where it stopped; a bad record is skipped, the rest of its page still loads |
| Your own changes | Appear after the next sync | Written straight into the local index |
| Thumbnails | Downloaded again, because their signed URLs change on every listing | Cached on disk by file and modification time |
| Telemetry | Bundles Sentry crash reporting | None |
| Source | Closed | Open (GPL-2.0-or-later) |

**Where the official client is still ahead**
- **Downloads.** It uses Xunlei's P2SP/DCDN download SDK, which can be faster when the server throttles. MyPikPak uses segmented HTTP downloads with resume.
- **Updates.** MyPikPak does not update itself yet.

## Download and install

1. Install the [official PikPak Windows client](https://mypikpak.com) first. Installing is enough; you don't need to sign in to it.
2. Download `MyPikPak_x.y.z_x64-setup.exe` from [Releases](https://github.com/chuansao258-888/MyPikPak/releases).
3. Run it. It installs for your user only; no administrator rights needed.
4. Open MyPikPak and sign in with your PikPak account.

**Requirements:** Windows 10 or 11 (64-bit), the Microsoft Edge WebView2 runtime, and the official PikPak Windows client. Windows 11 includes WebView2; on Windows 10, install it from Microsoft if it is missing.

## FAQ

**Is this the official client?**
No. MyPikPak is an independent open-source project. You sign in with your own PikPak account.

**Where is my data?**
The local database, caches and settings are in `%APPDATA%\com.mypikpak.client.v2`. Your sign-in is in the Windows Credential Manager. After uninstalling, delete that folder to remove all local data.

**Does it send usage data anywhere?**
No. The client only talks to PikPak's servers. There are no analytics and no crash reporting.

**Why do I need the official client installed?**
Connecting to PikPak needs a set of client parameters. MyPikPak does not ship them; at startup it reads them from the official client on your computer and saves them in its local data folder. Without the official client, the sign-in page asks you to install it; after installing, reopen MyPikPak.

**Can I use it alongside the official client?**
Yes. They don't interfere with each other.

**What about the earlier Electron version of MyPikPak?**
The new version uses its own data folder, so you need to sign in once more. The old code is kept at Git commit `63aa6fc`.

## Build from source

<details>
<summary>Developer notes (click to expand)</summary>

**Prerequisites:**
- stable Rust (edition 2024)
- Node.js 24
- the Tauri CLI: `cargo install tauri-cli --version "^2"`

**Run in development**

```powershell
npm --prefix ui ci
$env:TAURI_APP_PATH = (Resolve-Path crates/desktop).Path
$env:TAURI_FRONTEND_PATH = (Resolve-Path ui).Path
cargo tauri dev
```

Debug builds run as **MyPikPak Dev** (`com.mypikpak.dev`) and use an offline fake provider by default. Set `MYPIKPAK_REAL_PORTS=1` to connect to the real service. To work on the UI alone in a browser with synthetic data, run `npm --prefix ui run dev:preview`.

**Checks**

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix ui run typecheck
npm --prefix ui run test
npm --prefix ui run test:e2e
```

The automated tests: 1,400+ Rust tests, 605 UI unit tests and 237+ end-to-end tests, plus 98 screens compared pixel by pixel.

**Build the installer**

```powershell
pwsh -File scripts/vendor-libmpv.ps1 -Archive <path-to-mpv-dev-lgpl-7z>   # extract and verify the pinned libmpv
pwsh -File scripts/build-release.ps1                                     # writes target/release/bundle/nsis/*.exe
```

**Architecture**

```mermaid
flowchart LR
  UI["ui/ — React (WebView2)"] <--> IPC["crates/desktop — Tauri host, typed IPC, libmpv"]
  IPC --> Core["crates/core — services (no I/O)"]
  Core --> Provider["provider-pikpak — PikPak HTTP"]
  Core --> Store["storage-sqlite — local index / FTS5 / caches"]
  Core --> OS["OS: credentials, files"]
```

- **No I/O in the core.** The core reaches the network, database and OS only through ports, so it can be tested with the offline `provider-fake`. Release builds leave the fake out at compile time.
- **Generated, restricted IPC.** The TypeScript bindings are generated from the Rust DTOs, and each window may call only the commands it is allowed to.
- **Verified operations only.** Every PikPak operation stays disabled until it has been verified against the live service ([`catalog.json`](specs/providers/pikpak/catalog.json)).

| Path | Contents |
|---|---|
| `crates/domain` | Shared domain types |
| `crates/core` | Services, ports and business rules |
| `crates/storage-sqlite` | Local database and index |
| `crates/provider-pikpak` | PikPak API provider |
| `crates/provider-fake` | Offline provider for tests and debug builds |
| `crates/desktop` | Tauri host, IPC, windows, libmpv |
| `ui/` | React UI and tests |

See also: [visual style](DESIGN.md) · [engineering standards](ENGINEERING_STANDARDS.md)

</details>

## License

[GPL-2.0-or-later](LICENSE). Notices for third-party components ship with the installer (`THIRD_PARTY_NOTICES.md`).

PikPak is a trademark of its owner. This project is for personal learning and use.

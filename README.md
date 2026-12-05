<div align="center">

# MyPikPak

**A lightweight, local-first PikPak client for Windows**

Local index · Full-text search · Collections & Pins · Built-in player · No telemetry · Open source

![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
![Rust](https://img.shields.io/badge/Rust-Tauri%202-B7410E)
![License](https://img.shields.io/badge/license-GPL--2.0--or--later-blue)

[简体中文](README.zh-CN.md) · [Why MyPikPak](#why-mypikpak) · [Screenshots](#screenshots) · [vs. official](#compared-with-the-official-client) · [Download](#download-and-install) · [Project structure](#project-structure) · [Changelog](CHANGELOG.md)

![MyPikPak](assets/readme/files-grid.webp)

</div>

> MyPikPak is an independent, open-source client. It is not affiliated with or endorsed by PikPak.

## Why MyPikPak

MyPikPak covers standard PikPak operations (browsing, search, transfers, cloud downloads, shares, archives, trash, multi-method sign-in, media playback, batch rename, duplicate finder, and system/HTTP/SOCKS5 proxy), and focuses on what the official Electron client does poorly or lacks:

- **⚡ Local-first & built for huge libraries**
  Your drive is mirrored in SQLite. Folders, Recent and Starred open locally in ~14 ms, then reconcile in the background with a 30 s cooldown. For libraries with hundreds of thousands of files: covering preview indexes, viewport-lazy folder covers, local paging, virtualized lists, zero-rerender isolation during background transfers, and foreground QoS so index builds automatically yield to browsing.
- **🔍 True full-text search (SQLite FTS5)**
  Answers 1–2 character queries in ~175 ms across ~1 million files and uses a trigram index for longer queries, with category filters. Interrupted index builds resume where they stopped instead of starting over.
- **🗂️ Local multi-level collections & pins**
  Organize files and folders into a multi-level local collections tree (drag to reorder or re-parent, keyboard-navigable tree, breadcrumbs, optional "include sub-collections" view) or pin favorites to the sidebar and top of each folder — pure local indexing with zero cloud writes, automatic rename/move/trash sync, deleting a collection can be undone, and removing from a collection is always separate from deleting cloud files.
- **🖼️ Persistent thumbnail cache & snappier media**
  Thumbnails are cached on disk and in a 64 MiB memory LRU keyed by `(file, modified_at)` instead of re-downloading every time PikPak rotates signed URLs. Includes a `libmpv` hardware-decoded player (with 60 s streaming descriptor caching) and an image viewer with background `Image.decode()` pre-decoding.
- **🧲 Non-intrusive desktop workflow**
  Copy a PikPak share link or magnet link (even inside a block of text) and switch back for an instant preview dialog; optional Windows `magnet:` browser protocol handler. Starting downloads or uploads keeps you on your current page with toast feedback and a full scrollable floating bubble (live percentages, multi-select delete, bulk clear).
- **🪶 Lightweight, private & open source**
  Built with Rust + system WebView2: `38.9 MB` installer (~130 MB installed, 98 MB of which is `libmpv`) vs. ~427 MB for the official Electron client. No telemetry, no Sentry crash reporting, Windows Credential Manager storage, and 100% open source (GPL-2.0-or-later).

## Screenshots

| Files (grid) | Files (list) |
|---|---|
| ![Files grid](assets/readme/files-grid.webp) | ![Files list](assets/readme/files-list.webp) |
| **Floating bubble & selection bar** | **Context menu** |
| ![Floating bubble](assets/readme/floating-bubble.webp) | ![Context menu](assets/readme/context-menu.webp) |
| **Search** | **Transfers** |
| ![Search](assets/readme/search.webp) | ![Transfers](assets/readme/transfers.webp) |
| **Trash** | **My shares** |
| ![Trash](assets/readme/trash.webp) | ![Shares](assets/readme/shares.webp) |
| **Cloud download** | **Details** |
| ![Cloud download](assets/readme/cloud-create.webp) | ![Details](assets/readme/details.webp) |

<sub>Screenshots use demo data, not a real account.</sub>

## Compared with the official client

The comparison is against the official Windows client 2.16.1. Each official behaviour was read from its installed package or measured live.

| | Official 2.16.1 | MyPikPak |
|---|---|---|
| Stack | Electron (bundled Chromium + Node.js) | Rust + system WebView2 |
| Installed size | about 427 MB | about 130 MB (38.9 MB installer) |
| Search | Scans a local IndexedDB | SQLite FTS5 + trigram full-text index (~175 ms over ~1 M files) |
| Building the local index | Restarts from scratch after an interruption | Resumes where it stopped; yields to foreground browsing (QoS); skips bad records |
| Local organization | Cloud folders only | Multi-level local collections & sidebar/in-folder pins (zero cloud writes) |
| Your own changes | Appear after the next sync | Written straight into the local index |
| Thumbnails | Re-downloaded whenever signed URLs rotate | Disk + 64 MiB memory LRU cache keyed by file and modification time |
| Clipboard & `magnet:` | Basic | Auto-detect share/magnet preview modals, `magnet:` protocol, scrollable bubble |
| Telemetry | Bundles Sentry crash reporting | None |
| Source | Closed | Open (GPL-2.0-or-later) |

**Where the official client is still ahead**
- **Downloads.** It uses Xunlei's P2SP/DCDN download SDK, which can be faster when the server throttles. MyPikPak uses segmented HTTP downloads with resume.
- **Updates.** MyPikPak does not update itself yet.

## Project structure

```text
MyPikPak/
├── crates/
│   ├── domain/             # Shared domain models, errors and settings keys
│   ├── core/               # Business services & port traits (no I/O: drive, search, transfers, cloud, playback, collections, pins, thumbnails, QoS)
│   ├── storage-sqlite/     # SQLite migrations (0001–0020), FTS5 search index, covering preview index, local pins & collections
│   ├── provider-pikpak/    # PikPak HTTP/OSS protocol adapter
│   ├── provider-fake/      # Offline deterministic provider for tests & debug builds (excluded from release builds)
│   └── desktop/            # Tauri 2 host, typed IPC commands, window lifecycle, Windows Credential Manager, libmpv integration
├── ui/
│   ├── src/
│   │   ├── app/            # Workspace shell, routing, render-isolated WorkspacePages, hooks & dialogs
│   │   ├── assets/         # App icon and 5 built-in WebP wallpapers
│   │   ├── components/     # Reusable Apple-inspired glass UI primitives & virtualization hooks
│   │   ├── domain/         # Frontend domain types and formatters
│   │   ├── features/       # Isolated feature modules (files, collections, batch-rename, search, transfers, cloud-downloads, floating-bubble, clipboard, shares, archive, trash, viewer, player, history, settings, account, login, uploads)
│   │   ├── ipc/            # Generated TypeScript IPC bindings and typed adapters
│   │   └── locales/        # Localization strings (zh-CN)
│   └── tests/              # Vitest unit suites (605 tests) and Playwright E2E specs
├── specs/                  # Provider operation catalog (catalog.json) and capability gates
├── scripts/                # Release build (build-release.ps1) and libmpv vendoring scripts
├── tools/                  # Live API probe and release verification scripts
└── assets/readme/          # Demo screenshots used in README
```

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

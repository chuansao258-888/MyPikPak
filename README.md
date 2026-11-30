# MyPikPak

[简体中文](README.zh-CN.md)

MyPikPak is an unofficial Windows desktop client for [PikPak](https://mypikpak.com). It is a Rust rewrite: a Rust core with a Tauri 2 desktop shell and a React web interface. It is not affiliated with or endorsed by PikPak.

## Features

- **Files**: browse folders, Recent and Starred. The client opens folders from a local index first, then reconciles with the server. Grid and list views remember their mode per folder. You can create folders and rename, star, move and copy entries, and select with Shift or Ctrl.
- **Search**: fast local search over an index of your drive, with category filters.
- **Trash**: list, restore, permanently delete and empty the trash.
- **Transfers**: download and upload with a queue, pause, resume and retry.
- **Cloud downloads**: add magnet or URL tasks, track their progress and manage them.
- **Sharing**: create, update and revoke share links, and open and save shared links.
- **Archives**: preview archive contents and extract them in the cloud.
- **Media**: built-in video and audio player (libmpv) with resume, quality switching, subtitles and a film strip. The client also includes an image viewer and a text reader.
- **Account**: storage quota in the sidebar, an account and security summary, and settings.

The PikPak operations above are tracked in [`specs/providers/pikpak/catalog.json`](specs/providers/pikpak/catalog.json). Each one is enabled only after it has been verified against the live service.

## Screenshots

| Files (grid) | Files (list) |
|---|---|
| ![Files grid](assets/readme/files-grid.jpg) | ![Files list](assets/readme/files-list.jpg) |
| **Context menu and selection bar** | **Recent** |
| ![Context menu](assets/readme/context-menu.jpg) | ![Recent](assets/readme/recent.jpg) |
| **Search** | **Transfers** |
| ![Search](assets/readme/search.jpg) | ![Transfers](assets/readme/transfers.jpg) |
| **Trash** | **My shares** |
| ![Trash](assets/readme/trash.jpg) | ![Shares](assets/readme/shares.jpg) |
| **Cloud download** | **Details** |
| ![Cloud download](assets/readme/cloud-create.jpg) | ![Details](assets/readme/details.jpg) |

The screenshots show synthetic demo data from the UI preview, not a real account.

## Architecture

```mermaid
flowchart LR
  subgraph UI["ui/ — React (WebView2)"]
    Pages["Pages: files, search, trash, transfers, shares, cloud, player"]
  end
  subgraph Host["crates/desktop — Tauri 2 host"]
    IPC["Typed IPC commands + events (tauri-specta)"]
    Win["Windows, viewer reveal, single instance"]
    Mpv["libmpv player (hardware decoding)"]
  end
  subgraph Core["crates/core — services (no I/O)"]
    Svc["drive · search · trash · transfer · playback · share · cloud · account"]
    Ports["Ports (traits)"]
  end
  Provider["crates/provider-pikpak — PikPak HTTP API"]
  Store["crates/storage-sqlite — local index, FTS5, caches"]
  OS["OS: credential store, file system"]
  Pages <--> IPC
  IPC --> Svc
  Win --- Mpv
  Svc --> Ports
  Ports --> Provider
  Ports --> Store
  Ports --> OS
```

- **Local first.**
  - The drive is mirrored into SQLite. Folders, Recent, Starred and search answer from it instantly, then reconcile with the server in the background.
  - The client's own changes are written through to the index, so they never wait for a sync.
- **Core has no I/O.** Every network, database and OS access goes through a port. That keeps the business rules testable with the offline `provider-fake`. Release builds compile the fake out, and a test enforces this.
- **Typed IPC.** The Rust command DTOs generate the TypeScript bindings. Each window gets only the commands its capability file allows.
- **Every PikPak operation is gated.** An operation runs only after it has been verified against the live service ([`catalog.json`](specs/providers/pikpak/catalog.json)).

## Numbers

| Measure | Result | How measured |
|---|---|---|
| Search, 1–2 character query | ≈ 175 ms | Live, about 1.05 M indexed entries |
| Search, ≥ 3 characters | FTS5 trigram index with keyset paging | Code |
| Index build | ≈ 1.8 s per 500 entries (server-bound); about 200 k entries in 12 min; resumes after a restart | Live, 28 TB account |
| Cached folder open | Answered locally in about 14 ms, then reconciled | Live |
| Video: click to first frame | 0.8–1.5 s typical; the window appears together with the picture | Live, 13 opens |
| Installer size | 37 MB NSIS installer (includes libmpv) | Release build |
| Automated tests | 1 414 Rust · 486 UI unit · 237 end-to-end | `cargo test`, Vitest, Playwright |
| Visual regression | 91 screens compared pixel by pixel | Headless screenshot gate |

## Compared with the official client

The comparison is with the official Windows client 2.16.1 (Electron). Each official behaviour was read from its installed package (static analysis) or measured live.

| Area | Official 2.16.1 | MyPikPak |
|---|---|---|
| Runtime | Electron: bundles Chromium and Node.js, 427 MB installed | Rust plus the system WebView2, about 130 MB installed (98 MB of it is the libmpv player library) |
| Search | Scans the local IndexedDB | SQLite FTS5 trigram index plus a covering name index, ≈ 175 ms on about 1 M entries |
| Building the local index | A full sync restarts from the beginning | Commits each page and resumes after a restart; a bad record is skipped instead of failing its page |
| Your own changes | Picked up by the next sync | Written straight into the local index |
| Thumbnails | Browser HTTP cache with signed URLs that change on every listing, so they are downloaded again | Persistent disk cache keyed by file id and modification time |
| Opening a video | — | The window appears together with the first frame. Slow starts show a spinner on the clicked file, and every open is bounded by a 15 s timeout |
| Crash reporting and telemetry | Bundles Sentry crash reporting | No telemetry or crash reporting |
| Source | Closed | Open source (GPL-2.0-or-later) |

Where the official client is still ahead:
- **Downloads.** The official client uses Xunlei's P2SP/DCDN download SDK, which can be faster when the origin server throttles. MyPikPak uses segmented HTTP range downloads with resume.
- **Updates.** MyPikPak has no automatic update yet.

## Requirements

- Windows 10 or 11 (x64) with the Microsoft Edge WebView2 runtime (included with Windows 11).
- Building from source also needs:
  - stable Rust with edition 2024 support;
  - Node.js 24;
  - the Tauri CLI (`cargo install tauri-cli --version "^2"`).

## Development

```powershell
npm --prefix ui ci
$env:TAURI_APP_PATH = (Resolve-Path crates/desktop).Path
$env:TAURI_FRONTEND_PATH = (Resolve-Path ui).Path
cargo tauri dev
```

Debug builds run as **MyPikPak Dev** (`com.mypikpak.dev`) with their own data folder. By default they use the offline fake provider. Set `MYPIKPAK_REAL_PORTS=1` before `cargo tauri dev` to connect to the real service. Release builds never include the fake provider.

To develop the UI on its own in a browser, run `npm --prefix ui run dev:preview`. This serves the UI with synthetic data.

### Checks

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix ui run typecheck
npm --prefix ui run test
npm --prefix ui run test:e2e
```

## Release build

1. Vendor the pinned `libmpv-2.dll`. The script checks the archive and DLL hashes against the pins in `scripts/vendor-libmpv.ps1` and `crates/desktop/src/platform/mpv/lib.rs`:

   ```powershell
   pwsh -File scripts/vendor-libmpv.ps1 -Archive <path-to-mpv-dev-lgpl-7z>
   ```

2. Build the installer:

   ```powershell
   pwsh -File scripts/build-release.ps1
   ```

   The NSIS installer is written to `target/release/bundle/nsis/`. It installs per user and does not need administrator rights.

The released app is named **MyPikPak** (`com.mypikpak.client.v2`). It keeps its data and login in `%APPDATA%\com.mypikpak.client.v2`, separate from development builds. Sign in once after installing.

## Repository layout

| Path | Contents |
|---|---|
| `crates/domain` | Shared domain types |
| `crates/core` | Services, ports and business rules |
| `crates/storage-sqlite` | Local database and index |
| `crates/provider-pikpak` | PikPak API provider |
| `crates/provider-fake` | Offline provider for tests and debug builds |
| `crates/desktop` | Tauri host, IPC commands, windows, libmpv integration |
| `ui/` | React UI, unit and Playwright tests |
| `specs/` | Provider and IPC contracts, replay fixtures |

## History and license

The previous Electron client is preserved at Git commit `63aa6fc`. The Rust client starts with its own empty data store, so you need to sign in again.

[DESIGN.md](DESIGN.md) is the visual style reference. See the [engineering standards](ENGINEERING_STANDARDS.md) and the [GPL-2.0-or-later license](LICENSE). Third-party notices ship with the installer (`THIRD_PARTY_NOTICES.md`).

<div align="center">

# MyPikPak

**A fast, local-first PikPak client for Windows, with a library you can organise yourself**

![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
![Rust](https://img.shields.io/badge/Rust-Tauri%202-B7410E)
![License](https://img.shields.io/badge/license-GPL--2.0--or--later-blue)

[简体中文](README.zh-CN.md) · [Library & Lists](#library-and-lists-your-own-catalogue-on-top-of-the-cloud) · [Performance](#performance) · [Download](#download-and-install) · [Changelog](CHANGELOG.md)

</div>

![A documentary collection shown as a poster wall](assets/readme/collections-wall.webp)

> MyPikPak is an independent, open-source client. It is not affiliated with or endorsed by PikPak.
>
> **Early development.** MyPikPak is still in early development and may have bugs.

## Library and Lists: your own catalogue on top of the cloud

Cloud folders follow how files were uploaded. The **Library** lets you browse by works, actors, series, studios, tags and custom lists — without duplicating a single video in the cloud.

- **Works discovered from your local index.** Pick one or more cloud folders as library roots; MyPikPak discovers every work inside from SQLite immediately (no network scan) and keeps metadata when folders move or rename.
- **Metadata scraping & Kodi NFO write-back.** Scrape official metadata, actor avatars and unwatermarked landscape covers, preview additive-only changes before writing, and save `movie.nfo` and `fanart.jpg` right back to each work's cloud folder (moving replaced files to Trash, never permanently deleting). Existing `movie.nfo` files import automatically. Uncensored works (1pondo, 10musume, Pacopacomama, Caribbeancom, Tokyo-Hot from their official sites; HEYZO and FC2 through JavDB) are recognised too, and scraping can also fetch a Chinese subtitle that matches the code exactly.
- **Browse by every dimension.** Switch between **Works**, **Actors**, **Series**, **Studios**, **Tags** and **Lists** (manual collections). Filter by multiple actors and tags (AND) with live counts, or jump from any metadata chip on a work page. Edit tags on one work, in batch, or globally (rename, merge, delete).
- **Folders become works.** A folder of videos shows up as one *work* with a two-column hero page: cover on the left, metadata and actions on the right, episodes with paired subtitles and resume positions right below.
- **Custom lists (collections) & pins.** Keep multi-level manual lists with drag-and-drop organisation, multi-folder import, and local pins at the top of folders and in the sidebar.

![A work page with episodes, resume position and stills](assets/readme/collections-work.webp)

## Performance

MyPikPak keeps a local copy of your drive's index in SQLite. Pages read that copy first, then refresh from PikPak in the background. You see your files at once, even with hundreds of thousands of them.

| What you do | How long it takes |
|---|---|
| Open a folder, Recent or Starred | about 14 ms from the local index, then a silent refresh |
| First rows of any page after start-up | within 300 ms on an index of 1 million entries, also while the index is being rebuilt |
| Search with 1–2 characters | about 175 ms over about 1 million files (SQLite FTS5 + trigram index) |
| Pause, resume or retry 1,344 downloads at once | under 100 ms, written as one database transaction |
| Click Download, Pause or Delete | the interface updates in the same frame; the slow work runs in the background |
| Install | about 40 MB installer, about 130 MB installed (98 MB of that is the `libmpv` player) |

How it stays fast:

- **Local first, network second.** Every page paints from local data or its last saved snapshot and revalidates quietly. A spinner only appears when nothing local exists yet.
- **Your clicks go first.** The index builder works in small batches and yields to whatever you are doing. Interrupted index builds resume where they stopped.
- **Large lists stay smooth.** Lists and grids are virtualised, folder covers load only when visible, and background transfers never re-render the page you are reading.
- **Thumbnails are kept.** They are cached on disk and in memory by file and modification time, so they are not downloaded again each time PikPak rotates its links.
- **No flashing pages.** Page code and the last page snapshots load during idle time after start-up, so the first visit to a page shows content straight away.

![Searching a large library](assets/readme/search.webp)

## Everything else you need

- **Files:** grid and list views, selection with mouse or keyboard, right-click menus, details with folder sizes, batch rename, duplicate finder.
- **Media:** a hardware-decoded `libmpv` player with multi-connection streaming, an image viewer, and play history with resume.
- **Transfers:** segmented downloads with resume, uploads by drag and drop, a floating progress bubble, cloud (offline) downloads, archive preview and extraction.
- **Sharing:** create and manage shares. Copy a PikPak share link, and MyPikPak offers it when you switch back; copy a magnet, ed2k, `thunder://` or FTP download link and it pops up at once, even while MyPikPak is minimized, with the name, size and cover previewed (optional); cloud download also accepts HTTP(S) links and `.torrent` files. Optionally handles `magnet:` links from the browser, in the same small popup.
- **Sign-in and network:** several sign-in methods, credentials in the Windows Credential Manager, and system, HTTP or SOCKS5 proxy.
- **Private:** no telemetry, no crash reporting. Besides PikPak, the client only contacts the metadata, subtitle and link-preview sites of features you use (link preview can be turned off). For bug reports, 设置 › 关于与更新 › 导出诊断包 puts redacted logs in a desktop folder.

<sub>Screenshots use a demo account with fictional titles. The photos are from [Unsplash](https://unsplash.com) (via Picsum) and are used under the Unsplash licence.</sub>

## Compared with the official client

Compared with the official Windows client 2.16.1. Each official behaviour was read from its installed package or measured live.

| | Official 2.16.1 | MyPikPak |
|---|---|---|
| Stack | Electron (bundled Chromium + Node.js) | Rust + system WebView2 |
| Installed size | about 427 MB | about 130 MB |
| Your own organisation | Cloud folders only | Library (metadata, scraping, tags, actors/series/studios), lists and pins |
| Search | Scans a local IndexedDB | SQLite FTS5 + trigram full-text index |
| Local index after an interruption | Starts again from scratch | Resumes where it stopped |
| Thumbnails | Downloaded again when links rotate | Cached on disk and in memory |
| Telemetry | Bundles Sentry crash reporting | None |
| Source | Closed | Open (GPL-2.0-or-later) |

**Where the official client is still ahead**
- **Downloads.** It uses Xunlei's P2SP/DCDN download SDK, which can be faster when the server throttles. MyPikPak uses segmented HTTP downloads with resume.
- **Updates.** MyPikPak does not update itself yet.

## Download and install

1. Install the [official PikPak Windows client](https://mypikpak.com) first. Installing is enough; you don't need to sign in to it.
2. Download `MyPikPak_x.y.z_x64-setup.exe` from [Releases](https://github.com/chuansao258-888/MyPikPak/releases).
3. Run it. It installs for your user only, without administrator rights.
4. Open MyPikPak and sign in with your PikPak account.

**Requirements:** Windows 10 or 11 (64-bit), the Microsoft Edge WebView2 runtime, and the official PikPak Windows client. Windows 11 includes WebView2; on Windows 10, install it from Microsoft if it is missing.

## FAQ

**Is this the official client?**
No. MyPikPak is an independent open-source project. You sign in with your own PikPak account.

**Where is my data?**
The local database, caches, collections and settings are in `%APPDATA%\com.mypikpak.client.v2`. Your sign-in is in the Windows Credential Manager. After uninstalling, delete that folder to remove all local data.

**Are my collections stored in PikPak?**
No. Collections and pins exist only on this computer. Back up the data folder above if you want to keep them.

**Does it send usage data anywhere?**
No. The client only talks to PikPak's servers. There are no analytics and no crash reporting.

**Why do I need the official client installed?**
Connecting to PikPak needs a set of client parameters. MyPikPak does not ship them; at startup it reads them from the official client on your computer and saves them in its local data folder.

**Can I use it alongside the official client?**
Yes. They don't interfere with each other.

## Build from source

<details>
<summary>Developer notes (click to expand)</summary>

**Prerequisites:** stable Rust (edition 2024), Node.js 24, and the Tauri CLI (`cargo install tauri-cli --version "^2"`).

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

The automated tests: 1,400+ Rust tests, 1,085 UI unit tests and 453 end-to-end tests, plus about 100 screens compared pixel by pixel.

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
| `crates/storage-sqlite` | Local database, migrations and the search index |
| `crates/provider-pikpak` | PikPak API provider |
| `crates/provider-fake` | Offline provider for tests and debug builds |
| `crates/desktop` | Tauri host, IPC, windows, libmpv |
| `ui/` | React UI, unit tests and end-to-end tests |

See also: [visual style](DESIGN.md) · [engineering standards](ENGINEERING_STANDARDS.md)

</details>

## License

[GPL-2.0-or-later](LICENSE). Notices for third-party components ship with the installer (`THIRD_PARTY_NOTICES.md`).

PikPak is a trademark of its owner. This project is for personal learning and use.

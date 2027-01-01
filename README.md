<img src="assets/readme/hero-en.webp" width="100%" alt="A million files, found in 3 ms. MyPikPak, a third-party Windows client that turns your PikPak drive into a film library">

<div align="center">

<a href="https://github.com/chuansao258-888/MyPikPak/releases/latest"><img src="assets/readme/download-en.png" width="250" alt="Download for Windows"></a>

Windows 10 / 11, free and open source

[Changelog](CHANGELOG.md) | [简体中文](README.zh-CN.md)

<img src="assets/readme/demo.webp" width="100%" alt="Demo: open a folder, search, scrape the library, open a film">

</div>

<br>

## Ten searches in one film frame

<img src="assets/readme/speed-en.webp" width="100%" alt="Measured against one film frame of 42 ms: searching, opening a folder, opening the library, filtering">

Built with SQLite WAL, FTS5 full-text search, trigram tokenizer, covering indexes, delta sync, hot-swapped index generations, reader/writer separation, keyset pagination, two-level LRU cache, virtual lists, optimistic updates and D3D11 hardware decoding.

| Operation | Data | p50 | p95 |
|---|---|--:|--:|
| Open a folder | 1M files | 1.0 ms | 1.3 ms |
| Search, about 200 hits | 1M files | 1.2 ms | 2.6 ms |
| Search, about 500,000 hits | 1M files | 3.7 ms | 5.4 ms |
| Search, about 10,000 hits | 1M files | 24 ms | 26 ms |
| Search, 1–2 characters | 1M files | 1–43 ms | — |
| Open the library | 20k films | 0.7 ms | 2.6 ms |
| Filter by actor | 20k films | 14 ms | 16 ms |
| Find duplicates | 1M files | 1.7 s | — |

<sub>The picture shows typical times. Release build, 8-core laptop, 16 GB RAM, NVMe. Local query time, rendering excluded. Reproduce: `$env:MYPK_PERF_ROWS=1000000; node tools/ci/perf-lane.mjs`</sub>

<br>

## Press Enter and it is there

<img src="assets/readme/search.webp" width="100%" alt="Results for yhy">

Forgot the hyphen? `yhy024` finds `YHY-024`.

<br>

## File names in, titles and covers out

<img src="assets/readme/scrape.webp" width="100%" alt="A file name on the left, the finished film page on the right">

Details, covers, actors and Chinese subtitles are found for you. You see every film before anything is written to your drive.

<br>

## Browse films, not folders

<img src="assets/readme/library.webp" width="100%" alt="A wall of film covers">

Pick by actor, series, studio or tag, and carry on from where you stopped.

<br>

## Hundreds of files, tidied in one go

<img src="assets/readme/tidy.webp" width="100%" alt="Batch rename with rules on the left and results on the right">

Rename in bulk and see the result first. Videos and pictures of the same film move into one folder. Duplicates among 1 million files are found in about **1.7 s**.

<br>

## Compared with the official app

| | Official PikPak 2.16.1 | MyPikPak |
|---|---|---|
| Installed size | 446 MB | **160 MB** |
| Finding a film | Folders and file names | **Covers, actors, series, tags** |
| Details and covers | By hand | **Scraped for you** |
| Renaming | One at a time | **Hundreds at once** |
| Sorting by code | Moved by hand | **Automatic, with undo** |
| Duplicates | Look for them yourself | **Found for you** |
| Wallpaper | Fixed | **Your own picture** |
| Crash reporting | Bundles Sentry | **None** |
| Source | Closed | **Open** |

<br>

## Start in three steps

1. Install the [official PikPak client](https://mypikpak.com); no sign-in needed
2. Install [MyPikPak](https://github.com/chuansao258-888/MyPikPak/releases/latest) and sign in with your PikPak account
3. Choose **影库 › 导入影库文件夹** (Library › Import folder) and pick the folder with your films

Your films line up as a wall of covers. The interface is in Simplified Chinese.

<br>

<details>
<summary><b>What else it does</b></summary>

- Downloads magnet, ed2k, `thunder://`, FTP and HTTP(S) links and torrents; copy one and a small window shows what is inside
- Uploads hundreds of folders at once and continues after a restart
- Plays with hardware decoding and external subtitles, and reconnects where it dropped
- Translates films without subtitles while you watch, with AI on your own computer
- Previews and extracts archives online; converts folders to `.tar` and back
- Looks up uncensored works on their own sites: Tokyo-Hot, 1pondo, Caribbeancom, 10musume, Pacopacomama
- Writes NFO files that Kodi reads

</details>

<details>
<summary><b>Command line</b></summary>

`mypikpak` runs MyPikPak commands from a terminal, script or AI agent without opening a window. If the app is not running, it starts hidden and exits when idle.

Turn it on at **设置 → 基本 → 允许命令行控制** (off by default).

```powershell
mypikpak status
mypikpak ls /
mypikpak search movie
mypikpak upload ./film.mkv --to /Videos --wait
mypikpak download /Videos/film.mkv
```

Add `--json` for machine-readable JSON on stdout.
Run `mypikpak --help` for all commands and options.
`mypikpak help --json` lists commands, flags, limits and exit codes.

An agent works in this order:
1. Look (`status`, `find`, `ls`, `library works`).
2. `--dry-run` on every write.
3. Show the user what would change.
4. Write, with `--yes` when the command asks.

Passwords go in on stdin (`--password-stdin`, `--passcode-stdin`), never as a flag value.
`--from <file>` or `--from -` reads items, one per line.

</details>

<details>
<summary><b>FAQ</b></summary>

**Is this the official client?** No, it is an independent third-party open-source project.

**Why does it need the official client?** It reads the parameters for connecting to PikPak from there. You can use both side by side.

**Does it send my data anywhere?** There are no analytics and no crash reports. It contacts other sites only when you use scraping, subtitles or link preview.

**Can I lose files by accident?** Replaced and cleaned-up files go to the trash, where you can restore them.

**Where is my data?** The sign-in is in the Windows Credential Manager, lists and index in `%APPDATA%\com.mypikpak.client.v2`.

**How do I update?** Download the new installer and run it over the old version.

</details>

<details>
<summary><b>Build from source</b></summary>

Rust stable (edition 2024), Node.js 24, `cargo install tauri-cli --version "^2"`

```powershell
npm --prefix ui ci
npm --prefix ui run dev:preview          # demo in a browser, no account needed

$env:TAURI_APP_PATH = (Resolve-Path crates/desktop).Path
$env:TAURI_FRONTEND_PATH = (Resolve-Path ui).Path
cargo tauri dev                          # desktop app, offline demo; MYPIKPAK_REAL_PORTS=1 for the real service
```

```powershell
# the installer, written to target/release/bundle/nsis
gh release download deps-libmpv-20261224 -R chuansao258-888/MyPikPak -p "*.7z"
pwsh -File scripts/vendor-libmpv.ps1 -Archive (Get-Item mpv-dev-lgpl-*.7z).FullName
npm --prefix ui run build
pwsh -File scripts/build-release.ps1
```

</details>

<br>

<sub>Open source under [GPL-2.0-or-later](LICENSE). Third-party project, not affiliated with PikPak, for personal learning and use. PikPak is a trademark of its owner.<br>The films, people and studios shown are fictional; photos from [Unsplash](https://unsplash.com) (via Picsum).</sub>

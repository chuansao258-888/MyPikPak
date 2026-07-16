# MyPikPak

[English](README.md) | [简体中文](README.zh-CN.md)

An unofficial Windows desktop client for PikPak, built with Electron and
Node.js. It provides cloud file management, transfers, sharing, and native
image/video viewing in a desktop-focused interface.

> [!IMPORTANT]
> This project is not affiliated with or endorsed by PikPak. It uses
> unofficial service APIs that may change without notice.

## Download

[Download PikPak Desktop v0.1.0 for Windows x64](https://github.com/chuansao258-888/MyPikPak/releases/download/v0.1.0/PikPak.Setup.0.1.0.exe)

See the [v0.1.0 release notes](https://github.com/chuansao258-888/MyPikPak/releases/tag/v0.1.0)
or the full [changelog](CHANGELOG.md).

- Supported systems: Windows 10/11, x64.
- Installer type: per-user NSIS installer with a selectable install directory.
- SHA-256: `036615E59E6EE8C15276A3883A9B8E9269FB4728E2ABBF5AC3FDA3D82EF68654`.
- The installer is not code-signed. Windows SmartScreen may show an
  unknown-publisher warning; verify the checksum before running it.
- Updates are currently installed manually from GitHub Releases.

## Features

### Accounts and authentication

- Password login for phone, email, or username accounts.
- Google, Facebook, and Apple OAuth entry points, plus QR/device-code login.
- Persisted local sessions, bounded captcha handling, and account-safe session
  replacement.

### Cloud files and sharing

- Browse folders with pagination, collapsible breadcrumbs, sorting, and
  folder-first grouping.
- Search the complete account index and view recent, starred, trash, playback
  history, and owned-share collections.
- Create, rename, move, copy, star, restore, permanently delete, download, and
  share files or folders.
- Open shared links, save shared content, create shares, and remove owned shares.
- Pin folders in the browser; `My Pack` and `Pack From Shared` are prioritized
  when present.

### Cloud tasks and transfers

- Create cloud-download tasks from supported links, magnet URIs, and local
  Torrent files, including bounded multi-link batches.
- Upload multiple files in one selection or upload complete folder trees,
  including nested and empty directories.
- Pause, resume, retry, cancel, and clear eligible local transfer records.
- Use one themed transfer center for cloud downloads, local uploads, and
  completed transfer history.

### Image and video viewer

- Navigate media galleries with centered thumbnails, keyboard/mouse controls,
  and bounded image-resource reuse.
- Zoom, pan, rotate, and view images in fullscreen without re-fetching every
  adjacent item.
- Play videos through the bundled native libmpv integration with rendition,
  seek, volume, speed, fullscreen, and playback-end controls.
- Load local or cloud subtitles, select subtitle/audio tracks, adjust subtitle
  and audio timing, and control hardware acceleration.

### Desktop experience

- Shared dark, light, and system themes across first-party windows.
- Official-inspired navigation, starred markers, storage/VIP status, settings,
  and a frameless media experience.
- Main-process ownership for authentication, filesystem access, API calls,
  transfers, and player control, exposed through a constrained preload bridge.

## Verification Status

The `v0.1.0` source passed 421 automated Node/Electron tests, native-player
checks, renderer smoke probes, and packaged-runtime/SQLite verification before
release.

Google login was exercised with a live account during development. Facebook,
Apple, QR, and password/captcha flows have request, callback, cancellation, and
session-safety contract coverage plus recorded user acceptance, but are not
claimed as independently repeated live end-to-end checks for this release.

Automated coverage and local acceptance are not a security audit. Do not post
credentials, tokens, device identifiers, signed URLs, or provider responses in
issues, logs, or screenshots.

## Known Limitations

- PikPak can change unofficial endpoints, captcha rules, or provider behavior
  without maintaining compatibility with this client.
- The current release is Windows x64 only and is not code-signed.
- There is no automatic updater yet; install newer releases manually.
- Real-account behavior can vary by account region, subscription, server-side
  feature flags, and media availability.

## Repository Layout

```text
electron/                  Active Electron application
electron/main/             Window lifecycle, protocols, and IPC routing
electron/preload/          Constrained renderer bridge
electron/renderer/         HTML, CSS, and JavaScript user interfaces
electron/services/         API, auth, persistence, player, and transfers
electron/test/             Node/Electron regression suite
```

The historical Qt client is not the active product and is not required to run
or package the Electron application.

## Development

### Requirements

- Windows 10/11 x64.
- Node.js 22.12 or newer and npm.
- Python supported by `node-gyp`.
- Visual Studio 2022 Build Tools with **Desktop development with C++** and a
  Windows SDK.
- Windows `tar` and network access to npm, Electron headers, and the pinned
  libmpv release asset on the first build.

### Install and run

```powershell
cd electron
npm ci
npm run prepare:mpv
npm start
```

`prepare:mpv` verifies the upstream archive and extracted `libmpv-2.dll`
SHA-256 values before building the native addon. Generated third-party binaries
remain untracked.

`npm start` is the only supported source-client entry point. It probes the
`better-sqlite3` Electron ABI, rebuilds only when required, launches this
checkout through its bundled Electron runtime, and restores the Node ABI after
the client exits. Do not launch a packaged `PikPak.exe` for source validation.

### Test

```powershell
cd electron
npm test
npm run smoke -- --page=login --probe
npm run smoke -- --page=media-viewer --probe
```

Live-account verification tools are intentionally separate from the default
test suite. `npm test` ensures the Node ABI first, while smoke runs execute a
real in-memory SQLite query under Electron and restore Node afterward. Never
commit or paste real credential overrides.

### Package

```powershell
cd electron
npm run pack
npm run dist
```

Both commands prepare libmpv, rebuild native dependencies for Electron, verify
the packaged runtime, and restore the local Node ABI. For a release, also build
from a clean checkout so ignored local binaries cannot hide missing inputs.

The bundled libmpv component is hash-pinned. Its source, hashes, licenses, and
known provenance limitation are documented in
[`electron/third_party_notices/mpv/SOURCE.txt`](electron/third_party_notices/mpv/SOURCE.txt).

### Optional environment overrides

No environment variable is required for normal use. The following development
overrides must never contain real values in committed files or public reports.

| Variable | Purpose | Live-test only |
| --- | --- | --- |
| `PIKPAK_CLIENT_VERSION` | API client-version override | No |
| `PIKPAK_PACKAGE_NAME` | API package-name override | No |
| `PIKPAK_OAUTH_CLIENT_ID` | Desktop OAuth client-id override | No |
| `PIKPAK_OAUTH_REDIRECT_URI` | Provider callback override | No |
| `PIKPAK_SHIELD_CAPTCHA_TIMESTAMP` | Shield compatibility metadata override | No |
| `PIKPAK_ELECTRON_DATA_DIR` | Local Electron data-directory override | No |
| `PIKPAK_SMOKE_DIR` | Smoke-test working directory | No |
| `PIKPAK_SMOKE_LOG` | Smoke-test log destination | No |
| `PIKPAK_USERNAME` | Real account used by a live verifier | Yes |
| `PIKPAK_PASSWORD` | Real account password used by a live verifier | Yes |
| `PIKPAK_DEVICE_ID` | Optional fixed device ID for a live verifier | Yes |

## License

MyPikPak is distributed under the
[GNU General Public License v2.0 or later](LICENSE). Third-party components keep
their own notices and license terms under `electron/third_party_notices/` and
the packaged `licenses/` directory.

The software is provided without warranty. Use it only with accounts and data
you are authorized to access.

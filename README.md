# MyPikPak

An unofficial PikPak desktop client built with Electron and Node.js.

The app keeps API credentials, login tokens, and playback control in the
Electron main process, exposes a narrow preload bridge to renderer pages, and
uses Chromium for the desktop UI.

## Features

- Password login, Google/Facebook/Apple OAuth, and QR login.
- Persisted login session and device id.
- Cloud file browsing, folder navigation, search, trash, favorites, and file
  operations.
- Account quota and VIP status display.
- Share open/save/create/delete flows.
- Cloud download, upload, and transfer status UI.
- Dedicated image/video viewer windows with gallery navigation and thumbnails.
- Dedicated video viewer window and player bridge integration points.
- Local settings for download path, concurrency, playback quality, cache, and UI
  options.

## Repository Layout

```text
electron/                 Electron app, renderer pages, services, tests
electron/main/            BrowserWindow and IPC wiring
electron/preload/         Narrow renderer bridge
electron/renderer/        HTML/CSS/JS renderer surfaces
electron/services/        Auth, API, persistence, player, transfer services
electron/test/            Node test suite
```

## Development

Requirements:

- Windows 10/11
- Node.js 22.12 or newer and npm
- Python 3 supported by `node-gyp`
- Visual Studio 2022 Build Tools with the Desktop development with C++ workload
  and a Windows SDK
- Windows `tar` (included with supported Windows versions) for the pinned
  libmpv development archive
- Network access to npm, Electron headers, and the pinned GitHub release asset
  on the first build

Install dependencies:

```powershell
cd electron
npm ci
```

Prepare the pinned player dependency and native addon:

```powershell
cd electron
npm run prepare:mpv
```

The fetch step verifies both the upstream archive SHA-256 and the extracted
`libmpv-2.dll` SHA-256. Generated third-party binaries remain untracked.

Run tests:

```powershell
cd electron
npm test
```

Run the app:

```powershell
cd electron
npm start
```

Useful checks:

```powershell
cd electron
npm run rebuild:electron-deps
npm run smoke -- --page=login --probe
npm run smoke -- --page=media-viewer --probe
npm run rebuild:node-deps
npm test
```

Build/package:

```powershell
cd electron
npm run pack
npm run dist
```

`pack` and `dist` run `prepare:mpv` automatically. The bundled libmpv is a
hash-pinned third-party prebuilt component; see
`electron/third_party_notices/mpv/SOURCE.txt` for its source, hashes, licenses,
and the known provenance limitation.

## Disclaimer

This project is unofficial and is not affiliated with PikPak. Use it only with
accounts and data you are authorized to access.

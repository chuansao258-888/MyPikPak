# Changelog

All notable changes to MyPikPak (the Rust client) are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions match the [GitHub releases](https://github.com/chuansao258-888/MyPikPak/releases).

简体中文：[CHANGELOG.zh-CN.md](CHANGELOG.zh-CN.md)

## [Unreleased]

### Added

- More sign-in methods: email/phone + password, phone verification code, QR code scan, Facebook and Apple — alongside the existing Google sign-in. An unregistered phone number is reported as such; the client never creates an account.

### Changed

- Release builds use an independent Windows credential name, so dev and release logins no longer share credentials. After updating, the release app asks you to sign in once.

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
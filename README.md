# MyPikPak

[简体中文](README.zh-CN.md)

MyPikPak is an unofficial Windows client for PikPak. This branch prepares a Rust rewrite with a Tauri desktop shell and a web interface.

The project is in the API discovery and architecture design stage. The local design starts at `docs/plans/rust-rewrite.md`. Verified provider contracts, replay fixtures, and desktop IPC contracts are intended to live under the versioned `specs/` directory. A runnable Rust client and build commands will arrive with the first accepted implementation phase.

The previous Electron client is preserved at Git commit `63aa6fc`. The Rust version starts with its own empty data store and will ask the user to sign in again.

[DESIGN.md](DESIGN.md) is the sole visual style reference for the new client. Figma screens are applications of that reference.

See [Engineering standards](ENGINEERING_STANDARDS.md) and the [GPL-2.0-or-later license](LICENSE).

## Release build

1. Vendor the pinned `libmpv-2.dll` (verified against `REGISTERED_DLL_SHA256` in `crates/desktop/src/platform/mpv/lib.rs`):

   ```powershell
   pwsh -File scripts/vendor-libmpv.ps1 -Archive <path-to-mpv-dev-lgpl-7z>
   ```

2. Build the release bundle with the release Tauri configuration:

   ```powershell
   pwsh -File scripts/build-release.ps1
   ```

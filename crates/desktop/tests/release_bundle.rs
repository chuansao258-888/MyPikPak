#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! M8-R94 release bundle contract tests:
//! - `crates/desktop/tauri.release.conf.json` maps `libmpv-2.dll` to the
//!   resource root (`DLL_FILENAME`, i.e., exe dir on Windows) and maps
//!   `THIRD_PARTY_NOTICES.md`.
//! - `crates/desktop/tauri.conf.json` has no `libmpv` resource so dev builds
//!   and clean checkouts do not require the vendored DLL.
//! - `scripts/vendor-libmpv.ps1` and `scripts/build-release.ps1` parse
//!   `REGISTERED_DLL_SHA256` from `crates/desktop/src/platform/mpv/lib.rs`
//!   rather than duplicating the hash.

use std::{
    fs,
    path::{Path, PathBuf},
};

use mypikpak_desktop::platform::mpv::{DLL_FILENAME, REGISTERED_DLL_SHA256};
use serde_json::Value;

fn desktop_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn repo_root() -> PathBuf {
    desktop_dir()
        .parent()
        .and_then(|p| p.parent())
        .expect("crates/desktop has repo root ancestor")
        .to_path_buf()
}

fn read_text(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()))
}

#[test]
fn release_conf_maps_libmpv_dll_and_notices_at_resource_root() {
    let release_conf_path = desktop_dir().join("tauri.release.conf.json");
    let raw = read_text(&release_conf_path);
    let json: Value = serde_json::from_str(&raw).expect("tauri.release.conf.json is valid JSON");

    let resources = json
        .get("bundle")
        .and_then(|b| b.get("resources"))
        .and_then(Value::as_object)
        .expect("tauri.release.conf.json defines bundle.resources as a map");

    let dll_mapping = resources
        .iter()
        .find(|(src, _)| src.ends_with(DLL_FILENAME))
        .expect("bundle.resources includes libmpv-2.dll source entry");
    assert_eq!(
        dll_mapping.0, "../../third_party/mpv/libmpv-2.dll",
        "DLL source path must point to repo-root third_party/mpv/libmpv-2.dll"
    );
    assert_eq!(
        dll_mapping.1.as_str(),
        Some(DLL_FILENAME),
        "DLL target must be exactly DLL_FILENAME at the resource root"
    );

    let notices_target = resources
        .get("third-party/THIRD_PARTY_NOTICES.md")
        .and_then(Value::as_str)
        .expect("bundle.resources includes third-party/THIRD_PARTY_NOTICES.md");
    assert_eq!(
        notices_target, "THIRD_PARTY_NOTICES.md",
        "notices target must be THIRD_PARTY_NOTICES.md at the resource root"
    );

    let notices_file = desktop_dir().join("third-party/THIRD_PARTY_NOTICES.md");
    assert!(
        notices_file.is_file(),
        "tracked notices file must exist at {}",
        notices_file.display()
    );

    // LC-51: the licence texts ship next to the library and the notices. mpv is
    // LGPL 2.1, the FFmpeg linked into the DLL makes the whole file LGPL 3.
    let notices = read_text(&notices_file);
    assert!(notices.contains(REGISTERED_DLL_SHA256));
    for (file, title, version) in [
        (
            "LGPL-2.1.txt",
            "GNU LESSER GENERAL PUBLIC LICENSE",
            "Version 2.1",
        ),
        (
            "LGPL-3.0.txt",
            "GNU LESSER GENERAL PUBLIC LICENSE",
            "Version 3",
        ),
        ("GPL-3.0.txt", "GNU GENERAL PUBLIC LICENSE", "Version 3"),
    ] {
        let source = format!("third-party/{file}");
        assert_eq!(
            resources.get(&source).and_then(Value::as_str),
            Some(file),
            "{file} must ship next to the library"
        );
        let text = read_text(&desktop_dir().join(&source));
        assert!(text.contains(title) && text.contains(version), "{file}");
        assert!(notices.contains(file), "the notices must name {file}");
    }
}

#[test]
fn dev_conf_has_no_libmpv_resource() {
    let dev_conf_path = desktop_dir().join("tauri.conf.json");
    let raw = read_text(&dev_conf_path);
    let json: Value = serde_json::from_str(&raw).expect("tauri.conf.json is valid JSON");

    if let Some(resources) = json.get("bundle").and_then(|b| b.get("resources")) {
        let serialized = resources.to_string().to_ascii_lowercase();
        assert!(
            !serialized.contains("libmpv")
                && !serialized.contains(&DLL_FILENAME.to_ascii_lowercase()),
            "tauri.conf.json must not reference libmpv resources"
        );
    }
}

#[test]
fn scripts_parse_registered_dll_sha256_without_hardcoding() {
    for rel in ["scripts/vendor-libmpv.ps1", "scripts/build-release.ps1"] {
        let path = repo_root().join(rel);
        let text = read_text(&path);
        assert!(
            text.contains("REGISTERED_DLL_SHA256"),
            "{rel} must parse REGISTERED_DLL_SHA256 from crates/desktop/src/platform/mpv/lib.rs"
        );
        assert!(
            text.contains("crates/desktop/src/platform/mpv/lib.rs"),
            "{rel} must reference crates/desktop/src/platform/mpv/lib.rs"
        );
        assert!(
            !text
                .to_ascii_lowercase()
                .contains(&REGISTERED_DLL_SHA256.to_ascii_lowercase()),
            "{rel} must not hard-code REGISTERED_DLL_SHA256"
        );
    }
}

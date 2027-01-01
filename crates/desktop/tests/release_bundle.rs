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

#[test]
fn cli_rel_the_client_is_bundled_beside_the_app() {
    let release_conf = read_text(&desktop_dir().join("tauri.release.conf.json"));
    let release_json: Value =
        serde_json::from_str(&release_conf).expect("tauri.release.conf.json is valid JSON");
    let resources = release_json
        .get("bundle")
        .and_then(|b| b.get("resources"))
        .and_then(Value::as_object)
        .expect("tauri.release.conf.json defines bundle.resources as a map");

    assert_eq!(
        resources
            .get("../../target/release/mypikpak.exe")
            .and_then(Value::as_str),
        Some("mypikpak.exe"),
        "mypikpak.exe must ship at the resource root beside mypikpak-desktop.exe"
    );

    let dev_conf = read_text(&desktop_dir().join("tauri.conf.json"));
    let dev_json: Value = serde_json::from_str(&dev_conf).expect("tauri.conf.json is valid JSON");
    if let Some(dev_resources) = dev_json.get("bundle").and_then(|b| b.get("resources")) {
        assert!(
            !dev_resources.to_string().contains("mypikpak.exe"),
            "tauri.conf.json must not require mypikpak.exe"
        );
    }

    let build_script = read_text(&repo_root().join("scripts/build-release.ps1"));
    assert!(
        build_script.contains("mypikpak-cli"),
        "build-release.ps1 must build mypikpak-cli"
    );
    assert!(
        build_script.contains("target/release/mypikpak.exe"),
        "build-release.ps1 must verify target/release/mypikpak.exe exists"
    );
    assert!(
        build_script.contains("--version"),
        "build-release.ps1 must check the CLI binary version"
    );

    let fake_scan = read_text(&repo_root().join("tools/check-release-fake.ps1"));
    assert!(
        fake_scan.contains("target/release/mypikpak-desktop.exe"),
        "check-release-fake.ps1 must default to scanning mypikpak-desktop.exe"
    );
    assert!(
        fake_scan.contains("target/release/mypikpak.exe"),
        "check-release-fake.ps1 must default to scanning mypikpak.exe"
    );
}

#[test]
fn cli_rel_only_the_uninstaller_takes_the_path_away() {
    let hooks = read_text(&desktop_dir().join("installer/hooks.nsh"));

    let preinstall_start = hooks
        .find("!macro NSIS_HOOK_PREINSTALL")
        .expect("hooks.nsh must define NSIS_HOOK_PREINSTALL");
    let postinstall_start = hooks
        .find("!macro NSIS_HOOK_POSTINSTALL")
        .expect("hooks.nsh must keep NSIS_HOOK_POSTINSTALL");
    let preuninstall_start = hooks
        .find("!macro NSIS_HOOK_PREUNINSTALL")
        .expect("hooks.nsh must keep NSIS_HOOK_PREUNINSTALL");

    let preinstall = &hooks[preinstall_start..postinstall_start];
    assert!(
        !hooks.to_ascii_lowercase().contains("taskkill"),
        "hooks.nsh must never taskkill by image name"
    );
    assert!(
        preinstall.contains("nsExec::Exec") && preinstall.contains("mypikpak.exe"),
        "NSIS_HOOK_PREINSTALL must stop a running mypikpak.exe hidden"
    );
    assert!(
        !preinstall.contains("${MAINBINARYNAME}.exe"),
        "NSIS_HOOK_PREINSTALL must let Tauri ask before closing the desktop app"
    );

    let postinstall = &hooks[postinstall_start..preuninstall_start];
    assert!(
        postinstall.contains(r#"Software\Classes\magnet"#),
        "NSIS_HOOK_POSTINSTALL must keep magnet: registration"
    );

    let preuninstall = &hooks[preuninstall_start..];
    assert!(
        preuninstall.contains("--remove-cli-path"),
        "NSIS_HOOK_PREUNINSTALL must call --remove-cli-path"
    );
    assert!(
        preuninstall.contains("$UpdateMode"),
        "NSIS_HOOK_PREUNINSTALL must skip --remove-cli-path during an update"
    );
    assert!(
        preuninstall.contains("nsExec::Exec"),
        "NSIS_HOOK_PREUNINSTALL must run --remove-cli-path hidden and wait"
    );
    assert!(
        preuninstall.contains(r#"Software\Classes\magnet"#),
        "NSIS_HOOK_PREUNINSTALL must keep magnet: cleanup"
    );
}

#[test]
fn cli_rel_the_installer_ends_only_the_client_of_its_own_folder() {
    let hooks = read_text(&desktop_dir().join("installer/hooks.nsh"));
    assert!(
        !hooks.to_ascii_lowercase().contains("taskkill"),
        "hooks.nsh must not contain taskkill by image name"
    );

    let preinstall_start = hooks
        .find("!macro NSIS_HOOK_PREINSTALL")
        .expect("hooks.nsh must define NSIS_HOOK_PREINSTALL");
    let postinstall_start = hooks
        .find("!macro NSIS_HOOK_POSTINSTALL")
        .expect("hooks.nsh must define NSIS_HOOK_POSTINSTALL");
    let preinstall = &hooks[preinstall_start..postinstall_start];

    assert!(
        !preinstall.contains("${MAINBINARYNAME}.exe"),
        "NSIS_HOOK_PREINSTALL must not stop the desktop app before Tauri asks"
    );
    assert!(
        preinstall.contains("nsExec::Exec"),
        "NSIS_HOOK_PREINSTALL must run hidden through nsExec"
    );
    assert!(
        preinstall.contains("powershell.exe") && preinstall.contains("-WindowStyle Hidden"),
        "NSIS_HOOK_PREINSTALL must invoke hidden PowerShell"
    );
    assert!(
        preinstall.contains(r#"$INSTDIR\mypikpak.exe"#),
        "NSIS_HOOK_PREINSTALL must compare against $INSTDIR\\mypikpak.exe"
    );
    assert!(
        preinstall.contains("$$_.Path") && preinstall.contains("OrdinalIgnoreCase"),
        "NSIS_HOOK_PREINSTALL must compare the full process path case-insensitively"
    );
    assert!(
        preinstall.contains("Stop-Process") && preinstall.contains("-ErrorAction SilentlyContinue"),
        "NSIS_HOOK_PREINSTALL must continue cleanly when nothing is found"
    );

    let pushes = preinstall
        .lines()
        .filter(|l| l.trim_start().starts_with("Push "))
        .count();
    let execs = preinstall
        .lines()
        .filter(|l| l.trim_start().starts_with("nsExec::Exec"))
        .count();
    let pops = preinstall
        .lines()
        .filter(|l| l.trim_start().starts_with("Pop "))
        .count();
    assert_eq!(
        pushes + execs,
        pops,
        "NSIS_HOOK_PREINSTALL stack must stay balanced"
    );
}

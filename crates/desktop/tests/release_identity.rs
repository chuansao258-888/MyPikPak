#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! DSK-REL-1 release identity contract: `tauri.release.conf.json` must carry the
//! release product name, identifier, window titles, NSIS-only targets and
//! per-user install mode, while the dev identity stays untouched.
//! DSK-REL-2: release builds keep distinct Windows credential names.

use std::{fs, path::PathBuf};

use mypikpak_desktop::wiring::{DEV_APP_IDENTIFIER, RELEASE_APP_IDENTIFIER};
use serde_json::{Value, json};

fn desktop_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_conf(name: &str) -> Value {
    let path = desktop_dir().join(name);
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
    serde_json::from_str(&raw).unwrap_or_else(|err| panic!("{name} is invalid JSON: {err}"))
}

fn windows(conf: &Value) -> Vec<Value> {
    conf["app"]["windows"]
        .as_array()
        .unwrap_or_else(|| panic!("config defines app.windows as an array"))
        .clone()
}

/// Window object without its title, so geometry and identity can be compared.
fn without_title(window: &Value) -> Value {
    let mut copy = window.clone();
    copy.as_object_mut()
        .expect("window is an object")
        .remove("title");
    copy
}

#[test]
fn release_config_matches_release_identity() {
    let release = read_conf("tauri.release.conf.json");
    let base = read_conf("tauri.conf.json");

    assert_eq!(release["identifier"], json!(RELEASE_APP_IDENTIFIER));
    assert_eq!(release["productName"], json!("MyPikPak"));

    let release_windows = windows(&release);
    let base_windows = windows(&base);
    assert_eq!(
        release_windows.len(),
        base_windows.len(),
        "release config keeps every base window"
    );
    for (release_window, base_window) in release_windows.iter().zip(&base_windows) {
        assert_eq!(release_window["label"], base_window["label"]);
        assert_eq!(
            without_title(release_window),
            without_title(base_window),
            "window {} differs from the base config beyond its title",
            release_window["label"]
        );
        assert_eq!(release_window["title"], json!("MyPikPak"));
    }

    assert_eq!(release["bundle"]["targets"], json!(["nsis"]));
    assert_eq!(
        release["bundle"]["windows"]["nsis"]["installMode"],
        json!("currentUser")
    );
    // The installer shows our icon and the install notes (official client required).
    for (value, key) in [
        (
            &release["bundle"]["windows"]["nsis"]["installerIcon"],
            "nsis.installerIcon",
        ),
        // MAG-1f: the magnet: protocol hooks ship with the release installer.
        (
            &release["bundle"]["windows"]["nsis"]["installerHooks"],
            "nsis.installerHooks",
        ),
        (&release["bundle"]["licenseFile"], "bundle.licenseFile"),
    ] {
        let rel = value.as_str().unwrap_or_else(|| panic!("{key} is set"));
        assert!(desktop_dir().join(rel).is_file(), "{key} points at {rel}");
    }

    let resources = release["bundle"]["resources"]
        .as_object()
        .expect("release config keeps bundle.resources");
    assert!(
        resources
            .iter()
            .any(|(source, target)| source.ends_with("libmpv-2.dll") && target == "libmpv-2.dll"),
        "release resources still bundle libmpv-2.dll"
    );

    assert_eq!(base["identifier"], json!(DEV_APP_IDENTIFIER));
    assert_eq!(base["productName"], json!("MyPikPak Dev"));
    assert_eq!(base["app"]["windows"][0]["title"], json!("MyPikPak Dev"));
    assert_eq!(base["app"]["windows"][1]["title"], json!("MyPikPak Dev"));
}

#[test]
fn debug_build_identity_stays_dev_and_release_identity_is_distinct() {
    assert_eq!(DEV_APP_IDENTIFIER, "com.mypikpak.dev");
    assert_eq!(RELEASE_APP_IDENTIFIER, "com.mypikpak.client.v2");
    #[cfg(debug_assertions)]
    assert_eq!(
        mypikpak_desktop::wiring::APP_IDENTIFIER,
        DEV_APP_IDENTIFIER,
        "debug builds keep the dev data directory"
    );
}

#[test]
fn dsk_rel2_release_credential_names_are_distinct() {
    use mypikpak_desktop::platform::{credentials, login_item, secrets};

    assert_eq!(credentials::DEV_SLOT, "MyPikPak.Rust.v1");
    assert_eq!(credentials::RELEASE_SLOT, "MyPikPak.Rust.Release.v1");
    assert_ne!(credentials::DEV_SLOT, credentials::RELEASE_SLOT);
    #[cfg(debug_assertions)]
    assert_eq!(credentials::SLOT, credentials::DEV_SLOT);

    assert_eq!(secrets::DEV_TARGET_PREFIX, "MyPikPak.Rust.v1.secret.");
    assert_eq!(
        secrets::RELEASE_TARGET_PREFIX,
        "MyPikPak.Rust.Release.v1.secret."
    );
    assert_ne!(secrets::DEV_TARGET_PREFIX, secrets::RELEASE_TARGET_PREFIX);
    #[cfg(debug_assertions)]
    assert_eq!(secrets::TARGET_PREFIX, secrets::DEV_TARGET_PREFIX);

    assert_eq!(login_item::DEV_VALUE_NAME, "MyPikPak.Rust.v1");
    assert_eq!(login_item::RELEASE_VALUE_NAME, "MyPikPak.Rust.Release.v1");
    assert_ne!(login_item::DEV_VALUE_NAME, login_item::RELEASE_VALUE_NAME);
    #[cfg(debug_assertions)]
    assert_eq!(login_item::VALUE_NAME, login_item::DEV_VALUE_NAME);
}

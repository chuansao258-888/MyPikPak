#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! Versioning rule (AGENTS.md, user 2026-12-05): `[workspace.package] version` in
//! the root `Cargo.toml` is the single source; the Tauri config and the UI
//! package must carry the same version, and it must be SemVer without build
//! metadata (a GitHub release never reuses a version with only a `+sha` suffix).

use std::{fs, path::PathBuf};

use serde_json::Value;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn json_version(relative: &str) -> String {
    let path = repo_root().join(relative);
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
    let value: Value = serde_json::from_str(&raw)
        .unwrap_or_else(|err| panic!("{relative} is invalid JSON: {err}"));
    value["version"]
        .as_str()
        .unwrap_or_else(|| panic!("{relative} has no string \"version\""))
        .to_owned()
}

#[test]
fn version_is_single_sourced_across_cargo_tauri_and_ui() {
    let cargo = env!("CARGO_PKG_VERSION");
    assert_eq!(
        json_version("crates/desktop/tauri.conf.json"),
        cargo,
        "tauri.conf.json"
    );
    assert_eq!(json_version("ui/package.json"), cargo, "ui/package.json");
    let cli_manifest = fs::read_to_string(repo_root().join("crates/cli/Cargo.toml"))
        .expect("failed to read crates/cli/Cargo.toml");
    assert!(
        cli_manifest
            .lines()
            .any(|line| line.trim() == "version.workspace = true"),
        "crates/cli/Cargo.toml must inherit version.workspace = true"
    );
}

#[test]
fn version_is_semver_without_build_metadata() {
    let cargo = env!("CARGO_PKG_VERSION");
    assert!(
        !cargo.contains('+'),
        "release version must not carry +build metadata: {cargo}"
    );
    let core = cargo.split('-').next().unwrap();
    let parts: Vec<&str> = core.split('.').collect();
    assert_eq!(parts.len(), 3, "MAJOR.MINOR.PATCH expected: {cargo}");
    assert!(
        parts.iter().all(|p| p.parse::<u64>().is_ok()),
        "numeric parts expected: {cargo}"
    );
}

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! P08 / DESIGN-PREF-29 static evidence: the release build must contain no
//! fake provider code path. These tests scan `crates/desktop/src` (production
//! code, not tests) and assert every fake reference is compiled only under
//! `cfg(any(debug_assertions, feature = "dev-fake"))`. The binary-content
//! half of the evidence lives in `tools/check-release-fake.ps1`.

use std::{fs, path::PathBuf};

const GATE: &str = "feature = \"dev-fake\"";
const MARKERS: &[&str] = &[
    "mypikpak_provider_fake",
    "MYPIKPAK_FAKE",
    "development_state",
    "FakeAuth",
    "FakeScrapeSource",
    "FakePhotoSources",
    "DEMO-",
];

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &PathBuf) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The line itself is gated, or the cfg attribute that heads the statement
/// it belongs to: walk backwards over non-blank continuation lines until a
/// `#[cfg(...)]` attribute (gate must match) or a statement boundary.
fn is_gated(lines: &[&str], index: usize) -> bool {
    if lines[index].contains(GATE) {
        return true;
    }
    for offset in (0..index).rev().take(8) {
        let line = lines[offset].trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#[cfg(") {
            return line.contains(GATE);
        }
        if line.ends_with(';') || line.ends_with('{') || line.ends_with('}') {
            return false;
        }
    }
    false
}

fn walk_rust_files(dir: &PathBuf, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("src tree readable") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            walk_rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn release_source_has_no_unconditional_fake_reference() {
    let src = manifest_dir().join("src");
    let development = src.join("wiring").join("development.rs");
    let mut files = Vec::new();
    walk_rust_files(&src, &mut files);
    files.sort();
    let mut violations = Vec::new();
    for file in files {
        // The whole development module is gated at its `mod` declaration
        // (checked by debug_build_keeps_the_fake_path); scanning its bodies
        // would only restate that gate.
        if file == development {
            continue;
        }
        let text = read(&file);
        let lines: Vec<&str> = text.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            // Comments never reach the binary; only compiled references matter.
            if line.trim_start().starts_with("//") {
                continue;
            }
            if MARKERS.iter().any(|marker| line.contains(marker)) && !is_gated(&lines, index) {
                violations.push(format!("{}:{}", file.display(), index + 1));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "unconditional fake references at: {}",
        violations.join("; ")
    );
}

#[test]
fn debug_build_keeps_the_fake_path() {
    // Integration tests always compile with the dev profile, so
    // debug_assertions is on and the fake path must be compiled in.
    if cfg!(not(debug_assertions)) {
        panic!("integration tests must run in the dev profile for this evidence");
    }
    let mod_text = read(&manifest_dir().join("src").join("wiring").join("mod.rs"));
    let lines: Vec<&str> = mod_text.lines().collect();
    let declared = lines
        .iter()
        .position(|line| line.trim() == "mod development;")
        .expect("wiring/mod.rs declares `mod development;`");
    assert!(
        is_gated(&lines, declared) && !lines[declared.saturating_sub(1)].contains("not("),
        "`mod development;` must be gated by cfg(any(debug_assertions, feature = \"dev-fake\"))"
    );
    // The dependency must stay unconditional so `cargo run`/`cargo test`
    // compile the fake path in debug without any command-line feature.
    let cargo_toml = read(&manifest_dir().join("Cargo.toml"));
    assert!(
        cargo_toml.contains("mypikpak-provider-fake.workspace = true")
            && !cargo_toml.contains("mypikpak-provider-fake.workspace = {")
            && !cargo_toml.contains("optional = true"),
        "mypikpak-provider-fake must stay a non-optional regular dependency"
    );
    assert!(
        cargo_toml.contains("dev-fake = []") && !cargo_toml.contains("default = [\"dev-fake\"]"),
        "dev-fake feature must exist and stay off by default"
    );
}

#[test]
fn release_profile_uses_production_setup() {
    let setup_text = read(&manifest_dir().join("src").join("wiring").join("setup.rs"));
    let lines: Vec<&str> = setup_text.lines().collect();
    assert!(
        !setup_text.contains("if cfg!(debug_assertions)"),
        "setup() must dispatch by compile-time cfg, not a runtime cfg! check"
    );
    let call = lines
        .iter()
        .position(|line| {
            line.contains("let state = production_state(instance, &data_dir")
                && line.contains(")?;")
        })
        .expect("setup() calls production_state for the packaged build");
    let preceding = lines[..call]
        .iter()
        .rev()
        .find(|line| !line.trim().is_empty())
        .expect("production_state call has a gate line");
    assert!(
        preceding.contains("cfg(not(any(debug_assertions,") && preceding.contains(GATE),
        "the production_state dispatch must sit under cfg(not(any(debug_assertions, \
         feature = \"dev-fake\")))"
    );
}

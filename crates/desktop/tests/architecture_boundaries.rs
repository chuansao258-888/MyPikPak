#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use syn::visit::Visit;

#[path = "support/mod.rs"]
mod support;

use support::{root, rust_files};

fn binding() -> PathBuf {
    root().join("ui/src/ipc/generated/bindings.ts")
}

#[test]
#[ignore = "explicit write to the repository binding"]
fn regenerate_specta_bindings() {
    mypikpak_desktop::ipc::export::export(&binding()).unwrap();
}

#[test]
fn tauri_specta_types_are_up_to_date() {
    let directory = std::env::temp_dir().join(format!("mypikpak-specta-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let path = directory.join("bindings.ts");
    let generated =
        mypikpak_desktop::ipc::export::export(&path).and_then(|()| Ok(fs::read(&path)?));
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("remove temporary Specta binding: {error}"),
    }
    fs::remove_dir(&directory).unwrap();
    let checked_out = fs::read_to_string(binding()).unwrap().replace("\r\n", "\n");
    assert_eq!(
        generated.unwrap(),
        checked_out.as_bytes(),
        "regenerate bindings"
    );
}

#[test]
fn cargo_workspace_members_and_dependency_edges() {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--no-deps", "--locked"])
        .current_dir(root())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let packages = metadata["packages"].as_array().unwrap();
    let names: BTreeSet<_> = packages
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        BTreeSet::from([
            "mypikpak-domain",
            "mypikpak-core",
            "mypikpak-provider-fake",
            "mypikpak-provider-pikpak",
            "mypikpak-storage-sqlite",
            "mypikpak-desktop",
            "mypikpak-scrape",
            "mypikpak-probe"
        ])
    );
    for package in packages {
        let name = package["name"].as_str().unwrap();
        if name == "mypikpak-desktop" {
            let tauri = package["dependencies"]
                .as_array()
                .unwrap()
                .iter()
                .find(|dep| {
                    dep["name"].as_str() == Some("tauri")
                        && dep.get("kind").and_then(|kind| kind.as_str()) != Some("dev")
                })
                .expect("mypikpak-desktop normal tauri dependency");
            let features: Vec<_> = tauri["features"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|feature| feature.as_str())
                .collect();
            assert!(
                !features.contains(&"test"),
                "mypikpak-desktop's normal tauri dependency must not enable the \"test\" feature"
            );
        }
        let allowed: &[&str] = match name {
            "mypikpak-scrape" => &[
                "mypikpak-core",
                "mypikpak-domain",
                "reqwest",
                "scraper",
                "image",
                "serde",
                "serde_json",
                "tokio",
                // SCRX R10: Caribbean pages are EUC-JP; decodes at the parse boundary.
                "encoding_rs",
            ],
            "mypikpak-domain" => &["serde", "specta", "serde_json"],
            "mypikpak-core" => &[
                "mypikpak-domain",
                "serde_json",
                "tokio",
                "encoding_rs",
                "bytes",
                "unicode-normalization",
            ],
            "mypikpak-provider-fake" => &["mypikpak-core", "mypikpak-domain", "tokio"],
            "mypikpak-provider-pikpak" => &[
                "mypikpak-core",
                "mypikpak-domain",
                "serde",
                "serde_json",
                "tokio",
                "reqwest",
                "bytes",
                "futures-util",
                "getrandom",
                "md5",
                "sha1",
            ],
            "mypikpak-storage-sqlite" => {
                &["mypikpak-domain", "mypikpak-core", "rusqlite", "tempfile"]
            }
            "mypikpak-desktop" => &[
                "mypikpak-scrape",
                "mypikpak-core",
                "mypikpak-domain",
                "serde",
                "specta",
                "specta-typescript",
                "tauri",
                "tauri-specta",
                "tauri-plugin-notification",
                "tauri-plugin-single-instance",
                "tauri-build",
                "serde_json",
                "syn",
                "mypikpak-provider-fake",
                "mypikpak-provider-pikpak",
                "mypikpak-storage-sqlite",
                "tokio",
                "windows-sys",
                "tempfile",
                "getrandom",
                "sha1",
                "qrcode",
            ],
            "mypikpak-probe" => &[
                // CA-2: the probe shares the provider's signing/identity/auth primitives
                // (code-layout.md §2.5); it must not carry a second copy.
                "mypikpak-provider-pikpak",
                "mypikpak-domain",
                "getrandom",
                "keyring",
                "reqwest",
                "rpassword",
                "serde",
                "serde_json",
                "tokio",
            ],
            _ => unreachable!(),
        };
        for dep in package["dependencies"].as_array().unwrap() {
            // Test-only dependencies (e.g. tokio in storage-sqlite tests) do not
            // create a runtime dependency edge.
            if dep.get("kind").and_then(|kind| kind.as_str()) == Some("dev") {
                continue;
            }
            let dep_name = dep["name"].as_str().unwrap();
            assert!(allowed.contains(&dep_name), "{name} -> {dep_name}");
            assert_eq!(
                dep["path"].is_string(),
                names.contains(dep_name),
                "{name} -> {dep_name}"
            );
        }
    }
}

#[derive(Default)]
struct Paths {
    paths: Vec<Vec<String>>,
}

impl Paths {
    fn use_tree(&mut self, prefix: Vec<String>, tree: &syn::UseTree) {
        match tree {
            syn::UseTree::Path(path) => {
                let mut path_prefix = prefix;
                path_prefix.push(path.ident.to_string());
                self.use_tree(path_prefix, &path.tree);
            }
            syn::UseTree::Group(group) => {
                for child in &group.items {
                    self.use_tree(prefix.clone(), child);
                }
            }
            syn::UseTree::Name(name) => {
                let mut path = prefix;
                path.push(name.ident.to_string());
                self.paths.push(path);
            }
            syn::UseTree::Rename(rename) => {
                let mut path = prefix;
                path.push(rename.ident.to_string());
                self.paths.push(path);
            }
            syn::UseTree::Glob(_) => self.paths.push(prefix),
        }
    }
}

impl<'ast> Visit<'ast> for Paths {
    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        self.use_tree(Vec::new(), &item.tree);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.paths.push(
            path.segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect(),
        );
        syn::visit::visit_path(self, path);
    }
}

fn violations(
    layer: &str,
    relative: &Path,
    source: &str,
    core_areas: &BTreeSet<String>,
) -> Vec<String> {
    let mut imports = Paths::default();
    imports.visit_file(&syn::parse_file(source).unwrap());
    let area = relative
        .components()
        .next()
        .unwrap()
        .as_os_str()
        .to_string_lossy();
    let own = area.trim_end_matches(".rs");
    imports
        .paths
        .into_iter()
        .filter(|path| {
            let has = |name: &str| path.iter().any(|part| part == name);
            // PERF-V1 ruling: tokio's clock follows paused test time, so only the
            // wall clock (std/SystemTime) counts as a core clock read.
            let tokio_time = path.first().is_some_and(|part| part == "tokio") && has("time");
            let io = || {
                ["fs", "net", "env", "process", "rusqlite"]
                    .into_iter()
                    .any(has)
                    || (!tokio_time && ["SystemTime", "Instant"].into_iter().any(has))
            };
            match layer {
                "desktop" if own != "wiring" => {
                    [
                        "mypikpak_provider_fake",
                        "mypikpak_provider_pikpak",
                        "mypikpak_storage_sqlite",
                    ]
                    .into_iter()
                    .any(has)
                        || (own != "platform" && has("platform"))
                }
                "storage-sqlite" => [
                    "tauri",
                    "windows",
                    "windows_sys",
                    "tokio",
                    "mypikpak_provider_fake",
                    "mypikpak_provider_pikpak",
                ]
                .into_iter()
                .any(has),
                "scrape" => [
                    "tauri",
                    "windows",
                    "windows_sys",
                    "rusqlite",
                    "mypikpak_provider_fake",
                    "mypikpak_provider_pikpak",
                    "mypikpak_storage_sqlite",
                ]
                .into_iter()
                .any(has),
                "provider-pikpak" => ["tauri", "rusqlite", "windows_sys"].into_iter().any(has),
                "core" => {
                    io() || (own == "ledger"
                        && path.first().is_some_and(|part| part == "crate")
                        && path
                            .iter()
                            .any(|part| core_areas.contains(part) && part != own))
                        || path.windows(2).any(|edge| {
                            core_areas.contains(&edge[0])
                                && edge[0] != own
                                // `ledger` is the shared submission ledger every
                                // capability may depend on (M5 Architecture Contract).
                                && edge[0] != "ledger"
                                // CA-1: `shared` is the non-capability utility area
                                // (cursor chain) importable by every core area.
                                && edge[0] != "shared"
                                && matches!(
                                    edge[1].as_str(),
                                    "state" | "ports" | "cursors" | "ledger"
                                )
                        })
                }
                "domain" | "provider-fake" => io(),
                _ => false,
            }
        })
        .map(|path| path.join("::"))
        .collect()
}

#[test]
fn checks_all_rust_source_boundaries_and_negative_cases() {
    let core_src = root().join("crates/core/src");
    let mut core_areas: BTreeSet<_> = fs::read_dir(core_src)
        .unwrap()
        .map(|entry| {
            entry
                .unwrap()
                .path()
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    for layer in [
        "domain",
        "core",
        "provider-fake",
        "scrape",
        "provider-pikpak",
        "storage-sqlite",
        "desktop",
    ] {
        let dir = root().join("crates").join(layer).join("src");
        for file in rust_files(&dir) {
            let found = violations(
                layer,
                file.strip_prefix(&dir).unwrap(),
                &fs::read_to_string(&file).unwrap(),
                &core_areas,
            );
            assert!(found.is_empty(), "{}: {found:?}", file.display());
        }
    }
    core_areas.extend([
        "drive".into(),
        "session".into(),
        "transfers".into(),
        "trash".into(),
    ]);
    for (layer, path, mutation) in [
        (
            "desktop",
            "commands/capability.rs",
            "use mypikpak_provider_fake::Auth;",
        ),
        (
            "desktop",
            "lib.rs",
            "pub use mypikpak_storage_sqlite::Store;",
        ),
        (
            "desktop",
            "ipc/access.rs",
            "fn f() { crate::platform::credentials::WindowsCredentialStore::new(); }",
        ),
        (
            "desktop",
            "commands/trash.rs",
            "use mypikpak_provider_fake::trash::FakeTrash;",
        ),
        (
            "desktop",
            "ipc/dto/mod.rs",
            "use mypikpak_provider_pikpak::Protocol;",
        ),
        (
            "core",
            "drive/mod.rs",
            "use crate::{session::{state::State, ports::CredentialStore}};",
        ),
        (
            "core",
            "drive/state.rs",
            "fn f() { crate::session::state::hidden(); }",
        ),
        (
            "core",
            "trash/mod.rs",
            "use crate::drive::state::DriveState;",
        ),
        (
            "core",
            "share/mod.rs",
            "use crate::drive::cursors::CursorChains;",
        ),
        (
            "core",
            "share/ports.rs",
            "use crate::trash::state::TrashState;",
        ),
        (
            "core",
            "share/state.rs",
            "use crate::transfers::ports::TransferPort;",
        ),
        (
            "core",
            "playback/descriptor_cache.rs",
            "use std::time::Instant;",
        ),
        (
            "provider-fake",
            "share.rs",
            "fn f() { std::env::var(\"MYPIKPAK_FAKE_SCENARIO\"); }",
        ),
        ("core", "transfers/mod.rs", "use rusqlite::Connection;"),
        (
            "storage-sqlite",
            "lib.rs",
            "use tokio::task::spawn_blocking;",
        ),
        ("storage-sqlite", "store.rs", "use tauri::Manager;"),
        ("storage-sqlite", "store.rs", "use windows::core::HRESULT;"),
        (
            "storage-sqlite",
            "migrations.rs",
            "use mypikpak_provider_fake::transfers::FakeTransfer;",
        ),
        (
            "desktop",
            "commands/transfers.rs",
            "use mypikpak_storage_sqlite::SqliteTransferStore;",
        ),
        (
            "core",
            "cloud/mod.rs",
            "use crate::transfers::ports::TransferPort;",
        ),
        (
            "core",
            "transfers/mod.rs",
            "use crate::cloud::state::Runtime;",
        ),
        (
            "core",
            "trash/cursors.rs",
            "use crate::drive::cursors::DriveCursorChains;",
        ),
        (
            "core",
            "trash/mod.rs",
            "use crate::transfers::ports::TransferPort;",
        ),
        (
            "core",
            "drive/mod.rs",
            "use crate::trash::ledger::TrashLedger;",
        ),
        // CA-1: the `shared` carve-out must not widen the whitelist: a chain
        // import from any other area name is still a violation.
        (
            "core",
            "shared/mod.rs",
            "use crate::drive::cursors::CursorChains;",
        ),
        (
            "core",
            "search/mod.rs",
            "use crate::trash::cursors::TrashCursorChains;",
        ),
        (
            "provider-fake",
            "drive.rs",
            "fn f() { std::env::var(\"MYPIKPAK_FAKE_SCENARIO\"); }",
        ),
        (
            "provider-fake",
            "trash.rs",
            "fn f() { std::env::var(\"MYPIKPAK_FAKE_SCENARIO\"); }",
        ),
        ("provider-pikpak", "lib.rs", "use tauri::Manager;"),
        ("provider-pikpak", "lib.rs", "use rusqlite::Connection;"),
        (
            "provider-pikpak",
            "lib.rs",
            "use windows_sys::Win32::Foundation::HINSTANCE;",
        ),
    ] {
        assert!(
            !violations(layer, Path::new(path), mutation, &core_areas).is_empty(),
            "{mutation}"
        );
    }
    // P2R-01: provider-pikpak may depend on the core shared facade (retry).
    assert!(
        violations(
            "provider-pikpak",
            Path::new("transport/sleeper.rs"),
            "use mypikpak_core::retry::{Sleeper, run_retry};",
            &core_areas,
        )
        .is_empty(),
        "provider-pikpak -> mypikpak_core::retry must stay allowed"
    );
    // CA-1: `shared` is the one cross-area whitelist for every core area. The
    // inner segment deliberately uses a guarded name (`cursors`) so removing
    // the carve-out flips these assertions into violations.
    for path in [
        "drive/mod.rs",
        "trash/mod.rs",
        "share/mod.rs",
        "search/mod.rs",
        "cloud/mod.rs",
        "transfers/mod.rs",
    ] {
        for mutation in [
            "use crate::shared::cursors::CursorChains;",
            "use crate::shared::cursor_chain::MAX_CHAINS;",
        ] {
            assert!(
                violations("core", Path::new(path), mutation, &core_areas).is_empty(),
                "{path}: {mutation}"
            );
        }
    }
}

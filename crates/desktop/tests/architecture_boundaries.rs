#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path, process::Command};
use syn::visit::Visit;

#[path = "support/mod.rs"]
mod support;

use support::{is_cfg_test, root, rust_files};

#[cfg(not(mypikpak_gates))]
fn binding() -> std::path::PathBuf {
    root().join("ui/src/ipc/generated/bindings.ts")
}

#[test]
fn only_library_writer_calls_raw_directory_listing() {
    #[derive(Default)]
    struct Calls {
        raw: usize,
        live: usize,
    }
    impl<'ast> Visit<'ast> for Calls {
        // Every mention counts but the definition itself: a provider may have
        // its own body of the port method, nobody else may call it.
        fn visit_signature(&mut self, node: &'ast syn::Signature) {
            for input in &node.inputs {
                self.visit_fn_arg(input);
            }
        }
        fn visit_ident(&mut self, node: &'ast syn::Ident) {
            if node == "list_directory_raw" {
                self.raw += 1;
            } else if node == "list_directory_live" {
                self.live += 1;
            }
        }
    }

    let crates = root().join("crates");
    let mut raw = Vec::new();
    let mut live = Vec::new();
    for krate in fs::read_dir(&crates).unwrap() {
        let src = krate.unwrap().path().join("src");
        if !src.is_dir() {
            continue;
        }
        for path in rust_files(&src) {
            let mut calls = Calls::default();
            calls.visit_file(&syn::parse_file(&fs::read_to_string(&path).unwrap()).unwrap());
            let path = support::relative(&path, &crates);
            raw.extend(std::iter::repeat_n(path.clone(), calls.raw));
            live.extend(std::iter::repeat_n(path, calls.live));
        }
    }
    raw.sort();
    live.sort();
    assert_eq!(raw, ["desktop/src/wiring/library.rs"]);
    assert_eq!(
        live,
        [
            "core/src/drive/browse.rs",
            "core/src/search/incremental/write_through.rs",
        ]
    );
}

/// LUP-B20: in the code of an upload one function sends creates, and it takes
/// the pass of the gate by value. A second sender would go around the pace.
#[test]
fn lup_b20_every_create_of_an_upload_takes_a_pass() {
    #[derive(Default)]
    struct Senders {
        function: String,
        takes_pass: bool,
        found: Vec<(String, bool)>,
    }
    impl Senders {
        fn enter(&mut self, signature: &syn::Signature, visit: impl FnOnce(&mut Self)) {
            let takes_pass = signature.inputs.iter().any(|input| {
                matches!(input, syn::FnArg::Typed(input)
                    if matches!(&*input.ty, syn::Type::Path(ty) if ty.path.is_ident("UploadPass")))
            });
            let outer = (
                std::mem::replace(&mut self.function, signature.ident.to_string()),
                std::mem::replace(&mut self.takes_pass, takes_pass),
            );
            visit(self);
            (self.function, self.takes_pass) = outer;
        }
    }
    impl<'ast> Visit<'ast> for Senders {
        fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
            if !node.attrs.iter().any(is_cfg_test) {
                syn::visit::visit_item_mod(self, node);
            }
        }
        fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
            self.enter(&node.sig, |this| syn::visit::visit_item_fn(this, node));
        }
        fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
            self.enter(&node.sig, |this| syn::visit::visit_impl_item_fn(this, node));
        }
        fn visit_ident(&mut self, node: &'ast syn::Ident) {
            if node == "send_write" || node == "send_write_detailed" {
                self.found.push((self.function.clone(), self.takes_pass));
            }
        }
    }

    let ops = root().join("crates/provider-pikpak/src/ops");
    let mut files = rust_files(&ops.join("upload"));
    files.push(ops.join("folder_path.rs"));
    let mut found = Vec::new();
    for path in files {
        let mut senders = Senders::default();
        senders.visit_file(&syn::parse_file(&fs::read_to_string(&path).unwrap()).unwrap());
        let path = support::relative(&path, &ops);
        found.extend(
            senders
                .found
                .into_iter()
                .map(|(function, takes_pass)| (path.clone(), function, takes_pass)),
        );
    }
    assert_eq!(
        found,
        [("upload/paced.rs".to_owned(), "create".to_owned(), true)]
    );
}

fn collect_javdb_literals(tokens: &str, out: &mut Vec<String>) {
    let mut chars = tokens.chars();
    while let Some(ch) = chars.next() {
        if ch != '"' {
            continue;
        }
        let mut value = String::new();
        while let Some(next) = chars.next() {
            match next {
                '\\' => {
                    if let Some(escaped) = chars.next() {
                        value.push(escaped);
                    }
                }
                '"' => break,
                other => value.push(other),
            }
        }
        if value.contains("https://javdb.com") {
            out.push(value);
        }
    }
}

fn javdb_host_literals(source: &str) -> Vec<String> {
    struct Literals(Vec<String>);
    impl<'ast> Visit<'ast> for Literals {
        fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
            if item.attrs.iter().any(is_cfg_test) {
                return;
            }
            syn::visit::visit_item_mod(self, item);
        }
        fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
            if item.attrs.iter().any(is_cfg_test) {
                return;
            }
            syn::visit::visit_item_fn(self, item);
        }
        fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
            if item.attrs.iter().any(is_cfg_test) {
                return;
            }
            syn::visit::visit_impl_item_fn(self, item);
        }
        fn visit_lit_str(&mut self, literal: &'ast syn::LitStr) {
            let value = literal.value();
            if value.contains("https://javdb.com") {
                self.0.push(value);
            }
            syn::visit::visit_lit_str(self, literal);
        }
        fn visit_expr_macro(&mut self, mac: &'ast syn::ExprMacro) {
            collect_javdb_literals(&mac.mac.tokens.to_string(), &mut self.0);
            syn::visit::visit_expr_macro(self, mac);
        }
        fn visit_stmt_macro(&mut self, mac: &'ast syn::StmtMacro) {
            collect_javdb_literals(&mac.mac.tokens.to_string(), &mut self.0);
            syn::visit::visit_stmt_macro(self, mac);
        }
    }
    let ast = syn::parse_file(source).unwrap();
    if support::has_inner_cfg_test(&ast) {
        return Vec::new();
    }
    let mut literals = Literals(Vec::new());
    literals.visit_file(&ast);
    literals.0
}

#[test]
fn javdb_site_addresses_are_built_only_in_the_javdb_module() {
    let src = root().join("crates/scrape/src");
    let mut sites = Vec::new();
    for path in rust_files(&src) {
        let relative = support::relative(&path, &root());
        let source = fs::read_to_string(&path).unwrap();
        for literal in javdb_host_literals(&source) {
            sites.push((relative.clone(), literal));
        }
    }
    sites.sort();
    assert!(
        !sites.is_empty()
            && sites
                .iter()
                .all(|(path, _)| path == "crates/scrape/src/javdb/mod.rs"),
        "https://javdb.com may only be formatted in crates/scrape/src/javdb/mod.rs: {sites:?}"
    );
    assert!(
        sites
            .iter()
            .any(|(_, literal)| literal.contains("https://javdb.com{path}")),
        "the guarded page GET must remain in the javdb module: {sites:?}"
    );
    // A planted violation in any other module is refused.
    assert!(
        !javdb_host_literals(r#"fn f() { let _ = format!("https://javdb.com/v/{id}"); }"#)
            .is_empty()
    );
}

#[cfg(not(mypikpak_gates))]
#[test]
#[ignore = "tool: writes the repository bindings"]
fn regenerate_specta_bindings() {
    mypikpak_desktop::ipc::export::export(&binding()).unwrap();
}

#[cfg(not(mypikpak_gates))]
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
            "mypikpak-cli",
            "mypikpak-scrape",
            "mypikpak-probe",
            "mypikpak-gates"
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
                "sha1",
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
                "zip",
            ],
            // CLI-R1: the client opens no database, no network, no credentials.
            "mypikpak-cli" => &[
                "mypikpak-domain",
                "mypikpak-core",
                "serde_json",
                "windows-sys",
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
            // Source gates read files; syn, serde_json and tempfile are dev-dependencies only.
            "mypikpak-gates" => &[],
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

fn gates_workspace_dependencies<'a>(
    dependencies: &'a Value,
    workspace: &BTreeSet<&str>,
) -> Vec<&'a str> {
    dependencies
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|dep| {
            let name = dep["name"].as_str().unwrap();
            workspace.contains(name).then_some(name)
        })
        .collect()
}

#[test]
fn the_gates_crate_depends_on_no_crate_of_the_workspace() {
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
    let workspace: BTreeSet<_> = packages
        .iter()
        .map(|package| package["name"].as_str().unwrap())
        .collect();
    let gates = packages
        .iter()
        .find(|package| package["name"].as_str() == Some("mypikpak-gates"))
        .expect("mypikpak-gates");
    let found = gates_workspace_dependencies(&gates["dependencies"], &workspace);
    assert!(
        found.is_empty(),
        "mypikpak-gates must depend on no crate of the workspace: {found:?}"
    );
    let planted: Value =
        serde_json::from_str(r#"[{"name":"mypikpak-core","path":"../core","kind":null}]"#).unwrap();
    assert_eq!(
        gates_workspace_dependencies(&planted, &workspace),
        ["mypikpak-core"],
        "a planted workspace dependency of mypikpak-gates is refused"
    );
    let core_areas = BTreeSet::new();
    assert!(
        !violations(
            "gates",
            Path::new("lib.rs"),
            "use mypikpak_desktop::ipc::export;",
            &core_areas,
        )
        .is_empty(),
        "a planted import of a workspace crate is refused"
    );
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
                "cli" => has("net"),
                "gates" => [
                    "mypikpak_domain",
                    "mypikpak_core",
                    "mypikpak_provider_fake",
                    "mypikpak_provider_pikpak",
                    "mypikpak_storage_sqlite",
                    "mypikpak_desktop",
                    "mypikpak_cli",
                    "mypikpak_scrape",
                    "mypikpak_probe",
                ]
                .into_iter()
                .any(has),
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
        "cli",
        "gates",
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
        ("cli", "connect/pipe.rs", "use std::net::TcpStream;"),
        ("gates", "lib.rs", "use mypikpak_core::tasks::TaskRegistry;"),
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

/// CLI-R18: every command in `specs/ipc/commands/*.md` maps to a CLI command
/// or a reason it stays out of the CLI.
const CLI_R18_COMMANDS: &[(&str, &str)] = &[
    ("account_get_security_summary", "CLI: quota"),
    ("archive_list_entries", "CLI: archive list"),
    (
        "archive_issue_operation_id",
        "no CLI: host ledger step used inside archive unpack",
    ),
    ("archive_start_extract", "CLI: archive unpack"),
    ("archive_get_status", "CLI: archive status"),
    ("cloud_pick_torrent", "no CLI: OS file picker"),
    (
        "cloud_read_clipboard_magnet",
        "no CLI: clipboard popup helper",
    ),
    (
        "cloud_read_clipboard_share",
        "no CLI: clipboard popup helper",
    ),
    (
        "cloud_detect_clipboard_magnet",
        "no CLI: clipboard popup helper",
    ),
    (
        "cloud_precheck_links",
        "no CLI: page preview step used inside add",
    ),
    ("cloud_create_tasks", "CLI: add"),
    ("cloud_create_tar_pack", "no CLI: page-only archive packing"),
    (
        "cloud_unpack_tar",
        "no CLI: legacy tar helper superseded by archive unpack",
    ),
    (
        "cloud_get_tar_status",
        "no CLI: legacy tar status superseded by archive status",
    ),
    (
        "cloud_reconcile_submission",
        "no CLI: page-only ledger reconciliation",
    ),
    ("cloud_list_tasks", "CLI: tasks list"),
    ("cloud_subscribe", "no CLI: page-only event stream"),
    (
        "cloud_set_polling",
        "no CLI: page-only background polling toggle",
    ),
    ("cloud_remove_task", "no CLI: never for an agent"),
    ("cloud_link_preview", "no CLI: page-only link preview popup"),
    ("clip_popup_payload", "no CLI: popup window"),
    ("clip_popup_open_main", "no CLI: window control"),
    ("clip_popup_open_folder", "no CLI: window control"),
    ("clip_share_open", "no CLI: popup window"),
    ("clip_share_save", "CLI: shares save"),
    ("clip_share_view", "CLI: shares view"),
    ("drive_list", "CLI: ls"),
    ("drive_get", "CLI: info"),
    (
        "drive_list_facet",
        "no CLI: page facet view covered by find/search",
    ),
    ("drive_create_folder", "CLI: mkdir"),
    ("drive_rename", "CLI: rename"),
    ("drive_set_starred", "CLI: star/unstar"),
    ("drive_list_folders", "no CLI: page folder picker helper"),
    ("drive_move", "CLI: mv"),
    ("drive_copy", "CLI: cp"),
    (
        "drive_reconcile_mutation",
        "no CLI: page-only ledger reconciliation",
    ),
    ("duplicates_find", "CLI: duplicates"),
    ("duplicates_cancel", "no CLI: page-only scan cancellation"),
    ("duplicates_verify", "CLI: duplicates --verify"),
    ("duplicates_keep_rules_get", "no CLI: settings"),
    ("duplicates_keep_rules_set", "no CLI: settings"),
    ("library_roots_list", "CLI: library roots"),
    ("library_roots_import", "CLI: library add"),
    (
        "library_roots_merge_count",
        "no CLI: page-only import dialog helper",
    ),
    ("library_root_remove", "CLI: library remove"),
    (
        "library_roots_contains",
        "no CLI: page-only folder badge check",
    ),
    ("library_works_page", "CLI: library works"),
    ("library_facets", "CLI: library names"),
    ("library_entities_page", "CLI: library names"),
    ("library_work_detail", "CLI: library info"),
    ("library_work_details", "no CLI: page batch detail helper"),
    ("library_tags_edit", "CLI: library tag"),
    ("library_tag_rename", "CLI: library tag-rename"),
    ("library_tag_delete", "no CLI: never for an agent"),
    ("library_sync_now", "CLI: library sync"),
    ("library_set_manual_code", "CLI: library code"),
    ("library_scrape_preview", "CLI: library scrape"),
    (
        "library_scrape_retry",
        "no CLI: page-only scrape panel retry",
    ),
    ("library_scrape_status", "CLI: library scrape-results"),
    ("library_scrape_results", "CLI: library scrape-results"),
    ("library_scrape_choose", "CLI: library scrape-choose"),
    ("library_candidate_pictures", "no CLI: thumbnails"),
    ("library_work_length", "no CLI: page-only playback probe"),
    ("library_site_open", "no CLI: window control"),
    ("library_site_forget", "no CLI: settings"),
    ("library_site_state", "no CLI: window control"),
    (
        "library_scrape_cancel",
        "no CLI: page-only scrape panel cancel",
    ),
    ("library_actor_photos_start", "no CLI: thumbnails"),
    ("library_actor_photos_cancel", "no CLI: thumbnails"),
    ("library_actor_photo_urls", "no CLI: thumbnails"),
    ("library_scrape_commit", "CLI: library scrape-apply"),
    (
        "library_subtitle_enqueue",
        "no CLI: page-only embedded subtitle fetch",
    ),
    (
        "library_subtitle_status",
        "no CLI: page-only embedded subtitle status",
    ),
    ("library_write_ops_list", "no CLI: diagnostics"),
    ("library_write_retry", "no CLI: diagnostics"),
    ("library_write_discard", "no CLI: diagnostics"),
    ("library_organize_plan", "CLI: library organize"),
    ("library_organize_plan_page", "CLI: library organize"),
    ("library_organize_start", "CLI: library organize-run"),
    ("library_organize_status", "CLI: library organize-status"),
    ("library_organize_stop", "CLI: library organize-stop"),
    ("library_organize_resume", "CLI: library organize-resume"),
    ("library_organize_undo", "CLI: library organize-undo"),
    ("play_history_list", "CLI: history"),
    (
        "play_history_issue_clear_token",
        "no CLI: never for an agent",
    ),
    ("play_history_clear", "no CLI: never for an agent"),
    ("play_history_delete", "no CLI: never for an agent"),
    ("playback_open", "no CLI: playing"),
    ("playback_bootstrap", "no CLI: playing"),
    ("playback_control", "no CLI: playing"),
    ("playback_read_image", "no CLI: thumbnails"),
    ("playback_read_thumbnail", "no CLI: thumbnails"),
    ("playback_release_media", "no CLI: playing"),
    ("playback_fit_window", "no CLI: window control"),
    ("playback_request_host_action", "no CLI: window control"),
    ("media_open_default_app", "no CLI: playing"),
    ("playback_close", "no CLI: playing"),
    ("playback_close_window", "no CLI: window control"),
    ("playback_seek", "no CLI: playing"),
    ("playback_set_rate", "no CLI: playing"),
    ("playback_set_volume", "no CLI: playing"),
    ("playback_switch_variant", "no CLI: playing"),
    ("playback_select_track", "no CLI: playing"),
    ("playback_pick_subtitle", "no CLI: playing"),
    ("playback_refresh_stream", "no CLI: playing"),
    ("playback_list_external_players", "no CLI: playing"),
    ("playback_launch_external", "no CLI: playing"),
    ("playback_set_fullscreen", "no CLI: window control"),
    ("playback_event", "no CLI: playing"),
    ("workspace_feedback", "no CLI: page-only toast stream"),
    ("search_query", "CLI: search"),
    ("search_history_list", "no CLI: page-only search history"),
    ("search_history_remove", "no CLI: page-only search history"),
    ("search_history_clear", "no CLI: page-only search history"),
    ("search_index_status", "CLI: status"),
    ("search_rebuild", "no CLI: settings/page-only index rebuild"),
    (
        "search_cancel_rebuild",
        "no CLI: settings/page-only index rebuild",
    ),
    ("search_sibling_names", "no CLI: page-only dialog check"),
    ("search_names_taken", "no CLI: page-only dialog check"),
    ("session_get", "CLI: status"),
    ("session_subscribe", "no CLI: page-only event stream"),
    ("session_start_login", "no CLI: never for an agent"),
    ("session_submit_login_code", "no CLI: never for an agent"),
    ("session_cancel_login", "no CLI: never for an agent"),
    ("session_logout", "no CLI: never for an agent"),
    ("settings_get", "no CLI: settings"),
    ("settings_update", "no CLI: settings"),
    ("settings_pick_wallpaper", "no CLI: wallpaper"),
    ("settings_wallpaper_from_entry", "no CLI: wallpaper"),
    ("settings_test_proxy", "no CLI: settings"),
    ("settings_clear_cache", "no CLI: settings"),
    ("desktop_check_update", "no CLI: settings"),
    ("share_create", "CLI: shares create"),
    ("share_copy_link", "no CLI: clipboard helper"),
    ("share_list", "CLI: shares list"),
    ("share_get", "CLI: shares info"),
    ("share_update", "no CLI: page-only share edit"),
    (
        "share_issue_revoke_confirmation",
        "no CLI: never for an agent",
    ),
    ("share_revoke", "no CLI: never for an agent"),
    (
        "share_reconcile_mutation",
        "no CLI: page-only ledger reconciliation",
    ),
    ("share_resolve_code", "CLI: shares view"),
    ("share_browse", "CLI: shares view"),
    ("share_save", "CLI: shares save"),
    ("subtitle_ai_subscribe", "no CLI: page-only event stream"),
    ("subtitle_ai_start", "CLI: subtitle"),
    ("subtitle_ai_stop", "no CLI: page-only playback control"),
    ("subtitle_ai_retry", "no CLI: page-only retry button"),
    (
        "subtitle_ai_download",
        "no CLI: never downloads components from CLI",
    ),
    (
        "subtitle_ai_download_cancel",
        "no CLI: page-only download control",
    ),
    ("subtitle_ai_pick_file", "no CLI: OS file picker"),
    ("subtitle_ai_pick_folder", "no CLI: OS folder picker"),
    ("subtitle_ai_run_stop", "no CLI: page-only run control"),
    ("subtitle_ai_parts", "no CLI: settings"),
    ("subtitle_ai_parts_delete", "no CLI: settings"),
    ("transfer_pick_directory", "no CLI: OS folder picker"),
    ("transfer_enqueue_download", "CLI: download"),
    ("transfer_get_snapshot", "CLI: transfers list"),
    ("transfer_subscribe", "no CLI: page-only event stream"),
    ("transfer_pause", "CLI: transfers pause"),
    ("transfer_resume", "CLI: transfers resume"),
    ("transfer_retry", "no CLI: page-only retry button"),
    ("transfer_cancel", "CLI: transfers cancel"),
    ("transfer_remove", "no CLI: page-only queue cleanup"),
    ("transfer_reveal", "no CLI: OS file manager"),
    ("transfer_pick_upload_sources", "no CLI: OS file picker"),
    ("transfer_enqueue_upload", "CLI: upload"),
    (
        "transfer_reconcile_upload",
        "no CLI: page-only ledger reconciliation",
    ),
    ("transfer_upload_folders", "CLI: transfers list"),
    (
        "transfer_upload_folder_control",
        "CLI: transfers pause/resume/cancel",
    ),
    (
        "transfer_upload_folder_failures",
        "no CLI: page-only folder upload dialog",
    ),
    (
        "transfer_upload_folder_files",
        "no CLI: page-only folder upload dialog",
    ),
    ("trash_move", "CLI: rm"),
    ("trash_list", "CLI: trash list"),
    ("trash_restore", "CLI: trash restore"),
    ("trash_subscribe_changes", "no CLI: page-only event stream"),
    ("trash_issue_confirmation", "no CLI: never for an agent"),
    ("trash_delete_permanently", "no CLI: never for an agent"),
    ("trash_empty", "no CLI: never for an agent"),
    (
        "trash_reconcile_mutation",
        "no CLI: page-only ledger reconciliation",
    ),
];

fn spec_ipc_commands() -> BTreeSet<String> {
    let dir = root().join("specs/ipc/commands");
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "md") {
            continue;
        }
        let text = fs::read_to_string(path).unwrap();
        let mut in_table = false;
        for line in text.lines() {
            if !line.starts_with('|') {
                in_table = false;
                continue;
            }
            let first = line
                .trim_matches('|')
                .split('|')
                .next()
                .map(str::trim)
                .unwrap_or("");
            if first == "Command" {
                in_table = true;
                continue;
            }
            if first.chars().all(|c| c == '-' || c == ' ' || c == ':') {
                continue;
            }
            if !in_table {
                continue;
            }
            let mut rest = first;
            while let Some(start) = rest.find('`') {
                let after = &rest[start + 1..];
                let Some(end) = after.find('`') else {
                    break;
                };
                let token = &after[..end];
                if !token.is_empty()
                    && token
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                {
                    found.insert(token.to_owned());
                }
                rest = &after[end + 1..];
            }
        }
    }
    found
}

#[test]
fn cli_r18_every_command_of_the_app_is_in_the_list() {
    let listed: std::collections::BTreeMap<&str, &str> = CLI_R18_COMMANDS.iter().copied().collect();
    assert_eq!(
        listed.len(),
        CLI_R18_COMMANDS.len(),
        "duplicate entry in CLI_R18_COMMANDS"
    );
    for (command, mapping) in CLI_R18_COMMANDS {
        assert!(
            mapping.starts_with("CLI: ") || mapping.starts_with("no CLI: "),
            "CLI-R18: {command} must map to `CLI: ...` or `no CLI: ...`, got `{mapping}`"
        );
    }
    let commands = spec_ipc_commands();
    let missing: Vec<&str> = commands
        .iter()
        .map(String::as_str)
        .filter(|command| !listed.contains_key(command))
        .collect();
    assert!(
        missing.is_empty(),
        "CLI-R18: commands missing from CLI_R18_COMMANDS: {missing:?}"
    );
}

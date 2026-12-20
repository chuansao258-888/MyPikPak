#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "support/mod.rs"]
mod support;

#[allow(unused)]
#[path = "ipc_common/mod.rs"]
mod ipc_common;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use ipc_common::{
    Account, AppState, FakeAuth, FakeCredentialStore, MockRuntime, export, invoke, json,
    mock_builder, scenario, window,
};
use mypikpak_desktop::{
    ipc::{
        command::{run_blocking, run_blocking_or, timed_command, timed_command_sync},
        error::IpcError,
    },
    platform::diag::{self, init_file_logger},
    windows::viewer::PendingOpenFailure,
    wiring::PlaybackAssembly,
};
use mypikpak_domain::error::DomainError;
use mypikpak_provider_fake::drive::FakeDrive;
use syn::{
    Attribute, Expr, Item, Pat,
    visit::{self, Visit},
};
use tauri::Manager;

const LEGACY_SCOPE_CALLS: &[&str] = &[
    "require_window",
    "session_window",
    "require_viewer_window",
    "require_clip_popup_window",
    "require_workspace_or_clip_popup",
    "require_matching_viewer",
];

const SHELL_ENTRY_PATH: &str = "crates/desktop/src/ipc/command.rs";

struct FnRecord<'a> {
    path: String,
    name: String,
    is_command: bool,
    block: &'a syn::Block,
}

fn collect_records<'a>(path: &str, items: &'a [Item], out: &mut Vec<FnRecord<'a>>) {
    for item in items {
        match item {
            Item::Fn(function) if !function.attrs.iter().any(support::is_cfg_test) => {
                out.push(FnRecord {
                    path: path.to_string(),
                    name: function.sig.ident.to_string(),
                    is_command: attr_is_command(&function.attrs),
                    block: &function.block,
                });
            }
            Item::Mod(module) if !module.attrs.iter().any(support::is_cfg_test) => {
                if let Some((_, items)) = &module.content {
                    collect_records(path, items, out);
                }
            }
            Item::Impl(implementation)
                if !implementation.attrs.iter().any(support::is_cfg_test)
                    && implementation.trait_.is_none() =>
            {
                for impl_item in &implementation.items {
                    if let syn::ImplItem::Fn(function) = impl_item
                        && !function.attrs.iter().any(support::is_cfg_test)
                    {
                        out.push(FnRecord {
                            path: path.to_string(),
                            name: function.sig.ident.to_string(),
                            is_command: attr_is_command(&function.attrs),
                            block: &function.block,
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

fn attr_is_command(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "command")
    })
}

fn last_path_segment(path: &syn::Path) -> String {
    path.segments
        .last()
        .map(|segment| segment.ident.to_string())
        .unwrap_or_default()
}

#[derive(Default)]
struct Probe {
    calls: Vec<String>,
    raw_spawn_blocking: usize,
    useless_map_err: usize,
    legacy_scope: bool,
    direct_diag_report: bool,
    direct_instant_now: bool,
    start_instant: bool,
}

impl<'ast> Visit<'ast> for Probe {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let name = last_path_segment(&path.path);
            if name == "spawn_blocking" {
                self.raw_spawn_blocking += 1;
            }
            if LEGACY_SCOPE_CALLS.contains(&name.as_str()) {
                self.legacy_scope = true;
            }
            if name == "start_instant" {
                self.start_instant = true;
            }
            if path.path.segments.len() >= 2
                && path.path.segments[path.path.segments.len() - 2].ident == "Instant"
                && name == "now"
            {
                self.direct_instant_now = true;
            }
            self.calls.push(name);
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        match call.method.to_string().as_str() {
            "spawn_blocking" => self.raw_spawn_blocking += 1,
            "diag_report" => self.direct_diag_report = true,
            "map_err" => {
                if let Some(Expr::Closure(closure)) = call.args.first()
                    && closure.inputs.len() == 1
                    && matches!(closure.inputs.first(), Some(Pat::Wild(_)))
                    && closure_maps_ipc(closure)
                {
                    self.useless_map_err += 1;
                }
            }
            _ => {}
        }
        visit::visit_expr_method_call(self, call);
    }
}

struct ClosureProbe {
    matched: bool,
}

impl<'ast> Visit<'ast> for ClosureProbe {
    fn visit_path(&mut self, path: &'ast syn::Path) {
        let segments: Vec<String> = path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        if segments
            .iter()
            .any(|segment| segment == "IpcError" || segment == "StorageFailed")
            || segments
                .last()
                .is_some_and(|last| last == "error" || last == "work_error")
        {
            self.matched = true;
        }
        visit::visit_path(self, path);
    }
}

fn closure_maps_ipc(closure: &syn::ExprClosure) -> bool {
    let mut probe = ClosureProbe { matched: false };
    probe.visit_expr(&closure.body);
    probe.matched
}

fn probe(block: &syn::Block) -> Probe {
    let mut probe = Probe::default();
    probe.visit_block(block);
    probe
}

fn expr_roots_require_scope(expr: &Expr) -> bool {
    match expr {
        Expr::Call(call) => match &*call.func {
            Expr::Path(path) => last_path_segment(&path.path) == "require_scope",
            _ => false,
        },
        Expr::MethodCall(call) => {
            matches!(call.method.to_string().as_str(), "unwrap" | "expect")
                && expr_roots_require_scope(&call.receiver)
        }
        Expr::Try(inner) => expr_roots_require_scope(&inner.expr),
        Expr::Await(inner) => expr_roots_require_scope(&inner.base),
        Expr::Paren(paren) => expr_roots_require_scope(&paren.expr),
        Expr::Group(group) => expr_roots_require_scope(&group.expr),
        _ => false,
    }
}

fn first_exec_requires_scope(block: &syn::Block) -> bool {
    for stmt in &block.stmts {
        if matches!(stmt, syn::Stmt::Item(_)) {
            continue;
        }
        return match stmt {
            syn::Stmt::Expr(expr, _) => expr_roots_require_scope(expr),
            syn::Stmt::Macro(mac) => last_path_segment(&mac.mac.path) == "require_scope",
            _ => false,
        };
    }
    false
}

fn command_files() -> Vec<(String, syn::File)> {
    let root = support::root();
    let dir = root.join("crates/desktop/src/commands");
    let mut files: Vec<(String, String)> = support::rust_files(&dir)
        .into_iter()
        .map(|file| {
            let rel = support::relative(&file, &root);
            let source = fs::read_to_string(&file).unwrap();
            (rel, source)
        })
        .collect();
    support::exclude_test_modules(&mut files);
    files
        .into_iter()
        .map(|(rel, source)| {
            let ast =
                syn::parse_file(&source).unwrap_or_else(|error| panic!("parse {rel}: {error}"));
            (rel, ast)
        })
        .collect()
}

/// Shell entry points defined in `ipc/command.rs`: non-command functions that
/// check the window scope and route through a timing shell themselves, matching
/// `backend_foundation::shell_entry_helpers`.
fn verified_shell_helpers_from(path: &str, source: &str) -> BTreeSet<String> {
    let ast = syn::parse_file(source).unwrap_or_else(|error| panic!("parse {path}: {error}"));
    let mut all = Vec::new();
    collect_records(path, &ast.items, &mut all);
    all.into_iter()
        .filter(|record| !record.is_command)
        .filter_map(|record| {
            let probe = probe(record.block);
            let checks_scope = probe.calls.iter().any(|name| name == "require_scope");
            let uses_timing_shell = probe
                .calls
                .iter()
                .any(|name| name == "timed_command" || name == "timed_command_sync");
            (checks_scope && uses_timing_shell && probe.raw_spawn_blocking == 0)
                .then_some(record.name)
        })
        .collect()
}

fn verified_shell_helpers() -> BTreeSet<String> {
    let source = fs::read_to_string(support::root().join(SHELL_ENTRY_PATH)).unwrap();
    verified_shell_helpers_from(SHELL_ENTRY_PATH, &source)
}

fn records<'a>(files: &'a [(String, syn::File)]) -> Vec<FnRecord<'a>> {
    let mut out = Vec::new();
    for (path, ast) in files {
        collect_records(path, &ast.items, &mut out);
    }
    out
}

/// Helper functions keyed by `(path, name)` so two `fn service` definitions in
/// different modules cannot mask each other.
fn helper_definitions(records: &[FnRecord<'_>]) -> BTreeMap<String, Vec<usize>> {
    let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, record) in records.iter().enumerate() {
        if !record.is_command {
            by_name.entry(record.name.clone()).or_default().push(index);
        }
    }
    by_name
}

fn name_is_scoped_helper(
    name: &str,
    helpers: &BTreeSet<(String, String)>,
    definitions: &BTreeMap<String, Vec<usize>>,
    records: &[FnRecord<'_>],
) -> bool {
    definitions.get(name).is_some_and(|indices| {
        indices.iter().all(|&index| {
            let record = &records[index];
            helpers.contains(&(record.path.clone(), record.name.clone()))
        })
    })
}

fn scope_helpers(records: &[FnRecord<'_>]) -> BTreeSet<(String, String)> {
    let probes: Vec<Probe> = records.iter().map(|record| probe(record.block)).collect();
    let definitions = helper_definitions(records);
    let mut helpers = BTreeSet::new();
    let mut changed = true;
    while changed {
        changed = false;
        for (index, record) in records.iter().enumerate() {
            if record.is_command {
                continue;
            }
            let calls_scope = probes[index].calls.iter().any(|name| {
                name == "require_scope"
                    || name_is_scoped_helper(name, &helpers, &definitions, records)
            });
            if calls_scope && helpers.insert((record.path.clone(), record.name.clone())) {
                changed = true;
            }
        }
    }
    helpers
}

fn record_in<'a>(records: &'a [FnRecord<'a>], path_suffix: &str, name: &str) -> &'a FnRecord<'a> {
    records
        .iter()
        .find(|record| record.path.ends_with(path_suffix) && record.name == name)
        .unwrap_or_else(|| panic!("{path_suffix}::{name} missing"))
}

fn check_command_first_call(
    record: &FnRecord<'_>,
    probe: &Probe,
    is_scope: &dyn Fn(&str) -> bool,
    shell_helpers: &BTreeSet<String>,
) -> Result<(), String> {
    let preview = &probe.calls[..probe.calls.len().min(4)];
    let accepted = |name: &str| is_scope(name) || shell_helpers.contains(name);
    match probe.calls.first().map(String::as_str) {
        Some(name) if accepted(name) => Ok(()),
        Some("timed_command" | "timed_command_sync" | "run_blocking" | "run_blocking_or") => {
            let next = probe.calls.get(1).map(String::as_str);
            if next.is_some_and(accepted) {
                Ok(())
            } else {
                Err(format!(
                    "{}::{} must check scope first inside the shell (got {preview:?})",
                    record.path, record.name
                ))
            }
        }
        other => Err(format!(
            "{}::{} must start with require_scope or a scope helper, first call was {other:?} ({preview:?})",
            record.path, record.name
        )),
    }
}

#[test]
fn command_shell_scope_first() {
    let files = command_files();
    let records = records(&files);
    let helpers = scope_helpers(&records);
    let definitions = helper_definitions(&records);
    let shell_helpers = verified_shell_helpers();
    let is_scope = |name: &str| {
        name == "require_scope"
            || name_is_scoped_helper(name, &helpers, &definitions, &records)
            || (shell_helpers.contains(name) && !definitions.contains_key(name))
    };
    for record in &records {
        let probe = probe(record.block);
        assert!(
            !probe.legacy_scope,
            "{}::{} still uses a legacy window scope check",
            record.path, record.name
        );
        assert!(
            !probe.start_instant,
            "{}::{} must not call the removed start_instant helper",
            record.path, record.name
        );
        if record.is_command {
            if let Err(message) =
                check_command_first_call(record, &probe, &is_scope, &shell_helpers)
            {
                panic!("{message}");
            }
            assert!(
                probe
                    .calls
                    .iter()
                    .any(|name| is_scope(name) || shell_helpers.contains(name)),
                "{}::{} has no scope check in its body or helpers",
                record.path,
                record.name
            );
        } else if probe.calls.iter().any(|name| name == "require_scope") {
            assert!(
                first_exec_requires_scope(record.block),
                "{}::{} calls require_scope but not as its first statement",
                record.path,
                record.name
            );
        }
        assert_eq!(
            probe.raw_spawn_blocking, 0,
            "{}::{} still calls spawn_blocking directly",
            record.path, record.name
        );
        assert_eq!(
            probe.useless_map_err, 0,
            "{}::{} still has a wildcard map_err(|_| IpcError/StorageFailed/error)",
            record.path, record.name
        );
    }
}

#[test]
fn command_shell_rejects_arbitrary_non_shell_helper_first() {
    let shell_helpers = verified_shell_helpers();
    assert!(
        shell_helpers.contains("reconcile_mutation_command"),
        "reconcile_mutation_command must be verified as a shell entry: {shell_helpers:?}"
    );
    for not_shell in [
        "require_scope",
        "timed_command",
        "timed_command_sync",
        "run_blocking",
        "run_blocking_or",
    ] {
        assert!(
            !shell_helpers.contains(not_shell),
            "{not_shell} is not a scope+timing shell helper: {shell_helpers:?}"
        );
    }

    let seeded = r#"
fn full_shell(window: &Window) {
    require_scope(window, Scope::Workspace)?;
    timed_command(&state, "op", |e| e, async {});
}
fn sync_shell(window: &Window) {
    require_scope(window, Scope::Workspace)?;
    timed_command_sync(&state, "op", |e| e, || Ok(()));
}
fn scope_only(window: &Window) {
    require_scope(window, Scope::Workspace)?;
}
fn timing_only(state: State) {
    timed_command(&state, "op", |e| e, async {});
}
fn spawns_and_scopes(window: &Window) {
    require_scope(window, Scope::Workspace)?;
    spawn_blocking(|| Ok(()));
    timed_command(&state, "op", |e| e, async {});
}
"#;
    let seeded_helpers = verified_shell_helpers_from("seeded_command.rs", seeded);
    assert!(seeded_helpers.contains("full_shell"));
    assert!(seeded_helpers.contains("sync_shell"));
    assert!(!seeded_helpers.contains("scope_only"));
    assert!(!seeded_helpers.contains("timing_only"));
    assert!(!seeded_helpers.contains("spawns_and_scopes"));

    let files = [(
        "crates/desktop/src/commands/fake.rs".to_string(),
        syn::parse_file(
            r#"
fn untrusted_helper(window: &Window) {
    drop(window);
}
#[tauri::command]
async fn fake_cmd(window: Window) {
    untrusted_helper(&window);
}
#[tauri::command]
async fn fake_ok(window: Window) {
    reconcile_mutation_command(&window).await;
}
"#,
        )
        .unwrap(),
    )];
    let all = records(&files);
    let helpers = scope_helpers(&all);
    let definitions = helper_definitions(&all);
    let is_scope = |name: &str| {
        name == "require_scope"
            || name_is_scoped_helper(name, &helpers, &definitions, &all)
            || (shell_helpers.contains(name) && !definitions.contains_key(name))
    };
    let fake = record_in(&all, "commands/fake.rs", "fake_cmd");
    let error = check_command_first_call(fake, &probe(fake.block), &is_scope, &shell_helpers)
        .expect_err("a command starting with an arbitrary non-shell helper must fail");
    assert!(
        error.contains("first call was Some(\"untrusted_helper\")"),
        "{error}"
    );
    let ok = record_in(&all, "commands/fake.rs", "fake_ok");
    assert!(
        check_command_first_call(ok, &probe(ok.block), &is_scope, &shell_helpers).is_ok(),
        "a command routed through the verified shell helper must pass"
    );
}

fn direct_timing_in_timed_body(probe: &Probe) -> bool {
    probe
        .calls
        .iter()
        .any(|name| name == "timed_command" || name == "timed_command_sync")
        && (probe.direct_diag_report || probe.direct_instant_now || probe.start_instant)
}

#[test]
fn command_shell_rejects_direct_diag_report_with_timed_command() {
    let seeded = syn::parse_file(
        r#"
fn seeded(state: State, started: Instant) {
    timed_command(&state, "op", |e| e, async {});
    state.diag_report("op", started, &Ok(()));
}
"#,
    )
    .unwrap();
    let seeded_records: Vec<FnRecord<'_>> = {
        let mut out = Vec::new();
        collect_records("seeded.rs", &seeded.items, &mut out);
        out
    };
    let seeded_probe = probe(seeded_records[0].block);
    assert!(
        direct_timing_in_timed_body(&seeded_probe),
        "direct diag_report alongside timed_command must be rejected"
    );

    let seeded_now = syn::parse_file(
        r#"
fn seeded(state: State) {
    timed_command(&state, "op", |e| e, async {});
    let _ = Instant::now();
}
"#,
    )
    .unwrap();
    let mut out = Vec::new();
    collect_records("seeded.rs", &seeded_now.items, &mut out);
    assert!(
        direct_timing_in_timed_body(&probe(out[0].block)),
        "direct Instant::now alongside timed_command must be rejected"
    );

    let files = command_files();
    let records = records(&files);
    for record in &records {
        let probe = probe(record.block);
        assert!(
            !direct_timing_in_timed_body(&probe),
            "{}::{} calls diag_report/Instant::now/start_instant directly in a body that uses timed_command",
            record.path,
            record.name
        );
    }
}

#[test]
fn command_shell_rejects_helper_without_scope_with_duplicate_name() {
    let scoped = syn::parse_file("fn service(window: &Window) { require_scope(window); }").unwrap();
    let unscoped = syn::parse_file("fn service(window: &Window) { drop(window); }").unwrap();
    let command =
        syn::parse_file("#[tauri::command]\nfn command(window: Window) { service(&window); }")
            .unwrap();
    let mut all: Vec<FnRecord<'_>> = Vec::new();
    collect_records("a.rs", &scoped.items, &mut all);
    collect_records("b.rs", &unscoped.items, &mut all);
    collect_records("c.rs", &command.items, &mut all);
    let helpers = scope_helpers(&all);
    let definitions = helper_definitions(&all);
    assert!(
        helpers.contains(&("a.rs".into(), "service".into())),
        "scoped helper must be registered"
    );
    assert!(
        !helpers.contains(&("b.rs".into(), "service".into())),
        "unscoped duplicate must not be registered"
    );
    assert!(
        !name_is_scoped_helper("service", &helpers, &definitions, &all),
        "a call to service must not count as a scope check while one definition lacks scope"
    );

    let unscoped_now =
        syn::parse_file("fn service(window: &Window) { require_scope(window); }").unwrap();
    let mut both: Vec<FnRecord<'_>> = Vec::new();
    collect_records("a.rs", &scoped.items, &mut both);
    collect_records("b.rs", &unscoped_now.items, &mut both);
    collect_records("c.rs", &command.items, &mut both);
    let helpers = scope_helpers(&both);
    let definitions = helper_definitions(&both);
    assert!(
        name_is_scoped_helper("service", &helpers, &definitions, &both),
        "duplicate helper name is accepted only when every definition checks scope"
    );
}

#[tokio::test]
async fn run_blocking_maps_join_error() {
    let joined = run_blocking::<(), _>(|| panic!("join error fixture")).await;
    assert!(
        matches!(joined, Err(DomainError::StorageFailed)),
        "join error must map to StorageFailed, got {joined:?}"
    );
    let mapped: IpcError = joined.unwrap_err().into();
    assert_eq!(mapped.code, "storage_failed");
    let plain = run_blocking(|| Ok(7u32)).await.unwrap();
    assert_eq!(plain, 7);
    let inner = run_blocking(|| Err::<(), _>(DomainError::InvalidInput)).await;
    assert!(matches!(inner, Err(DomainError::InvalidInput)));
}

struct RunBlockingOrFileFailedProbe {
    found: bool,
}

impl<'ast> Visit<'ast> for RunBlockingOrFileFailedProbe {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func
            && last_path_segment(&path.path) == "run_blocking_or"
            && let Some(Expr::Path(argument)) = call.args.get(1)
            && last_path_segment(&argument.path) == "FileFailed"
        {
            self.found = true;
        }
        visit::visit_expr_call(self, call);
    }
}

fn calls_run_blocking_or_with_file_failed(block: &syn::Block) -> bool {
    let mut probe = RunBlockingOrFileFailedProbe { found: false };
    probe.visit_block(block);
    probe.found
}

#[tokio::test]
async fn diagnostics_join_error_preserves_file_failed() {
    let joined =
        run_blocking_or::<(), _>(|| panic!("join error fixture"), DomainError::FileFailed).await;
    assert!(
        matches!(joined, Err(DomainError::FileFailed)),
        "custom join error must map to FileFailed, got {joined:?}"
    );
    let mapped: IpcError = joined.unwrap_err().into();
    assert_eq!(mapped.code, "file_failed");
    let plain = run_blocking_or(|| Ok(7u32), DomainError::FileFailed)
        .await
        .unwrap();
    assert_eq!(plain, 7);
    let inner = run_blocking_or(
        || Err::<(), _>(DomainError::UnsupportedCapability),
        DomainError::FileFailed,
    )
    .await;
    assert!(matches!(inner, Err(DomainError::UnsupportedCapability)));

    let source =
        fs::read_to_string(support::root().join("crates/desktop/src/commands/diagnostics.rs"))
            .unwrap();
    let ast = syn::parse_file(&source).unwrap();
    let mut diagnostics = Vec::new();
    collect_records("diagnostics.rs", &ast.items, &mut diagnostics);
    for name in [
        "diagnostics_set_debug_logging",
        "diagnostics_open_logs_dir",
        "diagnostics_export_bundle",
    ] {
        let record = diagnostics
            .iter()
            .find(|record| record.name == name)
            .unwrap_or_else(|| panic!("diagnostics::{name} missing"));
        assert!(
            calls_run_blocking_or_with_file_failed(record.block),
            "diagnostics::{name} must keep DomainError::FileFailed as its join-error mapping"
        );
    }
}

#[tokio::test]
async fn timed_command_reports_once() {
    let state = AppState::with_session(
        "command-shell-test".into(),
        None,
        Arc::new(FakeCredentialStore::default()),
        false,
    )
    .unwrap();
    let operation = "transfer.pause";
    let before = diag::count(operation);
    let mapped = AtomicUsize::new(0);
    let failure: Result<(), IpcError> = timed_command(
        &state,
        operation,
        |error: DomainError| {
            mapped.fetch_add(1, Ordering::SeqCst);
            IpcError::from(error)
        },
        async { Err::<(), DomainError>(DomainError::InvalidInput) },
    )
    .await;
    assert!(failure.is_err());
    assert_eq!(mapped.load(Ordering::SeqCst), 1);
    assert_eq!(
        diag::count(operation),
        before + 1,
        "failure must be reported exactly once"
    );
    let success: Result<(), IpcError> = timed_command(
        &state,
        operation,
        |error: DomainError| {
            mapped.fetch_add(1, Ordering::SeqCst);
            IpcError::from(error)
        },
        async { Ok(()) },
    )
    .await;
    assert!(success.is_ok());
    assert_eq!(mapped.load(Ordering::SeqCst), 1);
    assert_eq!(
        diag::count(operation),
        before + 2,
        "success must be reported exactly once"
    );
    let sync_mapped = AtomicUsize::new(0);
    let sync_failure: Result<(), IpcError> = timed_command_sync(
        &state,
        operation,
        |error: DomainError| {
            sync_mapped.fetch_add(1, Ordering::SeqCst);
            IpcError::from(error)
        },
        || Err::<(), DomainError>(DomainError::InvalidInput),
    );
    assert!(sync_failure.is_err());
    assert_eq!(sync_mapped.load(Ordering::SeqCst), 1);
    let sync_success: Result<u32, IpcError> = timed_command_sync(
        &state,
        operation,
        |error: DomainError| {
            sync_mapped.fetch_add(1, Ordering::SeqCst);
            IpcError::from(error)
        },
        || Ok(7),
    );
    assert_eq!(sync_success.unwrap(), 7);
    assert_eq!(sync_mapped.load(Ordering::SeqCst), 1);
    assert_eq!(
        diag::count(operation),
        before + 4,
        "sync success and failure must each be reported exactly once"
    );
}

fn log_root() -> PathBuf {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir = ROOT.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        init_file_logger(dir.path());
        dir
    });
    dir.path().join("logs")
}

fn diag_reports(logs: &Path, operation: &str) -> usize {
    let needle = format!("op={operation} code=");
    fs::read_to_string(logs.join("mypikpak.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(" [ipc] ") && line.contains(&needle))
        .count()
}

fn capability_disabled_app() -> tauri::App<MockRuntime> {
    let state = AppState::with_playback_services(
        "command-shell-error-paths".into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        Some(Arc::new(FakeDrive::default())),
        PlaybackAssembly::disabled(None),
    )
    .unwrap();
    mock_builder()
        .manage(state)
        .invoke_handler(export::builder().invoke_handler())
        .build(tauri::generate_context!())
        .unwrap()
}

fn key_input(session: &str) -> serde_json::Value {
    json!({ "input": {
        "playbackId": "p1",
        "windowId": "viewer-1",
        "generation": 1,
        "expectedSessionId": session,
    } })
}

#[test]
fn timed_command_error_paths_preserve_legacy_reporting() {
    scenario(async {
        let logs = log_root();
        let app = capability_disabled_app();
        let viewer = window(&app, "viewer-1");

        let mut switch_variant = key_input("s1");
        switch_variant["input"]["variantId"] = json!("720p");
        let mut load_subtitle = key_input("s1");
        load_subtitle["input"]["matchId"] = json!("m1");
        let capability_cases = [
            ("playback_switch_variant", switch_variant),
            ("playback_refresh_stream", key_input("s1")),
            ("playback_list_server_subtitles", key_input("s1")),
            ("playback_load_server_subtitle", load_subtitle),
        ];
        for (operation, body) in capability_cases {
            let before = diag_reports(&logs, operation);
            let error = invoke(&viewer, operation, body)
                .await
                .expect_err("capability-disabled command must fail");
            assert_eq!(
                error["code"], "unsupported_capability",
                "{operation}: {error}"
            );
            assert_eq!(
                diag_reports(&logs, operation),
                before,
                "{operation} capability rejection must not emit a diag report"
            );
        }

        app.state::<AppState>()
            .pending_viewer_opens
            .register("viewer-1");
        let bootstrap = {
            let viewer = viewer.clone();
            tokio::spawn(async move { invoke(&viewer, "playback_bootstrap", json!({})).await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        let before = diag_reports(&logs, "playback_bootstrap");
        app.state::<AppState>()
            .pending_viewer_opens
            .resolve("viewer-1", Err(PendingOpenFailure::Timeout));
        let error = bootstrap
            .await
            .unwrap()
            .expect_err("pending-open timeout must fail bootstrap");
        assert_eq!(error["code"], "playback_open_timeout");
        assert_eq!(
            diag_reports(&logs, "playback_bootstrap"),
            before,
            "await_open error must not emit a diag report"
        );

        let files = command_files();
        let all = records(&files);
        let open = record_in(&all, "commands/playback.rs", "playback_open");
        let open_probe = probe(open.block);
        assert!(
            open_probe.calls.iter().any(|name| name == "timed_command"),
            "playback_open wrapper must route through the timed_command shell"
        );
        assert!(
            open_probe
                .calls
                .iter()
                .any(|name| name == "playback_open_inner"),
            "playback_open wrapper must delegate its body to playback_open_inner"
        );
        assert!(
            !open_probe.direct_diag_report && !open_probe.direct_instant_now,
            "playback_open wrapper must not time or report directly"
        );
        let inner = record_in(&all, "commands/playback.rs", "playback_open_inner");
        let inner_probe = probe(inner.block);
        assert!(
            !inner_probe
                .calls
                .iter()
                .any(|name| name == "timed_command" || name == "timed_command_sync"),
            "playback_open_inner must not open a second timing shell"
        );
        assert!(
            !inner_probe.direct_diag_report && !inner_probe.direct_instant_now,
            "playback_open_inner must not time or report directly"
        );
        assert!(
            inner_probe
                .calls
                .iter()
                .any(|name| name == "local_media_probe")
                && inner_probe.calls.iter().any(|name| name == "fail_attach"),
            "playback_open_inner must keep the open/attach work (got {:?})",
            &inner_probe.calls[..inner_probe.calls.len().min(8)]
        );
    });
}

struct SwitchReturnGateProbe {
    gated_return: bool,
    sets_flag: bool,
}

impl<'ast> Visit<'ast> for SwitchReturnGateProbe {
    fn visit_expr_if(&mut self, expr: &'ast syn::ExprIf) {
        if let Expr::Path(path) = &*expr.cond
            && last_path_segment(&path.path) == "switch_started"
        {
            let mut inner = ReturnCallProbe { found: false };
            inner.visit_block(&expr.then_branch);
            if inner.found {
                self.gated_return = true;
            }
        }
        visit::visit_expr_if(self, expr);
    }

    fn visit_expr_assign(&mut self, expr: &'ast syn::ExprAssign) {
        if let Expr::Path(path) = &*expr.left
            && last_path_segment(&path.path) == "switch_started"
            && let Expr::Lit(lit) = &*expr.right
            && let syn::Lit::Bool(value) = &lit.lit
            && value.value
        {
            self.sets_flag = true;
        }
        visit::visit_expr_assign(self, expr);
    }
}

struct ReturnCallProbe {
    found: bool,
}

impl<'ast> Visit<'ast> for ReturnCallProbe {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func
            && last_path_segment(&path.path) == "playback_switch_return"
        {
            self.found = true;
        }
        visit::visit_expr_call(self, call);
    }
}

#[test]
fn playback_switch_return_only_after_start() {
    let files = command_files();
    let all = records(&files);
    let control = record_in(&all, "commands/playback.rs", "playback_control");
    let control_probe = probe(control.block);
    assert!(
        control_probe
            .calls
            .iter()
            .any(|name| name == "playback_switch_start")
    );
    assert!(
        control_probe
            .calls
            .iter()
            .any(|name| name == "playback_switch_return")
    );
    let mut gate = SwitchReturnGateProbe {
        gated_return: false,
        sets_flag: false,
    };
    gate.visit_block(control.block);
    assert!(
        gate.sets_flag,
        "playback_control must set switch_started right after playback_switch_start"
    );
    assert!(
        gate.gated_return,
        "playback_switch_return must be gated on switch_started"
    );

    scenario(async {
        let app = capability_disabled_app();
        let viewer = window(&app, "viewer-1");
        let mut input = key_input("s1");
        input["input"]["windowId"] = json!("viewer-other");
        input["input"]["action"] = json!({ "kind": "step_next" });
        let error = invoke(&viewer, "playback_control", input)
            .await
            .expect_err("mismatched window must reject control");
        assert_eq!(error["code"], "stale_session");
    });
}

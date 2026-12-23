#![allow(dead_code)]
//! G26-D: semantic BE-R5 read-route scan for the search store.
//!
//! Wired from `backend_foundation.rs` via `#[path = "support/read_routes.rs"]
//! mod read_routes;` (that file is not edited here). The pattern scan already
//! freezes SQL literals, raw connections and writer lanes in `list_*`/`get_*`
//! style read names. It does not cover the search store's own vocabulary
//! (`store_query_*`, `store_children` / `store_entry`, `query_*`, `lookup_*`,
//! `fetch_*`), helper calls reached transitively, or writer lanes that arrive
//! through a local variable or a `use` alias. This module closes those gaps
//! with its own `syn` pass: it models every non-test function of a source set,
//! resolves every lane dispatch (`call*` helpers, `dispatch(lane, job)` with
//! literal/aliased/variable/unresolved lanes, `queue.push(WriterPriority, job)`),
//! follows same-set helper calls transitively, and asserts read-named search
//! functions never reach a writer lane.
//!
//! The real gate runs over `crates/storage-sqlite/src/store/search`; the
//! positive and negative fixtures are in-memory sources.

use crate::ImportMap;
use crate::support::{has_inner_cfg_test, is_cfg_test, relative, root, rust_files};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs;
use syn::visit::{self, Visit};
use syn::{Expr, File, ImplItem, Item, Member, Pat};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lane {
    Read,
    WriteForeground,
    WriteBackground,
}

impl Lane {
    fn is_writer(self) -> bool {
        !matches!(self, Lane::Read)
    }

    fn label(self) -> &'static str {
        match self {
            Lane::Read => "StoreLane::Read",
            Lane::WriteForeground => "StoreLane::WriteForeground",
            Lane::WriteBackground => "StoreLane::WriteBackground",
        }
    }
}

/// The lane entry points themselves are routing primitives, not routes.
const LANE_ENTRY_POINTS: &[&str] = &[
    "dispatch",
    "call",
    "call_read",
    "call_background",
    "call_search",
    "call_search_read",
    "call_search_background",
];

fn entry_lane(method: &str) -> Option<Lane> {
    match method {
        "call" | "call_search" => Some(Lane::WriteForeground),
        "call_background" | "call_search_background" => Some(Lane::WriteBackground),
        "call_read" | "call_search_read" => Some(Lane::Read),
        _ => None,
    }
}

const READ_SEGMENTS: &[&str] = &[
    "list", "get", "load", "read", "fetch", "query", "lookup", "page", "status", "count", "search",
    "find", "facet", "facets", "last", "pending", "roots", "works", "entities", "entity",
    "children", "child", "entry", "entries", "sibling", "siblings", "history", "stats", "coverage",
    "recent", "resolve", "taken",
];

const WRITE_SEGMENTS: &[&str] = &[
    "insert",
    "begin",
    "fail",
    "record",
    "remove",
    "clear",
    "save",
    "delete",
    "update",
    "mark",
    "create",
    "import",
    "apply",
    "touch",
    "purge",
    "prune",
    "bump",
    "rename",
    "pin",
    "unpin",
    "seed",
    "put",
    "upsert",
    "clean",
    "restore",
    "move",
    "copy",
    "enqueue",
    "reconcile",
    "vacuum",
    "checkpoint",
    "reset",
    "swap",
    "replace",
    "merge",
    "finish",
    "complete",
    "start",
    "stop",
    "schedule",
    "set",
    "write",
    "commit",
    "activate",
    "cancel",
    "add",
    "edit",
    "issue",
    "claim",
    "retire",
    "submit",
    "admit",
    "sync",
];

/// Functions that own the writer connection itself, by exact name.
const WRITER_CONNECTION_OWNERS: &[&str] = &[
    // Starts the writer thread and queues the purge loop.
    "open",
    // PRAGMA synchronous is per connection: only the writer can report its own.
    "synchronous_mode_for_test",
];

fn name_segments(name: &str) -> Vec<String> {
    name.to_ascii_lowercase()
        .split('_')
        .filter(|segment| !segment.is_empty())
        .map(str::to_string)
        .collect()
}

/// Search-area read naming: any read segment, no write segment, not an
/// entry point. Covers `store_query_*`, `store_children`/`store_entry`,
/// `query_*`, `lookup_*` and `fetch_*` on top of the pattern-scan names.
fn is_read_named(name: &str) -> bool {
    if LANE_ENTRY_POINTS.contains(&name) {
        return false;
    }
    let segments = name_segments(name);
    !segments
        .iter()
        .any(|segment| WRITE_SEGMENTS.contains(&segment.as_str()))
        && segments
            .iter()
            .any(|segment| READ_SEGMENTS.contains(&segment.as_str()))
}

fn strip_expr(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(inner) => expr = &inner.expr,
            Expr::Reference(inner) => expr = &inner.expr,
            _ => return expr,
        }
    }
}

fn lane_from_segments(segments: &[String]) -> Option<Lane> {
    for window in segments.windows(2) {
        let lane = match (window[0].as_str(), window[1].as_str()) {
            ("StoreLane", "Read") => Lane::Read,
            ("StoreLane", "WriteForeground") | ("StoreLane", "Foreground") => Lane::WriteForeground,
            ("StoreLane", "WriteBackground") | ("StoreLane", "Background") => Lane::WriteBackground,
            ("WriterPriority", "Foreground") => Lane::WriteForeground,
            ("WriterPriority", "Background") => Lane::WriteBackground,
            _ => continue,
        };
        return Some(lane);
    }
    None
}

fn receiver_name(expr: &Expr) -> String {
    match expr {
        Expr::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string())
            .unwrap_or_default(),
        Expr::Field(field) => match &field.member {
            Member::Named(ident) => ident.to_string(),
            Member::Unnamed(index) => index.index.to_string(),
        },
        Expr::Paren(inner) => receiver_name(&inner.expr),
        Expr::Reference(inner) => receiver_name(&inner.expr),
        _ => String::new(),
    }
}

#[derive(Default)]
struct FnSite {
    /// (lane, how the call was seen) for every direct lane dispatch.
    lanes: Vec<(Lane, String)>,
    /// `dispatch` calls whose lane argument could not be resolved.
    unresolved: Vec<String>,
    /// Same-model functions this body calls (self.method / Self::fn / bare fn).
    callees: Vec<String>,
}

struct BodyScan<'a> {
    imports: &'a ImportMap,
    bindings: HashMap<String, Lane>,
    site: FnSite,
}

impl BodyScan<'_> {
    fn lane_of_expr(&self, expr: &Expr) -> Option<Lane> {
        if let Expr::Path(path) = strip_expr(expr) {
            let resolved = self.imports.resolve_path(&path.path);
            if let Some(lane) = lane_from_segments(&resolved) {
                return Some(lane);
            }
            let last = path.path.segments.last()?.ident.to_string();
            return self.bindings.get(&last).copied();
        }
        None
    }
}

impl<'ast> Visit<'ast> for BodyScan<'_> {
    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let (Some(init), Pat::Ident(binding)) = (&local.init, &local.pat)
            && let Some(lane) = self.lane_of_expr(&init.expr)
        {
            self.bindings.insert(binding.ident.to_string(), lane);
        }
        visit::visit_local(self, local);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        let on_self = matches!(&*call.receiver, Expr::Path(path) if path.path.is_ident("self"));
        if let Some(lane) = entry_lane(&method) {
            self.site.lanes.push((lane, format!("self.{method}")));
        } else if method == "dispatch" {
            let arg_lane = call.args.first().map(|arg| self.lane_of_expr(arg));
            match arg_lane {
                Some(Some(lane)) => self.site.lanes.push((lane, "self.dispatch(lane)".into())),
                Some(None) => self
                    .site
                    .unresolved
                    .push("self.dispatch(<unresolved lane>)".to_string()),
                None => {}
            }
        } else if method == "push" && receiver_name(&call.receiver).contains("queue") {
            if let Some(Some(lane)) = call.args.first().map(|arg| self.lane_of_expr(arg)) {
                self.site.lanes.push((lane, "queue.push".to_string()));
            }
        } else if on_self || receiver_name(&call.receiver) == "store" {
            self.site.callees.push(method.clone());
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let segments: Vec<String> = path
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect();
            // `Self::call(self, job)`, `Store::dispatch(self, lane, job)`,
            // `module::helper(store)`: the path form routes like the method form.
            match segments.as_slice() {
                [.., owner, method] => {
                    if let Some(lane) = entry_lane(method) {
                        self.site.lanes.push((lane, format!("{owner}::{method}")));
                    } else if method == "dispatch" {
                        match call
                            .args
                            .iter()
                            .nth(1)
                            .and_then(|arg| self.lane_of_expr(arg))
                        {
                            Some(lane) => {
                                self.site.lanes.push((lane, format!("{owner}::dispatch")))
                            }
                            None => self
                                .site
                                .unresolved
                                .push(format!("{owner}::dispatch(<unresolved lane>)")),
                        }
                    } else if owner == "Self" || owner.starts_with(char::is_lowercase) {
                        self.site.callees.push(method.clone());
                    }
                }
                [single] => self.site.callees.push(single.clone()),
                [] => {}
            }
        }
        visit::visit_expr_call(self, call);
    }
}

fn collect_fn(
    attrs: &[syn::Attribute],
    name: &str,
    block: &syn::Block,
    imports: &ImportMap,
    sites: &mut BTreeMap<String, FnSite>,
) {
    if attrs.iter().any(is_cfg_test) {
        return;
    }
    let mut scan = BodyScan {
        imports,
        bindings: HashMap::new(),
        site: FnSite::default(),
    };
    scan.visit_block(block);
    // Same-named functions merge: a second definition can never hide its lanes.
    let site = sites.entry(name.to_string()).or_default();
    site.lanes.extend(scan.site.lanes);
    site.unresolved.extend(scan.site.unresolved);
    site.callees.extend(scan.site.callees);
}

fn collect_item(item: &Item, imports: &ImportMap, sites: &mut BTreeMap<String, FnSite>) {
    match item {
        Item::Fn(fun) => collect_fn(
            &fun.attrs,
            &fun.sig.ident.to_string(),
            &fun.block,
            imports,
            sites,
        ),
        Item::Impl(imp) => {
            for entry in &imp.items {
                if let ImplItem::Fn(fun) = entry {
                    collect_fn(
                        &fun.attrs,
                        &fun.sig.ident.to_string(),
                        &fun.block,
                        imports,
                        sites,
                    );
                }
            }
        }
        Item::Mod(module) => {
            if module.attrs.iter().any(is_cfg_test) {
                return;
            }
            if let Some((_, items)) = &module.content {
                for item in items {
                    collect_item(item, imports, sites);
                }
            }
        }
        _ => {}
    }
}

struct RouteModel {
    sites: BTreeMap<String, FnSite>,
}

impl RouteModel {
    fn from_sources(sources: &[(String, String)]) -> Self {
        let mut sites = BTreeMap::new();
        for (path, source) in sources {
            let ast: File =
                syn::parse_file(source).unwrap_or_else(|error| panic!("parse {path}: {error}"));
            if has_inner_cfg_test(&ast) {
                continue;
            }
            let imports = ImportMap::build(&ast);
            for item in &ast.items {
                collect_item(item, &imports, &mut sites);
            }
        }
        Self { sites }
    }

    /// QR-G1: every store function that can reach a writer lane, directly or
    /// through same-model helpers. Derived from the lane model, not a list.
    pub(crate) fn writer_reaching_names(&self) -> BTreeSet<String> {
        self.sites
            .keys()
            .filter(|name| {
                let (lanes, _) = self.lanes_reachable(name);
                lanes.iter().any(|(lane, _)| lane.is_writer())
            })
            .cloned()
            .collect()
    }

    /// Lanes reachable from `start` through direct dispatches and transitive
    /// same-model helper calls, plus unresolved dispatch arguments.
    fn lanes_reachable(&self, start: &str) -> (Vec<(Lane, String)>, Vec<String>) {
        let mut lanes = Vec::new();
        let mut unresolved = Vec::new();
        let mut visited: BTreeSet<String> = BTreeSet::new();
        let mut queue: VecDeque<(String, String)> = VecDeque::new();
        queue.push_back((start.to_string(), String::new()));
        while let Some((name, chain)) = queue.pop_front() {
            if !visited.insert(name.clone()) {
                continue;
            }
            let Some(site) = self.sites.get(&name) else {
                continue;
            };
            let origin = if chain.is_empty() {
                name.clone()
            } else {
                chain.clone()
            };
            for (lane, via) in &site.lanes {
                lanes.push((*lane, format!("{via} in {origin}")));
            }
            for entry in &site.unresolved {
                unresolved.push(format!("{entry} in {origin}"));
            }
            for callee in &site.callees {
                if !visited.contains(callee) {
                    queue.push_back((callee.clone(), format!("{callee} (helper of {origin})")));
                }
            }
        }
        (lanes, unresolved)
    }

    fn read_named_sites(&self) -> Vec<String> {
        self.sites
            .keys()
            .filter(|name| is_read_named(name))
            .cloned()
            .collect()
    }

    fn writer_violations(&self) -> Vec<String> {
        let mut out = Vec::new();
        for name in self.read_named_sites() {
            let (lanes, unresolved) = self.lanes_reachable(&name);
            for (lane, desc) in lanes {
                if lane.is_writer() {
                    out.push(format!(
                        "fn {name}: read-named search route reaches {} via {desc}",
                        lane.label()
                    ));
                }
            }
            for entry in unresolved {
                out.push(format!(
                    "fn {name}: read-named search route dispatches an unresolved lane ({entry})"
                ));
            }
        }
        out
    }
}

/// Fail closed: a function that reaches the writer, directly or through another
/// store function, must say so in its name. An unknown name on the writer lane or
/// a lane nobody can resolve is a violation, so a read with a vocabulary nobody
/// registered cannot slip past [`is_read_named`].
fn unnamed_writer_routes(model: &RouteModel) -> Vec<String> {
    let mut out = Vec::new();
    for name in model.sites.keys() {
        let names_a_write = name_segments(name)
            .iter()
            .any(|segment| WRITE_SEGMENTS.contains(&segment.as_str()));
        if names_a_write
            || LANE_ENTRY_POINTS.contains(&name.as_str())
            || WRITER_CONNECTION_OWNERS.contains(&name.as_str())
        {
            continue;
        }
        let (lanes, unresolved) = model.lanes_reachable(name);
        for (lane, via) in lanes.iter().filter(|(lane, _)| lane.is_writer()) {
            out.push(format!("fn {name}: {} via {via}", lane.label()));
        }
        out.extend(unresolved.iter().map(|via| format!("fn {name}: {via}")));
    }
    out
}

fn search_store_model() -> (RouteModel, Vec<String>) {
    store_model(&["search"])
}

fn store_model(below: &[&str]) -> (RouteModel, Vec<String>) {
    let repo = root();
    let mut dir = repo
        .join("crates")
        .join("storage-sqlite")
        .join("src")
        .join("store");
    dir.extend(below);
    let mut sources = Vec::new();
    let mut paths = Vec::new();
    for file in rust_files(&dir) {
        let rel = relative(&file, &repo);
        sources.push((rel, fs::read_to_string(&file).unwrap()));
    }
    crate::support::exclude_test_modules(&mut sources);
    for (rel, _) in &sources {
        paths.push(rel.clone());
    }
    assert!(
        paths.len() >= 10,
        "expected the full search store under crates/storage-sqlite/src/store/search, got {paths:?}"
    );
    (RouteModel::from_sources(&sources), paths)
}

/// QR-G1: writer-reaching store method names over the full store, from the
/// same lane model the BE-R5 read-route tests use.
pub(crate) fn writer_reaching_store_names() -> BTreeSet<String> {
    let (model, _) = store_model(&[]);
    model.writer_reaching_names()
}

fn fixture_model(sources: &[&str]) -> RouteModel {
    let pairs: Vec<(String, String)> = sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            (
                format!("crates/storage-sqlite/src/store/search/fixture-{index}.rs"),
                (*source).to_string(),
            )
        })
        .collect();
    RouteModel::from_sources(&pairs)
}

fn violations_for(model: &RouteModel, fn_name: &str) -> Vec<String> {
    model
        .writer_violations()
        .into_iter()
        .filter(|violation| violation.starts_with(&format!("fn {fn_name}:")))
        .collect()
}

#[test]
fn r5_search_store_read_routes_never_reach_writer_lane() {
    let (model, paths) = search_store_model();
    let violations = model.writer_violations();
    assert!(
        violations.is_empty(),
        "BE-R5: read-named search routes must stay on StoreLane::Read \
         ({} files scanned):\n{}",
        paths.len(),
        violations.join("\n")
    );
}

#[test]
fn r5_every_writer_route_in_the_store_names_a_write() {
    let (model, paths) = store_model(&[]);
    let violations = unnamed_writer_routes(&model);
    assert!(
        violations.is_empty(),
        "BE-R5: move reads to call_read/call_search_read, or name the write \
         ({} files scanned):\n{}",
        paths.len(),
        violations.join("\n")
    );
    for name in WRITER_CONNECTION_OWNERS {
        assert!(
            model.sites.contains_key(*name),
            "stale WRITER_CONNECTION_OWNERS entry {name}"
        );
    }
}

#[test]
fn r5_seeded_unregistered_name_on_the_writer_lane_fails() {
    let model = fixture_model(&[
        "impl S { fn snapshot_view(&self, job: Job) { self.call(job); } }",
        "impl S { fn glance(&self, job: Job) { self.call_read(job); } }",
        // The second definition of a name is merged, not skipped.
        "impl T { fn glance(&self, job: Job) { self.call_background(job); } }",
        "impl S { fn store_mark_seen(&self, job: Job) { self.call(job); } }",
    ]);
    let violations = unnamed_writer_routes(&model);
    assert_eq!(violations.len(), 2, "{violations:?}");
    assert!(violations[0].starts_with("fn glance: StoreLane::WriteBackground"));
    assert!(violations[1].starts_with("fn snapshot_view: StoreLane::WriteForeground"));
}

#[test]
fn r5_seeded_indirect_and_path_form_writer_routes_fail() {
    for source in [
        "fn glance(store: &S) { jobs::claim_next(store); } fn claim_next(s: &S) { s.call(job); }",
        "fn glance(store: &S) { store.claim_next(); } impl S { fn claim_next(&self) { self.call(job); } }",
        "impl S { fn glance(&self) { Self::call(self, job); } }",
        "impl S { fn glance(&self) { SqliteTransferStore::call_background(self, job); } }",
        "impl S { fn glance(&self) { S::dispatch(self, StoreLane::WriteForeground, job); } }",
        "impl S { fn glance(&self) { self.dispatch(lane_for(self), job); } }",
        "impl S { fn glance(&self) { S::dispatch(self, lane_for(self), job); } }",
    ] {
        let violations = unnamed_writer_routes(&fixture_model(&[source]));
        assert!(
            violations.iter().any(|v| v.starts_with("fn glance: ")),
            "{source}: {violations:?}"
        );
    }
    let read =
        "impl S { fn glance(&self) { S::dispatch(self, StoreLane::Read, job); rows::load(c); } }";
    assert!(unnamed_writer_routes(&fixture_model(&[read])).is_empty());
}

#[test]
fn r5_search_read_route_coverage_and_purity() {
    let (model, _) = search_store_model();

    // store_query_*, store_children/entry and the trait wrappers must exist,
    // be classified read-named and route transitively to the read lane.
    for name in [
        "store_query_page",
        "store_query_generations",
        "store_query_generations_sorted",
        "store_children",
        "store_entry",
        "store_entries_by_ids",
        "store_preview_children",
        "store_folder_stats",
        "store_folder_coverage",
        "store_facet_entries",
        "store_facet_page",
        "store_sibling_names",
        "store_names_taken",
        "store_history_list",
        "store_status",
        "list_directory_entries",
        "query_page",
        "query_generations",
        "query_generations_sorted",
        "children",
        "entry",
        "entries_by_ids",
        "sibling_names",
        "names_taken",
        "folder_stats",
        "folder_coverage",
        "facet_page",
        "preview_children",
        "history_list",
        "status",
    ] {
        assert!(
            model.sites.contains_key(name),
            "search store must define {name} inside crates/storage-sqlite/src/store/search"
        );
        assert!(
            is_read_named(name),
            "scanner must classify {name} as read-named"
        );
        let (lanes, unresolved) = model.lanes_reachable(name);
        assert!(
            unresolved.is_empty(),
            "{name} must not dispatch an unresolved lane: {unresolved:?}"
        );
        assert!(
            lanes.iter().all(|(lane, _)| *lane == Lane::Read),
            "{name} must stay on the read lane, got {lanes:?}"
        );
        assert!(
            lanes.iter().any(|(lane, _)| *lane == Lane::Read),
            "{name} must route through a read-lane entry point (call_search_read / \
             call_read / dispatch(StoreLane::Read)), got {lanes:?}"
        );
    }

    // fetch/lookup/query helpers borrow a connection and never dispatch a lane.
    for name in [
        "fetch_fts_candidates",
        "fetch_name_index_candidates",
        "lookup_node",
        "load_bounded_candidates",
        "search_status",
        "search_query_page",
        "execute_page_query",
        "resolve_location_labels",
    ] {
        assert!(
            model.sites.contains_key(name),
            "search store must define helper {name}"
        );
        assert!(
            is_read_named(name),
            "scanner must classify helper {name} as read-named"
        );
        let (lanes, unresolved) = model.lanes_reachable(name);
        assert!(
            lanes.is_empty() && unresolved.is_empty(),
            "helper {name} must be lane-free over a borrowed connection, got {lanes:?} {unresolved:?}"
        );
    }

    // Write routes must not be mistaken for reads (negative naming fixtures).
    for name in [
        "store_insert_batch",
        "store_commit_build_page",
        "store_mark_folder_coverage",
        "store_mark_generation_folder_coverage",
        "store_apply_active_patches",
        "store_purge_internal_staging",
        "store_history_record",
        "store_history_clear",
        "store_begin_generation",
        "store_activate_generation",
        "store_fail_generation",
        "store_clear_account",
        "call_search",
        "call_search_read",
    ] {
        assert!(
            !is_read_named(name),
            "{name} is a write route or a lane entry point and must not be read-named"
        );
    }
}

#[test]
fn r5_seeded_direct_writer_lane_in_read_routes_fails() {
    let model = fixture_model(&[r#"
impl SqliteTransferStore {
    fn store_query_page(&self, job: Job) { self.call_search(job); }
    fn store_children(&self, job: Job) { self.call(job); }
    fn lookup_hits(&self, job: Job) { self.call_background(job); }
}
"#]);
    for name in ["store_query_page", "store_children", "lookup_hits"] {
        let violations = violations_for(&model, name);
        assert!(
            !violations.is_empty(),
            "direct writer-lane call in read-named {name} must be flagged"
        );
    }
    assert_eq!(model.writer_violations().len(), 3);
}

#[test]
fn r5_seeded_writer_lane_variable_and_alias_fails() {
    // Writer lane held in a local variable.
    let model = fixture_model(&[r#"
use crate::store::StoreLane;
impl SqliteTransferStore {
    fn lookup_hits(&self, job: Job) {
        let lane = StoreLane::WriteForeground;
        self.dispatch(lane, job);
    }
}
"#]);
    let violations = violations_for(&model, "lookup_hits");
    assert!(
        violations
            .iter()
            .any(|violation| violation.contains("StoreLane::WriteForeground")),
        "writer lane via local variable must be flagged: {violations:?}"
    );

    // Same through a `use ... as Lane` alias.
    let model = fixture_model(&[r#"
use crate::store::StoreLane as Lane;
impl SqliteTransferStore {
    fn fetch_candidates(&self, job: Job) {
        let lane = Lane::WriteBackground;
        self.dispatch(lane, job);
    }
}
"#]);
    let violations = violations_for(&model, "fetch_candidates");
    assert!(
        violations
            .iter()
            .any(|violation| violation.contains("StoreLane::WriteBackground")),
        "aliased writer lane via variable must be flagged: {violations:?}"
    );

    // Direct writer-lane argument (no variable) through the alias.
    let model = fixture_model(&[r#"
use crate::store::StoreLane as Lane;
impl SqliteTransferStore {
    fn query_items(&self, job: Job) { self.dispatch(Lane::WriteForeground, job); }
}
"#]);
    assert!(
        !violations_for(&model, "query_items").is_empty(),
        "aliased direct writer lane must be flagged"
    );

    // Writer queue push.
    let model = fixture_model(&[r#"
impl SqliteTransferStore {
    fn query_items(&self, job: Job) { self.queue.push(WriterPriority::Background, job); }
}
"#]);
    assert!(
        !violations_for(&model, "query_items").is_empty(),
        "queue.push(WriterPriority, job) in a read route must be flagged"
    );

    // Unresolvable lane argument counts as a violation.
    let model = fixture_model(&[r#"
impl SqliteTransferStore {
    fn fetch_hits(&self, job: Job) { self.dispatch(lane_for(self.account), job); }
}
"#]);
    let violations = violations_for(&model, "fetch_hits");
    assert!(
        violations
            .iter()
            .any(|violation| violation.contains("unresolved lane")),
        "unresolved dispatch lane must be flagged: {violations:?}"
    );
}

#[test]
fn r5_seeded_transitive_helper_writer_lane_fails() {
    // store_children -> collect_hits (writer lane variable in the helper),
    // defined across two sources of the same model.
    let model = fixture_model(&[
        r#"
impl SqliteTransferStore {
    fn store_children(&self, job: Job) { self.collect_hits(job); }
}
"#,
        r#"
use crate::store::StoreLane;
impl SqliteTransferStore {
    fn collect_hits(&self, job: Job) {
        let lane = StoreLane::WriteBackground;
        self.dispatch(lane, job);
    }
}
"#,
    ]);
    let violations = violations_for(&model, "store_children");
    assert!(
        violations
            .iter()
            .any(|violation| violation.contains("collect_hits")
                && violation.contains("StoreLane::WriteBackground")),
        "transitive helper call reaching the writer lane must be flagged: {violations:?}"
    );

    // Deeper chain: store_query_page -> page_hits -> fetch_page -> call_search.
    let model = fixture_model(&[r#"
impl SqliteTransferStore {
    fn store_query_page(&self, job: Job) { self.page_hits(job); }
    fn page_hits(&self, job: Job) { Self::fetch_page(job); }
    fn fetch_page(job: Job) { STORE.with(|s| s.call_search(job)); }
}
"#]);
    assert!(
        !violations_for(&model, "store_query_page").is_empty(),
        "multi-hop transitive writer lane must be flagged"
    );
}

#[test]
fn r5_seeded_clean_read_routes_pass() {
    let model = fixture_model(&[r#"
use crate::store::StoreLane;
impl SqliteTransferStore {
    fn store_query_page(&self, job: Job) { self.call_search_read(job); }
    fn store_children(&self, job: Job) { self.call_read(job); }
    fn lookup_hits(&self, job: Job) {
        let lane = StoreLane::Read;
        self.dispatch(lane, job);
    }
    fn fetch_candidates(&self, job: Job) { self.page_hits(job); }
    fn page_hits(&self, job: Job) { self.call_search_read(job); }
    fn query_via_literal(&self, job: Job) { self.dispatch(StoreLane::Read, job); }
    // Write routes may reach the writer lane.
    fn store_mark_folder_coverage(&self, job: Job) { self.call_search(job); }
    fn store_commit_build_page(&self, job: Job) { self.call_search_background(job); }
    fn store_insert_batch(&self, job: Job) { let lane = StoreLane::WriteForeground; self.dispatch(lane, job); }
}
fn fetch_rows(conn: &rusqlite::Connection) -> Result<u64, rusqlite::Error> {
    conn.query_row("SELECT COUNT(1) FROM search_index_entries", [], |row| row.get(0))
}
// Lane entry points themselves are primitives, not routes.
impl SqliteTransferStore {
    fn call_search<T>(&self, job: Job) -> T { self.dispatch(StoreLane::WriteForeground, job) }
    fn call_search_read<T>(&self, job: Job) -> T { self.dispatch(StoreLane::Read, job) }
}
"#]);
    let violations = model.writer_violations();
    assert!(
        violations.is_empty(),
        "clean read routes and write routes must not be flagged, got:\n{}",
        violations.join("\n")
    );
}

#[test]
fn r5_read_name_semantics_cover_search_vocabulary() {
    for name in [
        "store_query_page",
        "store_query_generations_sorted",
        "store_children",
        "store_entry",
        "store_entries_by_ids",
        "query_page",
        "lookup_node",
        "fetch_fts_candidates",
        "list_directory_entries",
        "sibling_names",
        "names_taken",
        "store_names_taken",
    ] {
        assert!(is_read_named(name), "{name} must be read-named");
    }
    for name in [
        "store_commit_build_page",
        "store_activate_generation",
        "store_mark_folder_coverage",
        "upsert_entry_in_tx",
        "delete_subtree_in_tx",
        "dispatch",
        "call_search_read",
        "write_page",
    ] {
        assert!(
            !is_read_named(name),
            "{name} must not be read-named (write route or entry point)"
        );
    }
}

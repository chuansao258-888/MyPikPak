#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! BE-R1..BE-R10 hard gates (plan `docs/plans/backend-foundation.md` section R).
//!
//! Every rule scans non-test `crates/*/src` with `syn` (same file walker and
//! `cfg(test)` helpers as `architecture_boundaries.rs`, via `tests/support`).
//! Today's sites are frozen in `backend_foundation_allowlist.json`; the list
//! only shrinks. Added sites fail, stale entries fail, wrong categories fail.
//! Regeneration (after merges, with explicit orchestrator action):
//! `MYPIKPAK_REGEN_BEF_ALLOWLIST=1 cargo test -p mypikpak-desktop --test backend_foundation -- --ignored regenerate_allowlist --exact`.

#[path = "support/control_guard.rs"]
mod control_guard;
#[path = "support/coverage.rs"]
mod coverage;
#[path = "support/db_wait_guard.rs"]
mod db_wait_guard;
#[path = "support/ignored_tests.rs"]
mod ignored_tests;
#[path = "support/lint_scope.rs"]
mod lint_scope;
#[path = "support/read_routes.rs"]
mod read_routes;
#[path = "support/subtitle_ai_guard.rs"]
mod subtitle_ai_guard;
#[path = "support/mod.rs"]
mod support;

use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::Path,
    sync::{Mutex, OnceLock},
};
use support::{attr_is_command, is_cfg_test, root, rust_files};
use syn::{
    Attribute, BinOp, Expr, Item, Lit, Member, Pat, Type,
    visit::{self, Visit},
};

const CRATES: &[&str] = &[
    "domain",
    "core",
    "provider-fake",
    "provider-pikpak",
    "scrape",
    "storage-sqlite",
    "desktop",
    "cli",
    "gates",
];

const R1: &str = "BE-R1";
const R2: &str = "BE-R2";
const R3: &str = "BE-R3";
const R4: &str = "BE-R4";
const R5: &str = "BE-R5";
const R6: &str = "BE-R6";
const R7: &str = "BE-R7";
const R9: &str = "BE-R9";
const R10: &str = "BE-R10";
/// Ruling LC-9 (docs/plans/live-check-round-015.md): an event names its window.
const LC9: &str = "LC-9";

const ALLOWLIST_REL: &str = "crates/desktop/tests/backend_foundation_allowlist.json";
const INVENTORY_REL: &str = "crates/desktop/tests/fixtures/bef_retry_inventory.json";

const PROTOCOL_STATUS_PATHS: &[&str] = &[
    "crates/provider-pikpak/src/ops/download.rs",
    "crates/provider-pikpak/src/ops/media_content.rs",
    "crates/provider-pikpak/src/ops/media_parallel.rs",
    "crates/provider-pikpak/src/ops/drive_thumbs.rs",
    "crates/provider-pikpak/src/transport/content_http.rs",
    "crates/provider-pikpak/src/transport/oss.rs",
    "crates/desktop/src/wiring/stream_proxy.rs",
    "crates/provider-pikpak/src/proxy_probe.rs",
];

const OWNER_PATHS: &[&str] = &[
    "crates/storage-sqlite/src/store/mod.rs",
    "crates/desktop/src/platform/clipboard_listener.rs",
    "crates/desktop/src/platform/power.rs",
    "crates/desktop/src/platform/thumbnail_cache.rs",
];

fn is_owner_path(path: &str) -> bool {
    OWNER_PATHS.contains(&path) || path.starts_with("crates/desktop/src/platform/mpv/")
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Finding {
    rule: &'static str,
    path: String,
    snippet: String,
    hash: String,
    function: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AllowEntry {
    rule: String,
    path: String,
    snippet_hash: String,
    snippet: String,
    reason: String,
    category: String,
    consent: String,
}

fn norm_snippet(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn site_hash(snippet: &str) -> String {
    let normalized = norm_snippet(snippet);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in normalized.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn expected_category(rule: &str, path: &str) -> &'static str {
    match rule {
        R1 if PROTOCOL_STATUS_PATHS.contains(&path) => "protocol-status",
        R4 if is_owner_path(path) => "owner",
        _ => "stock-freeze",
    }
}

fn entry_help(rule: &str) -> &'static str {
    match rule {
        R1 => {
            "BE-R1: use domain::http::{ErrorSignal, HttpClass, classify_http(&ErrorSignal, write)}; provider transport and scrape::http map HttpClass -> DomainError in one mapper each (protocol range logic stays under category protocol-status)"
        }
        R2 => {
            "BE-R2: use domain::retry::RetryPolicy + core::shared::retry::run_retry(policy, sleeper, op, classify) or core::retry::{sleep_blocking, pump_for}; external-stop loops are named pollers under BE-R4 (F7)"
        }
        R3 => {
            "BE-R3: every #[tauri::command] starts with desktop::ipc::command::require_scope(window, WindowScope, ..) and returns through run_blocking(f), timed_command(state, op, map, fut) or timed_command_sync(state, op, map, body); no raw spawn_blocking or map_err(|_| IpcError)"
        }
        R4 => {
            "BE-R4: use core::shared::tasks::{TaskRegistry::spawn(name, TaskScope, fut), spawn_poller(name, scope, PollSpec { interval, idle_stop }, tick), cancel_scope, shutdown}; OS-thread owners register a handle"
        }
        R5 => {
            "BE-R5: SQL lives only in crates/storage-sqlite/src; route access through SqliteTransferStore::dispatch(StoreLane::{Read, WriteForeground, WriteBackground}, job); read-named methods use StoreLane::Read; Connection::open* only in store/mod.rs and the read_boot_* boot read"
        }
        R6 => {
            "BE-R6: log via desktop::platform::diag::log_event / diag_event! with DiagEvent { op, code, elapsed_ms, fields } and file_log::sanitize_log_text; provider logs use the provider_pikpak::diag ring (F3); no println!/eprintln!/dbg! in src"
        }
        R7 => {
            "BE-R7: use the Clock port (desktop platform/clock.rs, provider_pikpak::platform::{clock, random}), core::shared::clock::monotonic_now and core::shared::ids::{new_id, random_tag, new_operation_id}; no wall-clock/monotonic reads or ad-hoc id helpers"
        }
        R9 => {
            "BE-R9: use domain::http::ClientPolicy and the single factories provider_pikpak::transport::planes::Planes::from_policies / scrape::http::client_from_policy"
        }
        R10 => {
            "BE-R10: name limits and durations in domain::limits (or a per-crate policy module) instead of literal durations / limit arguments"
        }
        LC9 => {
            "LC-9: send events with tauri::Emitter::emit_to(<window label>, event, payload); in Tauri 2 emit / emit_filter / EventTarget::Any reach the page of every window"
        }
        _ => "unknown BE rule",
    }
}

fn push_finding(
    findings: &mut Vec<Finding>,
    path: &str,
    function: &str,
    occ: &mut HashMap<(String, String), usize>,
    rule: &'static str,
    base: String,
) {
    let key = (format!("{rule}|{path}"), base.clone());
    let count = occ.entry(key).or_insert(0);
    *count += 1;
    let snippet = if *count == 1 {
        base
    } else {
        format!("{base} #{}", *count)
    };
    let snippet = norm_snippet(&snippet);
    let hash = site_hash(&snippet);
    findings.push(Finding {
        rule,
        path: path.to_string(),
        snippet,
        hash,
        function: function.to_string(),
    });
}

// ---------------------------------------------------------------------------
// Parsed non-test source
// ---------------------------------------------------------------------------

fn sources() -> &'static [(String, String)] {
    static FILES: OnceLock<Vec<(String, String)>> = OnceLock::new();
    FILES.get_or_init(|| {
        let root = root();
        let mut files = Vec::new();
        for krate in CRATES {
            let dir = root.join("crates").join(krate).join("src");
            for file in rust_files(&dir) {
                let rel = support::relative(&file, &root);
                let source = fs::read_to_string(&file).unwrap();
                files.push((rel, source));
            }
        }
        support::exclude_test_modules(&mut files);
        files
    })
}

fn parse_non_test(rel: &str, source: &str) -> Option<syn::File> {
    let ast = syn::parse_file(source).unwrap_or_else(|error| panic!("parse {rel}: {error}"));
    if support::has_inner_cfg_test(&ast) {
        None
    } else {
        Some(ast)
    }
}

// ---------------------------------------------------------------------------
// Plan-named entry points exempt per rule (F01)
// ---------------------------------------------------------------------------

const ENTRY_PATHS: &[(&str, &str)] = &[
    (R1, "crates/domain/src/http.rs"),
    (R1, "crates/provider-pikpak/src/transport/classify.rs"),
    (R1, "crates/scrape/src/http.rs"),
    (R2, "crates/domain/src/retry.rs"),
    (R2, "crates/core/src/shared/retry.rs"),
    (R2, "crates/core/src/retry.rs"),
    (R2, "crates/provider-pikpak/src/transport/sleeper.rs"),
    (R4, "crates/core/src/shared/tasks.rs"),
    (R4, "crates/core/src/tasks.rs"),
    (R4, "crates/desktop/src/wiring/mod.rs"),
    (R7, "crates/desktop/src/platform/clock.rs"),
    (R7, "crates/provider-pikpak/src/platform/clock.rs"),
    (R7, "crates/provider-pikpak/src/platform/random.rs"),
    (R7, "crates/core/src/shared/clock.rs"),
    (R7, "crates/core/src/shared/ids.rs"),
    (R7, "crates/storage-sqlite/src/store/mod.rs"),
    (R9, "crates/provider-pikpak/src/transport/planes/client.rs"),
    (R9, "crates/scrape/src/http.rs"),
    (R10, "crates/domain/src/limits.rs"),
    (R10, "crates/core/src/limits.rs"),
    (R10, "crates/provider-fake/src/limits.rs"),
    (R10, "crates/desktop/src/limits.rs"),
    (R10, "crates/provider-pikpak/src/transport/tuning.rs"),
    (R10, "crates/domain/src/retry_policy.rs"),
];

fn is_entry_path(rule: &str, path: &str) -> bool {
    ENTRY_PATHS.iter().any(|(entry_rule, entry_path)| {
        *entry_rule == rule
            && if entry_path.ends_with('/') {
                path.starts_with(entry_path)
            } else {
                path == *entry_path
            }
    })
}

// ---------------------------------------------------------------------------
// Per-file `use` alias map (F02, F07)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct ImportMap {
    map: HashMap<String, Vec<String>>,
}

impl ImportMap {
    fn build(ast: &syn::File) -> Self {
        struct UseCollector<'a> {
            map: &'a mut HashMap<String, Vec<String>>,
        }
        impl<'ast> Visit<'ast> for UseCollector<'_> {
            fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
                let mut prefix = Vec::new();
                collect_use_tree(&item.tree, &mut prefix, self.map);
                visit::visit_item_use(self, item);
            }
        }
        let mut map = HashMap::new();
        let mut collector = UseCollector { map: &mut map };
        collector.visit_file(ast);
        Self { map }
    }

    fn resolve_segments(&self, segs: &[String]) -> Vec<String> {
        let Some(first) = segs.first() else {
            return Vec::new();
        };
        if let Some(target) = self.map.get(first) {
            let mut out = target.clone();
            out.extend_from_slice(&segs[1..]);
            out
        } else {
            segs.to_vec()
        }
    }

    fn resolve_path(&self, path: &syn::Path) -> Vec<String> {
        self.resolve_segments(&segments(path))
    }

    fn alias_targets(&self) -> impl Iterator<Item = (&String, &Vec<String>)> {
        self.map.iter()
    }
}

fn collect_use_tree(
    tree: &syn::UseTree,
    prefix: &mut Vec<String>,
    map: &mut HashMap<String, Vec<String>>,
) {
    match tree {
        syn::UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            collect_use_tree(&path.tree, prefix, map);
            prefix.pop();
        }
        syn::UseTree::Name(name) => {
            let ident = name.ident.to_string();
            if ident == "self" {
                if let Some(last) = prefix.last() {
                    map.insert(last.clone(), prefix.clone());
                }
            } else if !prefix.is_empty() {
                let mut target = prefix.clone();
                target.push(ident);
                // keep the last-segment binding; e.g. `use a::b::c` -> c -> a::b::c
                map.insert(last_segment(&target), target);
            } else {
                map.insert(ident.clone(), vec![ident]);
            }
        }
        syn::UseTree::Rename(rename) => {
            let ident = rename.ident.to_string();
            let alias = rename.rename.to_string();
            if alias == "_" {
                return;
            }
            let mut target = prefix.clone();
            if ident == "self" {
                map.insert(alias, target);
            } else {
                target.push(ident);
                map.insert(alias, target);
            }
        }
        syn::UseTree::Glob(_) => {}
        syn::UseTree::Group(group) => {
            for item in &group.items {
                collect_use_tree(item, prefix, map);
            }
        }
    }
}

fn last_segment(segments: &[String]) -> String {
    segments.last().cloned().unwrap_or_default()
}

// ---------------------------------------------------------------------------
// AST key helpers
// ---------------------------------------------------------------------------

fn segments(path: &syn::Path) -> Vec<String> {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect()
}

fn joined(path: &syn::Path) -> String {
    segments(path).join("::")
}

fn member_name(member: &Member) -> String {
    match member {
        Member::Named(ident) => ident.to_string(),
        Member::Unnamed(index) => index.index.to_string(),
    }
}

fn op_str(op: &BinOp) -> &'static str {
    match op {
        BinOp::Eq(_) => "==",
        BinOp::Ne(_) => "!=",
        BinOp::Lt(_) => "<",
        BinOp::Le(_) => "<=",
        BinOp::Gt(_) => ">",
        BinOp::Ge(_) => ">=",
        BinOp::And(_) => "&&",
        BinOp::Or(_) => "||",
        BinOp::Add(_) => "+",
        BinOp::Sub(_) => "-",
        BinOp::Mul(_) => "*",
        BinOp::Div(_) => "/",
        BinOp::Rem(_) => "%",
        BinOp::BitAnd(_) => "&",
        BinOp::BitOr(_) => "|",
        BinOp::BitXor(_) => "^",
        BinOp::Shl(_) => "<<",
        BinOp::Shr(_) => ">>",
        _ => "?",
    }
}

fn unary_op_str(op: &syn::UnOp) -> &'static str {
    match op {
        syn::UnOp::Deref(_) => "*",
        syn::UnOp::Not(_) => "!",
        syn::UnOp::Neg(_) => "-",
        _ => "?",
    }
}

fn type_key(ty: &Type) -> String {
    match ty {
        Type::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string())
            .unwrap_or_else(|| "_".into()),
        _ => "_".into(),
    }
}

fn expr_key(expr: &Expr) -> String {
    match expr {
        Expr::Path(path) => joined(&path.path),
        Expr::Lit(lit) => match &lit.lit {
            Lit::Str(text) => format!("{:?}", text.value()),
            Lit::Int(value) => value.base10_digits().to_string(),
            Lit::Float(value) => value.base10_digits().to_string(),
            Lit::Bool(value) => value.value.to_string(),
            _ => "_".into(),
        },
        Expr::Field(field) => format!("{}.{}", expr_key(&field.base), member_name(&field.member)),
        Expr::MethodCall(call) => format!(
            "{}.{}({})",
            expr_key(&call.receiver),
            call.method,
            call.args.iter().map(expr_key).collect::<Vec<_>>().join(",")
        ),
        Expr::Call(call) => format!(
            "{}({})",
            expr_key(&call.func),
            call.args.iter().map(expr_key).collect::<Vec<_>>().join(",")
        ),
        Expr::Paren(paren) => expr_key(&paren.expr),
        Expr::Group(group) => expr_key(&group.expr),
        Expr::Unary(unary) => format!("{}{}", unary_op_str(&unary.op), expr_key(&unary.expr)),
        Expr::Reference(reference) => format!("&{}", expr_key(&reference.expr)),
        Expr::Range(range) => format!(
            "{}..{}",
            range.start.as_deref().map(expr_key).unwrap_or_default(),
            range.end.as_deref().map(expr_key).unwrap_or_default()
        ),
        Expr::Binary(binary) => format!(
            "{} {} {}",
            expr_key(&binary.left),
            op_str(&binary.op),
            expr_key(&binary.right)
        ),
        Expr::Macro(mac) => format!("{}!(..)", joined(&mac.mac.path)),
        Expr::Cast(cast) => format!("{} as {}", expr_key(&cast.expr), type_key(&cast.ty)),
        Expr::Index(index) => format!("{}[{}]", expr_key(&index.expr), expr_key(&index.index)),
        Expr::If(_) => "if".into(),
        Expr::Match(_) => "match".into(),
        Expr::Closure(_) => "|..|".into(),
        Expr::Block(_) => "{..}".into(),
        Expr::Await(_) => "..await".into(),
        Expr::Try(_) => "..?".into(),
        _ => "_".into(),
    }
}

fn int_lit_value(expr: &Expr) -> Option<u64> {
    match expr {
        Expr::Lit(lit) => match &lit.lit {
            Lit::Int(value) => value
                .base10_parse::<u64>()
                .ok()
                .or_else(|| value.base10_digits().replace('_', "").parse().ok()),
            _ => None,
        },
        Expr::Paren(paren) => int_lit_value(&paren.expr),
        Expr::Group(group) => int_lit_value(&group.expr),
        _ => None,
    }
}

fn http_status_lit(expr: &Expr) -> bool {
    int_lit_value(expr).is_some_and(|value| (100..=599).contains(&value))
}

fn range_http(expr: &Expr) -> bool {
    match expr {
        Expr::Paren(paren) => range_http(&paren.expr),
        Expr::Group(group) => range_http(&group.expr),
        Expr::Reference(reference) => range_http(&reference.expr),
        Expr::Range(range) => {
            let start = range.start.as_deref().and_then(int_lit_value);
            let end = range.end.as_deref().and_then(int_lit_value);
            match (start, end) {
                (Some(start), Some(end)) => {
                    (100..=599).contains(&start) || (100..=599).contains(&end)
                }
                (Some(start), None) => (100..=599).contains(&start),
                _ => false,
            }
        }
        _ => false,
    }
}

fn status_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "status"
        || lower.ends_with("_status")
        || lower == "status_code"
        || lower.ends_with("_status_code")
}

fn status_like_with(expr: &Expr, locals: &BTreeSet<String>) -> bool {
    match expr {
        Expr::Paren(paren) => status_like_with(&paren.expr, locals),
        Expr::Group(group) => status_like_with(&group.expr, locals),
        Expr::Reference(reference) => status_like_with(&reference.expr, locals),
        Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Deref(_)) => {
            status_like_with(&unary.expr, locals)
        }
        Expr::Try(inner) => status_like_with(&inner.expr, locals),
        Expr::Await(inner) => status_like_with(&inner.base, locals),
        Expr::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| {
                let name = segment.ident.to_string();
                status_name(&name) || locals.contains(&name)
            })
            .unwrap_or(false),
        Expr::Field(field) => {
            let name = member_name(&field.member).to_ascii_lowercase();
            name == "status" || name.ends_with("_status")
        }
        Expr::MethodCall(call) => {
            if call.method == "status" || call.method == "status_code" || call.method == "as_u16" {
                true
            } else if matches!(
                call.method.to_string().as_str(),
                "unwrap" | "expect" | "clone"
            ) {
                status_like_with(&call.receiver, locals)
            } else {
                false
            }
        }
        Expr::Cast(cast) => status_like_with(&cast.expr, locals),
        _ => false,
    }
}

fn collect_status_pat(pat: &Pat, locals: &mut BTreeSet<String>) {
    match pat {
        Pat::Ident(ident) => {
            locals.insert(ident.ident.to_string());
        }
        Pat::Type(typed) => collect_status_pat(&typed.pat, locals),
        Pat::Tuple(tuple) => {
            for elem in &tuple.elems {
                collect_status_pat(elem, locals);
            }
        }
        Pat::Reference(reference) => collect_status_pat(&reference.pat, locals),
        Pat::Paren(paren) => collect_status_pat(&paren.pat, locals),
        Pat::TupleStruct(tuple) => {
            for elem in &tuple.elems {
                collect_status_pat(elem, locals);
            }
        }
        _ => {}
    }
}

fn pat_has_status_struct_http(pat: &Pat) -> bool {
    match pat {
        Pat::Struct(structure) => {
            structure.fields.iter().any(|field| {
                let name = member_name(&field.member).to_ascii_lowercase();
                (name == "status" || name.ends_with("_status")) && pat_has_http_lit(&field.pat)
            }) || structure
                .fields
                .iter()
                .any(|field| pat_has_status_struct_http(&field.pat))
        }
        Pat::TupleStruct(tuple) => tuple.elems.iter().any(pat_has_status_struct_http),
        Pat::Or(or) => or.cases.iter().any(pat_has_status_struct_http),
        Pat::Reference(reference) => pat_has_status_struct_http(&reference.pat),
        Pat::Paren(paren) => pat_has_status_struct_http(&paren.pat),
        Pat::Ident(ident) => ident
            .subpat
            .as_ref()
            .is_some_and(|(_, inner)| pat_has_status_struct_http(inner)),
        _ => false,
    }
}

fn numeric_arg(args: &syn::punctuated::Punctuated<Expr, syn::Token![,]>) -> bool {
    args.iter().any(|arg| {
        int_lit_value(arg).is_some()
            || matches!(arg, Expr::Lit(lit) if matches!(lit.lit, Lit::Float(_)))
    })
}

struct NumericProbe {
    found: bool,
}

impl<'ast> Visit<'ast> for NumericProbe {
    fn visit_expr(&mut self, expr: &'ast Expr) {
        if let Expr::Lit(lit) = expr
            && matches!(lit.lit, Lit::Int(_) | Lit::Float(_))
        {
            self.found = true;
        }
        visit::visit_expr(self, expr);
    }
}

fn expr_has_numeric(expr: &Expr) -> bool {
    let mut probe = NumericProbe { found: false };
    probe.visit_expr(expr);
    probe.found
}

fn macro_tokens_compact(mac: &syn::Macro) -> String {
    mac.tokens
        .to_string()
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect()
}

/// The names inside a macro, where nothing is parsed; texts are left out.
fn macro_words(mac: &syn::Macro) -> Vec<String> {
    strip_string_literals(&mac.tokens.to_string())
        .split(|sign: char| !(sign.is_alphanumeric() || sign == '_'))
        .map(str::to_owned)
        .collect()
}

fn contains_http_number(text: &str) -> bool {
    let mut digits = String::new();
    for character in text.chars() {
        if character.is_ascii_digit() {
            digits.push(character);
        } else if character == '_' && !digits.is_empty() {
            continue;
        } else if !digits.is_empty() {
            if let Ok(value) = digits.parse::<u64>()
                && (100..=599).contains(&value)
            {
                return true;
            }
            digits.clear();
        }
    }
    if let Ok(value) = digits.parse::<u64>()
        && (100..=599).contains(&value)
    {
        return true;
    }
    false
}

fn pat_has_http_lit(pat: &Pat) -> bool {
    match pat {
        Pat::Lit(lit) => {
            matches!(&lit.lit, Lit::Int(value) if value.base10_parse::<u64>().is_ok_and(|v| (100..=599).contains(&v)))
        }
        Pat::Range(range) => {
            let start = range.start.as_deref().and_then(int_lit_value);
            let end = range.end.as_deref().and_then(int_lit_value);
            start.is_some_and(|v| (100..=599).contains(&v))
                || end.is_some_and(|v| (100..=599).contains(&v))
        }
        Pat::Or(or) => or.cases.iter().any(pat_has_http_lit),
        Pat::Reference(reference) => pat_has_http_lit(&reference.pat),
        Pat::Paren(paren) => pat_has_http_lit(&paren.pat),
        Pat::TupleStruct(tuple) => tuple.elems.iter().any(pat_has_http_lit),
        Pat::Struct(structure) => structure
            .fields
            .iter()
            .any(|field| pat_has_http_lit(&field.pat)),
        _ => false,
    }
}

fn pat_is_status_variant_with_http(pat: &Pat) -> bool {
    match pat {
        Pat::Path(path) => path.path.segments.last().is_some_and(|segment| {
            let name = segment.ident.to_string().to_ascii_lowercase();
            name == "status"
        }),
        Pat::TupleStruct(tuple) => {
            let last = tuple
                .path
                .segments
                .last()
                .map(|segment| segment.ident.to_string().to_ascii_lowercase())
                .unwrap_or_default();
            (last == "status" && tuple.elems.iter().any(pat_has_http_lit))
                || tuple.elems.iter().any(pat_is_status_variant_with_http)
        }
        Pat::Struct(structure) => {
            let last = structure
                .path
                .segments
                .last()
                .map(|segment| segment.ident.to_string().to_ascii_lowercase())
                .unwrap_or_default();
            last == "status"
                || structure
                    .fields
                    .iter()
                    .any(|field| pat_is_status_variant_with_http(&field.pat))
        }
        Pat::Or(or) => or.cases.iter().any(pat_is_status_variant_with_http),
        Pat::Reference(reference) => pat_is_status_variant_with_http(&reference.pat),
        Pat::Paren(paren) => pat_is_status_variant_with_http(&paren.pat),
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// General scanner (R1, R2, R4, R5, R6, R7, R9, R10)
// ---------------------------------------------------------------------------

const LOOP_POLICY_KEYWORDS: &[&str] = &[
    "retry", "attempt", "backoff", "delay", "jitter", "wait", "poll", "interval", "timeout",
    "pause", "budget", "resend", "tries", "sleep", "max", "min", "cap", "spacing", "elapsed",
];

fn is_const_style(name: &str) -> bool {
    name.len() >= 3
        && name
            .chars()
            .any(|character| character.is_ascii_alphabetic())
        && name.chars().all(|character| {
            character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
        })
}

struct LoopProbe<'a> {
    imports: &'a ImportMap,
    sleep: bool,
    sleep_calls: BTreeSet<String>,
    policy_refs: BTreeSet<String>,
    numbers: BTreeSet<String>,
}

impl<'a> LoopProbe<'a> {
    fn new(imports: &'a ImportMap) -> Self {
        Self {
            imports,
            sleep: false,
            sleep_calls: BTreeSet::new(),
            policy_refs: BTreeSet::new(),
            numbers: BTreeSet::new(),
        }
    }

    fn note_ref(&mut self, name: &str) {
        let lower = name.to_ascii_lowercase();
        if LOOP_POLICY_KEYWORDS
            .iter()
            .any(|keyword| lower.contains(keyword))
            || is_const_style(name)
        {
            self.policy_refs.insert(name.to_string());
        }
    }
}

impl<'ast> Visit<'ast> for LoopProbe<'_> {
    fn visit_expr_loop(&mut self, _item: &'ast syn::ExprLoop) {}
    fn visit_expr_for_loop(&mut self, _item: &'ast syn::ExprForLoop) {}
    fn visit_expr_while(&mut self, _item: &'ast syn::ExprWhile) {}

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if let Expr::Lit(lit) = expr {
            match &lit.lit {
                Lit::Int(value) => {
                    self.numbers
                        .insert(value.base10_digits().replace('_', "").to_string());
                }
                Lit::Float(value) => {
                    self.numbers
                        .insert(value.base10_digits().replace('_', "").to_string());
                }
                _ => {}
            }
        }
        visit::visit_expr(self, expr);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        if matches!(
            method.as_str(),
            "sleep" | "sleep_until" | "park_timeout" | "park_timeout_ms"
        ) {
            self.sleep = true;
            let args = call.args.iter().map(expr_key).collect::<Vec<_>>().join(",");
            self.sleep_calls
                .insert(format!("{}.{method}({args})", expr_key(&call.receiver)));
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let resolved = self.imports.resolve_path(&path.path);
            let last = resolved.last().cloned().unwrap_or_default();
            if matches!(
                last.as_str(),
                "sleep" | "sleep_until" | "park_timeout" | "park_timeout_ms"
            ) {
                self.sleep = true;
                let args = call.args.iter().map(expr_key).collect::<Vec<_>>().join(",");
                self.sleep_calls
                    .insert(format!("{}({args})", resolved.join("::")));
            }
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_macro(&mut self, mac: &'ast syn::ExprMacro) {
        let text = mac.mac.tokens.to_string().to_ascii_lowercase();
        if text.contains("sleep") || text.contains("park_timeout") {
            self.sleep = true;
            let compact = macro_tokens_compact(&mac.mac);
            let preview: String = compact.chars().take(64).collect();
            let name = joined(&mac.mac.path);
            self.sleep_calls.insert(format!("{name}!({preview})"));
        }
        visit::visit_expr_macro(self, mac);
    }

    fn visit_stmt_macro(&mut self, stmt: &'ast syn::StmtMacro) {
        let text = stmt.mac.tokens.to_string().to_ascii_lowercase();
        if text.contains("sleep") || text.contains("park_timeout") {
            self.sleep = true;
            let compact = macro_tokens_compact(&stmt.mac);
            let preview: String = compact.chars().take(64).collect();
            let name = joined(&stmt.mac.path);
            self.sleep_calls.insert(format!("{name}!({preview})"));
        }
        visit::visit_stmt_macro(self, stmt);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        for segment in &path.segments {
            self.note_ref(&segment.ident.to_string());
        }
        visit::visit_path(self, path);
    }

    fn visit_pat_ident(&mut self, pat: &'ast syn::PatIdent) {
        self.note_ref(&pat.ident.to_string());
        visit::visit_pat_ident(self, pat);
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let Pat::Ident(ident) = &local.pat {
            self.note_ref(&ident.ident.to_string());
        } else if let Pat::Type(typed) = &local.pat
            && let Pat::Ident(ident) = &*typed.pat
        {
            self.note_ref(&ident.ident.to_string());
        }
        visit::visit_local(self, local);
    }
}

fn loop_probe(probe: &mut LoopProbe, block: &syn::Block) {
    probe.visit_block(block);
}

fn loop_snippet(probe: &LoopProbe, kind: &str) -> String {
    format!(
        "sleep-retry loop: {kind} + sleep({}) + policy({}) + lits({})",
        probe
            .sleep_calls
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(";"),
        probe
            .policy_refs
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("+"),
        probe.numbers.iter().cloned().collect::<Vec<_>>().join(",")
    )
}

struct WriterLaneProbe<'a> {
    imports: &'a ImportMap,
    used: bool,
}

impl<'a> WriterLaneProbe<'a> {
    fn path_is_writer_lane(&self, path: &syn::Path) -> bool {
        let resolved = self.imports.resolve_path(path);
        resolved
            .windows(2)
            .any(|window| window[0] == "StoreLane" && window[1].starts_with("Write"))
            || resolved
                .windows(2)
                .any(|window| window[0] == "StoreLane" && window[1] == "Foreground")
            || resolved.windows(2).any(|window| {
                window[0] == "WriterPriority"
                    && matches!(window[1].as_str(), "Foreground" | "Background")
            })
    }
}

impl<'ast> Visit<'ast> for WriterLaneProbe<'_> {
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        if matches!(
            method.as_str(),
            "call" | "call_search" | "call_background" | "call_search_background"
        ) {
            self.used = true;
        }
        if method == "push" && expr_key(&call.receiver).contains("queue") {
            self.used = true;
        }
        if method == "dispatch"
            && call.args.iter().any(|arg| {
                let mut probe = PathLaneCheck {
                    imports: self.imports,
                    found: false,
                };
                probe.visit_expr(arg);
                probe.found
            })
        {
            self.used = true;
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let resolved = self.imports.resolve_path(&path.path);
            let last = resolved.last().cloned().unwrap_or_default();
            if matches!(
                last.as_str(),
                "call" | "call_search" | "call_background" | "call_search_background"
            ) {
                self.used = true;
            }
            if resolved.ends_with(&["WriterQueue".to_string(), "push".to_string()]) {
                self.used = true;
            }
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_field(&mut self, field: &'ast syn::ExprField) {
        let name = member_name(&field.member);
        if matches!(name.as_str(), "queue" | "writer_thread") {
            self.used = true;
        }
        visit::visit_expr_field(self, field);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if self.path_is_writer_lane(path) {
            self.used = true;
        }
        visit::visit_path(self, path);
    }
}

struct PathLaneCheck<'a> {
    imports: &'a ImportMap,
    found: bool,
}

impl<'ast> Visit<'ast> for PathLaneCheck<'_> {
    fn visit_path(&mut self, path: &'ast syn::Path) {
        let resolved = self.imports.resolve_path(path);
        let writer = resolved
            .windows(2)
            .any(|window| window[0] == "StoreLane" && window[1].starts_with("Write"))
            || resolved.windows(2).any(|window| {
                window[0] == "WriterPriority"
                    && matches!(window[1].as_str(), "Foreground" | "Background")
            });
        if writer {
            self.found = true;
        }
        visit::visit_path(self, path);
    }
}

fn body_uses_writer_lane(block: &syn::Block, imports: &ImportMap) -> bool {
    let mut probe = WriterLaneProbe {
        imports,
        used: false,
    };
    probe.visit_block(block);
    probe.used
}

fn read_named(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let prefixes = [
        "list", "get", "load", "read", "page", "status", "count", "search", "find", "facets",
        "last", "pending", "roots", "works", "entities", "history",
    ];
    if !prefixes.iter().any(|prefix| lower.starts_with(prefix)) {
        return false;
    }
    let write_segments = [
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
        "delete",
    ];
    !lower
        .split('_')
        .any(|segment| write_segments.contains(&segment) && segment != "write")
}

fn looks_like_sql(text: &str) -> bool {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let upper = normalized.to_ascii_uppercase();
    if upper.contains("SELECT ")
        || upper.contains("INSERT INTO ")
        || upper.contains("INSERT OR REPLACE INTO ")
        || upper.contains("REPLACE INTO ")
        || upper.contains("DELETE FROM ")
        || upper.contains("CREATE TABLE ")
        || upper.contains("ALTER TABLE ")
        || upper.contains("DROP TABLE ")
    {
        return true;
    }
    if let Some(position) = upper.find("UPDATE ") {
        let rest = &upper[position + "UPDATE ".len()..];
        if let Some(set_position) = rest.find(" SET ") {
            let table = rest[..set_position].trim();
            if !table.is_empty() && !table.contains('(') {
                return true;
            }
        }
    }
    false
}

fn r10_policy_path(path: &str) -> bool {
    // N03 (orchestrator 2026-12-16): only the exact plan-named limits/policy
    // files are exempt; a new `*_policy.rs` elsewhere is still scanned.
    ENTRY_PATHS
        .iter()
        .any(|(rule, entry)| *rule == R10 && path == *entry)
}

fn const_is_limit(name: &str) -> bool {
    let tokens: Vec<String> = name
        .to_ascii_uppercase()
        .split('_')
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect();
    const KEYWORDS: &[&str] = &[
        "LIMIT",
        "MAX",
        "MIN",
        "TIMEOUT",
        "TTL",
        "CAP",
        "CAPACITY",
        "BACKOFF",
        "DELAY",
        "INTERVAL",
        "MS",
        "SECS",
        "SECONDS",
        "MILLIS",
        "NANOS",
        "BYTES",
        "SIZE",
        "CHUNK",
        "BATCH",
        "BUDGET",
        "QUOTA",
        "THROTTLE",
        "PACE",
        "WINDOW",
        "COOLDOWN",
        "RETENTION",
        "STALE",
        "DEBOUNCE",
        "DURATION",
        "DEPTH",
        "COUNT",
        "ATTEMPT",
        "ATTEMPTS",
        "RETRY",
        "RETRIES",
        "RESEND",
        "SPACING",
        "PREFETCH",
        "PERMIT",
        "PERMITS",
        "CONCURRENCY",
        "PAGE",
        "THREADS",
        "CONNECTIONS",
        "CONCURRENT",
        "POLL",
    ];
    const MULTI: &[&str] = &[
        "PAGE_SIZE",
        "PAGE_LIMIT",
        "MAX_ATTEMPTS",
        "MAX_RETRIES",
        "MAX_CONCURRENT",
    ];
    let upper_name = name.to_ascii_uppercase();
    for pattern in MULTI {
        if !upper_name.contains(pattern) {
            continue;
        }
        // multi-word patterns still need token boundaries: only allow exact token runs
        let pattern_tokens: Vec<&str> = pattern.split('_').collect();
        if tokens.len() >= pattern_tokens.len()
            && tokens.windows(pattern_tokens.len()).any(|window| {
                window
                    .iter()
                    .zip(pattern_tokens.iter())
                    .all(|(token, pattern_token)| token == pattern_token)
            })
        {
            return true;
        }
    }
    tokens
        .iter()
        .any(|token| KEYWORDS.contains(&token.as_str()))
}

fn macro_tokens_text(mac: &syn::Macro) -> String {
    mac.tokens.to_string()
}

fn extract_string_literals(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        if character != '"' {
            continue;
        }
        let mut literal = String::new();
        while let Some(next) = chars.next() {
            if next == '\\' {
                if let Some(escaped) = chars.next() {
                    literal.push(escaped);
                }
            } else if next == '"' {
                break;
            } else {
                literal.push(next);
            }
        }
        out.push_str(&literal);
        out.push(' ');
    }
    out
}

fn strip_string_literals(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        if character == '"' {
            while let Some(next) = chars.next() {
                if next == '\\' {
                    let _ = chars.next();
                } else if next == '"' {
                    break;
                }
            }
            out.push(' ');
        } else {
            out.push(character);
        }
    }
    out
}

fn struct_field_is_limit(name: &str) -> bool {
    let tokens: Vec<String> = name
        .to_ascii_uppercase()
        .split('_')
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect();
    const KEYWORDS: &[&str] = &[
        "MAX",
        "ATTEMPTS",
        "ATTEMPT",
        "RETRY",
        "RETRIES",
        "BACKOFF",
        "DELAY",
        "TIMEOUT",
        "TTL",
        "LIMIT",
        "INTERVAL",
        "POLL",
        "RESEND",
        "SPACING",
        "BUDGET",
        "QUOTA",
        "CONCURRENCY",
        "CHUNK",
        "BATCH",
        "COOLDOWN",
        "DEBOUNCE",
        "RETENTION",
        "STALE",
        "PREFETCH",
        "PERMIT",
        "PERMITS",
        "CAP",
        "CAPACITY",
    ];
    tokens
        .iter()
        .any(|token| KEYWORDS.contains(&token.as_str()))
        || tokens
            .windows(2)
            .any(|window| window[0] == "PAGE" && window[1] == "SIZE")
}

fn expr_has_nonzero_numeric(expr: &Expr) -> bool {
    let mut current = expr;
    loop {
        match current {
            Expr::Paren(paren) => current = &paren.expr,
            Expr::Group(group) => current = &group.expr,
            Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => {
                current = &unary.expr;
            }
            Expr::Cast(cast) => current = &cast.expr,
            _ => break,
        }
    }
    match current {
        Expr::Lit(lit) => match &lit.lit {
            Lit::Int(value) => value
                .base10_digits()
                .replace('_', "")
                .chars()
                .any(|character| character != '0'),
            Lit::Float(value) => value
                .base10_parse::<f64>()
                .is_ok_and(|number| number != 0.0),
            _ => false,
        },
        _ => false,
    }
}

fn compact_preview(text: &str, max: usize) -> String {
    let compact: String = text
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    compact.chars().take(max).collect()
}

fn find_ident_call(compact: &str, name: &str) -> Option<usize> {
    let pattern = format!("{name}(");
    let mut start = 0;
    while let Some(relative) = compact[start..].find(&pattern) {
        let position = start + relative;
        let boundary_ok = position == 0 || {
            let previous = compact.as_bytes()[position - 1];
            !previous.is_ascii_alphanumeric() && previous != b'_'
        };
        if boundary_ok {
            return Some(position + pattern.len());
        }
        start = position + 1;
    }
    None
}

fn call_rest_has_number(rest: &str) -> bool {
    let mut depth = 1i32;
    let mut previous = '\0';
    for character in rest.chars() {
        if character == '(' {
            depth += 1;
        } else if character == ')' {
            depth -= 1;
            if depth == 0 {
                break;
            }
        } else if character.is_ascii_digit()
            && !previous.is_ascii_alphanumeric()
            && previous != '_'
            && previous != ':'
        {
            return true;
        }
        previous = character;
    }
    false
}

fn macro_r10_hit(tokens_text: &str) -> Option<String> {
    let compact: String = tokens_text
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    for name in [
        "from_secs",
        "from_millis",
        "from_micros",
        "from_nanos",
        "from_secs_f64",
        "from_millis_f64",
        "from_secs_f32",
        "from_millis_f32",
    ] {
        if let Some(rest_start) = find_ident_call(&compact, name)
            && call_rest_has_number(&compact[rest_start..])
        {
            return Some(format!("Duration::{name}(..)"));
        }
    }
    if let Some(position) = compact.find("Duration::new(") {
        let boundary_ok = position == 0 || {
            let previous = compact.as_bytes()[position - 1];
            !previous.is_ascii_alphanumeric() && previous != b'_'
        };
        if boundary_ok && call_rest_has_number(&compact[position + "Duration::new(".len()..]) {
            return Some("Duration::new(..)".to_string());
        }
    }
    for name in [
        "timeout",
        "timeout_at",
        "sleep",
        "sleep_until",
        "interval",
        "buffer_unordered",
        "limit",
        "page_size",
        "recv_timeout",
    ] {
        if let Some(rest_start) = find_ident_call(&compact, name)
            && call_rest_has_number(&compact[rest_start..])
        {
            return Some(format!("{name}(..)"));
        }
    }
    None
}

fn type_is_duration(ty: &Type) -> bool {
    matches!(ty, Type::Path(path) if path.path.segments.last().is_some_and(|segment| segment.ident == "Duration"))
}

fn compact_contains_token(compact: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(relative) = compact[start..].find(needle) {
        let position = start + relative;
        let previous_ok = position == 0 || {
            let previous = compact.as_bytes()[position - 1];
            !previous.is_ascii_alphanumeric() && previous != b'_'
        };
        if previous_ok {
            return true;
        }
        start = position + 1;
    }
    false
}

/// Emitter methods that do not name one window (LC-9).
const BROADCAST_EMITS: &[&str] = &["emit", "emit_str", "emit_filter", "emit_str_filter"];

/// LC-9 looks at the only crate that owns windows.
fn owns_windows(path: &str) -> bool {
    path.starts_with("crates/desktop/src/")
}

/// The broadcast a path names: `Emitter::emit`, `WebviewWindow::emit`,
/// `EventTarget::Any`. A free function `module::emit` is something else.
fn broadcast_path(resolved: &[String]) -> Option<String> {
    let [.., owner, last] = resolved else {
        return None;
    };
    let on_type = owner.starts_with(|first: char| first.is_ascii_uppercase());
    let broadcast = (on_type && BROADCAST_EMITS.contains(&last.as_str()))
        || (owner == "EventTarget" && matches!(last.as_str(), "Any" | "any"));
    broadcast.then(|| format!("{owner}::{last}"))
}

/// The same inside macro tokens, where nothing is parsed.
fn broadcast_in_tokens(tokens_text: &str) -> Option<String> {
    let compact: String = strip_string_literals(tokens_text)
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    BROADCAST_EMITS
        .iter()
        .flat_map(|method| [format!(".{method}("), format!("Emitter::{method}(")])
        .chain(["EventTarget::Any".into(), "EventTarget::any(".into()])
        .find(|needle| compact.contains(needle.as_str()))
}

struct Mega<'a> {
    path: &'a str,
    imports: ImportMap,
    findings: Vec<Finding>,
    modules: Vec<String>,
    scopes: Vec<String>,
    trait_impl_depth: usize,
    occ: HashMap<(String, String), usize>,
    status_locals: Vec<BTreeSet<String>>,
}

impl<'a> Mega<'a> {
    fn new(path: &'a str, imports: ImportMap) -> Self {
        Self {
            path,
            imports,
            findings: Vec::new(),
            modules: Vec::new(),
            scopes: Vec::new(),
            trait_impl_depth: 0,
            occ: HashMap::new(),
            status_locals: Vec::new(),
        }
    }

    fn scope_label(&self) -> String {
        let mut all = self.modules.clone();
        all.extend(self.scopes.iter().cloned());
        if all.is_empty() {
            "<module>".into()
        } else {
            all.join("::")
        }
    }

    fn function(&self) -> String {
        self.scopes.last().cloned().unwrap_or_default()
    }

    fn push(&mut self, rule: &'static str, base: String) {
        if is_entry_path(rule, self.path) {
            return;
        }
        let function = self.function();
        push_finding(
            &mut self.findings,
            self.path,
            &function,
            &mut self.occ,
            rule,
            base,
        );
    }

    fn push_scope(&mut self, rule: &'static str, base: String) {
        let label = self.scope_label();
        self.push(rule, format!("{label}: {base}"));
    }

    fn status_like(&self, expr: &Expr) -> bool {
        self.status_locals
            .last()
            .map(|locals| status_like_with(expr, locals))
            .unwrap_or_else(|| status_like_with(expr, &BTreeSet::new()))
    }

    fn scan_macro(&mut self, mac: &syn::Macro) {
        let resolved = self.imports.resolve_path(&mac.path);
        let last = resolved.last().cloned().unwrap_or_default();
        let full = if resolved.is_empty() {
            joined(&mac.path)
        } else {
            resolved.join("::")
        };
        if matches!(
            last.as_str(),
            "println" | "eprintln" | "print" | "eprint" | "dbg"
        ) {
            self.push_scope(R6, format!("print macro: {full}!"));
        }
        let tokens_text = macro_tokens_text(mac);
        let sql_literals = extract_string_literals(&tokens_text);
        if !self.path.starts_with("crates/storage-sqlite/src") && looks_like_sql(&sql_literals) {
            self.push_scope(
                R5,
                format!("SQL macro: {}", compact_preview(&sql_literals, 96)),
            );
        }
        if owns_windows(self.path)
            && let Some(hit) = broadcast_in_tokens(&tokens_text)
        {
            self.push_scope(LC9, format!("macro broadcast event: {hit} in {last}!"));
        }
        let stripped = strip_string_literals(&tokens_text);
        let lower = stripped.to_ascii_lowercase();
        if (lower.contains("status") || lower.contains("as_u16") || lower.contains("statuscode"))
            && contains_http_number(&stripped)
        {
            self.push_scope(
                R1,
                format!("macro status match: {}", compact_preview(&tokens_text, 96)),
            );
        }
        if !r10_policy_path(self.path)
            && let Some(hit) = macro_r10_hit(&tokens_text)
        {
            self.push_scope(
                R10,
                format!(
                    "macro literal duration/limit: {hit} in {}!({})",
                    last,
                    compact_preview(&tokens_text, 72)
                ),
            );
        }
    }

    fn macro_rules_hits(&self, tokens_text: &str) -> Vec<(&'static str, String)> {
        let compact: String = tokens_text
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();
        let mut hits: Vec<(&'static str, String)> = Vec::new();
        let mut add = |rule: &'static str, label: String| {
            if !hits.iter().any(|(existing_rule, existing_label)| {
                *existing_rule == rule && *existing_label == label
            }) {
                hits.push((rule, label));
            }
        };
        for pattern in [
            "tokio::spawn(",
            "tokio::task::spawn(",
            "tauri::async_runtime::spawn(",
            "async_runtime::spawn(",
            "std::thread::spawn(",
            "thread::spawn(",
            "std::thread::Builder::new",
            "thread::Builder::new",
            "tokio::time::interval(",
            "tokio::time::interval_at(",
            "JoinSet::spawn(",
            "Handle::spawn(",
            "Builder::spawn(",
            "tauri::async_runtime::spawn_blocking(",
            "tokio::task::spawn_blocking(",
            "async_runtime::spawn_blocking(",
            "task::spawn_blocking(",
        ] {
            if compact_contains_token(&compact, pattern) {
                add(R4, pattern.to_string());
            }
        }
        for pattern in [
            "println!",
            "eprintln!",
            "print!",
            "eprint!",
            "dbg!",
            "diag_log(",
            "log_line(",
        ] {
            if compact_contains_token(&compact, pattern) {
                add(R6, pattern.to_string());
            }
        }
        for pattern in [
            "SystemTime::now(",
            "Utc::now(",
            "OffsetDateTime::now_utc(",
            "Instant::now(",
            "Uuid::new_v4(",
            "getrandom::getrandom(",
            "RandomState::new(",
            "DefaultHasher::new(",
        ] {
            if compact_contains_token(&compact, pattern) {
                add(R7, pattern.to_string());
            }
        }
        for pattern in [
            "Client::builder(",
            "Client::new(",
            "ClientBuilder::new(",
            "ClientBuilder::default(",
            "proxied(",
        ] {
            if compact_contains_token(&compact, pattern) {
                add(R9, pattern.to_string());
            }
        }
        let stripped = strip_string_literals(tokens_text);
        let lower = stripped.to_ascii_lowercase();
        if (lower.contains("status") || lower.contains("as_u16") || lower.contains("statuscode"))
            && contains_http_number(&stripped)
        {
            add(R1, "status+number".to_string());
        }
        let sql_literals = extract_string_literals(tokens_text);
        if !self.path.starts_with("crates/storage-sqlite/src") && looks_like_sql(&sql_literals) {
            add(R5, "SQL".to_string());
        }
        if owns_windows(self.path)
            && let Some(hit) = broadcast_in_tokens(tokens_text)
        {
            add(LC9, hit);
        }
        if !r10_policy_path(self.path)
            && let Some(hit) = macro_r10_hit(tokens_text)
        {
            add(R10, hit);
        }
        for (alias, target) in self.imports.alias_targets() {
            let target_text = target.join("::");
            let alias_path = format!("{alias}::");
            let alias_call = format!("{alias}(");
            let alias_macro = format!("{alias}!");
            let used_path = compact_contains_token(&compact, &alias_path)
                || compact_contains_token(&compact, &alias_call)
                || compact_contains_token(&compact, &alias_macro);
            if !used_path {
                continue;
            }
            let last_target = target.last().map(String::as_str).unwrap_or("");
            if matches!(
                last_target,
                "println" | "eprintln" | "print" | "eprint" | "dbg"
            ) {
                add(R6, format!("{alias}!"));
            }
            if matches!(last_target, "diag_log" | "log_line") {
                add(R6, format!("{alias}("));
            }
            if target_text.ends_with("SystemTime::now")
                || target_text == "std::time::SystemTime"
                || target_text.ends_with("Instant::now")
                || target_text == "std::time::Instant"
                || target_text == "tokio::time::Instant"
                || target_text.ends_with("Uuid::new_v4")
                || target_text == "uuid::Uuid"
                || target_text.ends_with("getrandom::getrandom")
            {
                add(R7, format!("{alias}::"));
            }
            if matches!(
                target_text.as_str(),
                "reqwest::Client" | "reqwest::ClientBuilder"
            ) {
                add(R9, format!("{alias}::"));
            }
            if matches!(
                target_text.as_str(),
                "tokio::spawn"
                    | "tokio::task::spawn"
                    | "tauri::async_runtime::spawn"
                    | "std::thread::spawn"
                    | "std::thread::Builder"
                    | "tokio::time::interval"
                    | "tokio::task::JoinSet"
                    | "tokio::task::spawn_blocking"
                    | "tauri::async_runtime::spawn_blocking"
            ) {
                add(R4, alias.to_string());
            }
        }
        hits
    }

    fn scan_macro_rules(&mut self, name: &str, mac: &syn::Macro) {
        let tokens_text = macro_tokens_text(mac);
        let hits = self.macro_rules_hits(&tokens_text);
        for (rule, label) in hits {
            self.push_scope(rule, format!("macro_rules! {name}: banned {label}"));
        }
    }
}

fn expr_is_default_call(expr: &Expr) -> bool {
    match expr {
        Expr::Call(call) => match &*call.func {
            Expr::Path(path) => {
                path.path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "default")
                    && path
                        .path
                        .segments
                        .iter()
                        .any(|segment| segment.ident == "Default")
            }
            _ => false,
        },
        Expr::Paren(paren) => expr_is_default_call(&paren.expr),
        Expr::Group(group) => expr_is_default_call(&group.expr),
        _ => false,
    }
}

fn r4_resolved_key(resolved: &[String]) -> Option<String> {
    let text = resolved.join("::");
    let matched = matches!(
        text.as_str(),
        "tokio::spawn"
            | "tokio::task::spawn"
            | "tauri::async_runtime::spawn"
            | "async_runtime::spawn"
            | "std::thread::spawn"
            | "thread::spawn"
            | "std::thread::Builder::new"
            | "thread::Builder::new"
            | "tokio::time::interval"
            | "tokio::time::interval_at"
            | "time::interval"
            | "time::interval_at"
            | "tauri::async_runtime::spawn_blocking"
            | "async_runtime::spawn_blocking"
            | "tokio::task::spawn_blocking"
            | "task::spawn_blocking"
            | "spawn_blocking"
    ) || text.ends_with("::JoinSet::spawn")
        || text == "JoinSet::spawn"
        || text.ends_with("::Handle::spawn")
        || text == "Handle::spawn"
        || text.ends_with("::Builder::spawn")
        || text == "Builder::spawn";
    matched.then_some(text)
}

fn r9_resolved_key(resolved: &[String]) -> Option<String> {
    let text = resolved.join("::");
    if matches!(
        text.as_str(),
        "reqwest::Client::builder"
            | "reqwest::Client::new"
            | "reqwest::ClientBuilder::new"
            | "reqwest::ClientBuilder::default"
            | "Client::builder"
    ) {
        Some(text)
    } else {
        None
    }
}

fn r7_resolved_kind(resolved: &[String]) -> Option<(&'static str, String)> {
    let len = resolved.len();
    if len < 2 {
        return None;
    }
    let prev = resolved[len - 2].as_str();
    let last = resolved[len - 1].as_str();
    let text = resolved.join("::");
    if prev == "SystemTime" && last == "now" {
        return Some(("wall", text));
    }
    if prev == "Instant" && last == "now" {
        return Some(("monotonic", text));
    }
    if prev == "Utc" && last == "now" {
        return Some(("wall", text));
    }
    if prev == "OffsetDateTime" && last == "now_utc" {
        return Some(("wall", text));
    }
    if prev == "Uuid" && last == "new_v4" {
        return Some(("ids", text));
    }
    if prev == "getrandom" && last == "getrandom" {
        return Some(("random", text));
    }
    if prev == "RandomState" && last == "new" {
        return Some(("ids", text));
    }
    if prev == "DefaultHasher" && last == "new" {
        return Some(("ids", text));
    }
    None
}

fn expr_contains_builder(expr: &Expr, imports: &ImportMap) -> bool {
    match expr {
        Expr::Call(call) => match &*call.func {
            Expr::Path(path) => {
                let resolved = imports.resolve_path(&path.path);
                let text = resolved.join("::");
                text.ends_with("Builder::new")
            }
            _ => false,
        },
        Expr::MethodCall(call) => expr_contains_builder(&call.receiver, imports),
        Expr::Paren(paren) => expr_contains_builder(&paren.expr, imports),
        Expr::Group(group) => expr_contains_builder(&group.expr, imports),
        Expr::Try(inner) => expr_contains_builder(&inner.expr, imports),
        Expr::Await(inner) => expr_contains_builder(&inner.base, imports),
        _ => false,
    }
}

fn receiver_last_ident(expr: &Expr) -> String {
    match expr {
        Expr::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string())
            .unwrap_or_default(),
        Expr::Field(field) => member_name(&field.member),
        Expr::Paren(paren) => receiver_last_ident(&paren.expr),
        Expr::Group(group) => receiver_last_ident(&group.expr),
        Expr::Reference(reference) => receiver_last_ident(&reference.expr),
        // `Handle::current()` / `handle()` / `rt.handle()`: name the call.
        Expr::Call(call) => receiver_last_ident(&call.func),
        Expr::MethodCall(method) => method.method.to_string(),
        _ => String::new(),
    }
}

impl<'ast> Visit<'ast> for Mega<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let name = item.ident.to_string();
        self.modules.push(name);
        visit::visit_item_mod(self, item);
        self.modules.pop();
    }

    fn visit_item_macro(&mut self, item: &'ast syn::ItemMacro) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        if item.mac.path.is_ident("macro_rules") {
            let name = item
                .ident
                .as_ref()
                .map(|ident| ident.to_string())
                .unwrap_or_default();
            self.scan_macro_rules(&name, &item.mac);
        } else {
            self.scan_macro(&item.mac);
        }
        visit::visit_item_macro(self, item);
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let name = item.sig.ident.to_string();
        self.scopes.push(name.clone());
        self.status_locals.push(BTreeSet::new());
        if matches!(name.as_str(), "now_ms" | "random_tag" | "new_id") {
            let label = self.scope_label();
            self.push(R7, format!("{label}: fn {name}"));
        }
        if self.path.starts_with("crates/storage-sqlite/src/store/")
            && read_named(&name)
            && body_uses_writer_lane(&item.block, &self.imports)
        {
            let label = self.scope_label();
            self.push(R5, format!("{label}: read-named fn uses writer lane"));
        }
        visit::visit_item_fn(self, item);
        self.status_locals.pop();
        self.scopes.pop();
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let name = item.sig.ident.to_string();
        self.scopes.push(name.clone());
        self.status_locals.push(BTreeSet::new());
        if self.trait_impl_depth == 0 && matches!(name.as_str(), "now_ms" | "random_tag" | "new_id")
        {
            let label = self.scope_label();
            self.push(R7, format!("{label}: fn {name}"));
        }
        if self.path.starts_with("crates/storage-sqlite/src/store/")
            && read_named(&name)
            && body_uses_writer_lane(&item.block, &self.imports)
        {
            let label = self.scope_label();
            self.push(R5, format!("{label}: read-named fn uses writer lane"));
        }
        visit::visit_impl_item_fn(self, item);
        self.status_locals.pop();
        self.scopes.pop();
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let is_trait = item.trait_.is_some();
        if is_trait {
            self.trait_impl_depth += 1;
        }
        visit::visit_item_impl(self, item);
        if is_trait {
            self.trait_impl_depth -= 1;
        }
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let name = item.ident.to_string();
        if !r10_policy_path(self.path)
            && const_is_limit(&name)
            && !type_is_duration(&item.ty)
            && expr_has_numeric(&item.expr)
        {
            let label = self.scope_label();
            self.push(R10, format!("{label}: const {name} literal limit"));
        }
        self.scopes.push(format!("const {name}"));
        visit::visit_item_const(self, item);
        self.scopes.pop();
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let name = item.ident.to_string();
        if !r10_policy_path(self.path)
            && const_is_limit(&name)
            && !type_is_duration(&item.ty)
            && expr_has_numeric(&item.expr)
        {
            let label = self.scope_label();
            self.push(R10, format!("{label}: static {name} literal limit"));
        }
        self.scopes.push(format!("static {name}"));
        visit::visit_item_static(self, item);
        self.scopes.pop();
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let Some(init) = &local.init
            && self.status_like(&init.expr)
            && let Some(locals) = self.status_locals.last_mut()
        {
            collect_status_pat(&local.pat, locals);
        }
        visit::visit_local(self, local);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if let Expr::Lit(lit) = expr
            && let Lit::Str(text) = &lit.lit
            && !self.path.starts_with("crates/storage-sqlite/src")
        {
            let value = text.value();
            if looks_like_sql(&value) {
                let compact = value.split_whitespace().collect::<Vec<_>>().join(" ");
                let preview: String = compact.chars().take(96).collect();
                self.push_scope(R5, format!("SQL literal: {preview}"));
            }
        }
        visit::visit_expr(self, expr);
    }

    fn visit_expr_binary(&mut self, binary: &'ast syn::ExprBinary) {
        let comparison = matches!(
            binary.op,
            BinOp::Eq(_) | BinOp::Ne(_) | BinOp::Lt(_) | BinOp::Le(_) | BinOp::Gt(_) | BinOp::Ge(_)
        );
        if comparison
            && ((self.status_like(&binary.left) && http_status_lit(&binary.right))
                || (self.status_like(&binary.right) && http_status_lit(&binary.left)))
        {
            self.push_scope(
                R1,
                format!(
                    "status match: {} {} {}",
                    expr_key(&binary.left),
                    op_str(&binary.op),
                    expr_key(&binary.right)
                ),
            );
        }
        visit::visit_expr_binary(self, binary);
    }

    fn visit_expr_struct(&mut self, item: &'ast syn::ExprStruct) {
        if !r10_policy_path(self.path) {
            let hits: Vec<String> = item
                .fields
                .iter()
                .filter(|field| {
                    struct_field_is_limit(&member_name(&field.member))
                        && expr_has_nonzero_numeric(&field.expr)
                })
                .map(|field| format!("{}: {}", member_name(&field.member), expr_key(&field.expr)))
                .collect();
            if !hits.is_empty() {
                let name = item
                    .path
                    .segments
                    .last()
                    .map(|segment| segment.ident.to_string())
                    .unwrap_or_default();
                self.push_scope(
                    R10,
                    format!("struct literal limit: {name} {{ {} }}", hits.join(", ")),
                );
            }
        }
        visit::visit_expr_struct(self, item);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        if owns_windows(self.path) && BROADCAST_EMITS.contains(&method.as_str()) {
            self.push_scope(
                LC9,
                format!("broadcast event: {}.{method}(..)", expr_key(&call.receiver)),
            );
        }
        if method == "contains"
            && let Some(Expr::Reference(reference)) = call.args.first()
            && range_http(&call.receiver)
            && self.status_like(&reference.expr)
        {
            self.push_scope(
                R1,
                format!(
                    "status range: {}.contains(&{})",
                    expr_key(&call.receiver),
                    expr_key(&reference.expr)
                ),
            );
        }
        if matches!(
            method.as_str(),
            "is_success" | "is_client_error" | "is_server_error" | "is_redirection"
        ) && self.status_like(&call.receiver)
        {
            self.push_scope(
                R1,
                format!("status method: {}.{}()", expr_key(&call.receiver), method),
            );
        }
        if matches!(method.as_str(), "diag_log" | "log_line")
            && !self.path.starts_with("crates/desktop/src/platform/diag/")
        {
            self.push_scope(
                R6,
                format!("diag call: {}.{method}", expr_key(&call.receiver)),
            );
        }
        if method == "spawn" {
            let receiver = &call.receiver;
            if expr_contains_builder(receiver, &self.imports) {
                self.push_scope(R4, "spawn method: Builder::spawn".to_string());
                for arg in &call.args {
                    self.visit_expr(arg);
                }
                return;
            }
            let last = receiver_last_ident(receiver).to_ascii_lowercase();
            if last.contains("join_set")
                || last.contains("joinset")
                || last == "handle"
                || last.ends_with("_handle")
                || last == "rt"
                || last == "runtime"
                // Handle::current().spawn(..) / executor.spawn(..) (bef-diag review)
                || last == "current"
                || last == "executor"
                || last.ends_with("_executor")
            {
                self.push_scope(R4, format!("spawn method: {}.spawn", expr_key(receiver)));
            }
        }
        if !r10_policy_path(self.path)
            && matches!(
                method.as_str(),
                "timeout" | "sleep" | "sleep_until" | "interval"
            )
            && numeric_arg(&call.args)
        {
            self.push_scope(
                R10,
                format!(
                    "literal duration arg: .{}({})",
                    method,
                    call.args.iter().map(expr_key).collect::<Vec<_>>().join(",")
                ),
            );
        }
        if !r10_policy_path(self.path)
            && matches!(method.as_str(), "limit" | "page_size")
            && numeric_arg(&call.args)
        {
            self.push_scope(
                R10,
                format!(
                    "literal limit arg: .{}({})",
                    method,
                    call.args.iter().map(expr_key).collect::<Vec<_>>().join(",")
                ),
            );
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let path_ref = &path.path;
            let resolved = self.imports.resolve_path(path_ref);
            let original = segments(path_ref);
            let last = resolved
                .last()
                .cloned()
                .or_else(|| original.last().cloned())
                .unwrap_or_default();
            let prev = if resolved.len() >= 2 {
                Some(resolved[resolved.len() - 2].as_str())
            } else {
                None
            };
            let full = if resolved.is_empty() {
                original.join("::")
            } else {
                resolved.join("::")
            };

            if let Some(key) = r4_resolved_key(&resolved) {
                self.push_scope(R4, format!("spawn: {key}"));
            }
            if let Some(key) = r9_resolved_key(&resolved) {
                self.push_scope(R9, format!("client: {key}"));
            }
            if last == "proxied" && call.args.iter().any(expr_is_default_call) {
                self.push_scope(R9, "client: proxied(Default::default(), ..)".into());
            }
            if matches!(last.as_str(), "diag_log" | "log_line")
                && !self.path.starts_with("crates/desktop/src/platform/diag/")
            {
                self.push_scope(R6, format!("diag call: {full}"));
            }
            if let Some((_kind, key)) = r7_resolved_kind(&resolved) {
                self.push_scope(R7, format!("clock/id call: {key}"));
            }
            if resolved.len() >= 2
                && prev == Some("Connection")
                && matches!(last.as_str(), "open" | "open_with_flags" | "open_in_memory")
            {
                let allowed_path = self.path == "crates/storage-sqlite/src/store/mod.rs"
                    || (self.path == "crates/storage-sqlite/src/store/preferences.rs"
                        && self.function().starts_with("read_boot"));
                if !allowed_path {
                    self.push_scope(R5, format!("raw connection: {full}"));
                }
            }
            if !r10_policy_path(self.path) {
                if prev == Some("Duration")
                    && (last.starts_with("from_") || last == "new")
                    && call.args.iter().any(expr_has_numeric)
                {
                    self.push_scope(
                        R10,
                        format!(
                            "literal duration: {}({})",
                            full,
                            call.args.iter().map(expr_key).collect::<Vec<_>>().join(",")
                        ),
                    );
                }
                if matches!(
                    last.as_str(),
                    "timeout"
                        | "sleep"
                        | "sleep_until"
                        | "interval"
                        | "timeout_at"
                        | "recv_timeout"
                ) && numeric_arg(&call.args)
                {
                    self.push_scope(
                        R10,
                        format!(
                            "literal timeout/sleep: {}({})",
                            full,
                            call.args.iter().map(expr_key).collect::<Vec<_>>().join(",")
                        ),
                    );
                }
                if last == "buffer_unordered" && numeric_arg(&call.args) {
                    self.push_scope(
                        R10,
                        format!(
                            "literal limit arg: {}({})",
                            full,
                            call.args.iter().map(expr_key).collect::<Vec<_>>().join(",")
                        ),
                    );
                }
                if last == "new" && prev == Some("Semaphore") && numeric_arg(&call.args) {
                    self.push_scope(
                        R10,
                        format!(
                            "literal limit arg: {}({})",
                            full,
                            call.args.iter().map(expr_key).collect::<Vec<_>>().join(",")
                        ),
                    );
                }
            }
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_macro(&mut self, mac: &'ast syn::ExprMacro) {
        self.scan_macro(&mac.mac);
        visit::visit_expr_macro(self, mac);
    }

    fn visit_stmt_macro(&mut self, stmt: &'ast syn::StmtMacro) {
        self.scan_macro(&stmt.mac);
        visit::visit_stmt_macro(self, stmt);
    }

    fn visit_attribute(&mut self, _attribute: &'ast Attribute) {}

    fn visit_expr_match(&mut self, item: &'ast syn::ExprMatch) {
        let scrub_status = self.status_like(&item.expr);
        let arm_http = item.arms.iter().any(|arm| pat_has_http_lit(&arm.pat));
        let struct_status = item
            .arms
            .iter()
            .any(|arm| pat_has_status_struct_http(&arm.pat));
        let arm_status_variant = item
            .arms
            .iter()
            .any(|arm| pat_is_status_variant_with_http(&arm.pat));
        if struct_status {
            self.push_scope(
                R1,
                format!(
                    "status struct pattern: match {} {{ status: .. }}",
                    expr_key(&item.expr)
                ),
            );
        } else if (scrub_status && arm_http) || arm_status_variant {
            self.push_scope(
                R1,
                format!("status match: match {} {{ .. }}", expr_key(&item.expr)),
            );
        }
        visit::visit_expr_match(self, item);
    }

    fn visit_expr_loop(&mut self, item: &'ast syn::ExprLoop) {
        let (flagged, snippet) = {
            let mut probe = LoopProbe::new(&self.imports);
            loop_probe(&mut probe, &item.body);
            (probe.sleep, loop_snippet(&probe, "loop"))
        };
        if flagged {
            self.push_scope(R2, snippet);
        }
        visit::visit_expr_loop(self, item);
    }

    fn visit_expr_for_loop(&mut self, item: &'ast syn::ExprForLoop) {
        let (flagged, snippet) = {
            let mut probe = LoopProbe::new(&self.imports);
            probe.visit_pat(&item.pat);
            probe.visit_expr(&item.expr);
            loop_probe(&mut probe, &item.body);
            (probe.sleep, loop_snippet(&probe, "for"))
        };
        if flagged {
            self.push_scope(R2, snippet);
        }
        visit::visit_expr_for_loop(self, item);
    }

    fn visit_expr_while(&mut self, item: &'ast syn::ExprWhile) {
        let (flagged, snippet) = {
            let mut probe = LoopProbe::new(&self.imports);
            probe.visit_expr(&item.cond);
            loop_probe(&mut probe, &item.body);
            (probe.sleep, loop_snippet(&probe, "while"))
        };
        if flagged {
            self.push_scope(R2, snippet);
        }
        visit::visit_expr_while(self, item);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let resolved = self.imports.resolve_path(path);
        if resolved.iter().any(|segment| segment == "StatusCode") {
            let text = if resolved.is_empty() {
                joined(path)
            } else {
                resolved.join("::")
            };
            self.push_scope(R1, format!("status path: {text}"));
        }
        if owns_windows(self.path)
            && let Some(key) = broadcast_path(&resolved)
        {
            self.push_scope(LC9, format!("broadcast event: {key}"));
        }
        visit::visit_path(self, path);
    }
}

fn scan_general_file(path: &str, ast: &syn::File) -> Vec<Finding> {
    let imports = ImportMap::build(ast);
    let mut scanner = Mega::new(path, imports);
    scanner.visit_file(ast);
    scanner.findings
}

// ---------------------------------------------------------------------------
// R3 command shape scanner (S1..S4 classifier)
// ---------------------------------------------------------------------------

const FINAL_SCOPE_CALLS: &[&str] = &["require_scope"];
const LEGACY_SCOPE_CALLS: &[&str] = &[
    "require_window",
    "session_window",
    "require_viewer_window",
    "require_clip_popup_window",
    "require_workspace_or_clip_popup",
    "require_matching_viewer",
];
const HELPER_SCOPE_CALLS: &[&str] = &["service", "control", "allow_any_app_window"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    S1,
    S2,
    S3,
    S4,
    Legacy,
}

struct ClosurePathProbe {
    matched: bool,
}

impl<'ast> Visit<'ast> for ClosurePathProbe {
    fn visit_path(&mut self, path: &'ast syn::Path) {
        let segs = segments(path);
        if segs
            .iter()
            .any(|segment| segment == "IpcError" || segment == "StorageFailed")
            || segs
                .last()
                .is_some_and(|last| last == "error" || last == "work_error")
        {
            self.matched = true;
        }
        visit::visit_path(self, path);
    }
}

fn closure_maps_ipc(closure: &syn::ExprClosure) -> bool {
    let mut probe = ClosurePathProbe { matched: false };
    probe.visit_expr(&closure.body);
    probe.matched
}

#[derive(Clone, Debug, Default)]
struct ProbeSummary {
    final_scope: bool,
    legacy_scope: bool,
    timed_shell: bool,
    blocking_shell: bool,
    raw_spawn_blocking: usize,
    useless_map_err: usize,
    legacy_timing: bool,
    called: BTreeSet<String>,
}

struct CommandProbe<'a> {
    imports: &'a ImportMap,
    summary: ProbeSummary,
}

impl<'ast> Visit<'ast> for CommandProbe<'_> {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let resolved = self.imports.resolve_path(&path.path);
            let name = resolved
                .last()
                .cloned()
                .or_else(|| {
                    path.path
                        .segments
                        .last()
                        .map(|segment| segment.ident.to_string())
                })
                .unwrap_or_default();
            self.summary.called.insert(name.clone());
            if FINAL_SCOPE_CALLS.contains(&name.as_str()) {
                self.summary.final_scope = true;
            } else if LEGACY_SCOPE_CALLS.contains(&name.as_str()) {
                self.summary.legacy_scope = true;
            } else if name == "timed_command" || name == "timed_command_sync" {
                self.summary.timed_shell = true;
            } else if name == "run_blocking" || name == "run_blocking_or" {
                self.summary.blocking_shell = true;
            } else if name == "spawn_blocking" {
                self.summary.raw_spawn_blocking += 1;
            }
            if resolved.len() >= 2
                && resolved[resolved.len() - 2] == "Instant"
                && resolved[resolved.len() - 1] == "now"
            {
                self.summary.legacy_timing = true;
            }
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        match call.method.to_string().as_str() {
            "spawn_blocking" => self.summary.raw_spawn_blocking += 1,
            "diag_report" => self.summary.legacy_timing = true,
            "map_err" => {
                if let Some(Expr::Closure(closure)) = call.args.first()
                    && closure.inputs.len() == 1
                    && matches!(closure.inputs.first(), Some(Pat::Wild(_)))
                    && closure_maps_ipc(closure)
                {
                    self.summary.useless_map_err += 1;
                }
            }
            _ => {}
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn probe_block(block: &syn::Block, imports: &ImportMap) -> ProbeSummary {
    let mut probe = CommandProbe {
        imports,
        summary: ProbeSummary::default(),
    };
    probe.visit_block(block);
    probe.summary
}

const SHELL_ENTRY_PATH: &str = "crates/desktop/src/ipc/command.rs";

/// BE-R3 entry-point helpers defined in the IPC command shell: functions that
/// check the window scope and route through `timed_command` themselves.
fn shell_entry_helpers() -> &'static BTreeSet<String> {
    static HELPERS: OnceLock<BTreeSet<String>> = OnceLock::new();
    HELPERS.get_or_init(|| {
        let Some((_, source)) = sources().iter().find(|(rel, _)| rel == SHELL_ENTRY_PATH) else {
            return BTreeSet::new();
        };
        let Some(ast) = parse_non_test(SHELL_ENTRY_PATH, source) else {
            return BTreeSet::new();
        };
        let imports = ImportMap::build(&ast);
        let mut records = Vec::new();
        collect_fn_records(SHELL_ENTRY_PATH, &ast.items, &imports, &mut records);
        records
            .into_iter()
            .filter(|record| !record.is_command)
            .filter_map(|record| {
                let probe = probe_block(record.block, &record.imports);
                (probe.final_scope && probe.timed_shell && probe.raw_spawn_blocking == 0)
                    .then_some(record.name)
            })
            .collect()
    })
}

fn expr_roots_require_scope(expr: &Expr, imports: &ImportMap) -> bool {
    match expr {
        Expr::Call(call) => match &*call.func {
            Expr::Path(path) => {
                let resolved = imports.resolve_path(&path.path);
                resolved.last().map(String::as_str) == Some("require_scope")
            }
            _ => false,
        },
        Expr::MethodCall(call) => {
            matches!(call.method.to_string().as_str(), "unwrap" | "expect")
                && expr_roots_require_scope(&call.receiver, imports)
        }
        Expr::Try(inner) => expr_roots_require_scope(&inner.expr, imports),
        Expr::Await(inner) => expr_roots_require_scope(&inner.base, imports),
        Expr::Paren(paren) => expr_roots_require_scope(&paren.expr, imports),
        Expr::Group(group) => expr_roots_require_scope(&group.expr, imports),
        _ => false,
    }
}

fn first_exec_requires_scope(block: &syn::Block, imports: &ImportMap) -> bool {
    for stmt in &block.stmts {
        if matches!(stmt, syn::Stmt::Item(_)) {
            continue;
        }
        return match stmt {
            syn::Stmt::Expr(expr, _) => expr_roots_require_scope(expr, imports),
            syn::Stmt::Macro(mac) => {
                let resolved = imports.resolve_path(&mac.mac.path);
                resolved.last().map(String::as_str) == Some("require_scope")
            }
            _ => false,
        };
    }
    false
}

struct FnRecord<'a> {
    path: &'a str,
    name: String,
    is_command: bool,
    block: &'a syn::Block,
    imports: ImportMap,
}

fn collect_fn_records<'a>(
    path: &'a str,
    items: &'a [Item],
    imports: &ImportMap,
    out: &mut Vec<FnRecord<'a>>,
) {
    for item in items {
        match item {
            Item::Fn(function) if !function.attrs.iter().any(is_cfg_test) => {
                out.push(FnRecord {
                    path,
                    name: function.sig.ident.to_string(),
                    is_command: attr_is_command(&function.attrs),
                    block: &function.block,
                    imports: imports.clone(),
                });
            }
            Item::Mod(module) if !module.attrs.iter().any(is_cfg_test) => {
                if let Some((_, items)) = &module.content {
                    collect_fn_records(path, items, imports, out);
                }
            }
            Item::Impl(implementation)
                if !implementation.attrs.iter().any(is_cfg_test)
                    && implementation.trait_.is_none() =>
            {
                for impl_item in &implementation.items {
                    if let syn::ImplItem::Fn(function) = impl_item
                        && !function.attrs.iter().any(is_cfg_test)
                    {
                        out.push(FnRecord {
                            path,
                            name: function.sig.ident.to_string(),
                            is_command: attr_is_command(&function.attrs),
                            block: &function.block,
                            imports: imports.clone(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

struct R3File {
    findings: Vec<Finding>,
    commands: Vec<(String, Shape)>,
    helpers_with_scope: Vec<(String, bool)>,
}

fn analyze_r3_records(records: &[FnRecord<'_>]) -> R3File {
    let summaries: Vec<ProbeSummary> = records
        .iter()
        .map(|record| probe_block(record.block, &record.imports))
        .collect();
    let first_scope: Vec<bool> = records
        .iter()
        .map(|record| first_exec_requires_scope(record.block, &record.imports))
        .collect();
    let mut scope_helpers: BTreeSet<String> = shell_entry_helpers().clone();
    let mut changed = true;
    while changed {
        changed = false;
        for (index, record) in records.iter().enumerate() {
            if record.is_command {
                continue;
            }
            let probe = &summaries[index];
            let direct = probe.final_scope || probe.legacy_scope;
            let calls_scope = probe
                .called
                .iter()
                .any(|callee| scope_helpers.contains(callee));
            if (direct || calls_scope) && scope_helpers.insert(record.name.clone()) {
                changed = true;
            }
        }
    }
    let mut occ = HashMap::new();
    let mut findings = Vec::new();
    let mut commands = Vec::new();
    let mut helpers_with_scope = Vec::new();
    for (index, record) in records.iter().enumerate() {
        let path = record.path;
        let name = &record.name;
        let probe = &summaries[index];
        for _ in 0..probe.raw_spawn_blocking {
            push_finding(
                &mut findings,
                path,
                name,
                &mut occ,
                R3,
                format!("fn {name}: raw spawn_blocking"),
            );
        }
        for _ in 0..probe.useless_map_err {
            push_finding(
                &mut findings,
                path,
                name,
                &mut occ,
                R3,
                format!("fn {name}: raw map_err(|_| IpcError/StorageFailed)"),
            );
        }
        if probe.legacy_timing && !probe.timed_shell {
            push_finding(
                &mut findings,
                path,
                name,
                &mut occ,
                R3,
                format!("fn {name}: legacy timing without timed_command"),
            );
        }
        let delegate_scope = probe
            .called
            .iter()
            .any(|callee| scope_helpers.contains(callee));
        if !record.is_command {
            let has_scope = probe.final_scope || probe.legacy_scope || delegate_scope;
            if HELPER_SCOPE_CALLS.contains(&name.as_str()) || name == "require_session" {
                helpers_with_scope.push((name.clone(), has_scope));
            }
            if has_scope {
                if probe.final_scope && !first_scope[index] {
                    push_finding(
                        &mut findings,
                        path,
                        name,
                        &mut occ,
                        R3,
                        format!("fn {name}: require_scope must be first statement"),
                    );
                }
                if probe.legacy_scope && !probe.final_scope {
                    push_finding(
                        &mut findings,
                        path,
                        name,
                        &mut occ,
                        R3,
                        format!("fn {name}: legacy window scope check"),
                    );
                }
            }
            continue;
        }
        let has_any_scope = probe.final_scope || probe.legacy_scope || delegate_scope;
        let final_first = probe.final_scope && first_scope[index];
        let shape = if probe.timed_shell {
            Shape::S4
        } else if probe.blocking_shell {
            Shape::S3
        } else if final_first
            && probe.raw_spawn_blocking == 0
            && !probe.legacy_timing
            && !probe.legacy_scope
        {
            Shape::S1
        } else if (delegate_scope || final_first)
            && probe.raw_spawn_blocking == 0
            && !probe.legacy_timing
            && !probe.legacy_scope
        {
            Shape::S2
        } else {
            Shape::Legacy
        };
        if probe.final_scope && !first_scope[index] {
            push_finding(
                &mut findings,
                path,
                name,
                &mut occ,
                R3,
                format!("command {name}: require_scope must be first statement"),
            );
        }
        if !has_any_scope {
            push_finding(
                &mut findings,
                path,
                name,
                &mut occ,
                R3,
                format!("command {name}: no window scope check"),
            );
        } else if !probe.final_scope && !delegate_scope {
            push_finding(
                &mut findings,
                path,
                name,
                &mut occ,
                R3,
                format!("command {name}: legacy window scope check"),
            );
        }
        commands.push((name.clone(), shape));
    }
    R3File {
        findings,
        commands,
        helpers_with_scope,
    }
}

fn analyze_r3_files(files: &[(&str, &syn::File)]) -> R3File {
    let mut records = Vec::new();
    for (path, ast) in files {
        let imports = ImportMap::build(ast);
        collect_fn_records(path, &ast.items, &imports, &mut records);
    }
    analyze_r3_records(&records)
}

fn analyze_r3_file(path: &str, ast: &syn::File) -> R3File {
    analyze_r3_files(&[(path, ast)])
}

fn scan_r3_in_file(path: &str, ast: &syn::File) -> Vec<Finding> {
    analyze_r3_file(path, ast).findings
}

fn all_findings() -> &'static [Finding] {
    static ALL: OnceLock<Vec<Finding>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut findings = Vec::new();
        let mut command_asts: Vec<(String, syn::File)> = Vec::new();
        for (rel, source) in sources() {
            let Some(ast) = parse_non_test(rel, source) else {
                continue;
            };
            findings.extend(scan_general_file(rel, &ast));
            if rel.starts_with("crates/desktop/src/commands/") {
                command_asts.push((rel.clone(), ast));
            }
        }
        let refs: Vec<(&str, &syn::File)> = command_asts
            .iter()
            .map(|(path, ast)| (path.as_str(), ast))
            .collect();
        findings.extend(analyze_r3_files(&refs).findings);
        findings.sort();
        findings
    })
}

fn scan_source(path: &str, source: &str) -> Vec<Finding> {
    let ast = syn::parse_file(source).unwrap_or_else(|error| panic!("parse {path}: {error}"));
    let mut findings = scan_general_file(path, &ast);
    if path.starts_with("crates/desktop/src/commands/") {
        findings.extend(scan_r3_in_file(path, &ast));
    }
    findings
}

// ---------------------------------------------------------------------------
// Allowlist: identity, validation, regeneration
// ---------------------------------------------------------------------------

fn allowlist_path() -> std::path::PathBuf {
    root().join(ALLOWLIST_REL)
}

fn parse_allowlist(text: &str) -> Vec<AllowEntry> {
    let value: Value =
        serde_json::from_str(text).expect("backend_foundation_allowlist.json is JSON");
    let array = value
        .as_array()
        .expect("backend_foundation_allowlist.json is a JSON array");
    array
        .iter()
        .map(|item| {
            let field = |name: &str| {
                item.get(name)
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| {
                        panic!("allowlist entry missing string field {name}: {item}")
                    })
                    .to_string()
            };
            AllowEntry {
                rule: field("rule"),
                path: field("path"),
                snippet_hash: field("snippet_hash"),
                snippet: field("snippet"),
                reason: field("reason"),
                category: field("category"),
                consent: field("consent"),
            }
        })
        .collect()
}

fn load_allowlist() -> Vec<AllowEntry> {
    let path = allowlist_path();
    let text = fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "read {}: {error}; generate it with MYPIKPAK_REGEN_BEF_ALLOWLIST=1 cargo test -p mypikpak-desktop --test backend_foundation -- --ignored regenerate_allowlist --exact",
            path.display()
        )
    });
    parse_allowlist(&text)
}

fn serialize_allowlist(entries: &[AllowEntry]) -> String {
    let values: Vec<Value> = entries
        .iter()
        .map(|entry| {
            json!({
                "rule": entry.rule,
                "path": entry.path,
                "snippet_hash": entry.snippet_hash,
                "snippet": entry.snippet,
                "reason": entry.reason,
                "category": entry.category,
                "consent": entry.consent,
            })
        })
        .collect();
    format!(
        "{}\n",
        serde_json::to_string_pretty(&Value::Array(values)).unwrap()
    )
}

fn default_reason(rule: &str, snippet: &str) -> &'static str {
    match rule {
        R1 => {
            "Stock HTTP status classification; migrate to domain::http::classify_http(&ErrorSignal, write) (BE-R1, BEF-transport)"
        }
        R2 => {
            "Stock sleep-retry loop; migrate to domain::retry::RetryPolicy + core::shared::retry::run_retry (BE-R2, F7)"
        }
        R3 if snippet.contains("spawn_blocking") => {
            "Stock command blocking call; migrate to desktop::ipc::command::run_blocking (BE-R3)"
        }
        R3 if snippet.contains("map_err") => {
            "Stock command wildcard map_err; migrate to desktop::ipc::command::run_blocking (BE-R3)"
        }
        R3 if snippet.contains("timing") => {
            "Stock timed command without shell; migrate to desktop::ipc::command::timed_command (BE-R3)"
        }
        R3 => {
            "Stock command scope check; migrate to desktop::ipc::command::require_scope(window, WindowScope, ..) (BE-R3)"
        }
        R4 => "Stock spawn/interval; route through core::shared::tasks::TaskRegistry (BE-R4)",
        R5 => {
            "Stock SQL/read-lane/connection site; route through SqliteTransferStore::dispatch(StoreLane, job) (BE-R5, BEF-storage)"
        }
        R6 if snippet.contains("print macro") => {
            "Stock direct print macro; route through desktop::platform::diag::log_event / provider_pikpak::diag (BE-R6, F3)"
        }
        R6 => {
            "Stock diag_log/log_line call; route through platform::diag::log_event with DiagEvent (BE-R6, BEF-diag)"
        }
        R7 => {
            "Stock wall-clock/id site; use Clock port and core::shared::ids::{new_id, random_tag, new_operation_id} (BE-R7, F4)"
        }
        R9 => {
            "Stock HTTP client construction; use domain::http::ClientPolicy + Planes::from_policies / scrape::http::client_from_policy (BE-R9, BEF-transport)"
        }
        R10 => {
            "Stock literal duration/limit; name it in domain::limits or a per-crate policy module (BE-R10, BEF-transport)"
        }
        _ => "Stock site frozen until its BE entry point exists",
    }
}

fn entry_from_finding_with_consent(finding: &Finding, consent: &str) -> AllowEntry {
    let category = expected_category(finding.rule, &finding.path).to_string();
    let reason = if category == "protocol-status" {
        "Protocol status/range logic (F8): keep under domain/http or the transport mapper; category protocol-status".to_string()
    } else if category == "owner" {
        "OS-thread owner (clipboard/mpv/storage/power/thumbnail cache); register its handle with TaskRegistry (BE-R4)".to_string()
    } else {
        default_reason(finding.rule, &finding.snippet).to_string()
    };
    AllowEntry {
        rule: finding.rule.to_string(),
        path: finding.path.clone(),
        snippet_hash: finding.hash.clone(),
        snippet: finding.snippet.clone(),
        reason,
        category,
        consent: consent.to_string(),
    }
}

fn entry_from_finding(finding: &Finding) -> AllowEntry {
    entry_from_finding_with_consent(finding, "")
}

#[derive(Default)]
struct Diff {
    added: Vec<Finding>,
    stale: Vec<AllowEntry>,
    invalid: Vec<String>,
}

impl Diff {
    fn is_clean(&self) -> bool {
        self.added.is_empty() && self.stale.is_empty() && self.invalid.is_empty()
    }
}

fn diff_rule(rule: &str, findings: &[Finding], entries: &[AllowEntry]) -> Diff {
    let mut diff = Diff::default();
    let rule_entries: Vec<&AllowEntry> =
        entries.iter().filter(|entry| entry.rule == rule).collect();
    let mut entry_counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    for entry in &rule_entries {
        if entry.snippet_hash != site_hash(&entry.snippet) {
            diff.invalid.push(format!(
                "allowlist entry hash does not match its snippet (rule={rule}, path={}, hash={})",
                entry.path, entry.snippet_hash
            ));
        }
        let expected = expected_category(rule, &entry.path);
        if entry.category != expected {
            diff.invalid.push(format!(
                "allowlist entry category must be {expected} for rule={rule} path={} (got {})",
                entry.path, entry.category
            ));
        }
        *entry_counts
            .entry((entry.path.clone(), entry.snippet_hash.clone()))
            .or_insert(0) += 1;
    }
    let rule_findings: Vec<&Finding> = findings
        .iter()
        .filter(|finding| finding.rule == rule)
        .collect();
    let mut finding_counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    for finding in &rule_findings {
        *finding_counts
            .entry((finding.path.clone(), finding.hash.clone()))
            .or_insert(0) += 1;
    }
    let mut matched: BTreeMap<(String, String), usize> = BTreeMap::new();
    for finding in &rule_findings {
        let key = (finding.path.clone(), finding.hash.clone());
        let seen = matched.entry(key.clone()).or_insert(0);
        let allowed = entry_counts.get(&key).copied().unwrap_or(0);
        let expected = expected_category(rule, &finding.path);
        if *seen < allowed {
            *seen += 1;
            if let Some(entry) = rule_entries
                .iter()
                .find(|entry| entry.path == finding.path && entry.snippet_hash == finding.hash)
                && entry.category != expected
            {
                diff.invalid.push(format!(
                    "site {path}: {snippet} requires category {expected} (got {})",
                    entry.category,
                    path = finding.path,
                    snippet = finding.snippet
                ));
            }
        } else {
            diff.added.push((*finding).clone());
        }
    }
    let mut stale_seen: BTreeMap<(String, String), usize> = BTreeMap::new();
    for entry in rule_entries {
        let key = (entry.path.clone(), entry.snippet_hash.clone());
        let seen = stale_seen.entry(key.clone()).or_insert(0);
        let available = finding_counts.get(&key).copied().unwrap_or(0);
        if *seen < available {
            *seen += 1;
        } else {
            diff.stale.push(entry.clone());
        }
    }
    diff
}

fn render_diff(rule: &str, diff: &Diff) -> String {
    let mut message = format!(
        "{rule} gate failed. Entry point / how to use it: {}\n",
        entry_help(rule)
    );
    if !diff.added.is_empty() {
        message.push_str("New or unallowlisted sites (migrate them or the gate stays red):\n");
        for finding in &diff.added {
            message.push_str(&format!("  {}: {}\n", finding.path, finding.snippet));
        }
    }
    if !diff.stale.is_empty() {
        message.push_str(
            "Stale allowlist entries (site is gone; the allowlist only shrinks — remove them):\n",
        );
        for entry in &diff.stale {
            message.push_str(&format!("  {}: {}\n", entry.path, entry.snippet));
        }
    }
    if !diff.invalid.is_empty() {
        message.push_str("Invalid allowlist entries:\n");
        for line in &diff.invalid {
            message.push_str(&format!("  {line}\n"));
        }
    }
    message.push_str(
        "Only the orchestrator regenerates the baseline after merges: MYPIKPAK_REGEN_BEF_ALLOWLIST=1 cargo test -p mypikpak-desktop --test backend_foundation -- --ignored regenerate_allowlist --exact\n",
    );
    message
}

fn assert_rule(rule: &str) {
    let findings = all_findings();
    let entries = load_allowlist();
    let diff = diff_rule(rule, findings, &entries);
    assert!(diff.is_clean(), "{}", render_diff(rule, &diff));
}

fn valid_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    parts.len() == 3
        && parts[0].len() == 4
        && parts[1].len() == 2
        && parts[2].len() == 2
        && parts
            .iter()
            .all(|part| part.chars().all(|character| character.is_ascii_digit()))
        && {
            let month = parts[1].parse::<u32>().unwrap_or(0);
            let day = parts[2].parse::<u32>().unwrap_or(0);
            (1..=12).contains(&month) && (1..=31).contains(&day)
        }
}

fn gate_waiver_valid(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("GATE-WAIVER: user ") else {
        return false;
    };
    if rest.len() < 12 {
        return false;
    }
    let (date, after) = rest.split_at(10);
    if !valid_date(date) {
        return false;
    }
    let Some(quoted) = after.strip_prefix(' ') else {
        return false;
    };
    if quoted.len() < 2 || !quoted.starts_with('"') || !quoted.ends_with('"') {
        return false;
    }
    let inner = &quoted[1..quoted.len() - 1];
    !inner.trim().is_empty()
}

fn regeneration_plan(
    findings: &[Finding],
    existing: &[AllowEntry],
    waiver: Option<&str>,
) -> Result<Vec<AllowEntry>, String> {
    let waiver_value = match waiver {
        Some(text) => {
            if !gate_waiver_valid(text) {
                return Err(format!(
                    "MYPIKPAK_BEF_ALLOWLIST_WAIVER must be 'GATE-WAIVER: user YYYY-MM-DD \"...\"' (got {text:?})"
                ));
            }
            Some(text.to_string())
        }
        None => None,
    };
    let mut existing_groups: BTreeMap<(String, String, String), Vec<AllowEntry>> = BTreeMap::new();
    for entry in existing {
        existing_groups
            .entry((
                entry.rule.clone(),
                entry.path.clone(),
                entry.snippet_hash.clone(),
            ))
            .or_default()
            .push(entry.clone());
    }
    let mut new_groups: BTreeMap<(String, String, String), Vec<&Finding>> = BTreeMap::new();
    for finding in findings {
        new_groups
            .entry((
                finding.rule.to_string(),
                finding.path.clone(),
                finding.hash.clone(),
            ))
            .or_default()
            .push(finding);
    }
    let mut grew = Vec::new();
    for (key, group) in &new_groups {
        let old_count = existing_groups.get(key).map_or(0, Vec::len);
        if group.len() > old_count {
            grew.push(format!(
                "{} {} {} (+{})",
                key.0,
                key.1,
                key.2,
                group.len() - old_count
            ));
        }
    }
    if !grew.is_empty() && waiver_value.is_none() {
        return Err(format!(
            "refusing to grow backend_foundation_allowlist.json: {} entries would grow ({}); only shrink/refresh is allowed without MYPIKPAK_BEF_ALLOWLIST_WAIVER='GATE-WAIVER: user YYYY-MM-DD \"...\"'",
            grew.len(),
            grew.join("; ")
        ));
    }
    let mut entries = Vec::new();
    for (key, group) in new_groups {
        let mut old_entries = existing_groups.get(&key).cloned().unwrap_or_default();
        for finding in group {
            if !old_entries.is_empty() {
                entries.push(old_entries.remove(0));
            } else {
                let Some(consent) = waiver_value.as_deref() else {
                    return Err(
                        "new allowlist entry requires a GATE-WAIVER consent (no default consent date)"
                            .to_string(),
                    );
                };
                entries.push(entry_from_finding_with_consent(finding, consent));
            }
        }
    }
    entries.sort_by(|left, right| {
        (&left.rule, &left.path, &left.snippet_hash, &left.snippet).cmp(&(
            &right.rule,
            &right.path,
            &right.snippet_hash,
            &right.snippet,
        ))
    });
    Ok(entries)
}

#[test]
#[ignore = "tool: regenerates backend_foundation_allowlist.json; requires MYPIKPAK_REGEN_BEF_ALLOWLIST=1"]
fn regenerate_allowlist() {
    assert_eq!(
        std::env::var("MYPIKPAK_REGEN_BEF_ALLOWLIST").as_deref(),
        Ok("1"),
        "refusing to write the allowlist without MYPIKPAK_REGEN_BEF_ALLOWLIST=1 (orchestrator only)"
    );
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let findings = all_findings();
    let existing = fs::read_to_string(allowlist_path())
        .ok()
        .map(|text| parse_allowlist(&text))
        .unwrap_or_default();
    let waiver = std::env::var("MYPIKPAK_BEF_ALLOWLIST_WAIVER").ok();
    let entries = regeneration_plan(findings, &existing, waiver.as_deref())
        .unwrap_or_else(|error| panic!("{error}"));
    fs::write(allowlist_path(), serialize_allowlist(&entries)).unwrap();
}

// ---------------------------------------------------------------------------
// Named guard tests
// ---------------------------------------------------------------------------

#[test]
fn be_r1_no_status_matching_outside_classifier() {
    assert_rule(R1);
}

#[test]
fn be_r2_no_sleep_retry_loops() {
    assert_rule(R2);
}

#[test]
fn be_r3_commands_use_shell() {
    assert_rule(R3);
}

// ---------------------------------------------------------------------------
// GATE-A2: state-mutating commands must log through timed_command (BE-R3)
// ---------------------------------------------------------------------------

const MUTATING_COMMANDS: &[&str] = &[
    // archive
    "archive_issue_operation_id",
    "archive_start_extract",
    // collections
    "collection_create",
    "collection_delete",
    "collection_move",
    "collection_remove_items",
    "collection_rename",
    "collection_restore",
    "collection_set_memberships",
    "collection_set_work_cover",
    "collection_work_cover_image",
    // diagnostics
    "diagnostics_export_bundle",
    "diagnostics_open_logs_dir",
    "diagnostics_set_debug_logging",
    // duplicates
    "duplicates_find",
    "duplicates_cancel",
    "duplicates_verify",
    "duplicates_keep_rules_get",
    "duplicates_keep_rules_set",
    // library
    "library_root_remove",
    "library_roots_import",
    "library_actor_photos_cancel",
    "library_actor_photos_start",
    "library_scrape_cancel",
    "library_scrape_choose",
    "library_scrape_commit",
    "library_site_forget",
    "library_site_open",
    "library_scrape_preview",
    "library_scrape_retry",
    "library_organize_plan",
    "library_organize_start",
    "library_organize_stop",
    "library_organize_resume",
    "library_organize_undo",
    "library_set_manual_code",
    "library_subtitle_enqueue",
    "library_sync_now",
    "library_tag_delete",
    "library_tag_rename",
    "library_tags_edit",
    "library_write_discard",
    "library_write_retry",
    // pins
    "drive_apply_default_pins",
    "drive_pin_entry",
    "drive_unpin_entry",
    // playback and player
    "media_open_default_app",
    "playback_bootstrap",
    "playback_close",
    "playback_close_window",
    "playback_control",
    "playback_fit_window",
    "playback_launch_external",
    "playback_load_server_subtitle",
    "playback_open",
    "playback_pick_subtitle",
    "playback_read_image",
    "playback_read_thumbnail",
    "playback_refresh_stream",
    "playback_release_media",
    "playback_request_host_action",
    "playback_seek",
    "playback_select_subtitle_candidate",
    "playback_select_track",
    "playback_set_fullscreen",
    "playback_set_rate",
    "playback_set_volume",
    "playback_switch_variant",
    "playback_viewer_ready",
    "subtitle_ai_start",
    "subtitle_ai_stop",
    "subtitle_ai_retry",
    "subtitle_ai_download",
    "subtitle_ai_download_cancel",
    "subtitle_ai_pick_file",
    "subtitle_ai_pick_folder",
    "subtitle_ai_run_stop",
    "subtitle_ai_parts_delete",
    // play history
    "play_history_clear",
    "play_history_delete",
    "play_history_issue_clear_token",
    // search
    "search_cancel_rebuild",
    "search_history_clear",
    "search_history_remove",
    "search_rebuild",
    // session
    "session_cancel_login",
    "session_logout",
    "session_start_login",
    "session_submit_login_code",
    // settings
    "settings_clear_cache",
    "settings_pick_wallpaper",
    "settings_wallpaper_from_entry",
    "settings_update",
    // window
    "window_ack_close_request",
    "window_cancel_close",
    "window_confirm_close",
    // drive
    "drive_cancel_thumbnails",
    "drive_copy",
    "drive_create_folder",
    "drive_display_set",
    "drive_move",
    "drive_reconcile_mutation",
    "drive_rename",
    "drive_set_starred",
    // cloud
    "clip_popup_hand_over",
    "clip_popup_take_save_orders",
    "cloud_clear_tasks",
    "cloud_create_tar_pack",
    "cloud_create_tasks",
    "cloud_detect_clipboard_magnet",
    "cloud_pick_torrent",
    "cloud_read_clipboard_magnet",
    "cloud_reconcile_submission",
    "cloud_remove_task",
    "cloud_set_polling",
    "cloud_take_pending_magnet",
    "cloud_unpack_tar",
    // share
    "clip_share_open",
    "clip_share_save",
    "clip_share_view",
    "share_copy_link",
    "share_create",
    "share_issue_revoke_confirmation",
    "share_reconcile_mutation",
    "share_revoke",
    "share_save",
    "share_update",
    // trash
    "trash_delete_permanently",
    "trash_empty",
    "trash_issue_confirmation",
    "trash_move",
    "trash_reconcile_mutation",
    "trash_restore",
    // transfers
    "transfer_cancel",
    "transfer_enqueue_download",
    "transfer_enqueue_upload",
    "transfer_pause",
    "transfer_pick_directory",
    "transfer_pick_upload_sources",
    "transfer_reconcile_upload",
    "transfer_remove",
    "transfer_resume",
    "transfer_retry",
    "transfer_reveal",
    "transfer_take_dropped_sources",
    "transfer_upload_folder_control",
];

const READ_OR_SUBSCRIBE_COMMANDS: &[&str] = &[
    // account
    "account_get_security_summary",
    // archive
    "archive_get_status",
    "archive_list_entries",
    // capability
    "capability_get",
    // collections
    "collection_delete_preview",
    "collection_entry_memberships",
    "collection_list_items",
    "collection_list_tree",
    "collection_work_detail",
    "collection_work_summaries",
    // diagnostics
    "diagnostics_get_status",
    // UI log bridge: writes a log line only, no app state mutation.
    "diagnostics_log_ui",
    // library
    "library_actor_photo_urls",
    "library_candidate_pictures",
    "library_entities_page",
    "library_facets",
    "library_roots_contains",
    "library_roots_list",
    "library_roots_merge_count",
    "library_subtitle_status",
    "library_scrape_results",
    "library_scrape_status",
    "library_site_state",
    "library_organize_plan_page",
    "library_organize_status",
    "library_work_detail",
    "library_work_details",
    "library_work_length",
    "library_works_page",
    "library_write_ops_list",
    // pins
    "drive_list_pins",
    // playback and player
    "playback_event",
    "playback_list_external_players",
    "playback_list_server_subtitles",
    "playback_read_text",
    "playback_subtitle_candidates",
    "subtitle_ai_subscribe",
    "subtitle_ai_parts",
    "workspace_feedback",
    // play history
    "play_history_list",
    "play_history_snapshot",
    // search
    "search_history_list",
    "search_index_status",
    "search_names_taken",
    "search_query",
    "search_sibling_names",
    // session
    "session_get",
    "session_subscribe",
    // settings
    "desktop_check_update",
    "settings_get",
    "settings_test_proxy",
    // drive
    "drive_display_list",
    "drive_facet_snapshot",
    "drive_force_sync",
    "drive_folder_previews",
    "drive_get",
    "drive_list",
    "drive_list_facet",
    "drive_list_folders",
    "drive_subscribe_changes",
    "trash_subscribe_changes",
    "drive_thumbnail_handles",
    // cloud
    "clip_popup_payload",
    // Window navigation only (focus workspace + emit event), no data mutation.
    "clip_popup_open_main",
    "clip_popup_open_folder",
    "save_announce",
    // Window presentation only (show/focus/hide the main window), no data
    // mutation; startup paint state is presentation, not user data.
    "window_main_ready",
    "cloud_get_tar_status",
    "cloud_link_preview",
    "cloud_list_tasks",
    "cloud_precheck_links",
    "cloud_read_clipboard_share",
    "cloud_subscribe",
    "cloud_tasks_snapshot",
    // share
    "share_browse",
    "share_get",
    "share_list",
    "share_resolve_code",
    "share_snapshot",
    // trash
    "trash_list",
    "trash_snapshot",
    // transfers
    "transfer_get_snapshot",
    "transfer_subscribe",
    "transfer_upload_folder_failures",
    "transfer_upload_folder_files",
    "transfer_upload_folders",
];

fn command_mutation_scope_path(path: &str) -> bool {
    path.starts_with("crates/desktop/src/commands/")
}

fn analyze_command_mutations(files: &[(String, syn::File)]) -> Vec<String> {
    let mut records: Vec<FnRecord<'_>> = Vec::new();
    for (path, ast) in files {
        let imports = ImportMap::build(ast);
        collect_fn_records(path, &ast.items, &imports, &mut records);
    }
    let summaries: Vec<ProbeSummary> = records
        .iter()
        .map(|record| probe_block(record.block, &record.imports))
        .collect();
    let shell_helpers = shell_entry_helpers();
    let mut timed_helpers: BTreeSet<(String, String)> = BTreeSet::new();
    let mut changed = true;
    while changed {
        changed = false;
        for (index, record) in records.iter().enumerate() {
            if record.is_command {
                continue;
            }
            let probe = &summaries[index];
            let direct = probe.timed_shell;
            let via_helper = probe.called.iter().any(|callee| {
                shell_helpers.contains(callee)
                    || timed_helpers.contains(&(record.path.to_string(), callee.clone()))
            });
            if (direct || via_helper)
                && timed_helpers.insert((record.path.to_string(), record.name.clone()))
            {
                changed = true;
            }
        }
    }
    let mut errors = Vec::new();
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for (index, record) in records.iter().enumerate() {
        if !record.is_command {
            continue;
        }
        let name = record.name.clone();
        let path = record.path.to_string();
        let mutating = MUTATING_COMMANDS.contains(&name.as_str());
        let read = READ_OR_SUBSCRIBE_COMMANDS.contains(&name.as_str());
        if mutating && read {
            errors.push(format!(
                "command {name} ({path}) is listed in both MUTATING_COMMANDS and READ_OR_SUBSCRIBE_COMMANDS"
            ));
            continue;
        }
        if !mutating && !read {
            errors.push(format!(
                "unlisted #[tauri::command] {name} ({path}): add it to MUTATING_COMMANDS (route through timed_command) or READ_OR_SUBSCRIBE_COMMANDS"
            ));
            continue;
        }
        if let Some(previous) = seen.insert(name.clone(), path.clone()) {
            errors.push(format!(
                "duplicate #[tauri::command] {name} ({path} and {previous})"
            ));
        }
        if mutating {
            let probe = &summaries[index];
            let via_helper = probe.called.iter().any(|callee| {
                shell_helpers.contains(callee)
                    || timed_helpers.contains(&(path.clone(), callee.clone()))
            });
            if !probe.timed_shell && !via_helper {
                errors.push(format!(
                    "mutation command {name} ({path}) must route through timed_command or timed_command_sync (crates/desktop/src/ipc/command.rs:106)"
                ));
            }
        }
    }
    for name in MUTATING_COMMANDS
        .iter()
        .chain(READ_OR_SUBSCRIBE_COMMANDS.iter())
    {
        if !seen.contains_key(*name) {
            errors.push(format!(
                "stale command classification entry {name}: no matching #[tauri::command] in scope"
            ));
        }
    }
    errors
}

fn command_mutation_files() -> Vec<(String, syn::File)> {
    sources()
        .iter()
        .filter(|(rel, _)| command_mutation_scope_path(rel))
        .filter_map(|(rel, source)| parse_non_test(rel, source).map(|ast| (rel.clone(), ast)))
        .collect()
}

/// LC-126 G5: closed list of synchronous `#[tauri::command]` functions that only
/// touch memory or a window handle. Shrink-only; growth needs GATE-WAIVER.
const SYNC_MEMORY_COMMANDS: &[&str] = &[
    "capability_get",
    "clip_popup_payload",
    "clip_popup_open_main",
    "clip_popup_open_folder",
    "window_main_ready",
    "window_ack_close_request",
    "window_confirm_close",
    "window_cancel_close",
];

struct StoreOrServiceCallProbe {
    hits: Vec<String>,
}

impl<'ast> Visit<'ast> for StoreOrServiceCallProbe {
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let name = call.method.to_string();
        if matches!(name.as_str(), "dispatch" | "block_on" | "store" | "service") {
            self.hits.push(format!(".{name}()"));
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_field(&mut self, field: &'ast syn::ExprField) {
        let name = member_name(&field.member);
        if matches!(name.as_str(), "store" | "service" | "db") {
            self.hits.push(format!(".{name}"));
        }
        visit::visit_expr_field(self, field);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = call.func.as_ref() {
            let full = joined(&path.path);
            if full.ends_with("run_blocking")
                || full.ends_with("block_on")
                || full.ends_with("Connection::open")
                || full.ends_with("Connection::open_with_flags")
            {
                self.hits.push(format!("{full}()"));
            }
        }
        visit::visit_expr_call(self, call);
    }
}

fn analyze_sync_commands(files: &[(String, syn::File)]) -> Vec<String> {
    let mut errors = Vec::new();
    let mut seen_sync = BTreeSet::new();
    for (path, ast) in files {
        for item in &ast.items {
            let Item::Fn(function) = item else {
                continue;
            };
            if !attr_is_command(&function.attrs) || function.sig.asyncness.is_some() {
                continue;
            }
            let name = function.sig.ident.to_string();
            seen_sync.insert(name.clone());
            if !SYNC_MEMORY_COMMANDS.contains(&name.as_str()) {
                errors.push(format!(
                    "synchronous #[tauri::command] {name} ({path}) is not allowed (LC-126 G5): make it async and use run_blocking/timed_command"
                ));
                continue;
            }
            let mut probe = StoreOrServiceCallProbe { hits: Vec::new() };
            probe.visit_block(&function.block);
            if !probe.hits.is_empty() {
                errors.push(format!(
                    "synchronous memory-only command {name} ({path}) calls a store or service: {}",
                    probe.hits.join(", ")
                ));
            }
        }
    }
    for name in SYNC_MEMORY_COMMANDS {
        if !seen_sync.contains(*name) {
            errors.push(format!(
                "stale sync command entry {name}: remove it from SYNC_MEMORY_COMMANDS"
            ));
        }
    }
    errors
}

#[test]
fn be_r3_write_commands_use_timed_command() {
    let files = command_mutation_files();
    let errors = analyze_command_mutations(&files);
    assert!(
        errors.is_empty(),
        "GATE-A2 BE-R3 mutation logging gate failed:\n{}",
        errors.join("\n")
    );
}

#[test]
fn lc126_g5_sync_commands_are_closed_and_memory_only() {
    let files = command_mutation_files();
    let errors = analyze_sync_commands(&files);
    assert!(
        errors.is_empty(),
        "LC-126 G5 sync command gate failed:\n{}",
        errors.join("\n")
    );
}

#[test]
fn be_r4_no_untracked_spawns() {
    assert_rule(R4);
}

#[test]
fn be_r5_no_sql_outside_storage() {
    assert_rule(R5);
}

#[test]
fn be_r5_read_fns_use_read_lane() {
    assert_rule(R5);
}

#[test]
fn be_r5_raw_connections_owned() {
    assert_rule(R5);
}

#[test]
fn be_r6_logs_through_event() {
    assert_rule(R6);
}

#[test]
fn be_r7_no_duplicate_time_id_helpers() {
    assert_rule(R7);
}

#[test]
fn be_r9_single_client_factory() {
    assert_rule(R9);
}

#[test]
fn be_r10_no_literal_timeouts() {
    assert_rule(R10);
}

#[test]
fn lc9_events_name_their_window() {
    assert_rule(LC9);
}

#[test]
fn allowlist_entries_are_live() {
    let findings = all_findings();
    let entries = load_allowlist();
    for rule in [R1, R2, R3, R4, R5, R6, R7, R9, R10, LC9] {
        let diff = diff_rule(rule, findings, &entries);
        assert!(diff.is_clean(), "{}", render_diff(rule, &diff));
    }
}

#[test]
fn allowlist_has_consent_dates() {
    let entries = load_allowlist();
    let known = [R1, R2, R3, R4, R5, R6, R7, R9, R10, LC9];
    for entry in &entries {
        assert!(
            known.contains(&entry.rule.as_str()),
            "unknown rule {}",
            entry.rule
        );
        assert!(
            !entry.reason.trim().is_empty() && !entry.reason.contains("TODO"),
            "{}: {} missing a concrete reason",
            entry.path,
            entry.snippet
        );
        assert!(
            matches!(
                entry.category.as_str(),
                "stock-freeze" | "protocol-status" | "owner"
            ),
            "{}: {} has unknown category {}",
            entry.path,
            entry.snippet,
            entry.category
        );
        let consent = entry.consent.as_str();
        assert!(
            valid_date(consent) || gate_waiver_valid(consent),
            "{}: {} has invalid consent {:?} (YYYY-MM-DD or GATE-WAIVER: user YYYY-MM-DD \"...\" required)",
            entry.path,
            entry.snippet,
            entry.consent
        );
        assert_eq!(
            entry.snippet_hash,
            site_hash(&entry.snippet),
            "{}: {} hash does not match snippet",
            entry.path,
            entry.snippet
        );
    }
}

#[test]
fn allowlist_site_identity_detects_removed_site() {
    let path = "crates/desktop/src/commands/fixture.rs";
    let source = "#[tauri::command]\npub fn fixture_cmd() { access::require_window(\"workspace\", &[\"workspace\"]); }\n";
    let findings: Vec<Finding> = scan_source(path, source)
        .into_iter()
        .filter(|finding| finding.rule == R3)
        .collect();
    assert!(!findings.is_empty(), "fixture must produce an R3 finding");
    let entries: Vec<AllowEntry> = findings.iter().map(entry_from_finding).collect();
    let clean = diff_rule(R3, &findings, &entries);
    assert!(clean.is_clean(), "{}", render_diff(R3, &clean));
    let removed = diff_rule(R3, &findings[1..], &entries);
    assert!(
        !removed.stale.is_empty(),
        "removed site must leave a stale entry"
    );
    assert!(
        !removed.is_clean() && render_diff(R3, &removed).contains("Stale allowlist entries"),
        "stale entry must fail the gate"
    );
    let mut extra = findings.clone();
    extra.push(Finding {
        rule: R3,
        path: path.to_string(),
        snippet: "fn fixture_extra: raw spawn_blocking".into(),
        hash: site_hash("fn fixture_extra: raw spawn_blocking"),
        function: "fixture_extra".into(),
    });
    let added = diff_rule(R3, &extra, &entries);
    assert!(!added.added.is_empty(), "new site must fail as added");
}

#[test]
fn protocol_status_category_allows_range_logic() {
    let protocol_path = "crates/provider-pikpak/src/ops/download.rs";
    let protocol_findings: Vec<Finding> = scan_source(
        protocol_path,
        "fn open(resp: Resp) { if resp.status == 206 { } }\n",
    )
    .into_iter()
    .filter(|finding| finding.rule == R1)
    .collect();
    assert_eq!(protocol_findings.len(), 1);
    let protocol_entry = entry_from_finding(&protocol_findings[0]);
    assert_eq!(protocol_entry.category, "protocol-status");
    let clean = diff_rule(
        R1,
        &protocol_findings,
        std::slice::from_ref(&protocol_entry),
    );
    assert!(
        clean.is_clean(),
        "protocol-status category must allow range logic: {}",
        render_diff(R1, &clean)
    );
    let mut wrong_category = protocol_entry.clone();
    wrong_category.category = "stock-freeze".into();
    let rejected = diff_rule(R1, &protocol_findings, &[wrong_category]);
    assert!(
        !rejected.is_clean() && !rejected.invalid.is_empty(),
        "protocol path must stay in protocol-status category"
    );
    let stock_path = "crates/provider-pikpak/src/ops/other.rs";
    let stock_findings: Vec<Finding> = scan_source(
        stock_path,
        "fn classify(resp: Resp) { if resp.status == 206 { } }\n",
    )
    .into_iter()
    .filter(|finding| finding.rule == R1)
    .collect();
    let stock_entry = entry_from_finding(&stock_findings[0]);
    assert_eq!(stock_entry.category, "stock-freeze");
    let stock_clean = diff_rule(R1, &stock_findings, std::slice::from_ref(&stock_entry));
    assert!(stock_clean.is_clean(), "{}", render_diff(R1, &stock_clean));
    let mut misclassified = stock_entry;
    misclassified.category = "protocol-status".into();
    let rejected = diff_rule(R1, &stock_findings, &[misclassified]);
    assert!(
        !rejected.is_clean(),
        "non-protocol path must not use protocol-status category"
    );
    let unallowlisted = diff_rule(R1, &protocol_findings, &[]);
    assert!(
        !unallowlisted.added.is_empty(),
        "new protocol-status site still needs an explicit allowlist entry"
    );
}

fn rule_findings(rule: &str, path: &str, source: &str) -> Vec<Finding> {
    scan_source(path, source)
        .into_iter()
        .filter(|finding| finding.rule == rule)
        .collect()
}

fn assert_finding_contains(rule: &str, path: &str, source: &str, needle: &str) {
    let findings = rule_findings(rule, path, source);
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains(needle)),
        "{rule} expected a finding containing {needle:?} at {path}, got {:?}",
        findings
            .iter()
            .map(|finding| finding.snippet.clone())
            .collect::<Vec<_>>()
    );
}

#[test]
fn be_r2_loops_classified_in_inventory() {
    let text = fs::read_to_string(root().join(INVENTORY_REL))
        .unwrap_or_else(|error| panic!("read {INVENTORY_REL}: {error}"));
    let value: Value = serde_json::from_str(&text).expect("retry inventory is JSON");
    let array = value.as_array().expect("retry inventory is a JSON array");
    // Coverage is proven below (every R2 loop is classified) and by
    // retry_inventory_entries_exist (every entry is a live loop); a fixed floor
    // would block migrating loops onto run_retry / pollers (BEF R9, 2026-12-17).
    assert!(
        !array.is_empty(),
        "retry inventory must not be empty (got {})",
        array.len()
    );
    let mut entries = HashMap::new();
    for item in array {
        let site = item
            .get("site")
            .and_then(Value::as_str)
            .expect("inventory site")
            .to_string();
        let class = item
            .get("class")
            .and_then(Value::as_str)
            .expect("inventory class");
        assert!(
            matches!(class, "run_retry" | "named_poller" | "protocol"),
            "{site}: invalid class {class}"
        );
        let test = item
            .get("test")
            .and_then(Value::as_str)
            .expect("inventory test");
        assert!(!test.trim().is_empty(), "{site}: missing test name");
        assert!(
            entries.insert(site.clone(), class.to_string()).is_none(),
            "duplicate inventory site {site}"
        );
    }
    let findings = all_findings();
    let loops: Vec<&Finding> = findings
        .iter()
        .filter(|finding| finding.rule == R2)
        .collect();
    assert!(!loops.is_empty(), "R2 guard must find sleep loops");
    let missing: Vec<String> = loops
        .iter()
        .map(|finding| format!("{}::{}", finding.path, finding.function))
        .filter(|site| !entries.contains_key(site))
        .collect();
    assert!(
        missing.is_empty(),
        "R2 loops not classified in {INVENTORY_REL}: {missing:?}"
    );
}

struct LoopFinder {
    found: bool,
}

impl<'ast> Visit<'ast> for LoopFinder {
    fn visit_expr_loop(&mut self, item: &'ast syn::ExprLoop) {
        self.found = true;
        visit::visit_expr_loop(self, item);
    }
    fn visit_expr_for_loop(&mut self, item: &'ast syn::ExprForLoop) {
        self.found = true;
        visit::visit_expr_for_loop(self, item);
    }
    fn visit_expr_while(&mut self, item: &'ast syn::ExprWhile) {
        self.found = true;
        visit::visit_expr_while(self, item);
    }
}

fn find_function_block<'a>(items: &'a [Item], name: &str) -> Option<&'a syn::Block> {
    for item in items {
        match item {
            Item::Fn(function) if function.sig.ident == name => return Some(&function.block),
            Item::Mod(module) => {
                if let Some((_, items)) = &module.content
                    && let Some(block) = find_function_block(items, name)
                {
                    return Some(block);
                }
            }
            Item::Impl(implementation) => {
                for impl_item in &implementation.items {
                    if let syn::ImplItem::Fn(function) = impl_item
                        && function.sig.ident == name
                    {
                        return Some(&function.block);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// Evaluate a `cfg(...)` predicate as a normal `cargo test` build sees it on
/// this host. Unknown configuration is `None` (may be active).
fn test_cfg(meta: &syn::Meta) -> Option<bool> {
    use syn::{Meta, Token, punctuated::Punctuated};
    if let Meta::Path(path) = meta {
        return if path.is_ident("test") {
            Some(true)
        } else if path.is_ident("windows") {
            Some(cfg!(windows))
        } else if path.is_ident("unix") {
            Some(cfg!(unix))
        } else if path.is_ident("debug_assertions") {
            Some(cfg!(debug_assertions))
        } else {
            None
        };
    }
    if let Meta::NameValue(value) = meta {
        let syn::Expr::Lit(lit) = &value.value else {
            return None;
        };
        let syn::Lit::Str(text) = &lit.lit else {
            return None;
        };
        if value.path.is_ident("feature") {
            return Some(false);
        }
        if value.path.is_ident("target_os") {
            return match text.value().as_str() {
                "windows" => Some(cfg!(target_os = "windows")),
                "linux" => Some(cfg!(target_os = "linux")),
                "macos" => Some(cfg!(target_os = "macos")),
                _ => None,
            };
        }
        return None;
    }
    let Meta::List(list) = meta else {
        return None;
    };
    let nested = list
        .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        .ok()?;
    if list.path.is_ident("not") {
        if nested.len() != 1 {
            return Some(false);
        }
        return test_cfg(nested.first()?).map(|value| !value);
    }
    if list.path.is_ident("all") {
        let mut unknown = false;
        for item in &nested {
            match test_cfg(item) {
                Some(false) => return Some(false),
                Some(true) => {}
                None => unknown = true,
            }
        }
        return if unknown { None } else { Some(true) };
    }
    if list.path.is_ident("any") {
        let mut unknown = false;
        for item in &nested {
            match test_cfg(item) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => unknown = true,
            }
        }
        return if unknown { None } else { Some(false) };
    }
    None
}

fn cfg_false_description(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if attr.path().is_ident("cfg")
            && let Ok(meta) = attr.parse_args::<syn::Meta>()
            && test_cfg(&meta) == Some(false)
        {
            let tokens = attr
                .meta
                .require_list()
                .map(|list| list.tokens.to_string())
                .unwrap_or_default();
            let compact = tokens.split_whitespace().collect::<Vec<_>>().join(" ");
            return Some(format!("cfg({compact})"));
        }
    }
    None
}

fn has_test_attribute(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("test")
            || attr
                .path()
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "test")
    })
}

fn has_ignore_attribute(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| attr.path().is_ident("ignore"))
}

fn parse_inventory_test_reference(test: &str) -> Option<(&str, &str)> {
    let (path, name) = test.rsplit_once("::")?;
    if !path.ends_with(".rs") || path.contains(':') || path.contains('\\') {
        return None;
    }
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    let mut chars = name.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    Some((path, name))
}

fn inventory_crate_name(rel: &str) -> Option<&str> {
    let mut parts = rel.split('/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("crates"), Some(name), Some(_)) if !name.is_empty() => Some(name),
        _ => None,
    }
}

fn is_test_target_root(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    (parts.len() == 4
        && parts[0] == "crates"
        && !parts[1].is_empty()
        && parts[2] == "tests"
        && parts[3].ends_with(".rs"))
        || (parts.len() == 5
            && parts[0] == "crates"
            && !parts[1].is_empty()
            && parts[2] == "tests"
            && parts[4] == "main.rs")
}

fn is_src_file(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    parts.len() >= 4 && parts[0] == "crates" && !parts[1].is_empty() && parts[2] == "src"
}

fn normalize_relative(path: &Path) -> Option<String> {
    use std::path::Component;
    let mut parts: Vec<String> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(parts.join("/"))
}

fn module_targets(file_rel: &str, module_dir: &Path, module: &syn::ItemMod) -> Vec<String> {
    let folder = Path::new(file_rel)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let explicit = module.attrs.iter().find_map(|attr| {
        if attr.path().is_ident("path")
            && let syn::Meta::NameValue(value) = &attr.meta
            && let syn::Expr::Lit(lit) = &value.value
            && let syn::Lit::Str(text) = &lit.lit
        {
            return Some(text.value());
        }
        None
    });
    if let Some(rel) = explicit {
        return normalize_relative(&folder.join(rel)).into_iter().collect();
    }
    let name = module.ident.to_string();
    let mut targets = Vec::new();
    for candidate in [
        module_dir.join(format!("{name}.rs")),
        module_dir.join(&name).join("mod.rs"),
    ] {
        if let Some(rel) = normalize_relative(&candidate) {
            targets.push(rel);
        }
    }
    targets
}

#[derive(Default)]
struct ReachableFiles {
    reached: BTreeSet<String>,
    cfg_test: BTreeSet<String>,
}

struct ReachWalker<'a> {
    root: &'a Path,
    reach: ReachableFiles,
    visited: BTreeSet<(String, bool)>,
}

impl ReachWalker<'_> {
    fn walk_file(&mut self, rel: &str, inherited_cfg_test: bool) {
        if !self.visited.insert((rel.to_string(), inherited_cfg_test)) {
            return;
        }
        let path = self.root.join(rel);
        let Ok(source) = fs::read_to_string(path) else {
            return;
        };
        let Ok(ast) = syn::parse_file(&source) else {
            return;
        };
        if cfg_false_description(&ast.attrs).is_some() {
            return;
        }
        let under_cfg_test = inherited_cfg_test || ast.attrs.iter().any(is_cfg_test);
        self.reach.reached.insert(rel.to_string());
        if under_cfg_test {
            self.reach.cfg_test.insert(rel.to_string());
        }
        let file_path = Path::new(rel);
        let folder = file_path
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .to_path_buf();
        let stem = file_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("");
        let module_dir = if matches!(stem, "lib" | "main" | "mod") {
            folder
        } else {
            folder.join(stem)
        };
        self.walk_items(rel, &module_dir, &ast.items, under_cfg_test);
    }

    fn walk_items(
        &mut self,
        file_rel: &str,
        module_dir: &Path,
        items: &[Item],
        under_cfg_test: bool,
    ) {
        for item in items {
            let Item::Mod(module) = item else {
                continue;
            };
            if cfg_false_description(&module.attrs).is_some() {
                continue;
            }
            let child_cfg_test = under_cfg_test || module.attrs.iter().any(is_cfg_test);
            if let Some((_, inner)) = &module.content {
                let child_dir = module_dir.join(module.ident.to_string());
                self.walk_items(file_rel, &child_dir, inner, child_cfg_test);
            } else {
                for target in module_targets(file_rel, module_dir, module) {
                    if self.root.join(&target).is_file() {
                        self.walk_file(&target, child_cfg_test);
                    }
                }
            }
        }
    }
}

fn reachable_from_roots(root: &Path, roots: &[String]) -> ReachableFiles {
    let mut walker = ReachWalker {
        root,
        reach: ReachableFiles::default(),
        visited: BTreeSet::new(),
    };
    for rel in roots {
        walker.walk_file(rel, false);
    }
    walker.reach
}

fn test_target_roots(root: &Path, crate_name: &str) -> Vec<String> {
    let mut roots = Vec::new();
    let tests = root.join("crates").join(crate_name).join("tests");
    let Ok(entries) = fs::read_dir(tests) else {
        return roots;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
            if let Some(rel) = path.strip_prefix(root).ok().and_then(normalize_relative) {
                roots.push(rel);
            }
        } else if path.is_dir() {
            let main = path.join("main.rs");
            if main.is_file()
                && let Some(rel) = main.strip_prefix(root).ok().and_then(normalize_relative)
            {
                roots.push(rel);
            }
        }
    }
    roots.sort();
    roots
}

fn crate_src_roots(root: &Path, crate_name: &str) -> Vec<String> {
    let mut roots = Vec::new();
    for name in ["lib.rs", "main.rs"] {
        let path = root.join("crates").join(crate_name).join("src").join(name);
        if path.is_file()
            && let Some(rel) = path.strip_prefix(root).ok().and_then(normalize_relative)
        {
            roots.push(rel);
        }
    }
    roots
}

struct InventoryTestFn<'a> {
    function: &'a syn::ItemFn,
    under_cfg_test_module: bool,
    cfg_false: Option<String>,
}

fn collect_inventory_test_fns<'a>(
    items: &'a [Item],
    name: &str,
    under_cfg_test_module: bool,
    inherited_cfg_false: Option<String>,
    out: &mut Vec<InventoryTestFn<'a>>,
) {
    for item in items {
        match item {
            Item::Fn(function) => {
                if function.sig.ident == name {
                    out.push(InventoryTestFn {
                        function,
                        under_cfg_test_module,
                        cfg_false: inherited_cfg_false
                            .clone()
                            .or_else(|| cfg_false_description(&function.attrs)),
                    });
                }
            }
            Item::Mod(module) => {
                let cfg_false = inherited_cfg_false
                    .clone()
                    .or_else(|| cfg_false_description(&module.attrs));
                let test_module = under_cfg_test_module || module.attrs.iter().any(is_cfg_test);
                if let Some((_, inner)) = &module.content {
                    collect_inventory_test_fns(inner, name, test_module, cfg_false, out);
                }
            }
            _ => {}
        }
    }
}

fn retry_inventory_errors(root: &Path, array: &[Value]) -> Vec<String> {
    let mut errors = Vec::new();
    let mut test_reach: HashMap<String, ReachableFiles> = HashMap::new();
    let mut src_reach: HashMap<String, ReachableFiles> = HashMap::new();
    for item in array {
        let site = item
            .get("site")
            .and_then(Value::as_str)
            .expect("inventory site");
        if let Some((site_path, fn_name)) = site.rsplit_once("::") {
            let file = root.join(site_path);
            match fs::read_to_string(&file) {
                Ok(source) => match syn::parse_file(&source) {
                    Ok(ast) => match find_function_block(&ast.items, fn_name) {
                        Some(block) => {
                            let mut finder = LoopFinder { found: false };
                            finder.visit_block(block);
                            if !finder.found {
                                errors.push(format!("{site}: function does not contain a loop"));
                            }
                        }
                        None => errors.push(format!("{site}: function not found in source")),
                    },
                    Err(error) => errors.push(format!("{site}: parse error {error}")),
                },
                Err(error) => errors.push(format!("{site}: file not readable ({error})")),
            }
        } else {
            errors.push(format!("{site}: site must be path::function"));
        }
        if item.get("planned").is_some() {
            errors.push(format!(
                "{site}: remove the planned key; bind the entry to a real test"
            ));
        }
        let Some(test) = item.get("test").and_then(Value::as_str) else {
            errors.push(format!("{site}: missing test reference"));
            continue;
        };
        let Some((test_path, test_fn)) = parse_inventory_test_reference(test) else {
            errors.push(format!(
                "{site}: test {test:?} must be <repo path>.rs::<fn>"
            ));
            continue;
        };
        let source = match fs::read_to_string(root.join(test_path)) {
            Ok(source) => source,
            Err(error) => {
                errors.push(format!(
                    "{site}: test file {test_path} not readable ({error})"
                ));
                continue;
            }
        };
        let ast = match syn::parse_file(&source) {
            Ok(ast) => ast,
            Err(error) => {
                errors.push(format!("{site}: test file {test_path} parse error {error}"));
                continue;
            }
        };
        let mut candidates = Vec::new();
        collect_inventory_test_fns(
            &ast.items,
            test_fn,
            ast.attrs.iter().any(is_cfg_test),
            cfg_false_description(&ast.attrs),
            &mut candidates,
        );
        if candidates.is_empty() {
            errors.push(format!("{site}: fn {test_fn} not found in {test_path}"));
            continue;
        }
        let crate_name = inventory_crate_name(test_path);
        let mut candidate_errors = Vec::new();
        let mut valid = false;
        for candidate in candidates {
            let function = candidate.function;
            let mut problem = None;
            if let Some(cfg) = &candidate.cfg_false {
                problem = Some(format!(
                    "{site}: fn {test_fn} in {test_path} is disabled by {cfg} in a normal cargo test"
                ));
            } else if !has_test_attribute(&function.attrs) {
                problem = Some(format!(
                    "{site}: fn {test_fn} in {test_path} lacks a #[test]/#[tokio::test] attribute"
                ));
            } else if has_ignore_attribute(&function.attrs) {
                problem = Some(format!("{site}: fn {test_fn} in {test_path} is #[ignore]d"));
            } else {
                let path_ok = if is_test_target_root(test_path) {
                    true
                } else if is_src_file(test_path) {
                    let Some(crate_name) = crate_name else {
                        candidate_errors.push(format!(
                            "{site}: test file {test_path} is not a test target root or reachable via mod/#[path] from one"
                        ));
                        continue;
                    };
                    let reach = src_reach.entry(crate_name.to_string()).or_insert_with(|| {
                        reachable_from_roots(root, &crate_src_roots(root, crate_name))
                    });
                    reach.reached.contains(test_path)
                        && (reach.cfg_test.contains(test_path) || candidate.under_cfg_test_module)
                } else {
                    let Some(crate_name) = crate_name else {
                        candidate_errors.push(format!(
                            "{site}: test file {test_path} is not a test target root or reachable via mod/#[path] from one"
                        ));
                        continue;
                    };
                    let reach = test_reach.entry(crate_name.to_string()).or_insert_with(|| {
                        reachable_from_roots(root, &test_target_roots(root, crate_name))
                    });
                    reach.reached.contains(test_path)
                };
                if !path_ok {
                    problem = Some(format!(
                        "{site}: test file {test_path} is not a test target root or reachable via mod/#[path] from one (or a #[cfg(test)] module of a src file)"
                    ));
                }
            }
            if let Some(problem) = problem {
                candidate_errors.push(problem);
            } else {
                valid = true;
                break;
            }
        }
        if !valid {
            errors.extend(candidate_errors);
        }
    }
    errors
}

#[test]
fn retry_inventory_entries_exist() {
    let text = fs::read_to_string(root().join(INVENTORY_REL))
        .unwrap_or_else(|error| panic!("read {INVENTORY_REL}: {error}"));
    let value: Value = serde_json::from_str(&text).expect("retry inventory is JSON");
    let array = value.as_array().expect("retry inventory is a JSON array");
    let errors = retry_inventory_errors(&root(), array);
    assert!(
        errors.is_empty(),
        "inventory errors:\n{}",
        errors.join("\n")
    );
}

#[test]
fn retry_inventory_rejects_planned_missing_ignored_and_unreachable_tests() {
    let dir = tempfile::tempdir().unwrap();
    let fixture_root = dir.path();
    let write = |rel: &str, source: &str| {
        let path = fixture_root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    };
    write(
        "crates/foo/src/site.rs",
        "fn site_loop() { loop { break; } }\n",
    );
    write(
        "crates/foo/tests/valid.rs",
        r#"
#[test]
fn valid_entry() {}

#[test]
#[ignore]
fn ignored_entry() {}

fn helper_without_test() {}

#[cfg(not(test))]
#[test]
fn never_in_normal_test() {}
"#,
    );
    write(
        "crates/foo/tests/suite.rs",
        "#[path = \"nested/child.rs\"]\nmod child;\n",
    );
    write(
        "crates/foo/tests/nested/child.rs",
        "#[test]\nfn reachable_child() {}\n",
    );
    write(
        "crates/foo/tests/nested/orphan.rs",
        "#[test]\nfn orphan_entry() {}\n",
    );
    let entry = |test: &str| {
        json!({
            "site": "crates/foo/src/site.rs::site_loop",
            "class": "run_retry",
            "test": test,
        })
    };
    let valid = vec![
        entry("crates/foo/tests/valid.rs::valid_entry"),
        entry("crates/foo/tests/nested/child.rs::reachable_child"),
    ];
    let errors = retry_inventory_errors(fixture_root, &valid);
    assert!(errors.is_empty(), "valid entries must pass: {errors:?}");
    let cases = [
        (
            json!({
                "site": "crates/foo/src/site.rs::site_loop",
                "class": "run_retry",
                "test": "crates/foo/tests/valid.rs::valid_entry",
                "planned": true,
            }),
            "planned",
        ),
        (entry("crates/foo/tests/valid.rs::missing_fn"), "not found"),
        (
            entry("crates/foo/tests/valid.rs::helper_without_test"),
            "#[test]",
        ),
        (
            entry("crates/foo/tests/valid.rs::ignored_entry"),
            "#[ignore]",
        ),
        (
            entry("crates/foo/tests/valid.rs::never_in_normal_test"),
            "cfg",
        ),
        (
            entry("crates/foo/tests/nested/orphan.rs::orphan_entry"),
            "reachable",
        ),
        (entry("crates/foo/tests/valid.rs"), ".rs::"),
    ];
    for (case, needle) in cases {
        let errors = retry_inventory_errors(fixture_root, std::slice::from_ref(&case));
        assert!(
            errors.iter().any(|error| error.contains(needle)),
            "expected error containing {needle:?} for {case}, got {errors:?}"
        );
    }
}

#[test]
fn command_shapes_classified() {
    let fixture_path = "crates/desktop/src/commands/fixture.rs";
    let fixture = r#"
fn service(window: &Window) { access::require_window(window.label(), &["workspace"]).unwrap(); }
#[tauri::command]
pub fn sync_cmd(window: Window) { access::require_scope(&window, Scope::Workspace, None).unwrap(); }
#[tauri::command]
pub fn helper_cmd(window: Window) { service(&window); }
#[tauri::command]
pub async fn blocking_cmd(window: Window, state: State<AppState>) -> Result<(), IpcError> {
    access::require_scope(&window, Scope::Workspace, None)?;
    run_blocking(|| Ok(())).await
}
#[tauri::command]
pub async fn blocking_or_cmd(window: Window) -> Result<(), IpcError> {
    access::require_scope(&window, Scope::Workspace, None)?;
    run_blocking_or(|| Ok(()), DomainError::FileFailed).await
}
#[tauri::command]
pub async fn timed_cmd(window: Window, state: State<AppState>) -> Result<(), IpcError> {
    access::require_scope(&window, Scope::Workspace, None)?;
    timed_command(&state, "fixture.op", IpcError::from, async { Ok(()) }).await
}
#[tauri::command]
pub async fn legacy_cmd(window: Window) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    tokio::task::spawn_blocking(|| ()).await.map_err(|_| IpcError::from(DomainError::StorageFailed))?;
    Ok(())
}
#[tauri::command]
pub fn late_scope_cmd(window: Window) {
    side_effect();
    access::require_scope(&window, Scope::Workspace, None).unwrap();
}
impl Fixture {
    #[tauri::command]
    pub fn impl_cmd(window: Window) {
        access::require_window(window.label(), &["workspace"]).unwrap();
    }
}
"#;
    let ast = syn::parse_file(fixture).unwrap();
    let analysis = analyze_r3_file(fixture_path, &ast);
    let shape_of = |name: &str| {
        analysis
            .commands
            .iter()
            .find(|(command, _)| command == name)
            .map(|(_, shape)| *shape)
    };
    assert_eq!(shape_of("sync_cmd"), Some(Shape::S1));
    assert_eq!(shape_of("helper_cmd"), Some(Shape::S2));
    assert_eq!(shape_of("blocking_cmd"), Some(Shape::S3));
    assert_eq!(shape_of("blocking_or_cmd"), Some(Shape::S3));
    assert_eq!(shape_of("timed_cmd"), Some(Shape::S4));
    assert_eq!(shape_of("legacy_cmd"), Some(Shape::Legacy));
    assert_eq!(shape_of("impl_cmd"), Some(Shape::Legacy));
    assert!(
        analysis
            .findings
            .iter()
            .any(|finding| finding.snippet.contains("raw spawn_blocking")),
        "raw spawn_blocking must be flagged"
    );
    assert!(
        analysis
            .findings
            .iter()
            .any(|finding| finding.snippet.contains("raw map_err")),
        "raw map_err must be flagged"
    );
    assert!(
        analysis
            .findings
            .iter()
            .any(|finding| finding.snippet.contains("legacy window scope")),
        "legacy scope check must be flagged"
    );
    assert!(
        analysis.findings.iter().any(|finding| finding
            .snippet
            .contains("late_scope_cmd: require_scope must be first statement")),
        "scope check after a side effect must be flagged"
    );
    assert!(
        analysis.findings.iter().any(|finding| finding
            .snippet
            .contains("impl_cmd: legacy window scope check")),
        "impl-block commands must be walked"
    );

    let mut command_count = 0;
    let mut command_shapes = HashMap::<String, Shape>::new();
    let mut helpers = HashMap::<String, Vec<(String, bool)>>::new();
    let command_asts: Vec<(String, syn::File)> = sources()
        .iter()
        .filter(|(rel, _)| rel.starts_with("crates/desktop/src/commands/"))
        .filter_map(|(rel, source)| parse_non_test(rel, source).map(|ast| (rel.clone(), ast)))
        .collect();
    let refs: Vec<(&str, &syn::File)> = command_asts
        .iter()
        .map(|(rel, ast)| (rel.as_str(), ast))
        .collect();
    let analysis = analyze_r3_files(&refs);
    command_count += analysis.commands.len();
    for (name, shape) in analysis.commands {
        command_shapes.insert(name, shape);
    }
    for (name, has_scope) in analysis.helpers_with_scope {
        let rel = "crates/desktop/src/commands/*".to_string();
        helpers.entry(name).or_default().push((rel, has_scope));
    }
    assert!(command_count > 0, "all tauri commands must be classified");
    for helper in HELPER_SCOPE_CALLS {
        let definitions = helpers
            .get(*helper)
            .unwrap_or_else(|| panic!("helper {helper} definition missing in commands/**"));
        assert!(
            definitions.iter().all(|(_, has_scope)| *has_scope),
            "delegated helper {helper} must perform the scope check ({definitions:?})"
        );
    }
    let expected_real: &[(&str, Shape)] = &[
        ("transfer_pause", Shape::S2),
        ("transfer_resume", Shape::S2),
        ("transfer_retry", Shape::S2),
        ("transfer_cancel", Shape::S2),
        ("diagnostics_log_ui", Shape::S2),
        ("capability_get", Shape::S2),
        ("library_sync_now", Shape::S4),
        ("library_works_page", Shape::S3),
        ("collection_list_tree", Shape::S3),
        ("drive_list_pins", Shape::S3),
        ("session_get", Shape::S1),
        ("window_main_ready", Shape::S1),
        ("diagnostics_get_status", Shape::S1),
        ("diagnostics_set_debug_logging", Shape::S4),
        ("diagnostics_open_logs_dir", Shape::S4),
        ("diagnostics_export_bundle", Shape::S4),
    ];
    assert!(
        expected_real.len() >= 10,
        "real command shape table too small"
    );
    for (name, expected) in expected_real {
        let actual = command_shapes.get(*name).unwrap_or_else(|| {
            panic!(
                "real command {name} missing; sample shapes: {:?}",
                command_shapes.iter().take(20).collect::<Vec<_>>()
            )
        });
        assert_eq!(
            actual, expected,
            "real command {name} classified as {actual:?}, expected {expected:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Seeded violations: every guard must fail on a violation fixture string
// ---------------------------------------------------------------------------

fn assert_seeded_fails(rule: &str, path: &str, source: &str) -> Vec<Finding> {
    let relevant = rule_findings(rule, path, source);
    assert!(
        !relevant.is_empty(),
        "{rule} guard did not flag seeded violation in {path}:\n{source}"
    );
    let diff = diff_rule(rule, &relevant, &[]);
    assert!(
        !diff.is_clean() && !diff.added.is_empty(),
        "{rule} guard must fail on seeded violation"
    );
    let message = render_diff(rule, &diff);
    let entry_name = match rule {
        R1 => "classify_http",
        R2 => "run_retry",
        R3 => "require_scope",
        R4 => "TaskRegistry",
        R5 => "SqliteTransferStore::dispatch",
        R6 => "log_event",
        R7 => "core::shared::ids",
        R9 => "ClientPolicy",
        R10 => "domain::limits",
        LC9 => "emit_to",
        _ => "",
    };
    assert!(
        message.contains(entry_name),
        "failure message for {rule} must name its entry point ({entry_name}): {message}"
    );
    relevant
}

#[test]
fn entry_point_paths_exempt_only() {
    fn entry_fixture(rule: &str) -> (&'static str, &'static str) {
        match rule {
            R1 => (
                "fn f(r: Resp) { if r.status == 429 { } }\n",
                "status match:",
            ),
            R2 => (
                "async fn f(s: S) { loop { s.sleep(d).await; } }\n",
                "sleep-retry loop:",
            ),
            R4 => (
                "fn f() { tokio::spawn(async {}); }\n",
                "spawn: tokio::spawn",
            ),
            R7 => (
                "fn f() { let _ = std::time::SystemTime::now(); }\n",
                "clock/id call:",
            ),
            R9 => (
                "fn f() { let _ = reqwest::Client::builder(); }\n",
                "client: reqwest::Client::builder",
            ),
            R10 => (
                "fn f() { let _ = tokio::time::timeout(std::time::Duration::from_secs(5), fut()); }\n",
                "literal duration:",
            ),
            _ => panic!("no fixture for {rule}"),
        }
    }
    let outside_path = "crates/provider-pikpak/src/ops/custom.rs";
    for (rule, entry_path) in ENTRY_PATHS {
        let (fixture, needle) = entry_fixture(rule);
        let inside = rule_findings(rule, entry_path, fixture);
        assert!(
            inside.is_empty(),
            "{rule} entry path {entry_path} must be exempt, got {:?}",
            inside
                .iter()
                .map(|finding| &finding.snippet)
                .collect::<Vec<_>>()
        );
        assert_finding_contains(rule, outside_path, fixture, needle);
        assert_finding_contains(
            R6,
            entry_path,
            "fn f() { println!(\"x\"); }\n",
            "print macro: println!",
        );
    }
    assert_finding_contains(
        R5,
        "crates/domain/src/http.rs",
        "fn f() { let _ = \"SELECT 1 FROM t\"; }\n",
        "SQL literal:",
    );
}

#[test]
fn transport_dir_is_not_an_entry_path() {
    // N01/N02 (orchestrator 2026-12-16): only the exact mapper and factory
    // files are exempt; any other file under transport/ is still scanned.
    assert_seeded_fails(
        R1,
        "crates/provider-pikpak/src/transport/custom.rs",
        "fn f(response: &Response) -> bool { response.status == 429 }\n",
    );
    assert_seeded_fails(
        R9,
        "crates/provider-pikpak/src/transport/planes/extra.rs",
        "fn f() { let _ = reqwest::Client::new(); }\n",
    );
    assert_seeded_fails(
        R10,
        "crates/core/src/foo_policy.rs",
        "fn f() { let _ = std::time::Duration::from_secs(5); }\n",
    );
}

#[test]
fn seeded_violation_fails_be_r1() {
    let findings = assert_seeded_fails(
        R1,
        "crates/provider-pikpak/src/ops/custom.rs",
        "fn f(response: Resp) { if response.status == 429 { } if response.status().is_success() { } }\n",
    );
    assert!(findings.iter().any(|finding| {
        finding
            .snippet
            .contains("status match: response.status == 429")
    }));
    assert!(findings.iter().any(|finding| {
        finding
            .snippet
            .contains("status method: response.status().is_success()")
    }));
    let findings = assert_seeded_fails(
        R1,
        "crates/provider-pikpak/src/ops/custom.rs",
        "fn f(status: u16) { let _ = matches!(status, 401 | 429 | 500..=599); }\n",
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("macro status match"))
    );
}

#[test]
fn seeded_violation_fails_be_r1_aliased_status_and_macro() {
    let path = "crates/provider-pikpak/src/ops/custom.rs";
    let source = "use reqwest::StatusCode as SC;\nfn f(response: Resp) {\n    let code = response.status().as_u16();\n    if code == 429 { }\n    match code { 429 => {}, _ => {} }\n    if response.status() == SC::NOT_FOUND { }\n}\n";
    assert_seeded_fails(R1, path, source);
    assert_finding_contains(R1, path, source, "status match: code == 429");
    assert_finding_contains(R1, path, source, "status match: match code");
    assert_finding_contains(
        R1,
        path,
        source,
        "status path: reqwest::StatusCode::NOT_FOUND",
    );
    assert_finding_contains(
        R1,
        path,
        "fn f(resp: Resp) { match resp { Resp { status: 200, .. } => {}, _ => {} } }\n",
        "status struct pattern",
    );
    let macro_source = "fn f(resp: Resp) { assert_eq!(resp.status().as_u16(), 200); }\n";
    assert_finding_contains(R1, path, macro_source, "macro status match");
    assert_finding_contains(R1, path, macro_source, "200");
}

#[test]
fn seeded_violation_fails_be_r2() {
    let findings = assert_seeded_fails(
        R2,
        "crates/provider-pikpak/src/ops/custom.rs",
        "async fn f(sleeper: S) { let mut attempt = 0; loop { attempt += 1; sleeper.sleep(delay).await; } }\n",
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("sleeper.sleep(delay)"))
    );
    let findings = assert_seeded_fails(
        R2,
        "crates/core/src/custom.rs",
        "async fn f(clock: C) { for retry in 0..3 { clock.sleep(delay).await; } }\n",
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("sleep-retry loop: for"))
    );
}

#[test]
fn seeded_violation_fails_be_r2_unmarked_counter() {
    let path = "crates/provider-pikpak/src/ops/custom.rs";
    let source = "async fn f(sleeper: S) { let mut poll = 0; loop { poll += 1; sleeper().sleep(pause).await; } }\n";
    assert_seeded_fails(R2, path, source);
    assert_finding_contains(
        R2,
        path,
        source,
        "sleep-retry loop: loop + sleep(sleeper().sleep(pause))",
    );
    let findings = rule_findings(R2, path, source);
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("policy(") && finding.snippet.contains("poll")),
        "snippet must carry policy references: {:?}",
        findings
            .iter()
            .map(|finding| &finding.snippet)
            .collect::<Vec<_>>()
    );
}

#[test]
fn seeded_violation_fails_be_r3() {
    let findings = assert_seeded_fails(
        R3,
        "crates/desktop/src/commands/fixture.rs",
        "#[tauri::command]\npub async fn bad(window: Window) -> Result<(), IpcError> { tokio::task::spawn_blocking(|| ()).await.map_err(|_| IpcError::from(DomainError::StorageFailed))?; Ok(()) }\n",
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("raw spawn_blocking"))
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("raw map_err"))
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("no window scope check"))
    );
}

#[test]
fn seeded_violation_fails_be_r3_scope_after_side_effect() {
    let path = "crates/desktop/src/commands/fixture.rs";
    let source = r#"
#[tauri::command]
pub fn bad(window: Window) {
    side_effect();
    access::require_scope(&window, Scope::Workspace, None).unwrap();
}
#[tauri::command]
pub fn hidden(window: Window) {
    if false { access::require_scope(&window, Scope::Workspace, None).unwrap(); }
}
impl Fixture {
    #[tauri::command]
    pub fn impl_bad(window: Window) {
        access::require_window(window.label(), &["workspace"]).unwrap();
    }
}
"#;
    assert_seeded_fails(R3, path, source);
    assert_finding_contains(
        R3,
        path,
        source,
        "command bad: require_scope must be first statement",
    );
    assert_finding_contains(
        R3,
        path,
        source,
        "command hidden: require_scope must be first statement",
    );
    assert_finding_contains(
        R3,
        path,
        source,
        "command impl_bad: legacy window scope check",
    );
    let ast = syn::parse_file(source).unwrap();
    let analysis = analyze_r3_file(path, &ast);
    assert_eq!(
        analysis
            .commands
            .iter()
            .find(|(name, _)| name == "impl_bad")
            .map(|(_, shape)| *shape),
        Some(Shape::Legacy)
    );
}

#[test]
fn seeded_be_r3_run_blocking_or_is_blocking_shell() {
    let path = "crates/desktop/src/commands/fixture.rs";
    let source = r#"
#[tauri::command]
pub async fn blocking_or_cmd(window: Window) -> Result<(), IpcError> {
    access::require_scope(&window, Scope::Workspace, None)?;
    run_blocking_or(|| Ok(()), DomainError::FileFailed).await
}
"#;
    let ast = syn::parse_file(source).unwrap();
    let analysis = analyze_r3_file(path, &ast);
    assert_eq!(
        analysis
            .commands
            .iter()
            .find(|(name, _)| name == "blocking_or_cmd")
            .map(|(_, shape)| *shape),
        Some(Shape::S3)
    );
    assert!(
        analysis.findings.is_empty(),
        "run_blocking_or shell must not be flagged: {:?}",
        analysis.findings
    );
}

#[test]
fn seeded_violation_fails_be_r3_helper_timing() {
    let path = "crates/desktop/src/commands/fixture.rs";
    let source = r#"
fn control(window: Window, state: State) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    state.diag_report("x", started, &Ok(()));
    Ok(())
}
"#;
    assert_seeded_fails(R3, path, source);
    assert_finding_contains(
        R3,
        path,
        source,
        "fn control: legacy timing without timed_command",
    );
    assert_finding_contains(R3, path, source, "fn control: legacy window scope check");
    let fake = r#"
fn allow_any_app_window(_label: &str) {}
#[tauri::command]
pub fn fake_cmd(window: Window) { allow_any_app_window(window.label()); }
"#;
    assert_seeded_fails(R3, path, fake);
    assert_finding_contains(R3, path, fake, "command fake_cmd: no window scope check");
}

#[test]
fn seeded_violation_fails_be_r2_park_timeout_wait_loop() {
    let path = "crates/desktop/src/wiring/custom.rs";
    let source = "fn f(until: std::time::Instant) { while std::time::Instant::now() < until { pump(); std::thread::park_timeout(std::time::Duration::from_millis(20)); } }\n";
    let findings = assert_seeded_fails(R2, path, source);
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("park_timeout")),
        "park_timeout wait loop must be flagged: {findings:?}"
    );
    assert_finding_contains(
        R2,
        path,
        "async fn g(t: T) { loop { t.park_timeout(d); } }\n",
        "park_timeout",
    );
    assert!(
        rule_findings(
            R2,
            "crates/core/src/shared/retry.rs",
            "fn f(until: std::time::Instant) { while std::time::Instant::now() < until { std::thread::park_timeout(d); } }\n",
        )
        .is_empty(),
        "R2 entry path stays exempt for park_timeout waits"
    );
}

#[test]
fn seeded_violation_fails_be_r4_spawn_blocking_forms() {
    let path = "crates/desktop/src/wiring/custom.rs";
    let source = r#"
use tauri::async_runtime::spawn_blocking as tauri_blocking;
use tokio::task::spawn_blocking;
fn f() {
    tauri::async_runtime::spawn_blocking(|| {});
    tokio::task::spawn_blocking(|| {});
    spawn_blocking(|| {});
    tauri_blocking(|| {});
}
"#;
    let findings = assert_seeded_fails(R4, path, source);
    assert_finding_contains(
        R4,
        path,
        source,
        "spawn: tauri::async_runtime::spawn_blocking",
    );
    assert_finding_contains(R4, path, source, "spawn: tokio::task::spawn_blocking");
    assert!(
        findings
            .iter()
            .filter(|finding| finding.snippet.contains("spawn_blocking"))
            .count()
            >= 4,
        "every spawn_blocking spelling must be flagged: {findings:?}"
    );
    let entry_call = rule_findings(
        R4,
        path,
        "fn g() { let _ = mypikpak_core::tasks::spawn_blocking(|| {}); }\n",
    );
    assert!(
        entry_call.is_empty(),
        "the task entry call is not a finding: {entry_call:?}"
    );
    let inside = rule_findings(
        R4,
        "crates/core/src/shared/tasks.rs",
        "fn f() { let _ = tokio::task::spawn_blocking(|| {}); }\n",
    );
    assert!(
        inside.is_empty(),
        "R4 entry module stays exempt: {inside:?}"
    );
}

#[test]
fn gate_a2_classifier_covers_all_command_groups() {
    let path = "crates/desktop/src/commands/library/fixture.rs";
    assert!(command_mutation_scope_path(path));
    let ast = syn::parse_file(
        "#[tauri::command]\npub async fn fixture_mutation(window: Window, state: State) -> Result<(), IpcError> { access::require_scope(&window, Scope::Workspace)?; run_blocking(|| Ok(())).await?; Ok(()) }\n#[tauri::command]\npub async fn fixture_read(window: Window) -> Result<(), IpcError> { access::require_scope(&window, Scope::Workspace)?; Ok(()) }\n",
    )
    .unwrap();
    let errors = analyze_command_mutations(&[(path.to_string(), ast)]);
    assert!(
        errors
            .iter()
            .any(|error| error.contains("unlisted #[tauri::command] fixture_mutation")),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|error| error.contains("unlisted #[tauri::command] fixture_read")),
        "{errors:?}"
    );
    let ast = syn::parse_file(
        "#[tauri::command]\npub fn duplicates_find(window: Window) -> Result<(), IpcError> { access::require_scope(&window, Scope::Workspace)?; Ok(()) }\n",
    )
    .unwrap();
    let errors = analyze_command_mutations(&[(
        "crates/desktop/src/commands/duplicates.rs".to_string(),
        ast,
    )]);
    assert!(
        errors.iter().any(|error| {
            error.contains("mutation command duplicates_find") && error.contains("timed_command")
        }),
        "a sync mutating command without the wrapper must fail: {errors:?}"
    );
    let ast = syn::parse_file(
        "#[tauri::command]\npub fn duplicates_find(window: Window, state: State) -> Result<(), IpcError> { access::require_scope(&window, Scope::Workspace)?; timed_command_sync(&state, \"duplicates_find\", IpcError::from, || Ok(())) }\n",
    )
    .unwrap();
    let errors = analyze_command_mutations(&[(
        "crates/desktop/src/commands/duplicates.rs".to_string(),
        ast,
    )]);
    assert!(
        !errors.iter().any(|error| error.contains("duplicates_find")),
        "a sync mutating command wrapped in timed_command_sync must pass: {errors:?}"
    );
}

#[test]
fn seeded_violation_fails_lc126_g5_sync_command() {
    let bad_sync = syn::parse_file(
        "#[tauri::command]\npub fn ninth_sync_command() -> Result<(), ()> { Ok(()) }\n",
    )
    .unwrap();
    let errors = analyze_sync_commands(&[("crates/desktop/src/commands/demo.rs".into(), bad_sync)]);
    assert!(
        errors
            .iter()
            .any(|error| error.contains("synchronous #[tauri::command] ninth_sync_command")),
        "a ninth sync command must fail LC-126 G5: {errors:?}"
    );

    let bad_store = syn::parse_file(
        "#[tauri::command]\npub fn capability_get(state: State) { let _ = state.store.dispatch(job); }\n",
    )
    .unwrap();
    let errors = analyze_sync_commands(&[(
        "crates/desktop/src/commands/capability.rs".into(),
        bad_store,
    )]);
    assert!(
        errors
            .iter()
            .any(|error| error.contains("capability_get")
                && error.contains("calls a store or service")),
        "a sync memory command calling a store must fail LC-126 G5: {errors:?}"
    );

    let good_async = syn::parse_file(
        "#[tauri::command]\npub async fn fine_async() -> Result<(), ()> { Ok(()) }\n",
    )
    .unwrap();
    let errors =
        analyze_sync_commands(&[("crates/desktop/src/commands/demo.rs".into(), good_async)]);
    assert!(
        !errors.iter().any(|error| error.contains("fine_async")),
        "an async command must pass LC-126 G5: {errors:?}"
    );
}

#[test]
fn seeded_violation_fails_be_r4() {
    let findings = assert_seeded_fails(
        R4,
        "crates/desktop/src/wiring/custom.rs",
        "fn f() { tokio::spawn(async {}); tauri::async_runtime::spawn(async {}); std::thread::spawn(|| {}); let _ = tokio::time::interval(d); }\n",
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("spawn: tokio::spawn"))
    );
    assert!(findings.iter().any(|finding| {
        finding
            .snippet
            .contains("spawn: tauri::async_runtime::spawn")
    }));
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("spawn: std::thread::spawn"))
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("spawn: tokio::time::interval"))
    );
}

#[test]
fn seeded_violation_fails_be_r4_current_handle_and_executor() {
    let path = "crates/desktop/src/wiring/custom.rs";
    let source = "fn f(executor: &tauri::async_runtime::RuntimeHandle) { tokio::runtime::Handle::current().spawn(async {}); executor.spawn(async {}); }\n";
    let findings = assert_seeded_fails(R4, path, source);
    assert!(
        findings.len() >= 2,
        "both spawn forms must be found: {findings:?}"
    );
}

#[test]
fn seeded_violation_fails_be_r4_imported_joinset_handle() {
    let path = "crates/desktop/src/wiring/custom.rs";
    let source = r#"
use tokio::task::{JoinSet, spawn};
use tokio::task::JoinSet as JS;
use tokio::runtime::Handle;
use std::thread::Builder;
use std::thread::Builder as TB;
fn f(mut join_set: JoinSet<()>, handle: Handle, mut js: JS<()>) {
    spawn(async {});
    join_set.spawn(async {});
    handle.spawn(async {});
    let _ = Builder::new().name("x".into()).spawn(|| {});
    let _ = TB::new().spawn(|| {});
    JS::spawn(&mut js, async {});
    let _ = tokio::time::interval(d);
}
"#;
    assert_seeded_fails(R4, path, source);
    assert_finding_contains(R4, path, source, "spawn: tokio::task::spawn");
    assert_finding_contains(R4, path, source, "spawn method: join_set.spawn");
    assert_finding_contains(R4, path, source, "spawn method: handle.spawn");
    assert_finding_contains(R4, path, source, "spawn: tokio::task::JoinSet::spawn");
    assert_finding_contains(
        R4,
        path,
        "use std::thread::Builder;\nfn g() { let _ = Builder::new(); }\n",
        "spawn: std::thread::Builder::new",
    );
}

#[test]
fn seeded_violation_fails_be_r5() {
    let findings = assert_seeded_fails(
        R5,
        "crates/desktop/src/wiring/custom.rs",
        "fn f(conn: &Connection) { let _ = \"select id\n  from files\"; let _ = r\"INSERT INTO t(a) VALUES(1)\"; }\n",
    );
    assert!(findings.iter().any(|finding| {
        finding
            .snippet
            .contains("SQL literal: select id from files")
    }));
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("SQL literal: INSERT INTO"))
    );
    let findings = assert_seeded_fails(
        R5,
        "crates/desktop/src/wiring/custom.rs",
        "fn f() { let _ = rusqlite::Connection::open(path); }\n",
    );
    assert!(findings.iter().any(|finding| {
        finding
            .snippet
            .contains("raw connection: rusqlite::Connection::open")
    }));
    let findings = assert_seeded_fails(
        R5,
        "crates/storage-sqlite/src/store/custom.rs",
        "impl Store { fn list_items(&self) { self.call(move |conn| Ok(())); } }\n",
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("read-named fn uses writer lane"))
    );
}

#[test]
fn seeded_violation_fails_be_r5_dispatch_writer() {
    let path = "crates/storage-sqlite/src/store/custom.rs";
    let source = r#"
use crate::store::StoreLane as Lane;
impl Store {
    fn list_items(&self) { self.dispatch(StoreLane::WriteForeground, job); }
    fn page_items(&self) { self.dispatch(StoreLane::WriteBackground, job); }
    fn get_items(&self) { let _ = self.queue.push(WriterPriority::Background, job); }
    fn search_items(&self) { self.call_background(job); }
    fn find_items(&self) { self.call(job); }
    fn load_items(&self) { self.dispatch(Lane::WriteForeground, job); }
}
"#;
    assert_seeded_fails(R5, path, source);
    for name in [
        "list_items",
        "page_items",
        "get_items",
        "search_items",
        "find_items",
        "load_items",
    ] {
        assert_finding_contains(
            R5,
            path,
            source,
            &format!("{name}: read-named fn uses writer lane"),
        );
    }
}

#[test]
fn seeded_violation_fails_be_r5_sql_in_macro() {
    let path = "crates/desktop/src/wiring/custom.rs";
    let source = r#"
fn f() {
    let _ = format!("SELECT id FROM files WHERE id = {}", 1);
    let _ = concat!("REPLACE INTO t(a) VALUES(", "1)");
    let _ = "INSERT OR REPLACE INTO t(a) VALUES(1)";
}
"#;
    assert_seeded_fails(R5, path, source);
    let findings = rule_findings(R5, path, source);
    let macro_count = findings
        .iter()
        .filter(|finding| finding.snippet.contains("SQL macro:"))
        .count();
    assert!(
        macro_count >= 2,
        "format!/concat! SQL must be flagged: {:?}",
        findings
            .iter()
            .map(|finding| &finding.snippet)
            .collect::<Vec<_>>()
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("INSERT OR REPLACE INTO")),
        "INSERT OR REPLACE literal must be flagged"
    );
    assert_finding_contains(
        R5,
        path,
        "use rusqlite::Connection as Conn;\nfn g() { let _ = Conn::open(path); }\n",
        "raw connection: rusqlite::Connection::open",
    );
}

#[test]
fn seeded_violation_fails_be_r6() {
    let findings = assert_seeded_fails(
        R6,
        "crates/desktop/src/wiring/custom.rs",
        "fn f() { println!(\"x\"); eprintln!(\"y\"); dbg!(1); wiring::diag_log(level, \"t\", \"m\"); }\n",
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("print macro: println!"))
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("print macro: eprintln!"))
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("print macro: dbg!"))
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("diag call: wiring::diag_log"))
    );
}

#[test]
fn seeded_violation_fails_be_r7() {
    let findings = assert_seeded_fails(
        R7,
        "crates/desktop/src/commands/custom.rs",
        "fn f() { let _ = std::time::SystemTime::now(); let mut b = [0u8; 8]; let _ = getrandom::getrandom(&mut b); }\n",
    );
    assert!(findings.iter().any(|finding| {
        finding
            .snippet
            .contains("clock/id call: std::time::SystemTime::now")
    }));
    assert!(findings.iter().any(|finding| {
        finding
            .snippet
            .contains("clock/id call: getrandom::getrandom")
    }));
    let findings = assert_seeded_fails(
        R7,
        "crates/desktop/src/commands/custom.rs",
        "fn now_ms() -> i64 { 0 }\n",
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("fn now_ms"))
    );
}

#[test]
fn seeded_violation_fails_be_r7_instant_now() {
    let path = "crates/desktop/src/commands/custom.rs";
    let source = r#"
use std::time::Instant;
use tokio::time::Instant as TokioInstant;
fn f() {
    let _ = std::time::Instant::now();
    let _ = Instant::now();
    let _ = tokio::time::Instant::now();
    let _ = TokioInstant::now();
}
"#;
    let findings = assert_seeded_fails(R7, path, source);
    assert_finding_contains(R7, path, source, "clock/id call: std::time::Instant::now");
    assert_finding_contains(R7, path, source, "clock/id call: tokio::time::Instant::now");
    assert!(
        findings.len() >= 4,
        "every Instant::now spelling must be flagged: {findings:?}"
    );
    for entry in [
        "crates/desktop/src/platform/clock.rs",
        "crates/provider-pikpak/src/platform/clock.rs",
        "crates/core/src/shared/clock.rs",
        "crates/storage-sqlite/src/store/mod.rs",
    ] {
        let inside = rule_findings(R7, entry, "fn f() { let _ = std::time::Instant::now(); }\n");
        assert!(
            inside.is_empty(),
            "{entry} R7 entry must stay exempt: {inside:?}"
        );
    }
}

#[test]
fn seeded_violation_fails_be_r9() {
    let findings = assert_seeded_fails(
        R9,
        "crates/provider-pikpak/src/transport/custom.rs",
        "fn f() { let _ = reqwest::Client::builder(); let _ = reqwest::Client::new(); let _ = proxied(Default::default(), rule); }\n",
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("client: reqwest::Client::builder"))
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("client: reqwest::Client::new"))
    );
    assert!(findings.iter().any(|finding| {
        finding
            .snippet
            .contains("client: proxied(Default::default(), ..)")
    }));
}

#[test]
fn seeded_violation_fails_lc9() {
    let path = "crates/desktop/src/windows/custom.rs";
    for source in [
        "fn f(w: WebviewWindow) { let _ = w.emit(\"viewer:reset\", ()); }\n",
        "fn f(app: AppHandle) { app.emit_str(\"e\", s).ok(); }\n",
        "fn f(app: AppHandle) { let _ = app.emit_filter(\"e\", (), |_| true); }\n",
        "fn f(app: AppHandle) { let _ = tauri::Emitter::emit(&app, \"e\", ()); }\n",
        "use tauri::Emitter as E;\nfn f(app: AppHandle) { let _ = E::emit(&app, \"e\", ()); }\n",
        "fn f(app: AppHandle) { let _ = app.emit_to(EventTarget::Any, \"e\", ()); }\n",
        "use tauri::EventTarget as T;\nfn f(app: AppHandle) { let _ = app.emit_to(T::any(), \"e\", ()); }\n",
        "fn f(app: AppHandle) { tokio::select! { _ = x() => { let _ = app.emit(\"e\", ()); } } }\n",
        "macro_rules! tell { ($w:expr) => { $w.emit(\"e\", ()) }; }\n",
    ] {
        assert_seeded_fails(LC9, path, source);
    }
    for (path, source) in [
        (
            path,
            "fn f(w: WebviewWindow) { let _ = w.emit_to(\"viewer-1\", \"viewer:reset\", ()); }\n",
        ),
        (path, "fn f() { timeline::emit(line); }\n"),
        (path, "fn f() { log!(\"call .emit( here\"); }\n"),
        (
            "crates/core/src/transfers/custom.rs",
            "fn f(sink: Sink) { sink.emit(event); }\n",
        ),
    ] {
        let findings = rule_findings(LC9, path, source);
        assert!(findings.is_empty(), "{path}: {source}: {findings:?}");
    }
}

#[test]
fn seeded_aliased_and_macro_rules_violations_fail() {
    let path = "crates/provider-pikpak/src/ops/custom.rs";
    let source = r#"
use std::time::SystemTime as Clock;
use uuid::Uuid as Id;
use getrandom::getrandom as fill;
use reqwest::{Client as C, ClientBuilder as CB};
use crate::wiring::{diag_log as dl, log_line as ll};
use std::println as p;

macro_rules! noisy {
    () => {
        p!("x");
        ll(Level::Info, "t", "m");
        let _ = Clock::now();
        let _ = CB::new();
        tokio::spawn(async {});
    };
}

fn f(state: State) {
    let _ = Clock::now();
    let _ = Id::new_v4();
    let mut b = [0u8; 8];
    let _ = fill(&mut b);
    let _ = C::new();
    let _ = C::builder();
    let _ = CB::new();
    dl(Level::Info, "t", "m");
    state.diag_log(Level::Info, "t", "m");
    p!("x");
    noisy!();
}
"#;
    assert_seeded_fails(R6, path, source);
    assert_seeded_fails(R7, path, source);
    assert_seeded_fails(R9, path, source);
    assert_finding_contains(R6, path, source, "print macro: std::println!");
    assert_finding_contains(R6, path, source, "diag call: crate::wiring::diag_log");
    assert_finding_contains(R6, path, source, "diag call: state.diag_log");
    assert_finding_contains(R6, path, source, "macro_rules! noisy");
    assert_finding_contains(
        R7,
        path,
        source,
        "clock/id call: std::time::SystemTime::now",
    );
    assert_finding_contains(R7, path, source, "clock/id call: uuid::Uuid::new_v4");
    assert_finding_contains(R7, path, source, "clock/id call: getrandom::getrandom");
    let r7_findings = rule_findings(R7, path, source);
    assert!(
        r7_findings
            .iter()
            .any(|finding| finding.snippet.contains("macro_rules! noisy")),
        "alias inside macro_rules! must count as an R7 site: {:?}",
        r7_findings
            .iter()
            .map(|finding| &finding.snippet)
            .collect::<Vec<_>>()
    );
    assert_finding_contains(R9, path, source, "client: reqwest::Client::new");
    assert_finding_contains(R9, path, source, "client: reqwest::Client::builder");
    assert_finding_contains(R9, path, source, "client: reqwest::ClientBuilder::new");
    let r9_findings = rule_findings(R9, path, source);
    assert!(
        r9_findings
            .iter()
            .any(|finding| finding.snippet.contains("macro_rules! noisy")),
        "alias inside macro_rules! must count as an R9 site: {:?}",
        r9_findings
            .iter()
            .map(|finding| &finding.snippet)
            .collect::<Vec<_>>()
    );
}

#[test]
fn seeded_violation_fails_be_r10() {
    let findings = assert_seeded_fails(
        R10,
        "crates/desktop/src/wiring/custom.rs",
        "fn f() { let _ = tokio::time::timeout(std::time::Duration::from_secs(5), fut()); tokio::time::sleep(std::time::Duration::from_millis(50)); }\n",
    );
    assert!(findings.iter().any(|finding| {
        finding
            .snippet
            .contains("literal duration: std::time::Duration::from_secs")
    }));
    assert!(findings.iter().any(|finding| {
        finding
            .snippet
            .contains("literal duration: std::time::Duration::from_millis")
    }));
    let findings = assert_seeded_fails(
        R10,
        "crates/desktop/src/wiring/custom.rs",
        "const PAGE_LIMIT: usize = 500;\nconst RETRY_TIMEOUT_MS: u64 = 2_000;\n",
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("const PAGE_LIMIT literal limit"))
    );
    assert!(findings.iter().any(|finding| {
        finding
            .snippet
            .contains("const RETRY_TIMEOUT_MS literal limit")
    }));
}

#[test]
fn seeded_violation_fails_be_r10_struct_literal_and_macro() {
    let path = "crates/desktop/src/wiring/custom.rs";
    let source = r#"
static PAGE_SIZE: usize = 500;
fn f() {
    let _ = RetryPolicy { max_attempts: 3, initial_delay_ms: 500 };
    let _ = tokio::select! { _ = sleep(Duration::from_secs(5)) => {} };
}
fn g() {
    let _ = tokio::select! { _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {} };
}
"#;
    assert_seeded_fails(R10, path, source);
    assert_finding_contains(R10, path, source, "struct literal limit: RetryPolicy");
    assert_finding_contains(R10, path, source, "static PAGE_SIZE literal limit");
    assert_finding_contains(R10, path, source, "macro literal duration/limit");
}

#[test]
fn r10_const_keyword_does_not_match_substrings() {
    let path = "crates/desktop/src/wiring/custom.rs";
    let negatives =
        "const ITEMS: usize = 10;\nconst ACCOUNT_TAG: u32 = 1;\nconst DISCOUNT: u32 = 1;\n";
    let findings = rule_findings(R10, path, negatives);
    assert!(
        findings.is_empty(),
        "token-boundary keywords must not match substrings: {:?}",
        findings
            .iter()
            .map(|finding| &finding.snippet)
            .collect::<Vec<_>>()
    );
    let positives = "const RETRY_TIMEOUT_MS: u64 = 2_000;\nconst MAX_PAGE_COUNT: usize = 5;\n";
    let findings = rule_findings(R10, path, positives);
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("RETRY_TIMEOUT_MS"))
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.snippet.contains("MAX_PAGE_COUNT"))
    );
}

#[test]
fn allowlist_regeneration_never_grows() {
    let path = "crates/provider-pikpak/src/ops/custom.rs";
    let source = "async fn f(s: S) { loop { s.sleep(d).await; } }\n";
    let findings: Vec<Finding> = rule_findings(R2, path, source);
    assert_eq!(findings.len(), 1, "fixture must yield one R2 finding");
    let mut existing: Vec<AllowEntry> = findings.iter().map(entry_from_finding).collect();
    existing[0].consent = "2026-12-16".into();
    let same = regeneration_plan(&findings, &existing, None).expect("unchanged plan is allowed");
    assert_eq!(same.len(), 1);
    let mut grown = findings.clone();
    grown.push(Finding {
        rule: R2,
        path: path.to_string(),
        snippet: "new site".into(),
        hash: site_hash("new site"),
        function: "g".into(),
    });
    let refused = regeneration_plan(&grown, &existing, None).expect_err("growth must be refused");
    assert!(
        refused.contains("GATE-WAIVER"),
        "growth refusal must mention the waiver: {refused}"
    );
    let waiver = "GATE-WAIVER: user 2026-12-16 \"后端你也完成，自己裁定\"";
    let planned = regeneration_plan(&grown, &existing, Some(waiver)).expect("waiver allows growth");
    assert_eq!(planned.len(), 2);
    let new_entry = planned
        .iter()
        .find(|entry| entry.snippet == "new site")
        .expect("new entry present");
    assert_eq!(
        new_entry.consent, waiver,
        "waiver recorded in new entry consent"
    );
    assert!(
        planned
            .iter()
            .find(|entry| entry.snippet != "new site")
            .is_some_and(|entry| entry.consent == "2026-12-16"),
        "existing consent preserved"
    );
    let invalid = regeneration_plan(&grown, &existing, Some("GATE-WAIVER: user 2026-12-16 nope"))
        .expect_err("malformed waiver must be refused");
    assert!(invalid.contains("MYPIKPAK_BEF_ALLOWLIST_WAIVER"));
    let mut shrunk = existing.clone();
    shrunk.push(AllowEntry {
        rule: R2.to_string(),
        path: path.to_string(),
        snippet: "stale".into(),
        snippet_hash: site_hash("stale"),
        reason: "stale".into(),
        category: "stock-freeze".into(),
        consent: "2026-12-16".into(),
    });
    let plan =
        regeneration_plan(&findings, &shrunk, None).expect("shrink is allowed without waiver");
    assert_eq!(plan.len(), 1, "stale entry removed");
}

#[test]
fn allowlist_site_identity_detects_removed_duplicate_and_policy_change() {
    let path = "crates/provider-pikpak/src/ops/custom.rs";
    let duplicate_finding = Finding {
        rule: R2,
        path: path.to_string(),
        snippet: "same".into(),
        hash: site_hash("same"),
        function: "f".into(),
    };
    let entries: Vec<AllowEntry> = vec![
        entry_from_finding(&duplicate_finding),
        entry_from_finding(&duplicate_finding),
    ];
    let clean = diff_rule(
        R2,
        &[duplicate_finding.clone(), duplicate_finding.clone()],
        &entries,
    );
    assert!(
        clean.is_clean(),
        "two identical sites need two entries: {}",
        render_diff(R2, &clean)
    );
    let removed = diff_rule(R2, std::slice::from_ref(&duplicate_finding), &entries);
    assert_eq!(
        removed.stale.len(),
        1,
        "removing one duplicate leaves a stale entry"
    );
    let missing = diff_rule(
        R2,
        &[duplicate_finding.clone(), duplicate_finding],
        &entries[..1],
    );
    assert_eq!(
        missing.added.len(),
        1,
        "missing duplicate entry is detected"
    );

    let source_one = "async fn f(s: S) { let mut attempt = 0; while attempt < 3 { attempt += 1; s.sleep(delay).await; } }\n";
    let source_two = "async fn f(s: S) { let mut attempt = 0; while attempt < 5 { attempt += 1; s.sleep(other_delay).await; attempt += 2; } }\n";
    let one = rule_findings(R2, path, source_one);
    let two = rule_findings(R2, path, source_two);
    assert_eq!(one.len(), 1);
    assert_eq!(two.len(), 1);
    assert_ne!(
        one[0].snippet, two[0].snippet,
        "policy change must change the snippet"
    );
    assert!(
        one[0].snippet.contains("s.sleep(delay)") || one[0].snippet.contains("sleep("),
        "R2 snippet must include the sleep call: {}",
        one[0].snippet
    );
    assert!(
        one[0].snippet.contains("delay") && one[0].snippet.contains("attempt"),
        "R2 snippet must include policy references: {}",
        one[0].snippet
    );
    let entries_one: Vec<AllowEntry> = one.iter().map(entry_from_finding).collect();
    let changed = diff_rule(R2, &two, &entries_one);
    assert_eq!(changed.added.len(), 1, "policy change adds a new identity");
    assert_eq!(
        changed.stale.len(),
        1,
        "policy change leaves the old identity stale"
    );
}

// ---------------------------------------------------------------------------
// QR-G1: no writer-lane store call on an async worker or under the session lock
// ---------------------------------------------------------------------------

/// Out of scope, user 2026-12-22 「全量重建不用动」: the full index rebuild and
/// its two desktop commands stay untouched.
const QR_G1_EXCLUDED_BUILDER_PREFIX: &str = "crates/core/src/search/builder/";
const QR_G1_EXCLUDED_REBUILD_COMMANDS: &[(&str, &str)] = &[
    ("crates/desktop/src/commands/search.rs", "search_rebuild"),
    (
        "crates/desktop/src/commands/search.rs",
        "search_cancel_rebuild",
    ),
];

#[test]
fn qr_g1_no_writer_wait_on_an_async_worker_or_under_the_session_lock() {
    let writer_names = read_routes::writer_reaching_store_names();
    assert!(
        writer_names.contains("upsert_write_op") && writer_names.contains("update_nfo_import"),
        "lane model must expose writer-reaching store methods: {} names",
        writer_names.len()
    );
    let all = sources();
    let store_traits = db_wait_guard::sqlite_store_traits(all);
    assert!(
        store_traits.contains("LibraryStore") && store_traits.contains("SearchIndexStore"),
        "store trait objects must be recognised: {store_traits:?}"
    );
    let read: Vec<(String, String)> = all
        .iter()
        .filter(|(path, _)| {
            path.starts_with("crates/core/src/") || path.starts_with("crates/desktop/src/")
        })
        .cloned()
        .collect();
    let scoped: Vec<(String, String)> = read
        .iter()
        .filter(|(path, _)| !path.starts_with(QR_G1_EXCLUDED_BUILDER_PREFIX))
        .cloned()
        .collect();
    let excluded: Vec<(String, String)> = QR_G1_EXCLUDED_REBUILD_COMMANDS
        .iter()
        .map(|(path, name)| ((*path).to_owned(), (*name).to_owned()))
        .collect();
    let mut violations = db_wait_guard::qr_w1_violations(
        &read,
        &writer_names,
        &store_traits,
        &excluded,
        &[QR_G1_EXCLUDED_BUILDER_PREFIX],
    );
    violations.extend(db_wait_guard::qr_w2_violations(
        &scoped,
        &store_traits,
        &excluded,
    ));
    assert!(
        violations.is_empty(),
        "QR-G1: no writer-lane store call on an async worker (QR-W1) and no store call \
         inside with_committed_account/with_committed_session (QR-W2):\n{}",
        violations.join("\n")
    );
}

// ---------------------------------------------------------------------------
// Clippy disallowed_* allow-scope guard (BEF P2R-08)
// ---------------------------------------------------------------------------

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(item) => &item.attrs,
        Item::Enum(item) => &item.attrs,
        Item::ExternCrate(item) => &item.attrs,
        Item::Fn(item) => &item.attrs,
        Item::ForeignMod(item) => &item.attrs,
        Item::Impl(item) => &item.attrs,
        Item::Macro(item) => &item.attrs,
        Item::Mod(item) => &item.attrs,
        Item::Static(item) => &item.attrs,
        Item::Struct(item) => &item.attrs,
        Item::Trait(item) => &item.attrs,
        Item::TraitAlias(item) => &item.attrs,
        Item::Type(item) => &item.attrs,
        Item::Union(item) => &item.attrs,
        Item::Use(item) => &item.attrs,
        Item::Verbatim(_) => &[],
        _ => &[],
    }
}

fn impl_item_attrs(item: &syn::ImplItem) -> &[Attribute] {
    match item {
        syn::ImplItem::Const(item) => &item.attrs,
        syn::ImplItem::Fn(item) => &item.attrs,
        syn::ImplItem::Type(item) => &item.attrs,
        syn::ImplItem::Macro(item) => &item.attrs,
        syn::ImplItem::Verbatim(_) => &[],
        _ => &[],
    }
}

fn trait_item_attrs(item: &syn::TraitItem) -> &[Attribute] {
    match item {
        syn::TraitItem::Const(item) => &item.attrs,
        syn::TraitItem::Fn(item) => &item.attrs,
        syn::TraitItem::Type(item) => &item.attrs,
        syn::TraitItem::Macro(item) => &item.attrs,
        syn::TraitItem::Verbatim(_) => &[],
        _ => &[],
    }
}

use lint_scope::clippy_allow_violations;

#[test]
fn clippy_disallowed_allows_only_in_entry_paths() {
    let mut violations = Vec::new();
    for (path, source) in sources() {
        let Some(_ast) = parse_non_test(path, source) else {
            continue;
        };
        violations.extend(clippy_allow_violations(path, source));
    }
    assert!(
        violations.is_empty(),
        "allow/expect of clippy::disallowed_* in non-test src outside ENTRY_PATHS:\n{}",
        violations.join("\n")
    );
}

#[test]
fn seeded_clippy_disallow_allow_outside_entry_path_fails() {
    let source = "fn outer() {\n    #[allow(clippy::disallowed_methods)]\n    fn helper() {}\n}\n";
    let violations = clippy_allow_violations("crates/core/src/outside.rs", source);
    assert!(
        violations.iter().any(|violation| {
            violation.contains("crates/core/src/outside.rs:2")
                && violation.contains("clippy::disallowed_methods")
                && violation.contains("entry point")
        }),
        "seeded non-entry allow must fail naming file:line and the entry point: {violations:?}"
    );
    let root_blanket = clippy_allow_violations(
        "crates/core/src/lib.rs",
        "#![allow(clippy::disallowed_macros)]\nfn f() {}\n",
    );
    assert_eq!(root_blanket.len(), 1, "{root_blanket:?}");
    assert!(root_blanket[0].contains("crates/core/src/lib.rs:1"));
    assert!(
        clippy_allow_violations(
            "crates/core/src/shared/tasks.rs",
            "#[allow(clippy::disallowed_methods, reason = \"BE-R4 entry point\")]\npub fn spawn_blocking() { tokio::task::spawn_blocking(f) }\n"
        )
        .is_empty(),
        "entry item inside ENTRY_PATHS stays allowed"
    );
    assert!(
        clippy_allow_violations(
            "crates/core/src/outside.rs",
            "#[cfg(test)]\nmod tests {\n    #[allow(clippy::disallowed_macros)]\n    fn t() {}\n}\n"
        )
        .is_empty(),
        "cfg(test) modules are test code, not non-test src"
    );
}

fn crate_root_files() -> Vec<(String, String)> {
    let repo = root();
    let mut roots = Vec::new();
    for krate in CRATES {
        for name in ["lib.rs", "main.rs", "build.rs"] {
            let path = repo.join("crates").join(krate).join("src").join(name);
            let path = if name == "build.rs" {
                repo.join("crates").join(krate).join(name)
            } else {
                path
            };
            if path.is_file() {
                let rel = support::relative(&path, &repo);
                roots.push((
                    rel,
                    fs::read_to_string(&path)
                        .unwrap_or_else(|error| panic!("read {path:?}: {error}")),
                ));
            }
        }
    }
    if let Ok(entries) = fs::read_dir(repo.join("tools")) {
        let mut dirs = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect::<Vec<_>>();
        dirs.sort();
        for dir in dirs {
            for name in ["lib.rs", "main.rs"] {
                let path = dir.join("src").join(name);
                if path.is_file() {
                    let rel = support::relative(&path, &repo);
                    roots.push((
                        rel,
                        fs::read_to_string(&path)
                            .unwrap_or_else(|error| panic!("read {path:?}: {error}")),
                    ));
                }
            }
        }
    }
    roots
}

fn has_blanket_disallowed_allow(path: &str, source: &str) -> bool {
    let ast = syn::parse_file(source).unwrap_or_else(|error| panic!("parse {path}: {error}"));
    ast.attrs.iter().any(|attr| {
        if !attr.path().is_ident("allow") {
            return false;
        }
        let Ok(list) = attr.meta.require_list() else {
            return false;
        };
        let compact: String = list
            .tokens
            .to_string()
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();
        compact.contains("clippy::disallowed_methods")
            && compact.contains("clippy::disallowed_macros")
    })
}

#[test]
fn api_probe_is_the_only_blanket_clippy_exemption() {
    let roots = crate_root_files();
    assert!(
        roots
            .iter()
            .any(|(path, _)| path == "tools/api-probe/src/main.rs"),
        "crate root scan must include tools/api-probe/src/main.rs"
    );
    let exempt: Vec<String> = roots
        .iter()
        .filter(|(path, source)| has_blanket_disallowed_allow(path, source))
        .map(|(path, _)| path.clone())
        .collect();
    assert_eq!(
        exempt,
        vec!["tools/api-probe/src/main.rs".to_owned()],
        "tools/api-probe is the recorded BEF F2 exemption (dev evidence CLI, never shipped)"
    );
    let (_, probe_source) = roots
        .iter()
        .find(|(path, _)| path == "tools/api-probe/src/main.rs")
        .expect("api-probe root");
    assert!(
        probe_source.contains("BEF F2"),
        "api-probe exemption reason must cite BEF F2"
    );
    // Seeded violation: the same blanket allow on any other crate root fails.
    assert!(has_blanket_disallowed_allow(
        "crates/core/src/main.rs",
        "#![allow(clippy::disallowed_methods, clippy::disallowed_macros)]\nfn main() {}\n"
    ));
    assert!(!has_blanket_disallowed_allow(
        "tools/api-probe/src/main.rs",
        "#![cfg_attr(test, allow(clippy::disallowed_methods, clippy::disallowed_macros))]\nfn main() {}\n"
    ));
}

// ---------------------------------------------------------------------------
// BE-R6 legacy diag_log migration parity (W3 carry, ruling R11)
// ---------------------------------------------------------------------------

struct LegacyLogCall {
    level: String,
    target: String,
    message: String,
    is_format: bool,
}

fn expr_path_tail(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string()),
        _ => None,
    }
}

fn unwrap_reference(expr: &Expr) -> &Expr {
    match expr {
        Expr::Reference(reference) => unwrap_reference(&reference.expr),
        other => other,
    }
}

fn message_expr(expr: &Expr) -> Option<(String, bool)> {
    match unwrap_reference(expr) {
        Expr::Lit(lit) => match &lit.lit {
            Lit::Str(text) => Some((text.value(), false)),
            _ => None,
        },
        Expr::Macro(mac) if mac.mac.path.is_ident("format") => {
            Some((mac.mac.tokens.to_string(), true))
        }
        _ => None,
    }
}

fn parse_legacy_log_call(call: &syn::ExprCall) -> Option<LegacyLogCall> {
    if expr_path_tail(&call.func).as_deref() != Some("log_event") || call.args.len() != 3 {
        return None;
    }
    let level = expr_path_tail(&call.args[0])?;
    let Expr::Lit(target_lit) = &call.args[1] else {
        return None;
    };
    let Lit::Str(target) = &target_lit.lit else {
        return None;
    };
    let Expr::Struct(event) = unwrap_reference(&call.args[2]) else {
        return None;
    };
    let field = |name: &str| {
        event
            .fields
            .iter()
            .find(|field| match &field.member {
                Member::Named(ident) => ident == name,
                Member::Unnamed(_) => false,
            })
            .map(|field| &field.expr)
    };
    let op = match field("op")? {
        Expr::Lit(lit) => match &lit.lit {
            Lit::Str(text) => text.value(),
            _ => return None,
        },
        _ => return None,
    };
    let code = match field("code")? {
        Expr::Lit(lit) => match &lit.lit {
            Lit::Str(text) => text.value(),
            _ => return None,
        },
        _ => return None,
    };
    if op != "legacy" || code != "-" {
        return None;
    }
    if expr_path_tail(field("elapsed_ms")?)?.as_str() != "None" {
        return None;
    }
    let Expr::Array(fields) = unwrap_reference(field("fields")?) else {
        return None;
    };
    let Expr::Tuple(pair) = fields.elems.first()? else {
        return None;
    };
    if pair.elems.len() != 2 {
        return None;
    }
    let Expr::Lit(key) = &pair.elems[0] else {
        return None;
    };
    let Lit::Str(key) = &key.lit else {
        return None;
    };
    if key.value() != "msg" {
        return None;
    }
    let (message, is_format) = message_expr(&pair.elems[1])?;
    Some(LegacyLogCall {
        level,
        target: target.value(),
        message,
        is_format,
    })
}

#[derive(Default)]
struct LegacyLogCalls {
    calls: Vec<LegacyLogCall>,
}

impl<'ast> Visit<'ast> for LegacyLogCalls {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Some(parsed) = parse_legacy_log_call(call) {
            self.calls.push(parsed);
        }
        visit::visit_expr_call(self, call);
    }
}

#[test]
fn be_r6_migrated_diag_log_sites_keep_level_target_and_message() {
    let expected: &[(&str, &str, &str, &str, bool)] = &[
        (
            "crates/desktop/src/commands/cloud/preview.rs",
            "Warn",
            "link_preview",
            "link_preview outcome=failed",
            false,
        ),
        (
            "crates/desktop/src/commands/cloud/write.rs",
            "Warn",
            "cloud",
            "create_rejected reason=line_shape text={} grant={}",
            true,
        ),
        (
            "crates/desktop/src/commands/diagnostics.rs",
            "Info",
            "diag",
            "opened logs directory",
            false,
        ),
        (
            "crates/desktop/src/commands/drive/preview.rs",
            "Warn",
            "thumb",
            "prepare_batch_err count={requested} err={error:?}",
            true,
        ),
        (
            "crates/desktop/src/ipc/access.rs",
            "Warn",
            "acl",
            "window_denied window={label} at={}:{}",
            true,
        ),
        (
            "crates/desktop/src/lib.rs",
            "Warn",
            "thumb",
            "status=404 kind=preview reason=empty_bytes",
            false,
        ),
    ];
    for (path, level, target, message, is_format) in expected {
        let source = fs::read_to_string(root().join(path))
            .unwrap_or_else(|error| panic!("read {path}: {error}"));
        let ast = syn::parse_file(&source).unwrap_or_else(|error| panic!("parse {path}: {error}"));
        let mut calls = LegacyLogCalls::default();
        calls.visit_file(&ast);
        let matched = calls.calls.iter().any(|call| {
            call.level == *level
                && call.target == *target
                && call.is_format == *is_format
                && if *is_format {
                    call.message.contains(&format!("\"{message}\""))
                } else {
                    call.message == *message
                }
        });
        assert!(
            matched,
            "{path}: migrated log_event site must keep level={level} target={target} message={message:?}; found {:?}",
            calls
                .calls
                .iter()
                .map(|call| (&call.level, &call.target, &call.message, call.is_format))
                .collect::<Vec<_>>()
        );
        let legacy = source.matches("diag_log(").count();
        assert_eq!(
            legacy, 0,
            "{path}: diag_log calls must be migrated to log_event"
        );
    }
}

// ---------------------------------------------------------------------------
// SPC-B01: the server quota code names stand in one Rust file
// ---------------------------------------------------------------------------

const SPC_QUOTA_TABLE: &str = "crates/provider-pikpak/src/transport/classify.rs";
const SPC_QUOTA_CODES: &[&str] = &[
    "file_space_not_enough",
    "monthly_upload_size_exceeded",
    "monthly_cloud_download_size_exceeded",
    "monthly_download_size_exceeded",
    "daily_download_size_exceeded",
    "task_daily_create_limit",
];

fn spc_second_table_sites(files: &[(String, String)]) -> Vec<String> {
    files
        .iter()
        .filter(|(path, _)| path != SPC_QUOTA_TABLE)
        .filter(|(_, source)| SPC_QUOTA_CODES.iter().any(|code| source.contains(code)))
        .map(|(path, _)| path.clone())
        .collect()
}

#[test]
fn spc_b01_quota_code_names_stand_in_one_file() {
    let files = sources();
    assert_eq!(
        spc_second_table_sites(files),
        Vec::<String>::new(),
        "a second quota table appeared outside {SPC_QUOTA_TABLE}"
    );
    let (_, table) = files
        .iter()
        .find(|(path, _)| path == SPC_QUOTA_TABLE)
        .expect("the quota table file exists");
    for code in SPC_QUOTA_CODES {
        assert!(table.contains(code), "{code} is missing from the table");
    }
}

#[test]
fn seeded_second_quota_table_fails_spc_b01() {
    let seeded = vec![
        (
            SPC_QUOTA_TABLE.to_owned(),
            "fn f() { let _ = \"file_space_not_enough\"; }".to_owned(),
        ),
        (
            "crates/core/src/cloud/state.rs".to_owned(),
            "fn g() { let _ = \"task_daily_create_limit\"; }".to_owned(),
        ),
    ];
    assert_eq!(
        spc_second_table_sites(&seeded),
        vec!["crates/core/src/cloud/state.rs".to_owned()]
    );
}

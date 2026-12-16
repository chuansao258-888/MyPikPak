//! BE-R1..BE-R10 hard gates (plan `docs/plans/backend-foundation.md` section R).
//!
//! Every rule scans non-test `crates/*/src` with `syn` (same file walker and
//! `cfg(test)` helpers as `architecture_boundaries.rs`, via `tests/support`).
//! Today's sites are frozen in `backend_foundation_allowlist.json`; the list
//! only shrinks. Added sites fail, stale entries fail, wrong categories fail.
//! Regeneration (after merges, with explicit orchestrator action):
//! `MYPIKPAK_REGEN_BEF_ALLOWLIST=1 cargo test -p mypikpak-desktop --test backend_foundation -- --ignored regenerate_allowlist --exact`.

#[path = "support/mod.rs"]
mod support;

use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::Path,
    sync::{Mutex, OnceLock},
};
use syn::{
    Attribute, BinOp, Expr, Item, Lit, Member, Pat, Type,
    visit::{self, Visit},
};
use support::{is_cfg_test, root, rust_files};

const CRATES: &[&str] = &[
    "domain",
    "core",
    "provider-fake",
    "provider-pikpak",
    "scrape",
    "storage-sqlite",
    "desktop",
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
        R1 => "BE-R1: use domain::http::{ErrorSignal, HttpClass, classify_http(&ErrorSignal, write)}; provider transport and scrape::http map HttpClass -> DomainError in one mapper each (protocol range logic stays under category protocol-status)",
        R2 => "BE-R2: use domain::retry::RetryPolicy + core::shared::retry::run_retry(policy, sleeper, op, classify); external-stop loops are named pollers under BE-R4 (F7)",
        R3 => "BE-R3: every #[tauri::command] starts with desktop::ipc::command::require_scope(window, WindowScope, ..) and returns through run_blocking(f) or timed_command(state, op, map, fut); no raw spawn_blocking or map_err(|_| IpcError)",
        R4 => "BE-R4: use core::shared::tasks::{TaskRegistry::spawn(name, TaskScope, fut), spawn_poller(name, scope, PollSpec { interval, idle_stop }, tick), cancel_scope, shutdown}; OS-thread owners register a handle",
        R5 => "BE-R5: SQL lives only in crates/storage-sqlite/src; route access through SqliteTransferStore::dispatch(StoreLane::{Read, WriteForeground, WriteBackground}, job); read-named methods use StoreLane::Read; Connection::open* only in store/mod.rs and the read_boot_* boot read",
        R6 => "BE-R6: log via desktop::platform::diag::log_event / diag_event! with DiagEvent { op, code, elapsed_ms, fields } and file_log::sanitize_log_text; provider logs use the provider_pikpak::diag ring (F3); no println!/eprintln!/dbg! in src",
        R7 => "BE-R7: use the Clock port (desktop platform/clock.rs, provider_pikpak::platform::{clock, random}) and core::shared::ids::{new_id, random_tag, new_operation_id}; no wall-clock reads or ad-hoc id helpers",
        R9 => "BE-R9: use domain::http::ClientPolicy and the single factories provider_pikpak::transport::planes::Planes::from_policies / scrape::http::client_from_policy",
        R10 => "BE-R10: name limits and durations in domain::limits (or a per-crate policy module) instead of literal durations / limit arguments",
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
    let key = (rule.to_string(), base.clone());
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
                if support::is_test_only_file(&rel) {
                    continue;
                }
                let source = fs::read_to_string(&file).unwrap();
                files.push((rel, source));
            }
        }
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
            call.args
                .iter()
                .map(expr_key)
                .collect::<Vec<_>>()
                .join(",")
        ),
        Expr::Call(call) => format!(
            "{}({})",
            expr_key(&call.func),
            call.args
                .iter()
                .map(expr_key)
                .collect::<Vec<_>>()
                .join(",")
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

fn status_like(expr: &Expr) -> bool {
    match expr {
        Expr::Paren(paren) => status_like(&paren.expr),
        Expr::Group(group) => status_like(&group.expr),
        Expr::Reference(reference) => status_like(&reference.expr),
        Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Deref(_)) => {
            status_like(&unary.expr)
        }
        Expr::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| {
                let name = segment.ident.to_string().to_ascii_lowercase();
                name == "status" || name.ends_with("_status") || name == "status_code"
            })
            .unwrap_or(false),
        Expr::Field(field) => {
            let name = member_name(&field.member).to_ascii_lowercase();
            name == "status" || name.ends_with("_status")
        }
        Expr::MethodCall(call) => {
            if call.method == "status" {
                true
            } else if call.method == "as_u16" {
                status_like(&call.receiver)
            } else {
                false
            }
        }
        _ => false,
    }
}

fn numeric_arg(args: &syn::punctuated::Punctuated<Expr, syn::Token![,]>) -> bool {
    args.iter().any(|arg| int_lit_value(arg).is_some() || matches!(arg, Expr::Lit(lit) if matches!(lit.lit, Lit::Float(_))))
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
        Pat::Lit(lit) => matches!(&lit.lit, Lit::Int(value) if value.base10_parse::<u64>().is_ok_and(|v| (100..=599).contains(&v))),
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
        Pat::Struct(structure) => structure.fields.iter().any(|field| pat_has_http_lit(&field.pat)),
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
            last == "status" || structure.fields.iter().any(|field| pat_is_status_variant_with_http(&field.pat))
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

struct LoopProbe {
    sleep: bool,
    markers: BTreeSet<String>,
}

impl LoopProbe {
    fn note(&mut self, text: &str) {
        let lower = text.to_ascii_lowercase();
        if lower.contains("attempt") {
            self.markers.insert("attempt".into());
        }
        if lower.contains("retr") || lower.contains("tries") {
            self.markers.insert("retry".into());
        }
        if lower.contains("backoff") {
            self.markers.insert("backoff".into());
        }
        if lower.contains("resend") {
            self.markers.insert("resend".into());
        }
    }
}

impl<'ast> Visit<'ast> for LoopProbe {
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "sleep" || call.method == "sleep_until" {
            self.sleep = true;
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func
            && let Some(last) = path.path.segments.last()
            && (last.ident == "sleep" || last.ident == "sleep_until")
        {
            self.sleep = true;
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_macro(&mut self, mac: &'ast syn::ExprMacro) {
        if mac.mac.tokens.to_string().to_ascii_lowercase().contains("sleep") {
            self.sleep = true;
        }
        visit::visit_expr_macro(self, mac);
    }

    fn visit_stmt_macro(&mut self, stmt: &'ast syn::StmtMacro) {
        if stmt.mac.tokens.to_string().to_ascii_lowercase().contains("sleep") {
            self.sleep = true;
        }
        visit::visit_stmt_macro(self, stmt);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        for segment in &path.segments {
            self.note(&segment.ident.to_string());
        }
        visit::visit_path(self, path);
    }

    fn visit_ident(&mut self, ident: &'ast syn::Ident) {
        self.note(&ident.to_string());
    }

    fn visit_pat_ident(&mut self, pat: &'ast syn::PatIdent) {
        self.note(&pat.ident.to_string());
        visit::visit_pat_ident(self, pat);
    }
}

fn loop_probe(probe: &mut LoopProbe, block: &syn::Block) {
    probe.visit_block(block);
}

struct WriterLaneProbe {
    used: bool,
}

impl<'ast> Visit<'ast> for WriterLaneProbe {
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if matches!(
            call.method.to_string().as_str(),
            "call" | "call_search" | "call_background" | "call_search_background"
        ) {
            self.used = true;
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func
            && let Some(last) = path.path.segments.last()
            && matches!(
                last.ident.to_string().as_str(),
                "call" | "call_search" | "call_background" | "call_search_background"
            )
        {
            self.used = true;
        }
        visit::visit_expr_call(self, call);
    }
}

fn body_uses_writer_lane(block: &syn::Block) -> bool {
    let mut probe = WriterLaneProbe { used: false };
    probe.visit_block(block);
    probe.used
}

fn read_named(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let prefixes = [
        "list", "get", "load", "read", "page", "status", "count", "search", "find",
        "facets", "last", "pending", "roots", "works", "entities", "history",
    ];
    if !prefixes.iter().any(|prefix| lower.starts_with(prefix)) {
        return false;
    }
    let write_segments = [
        "insert", "begin", "fail", "record", "remove", "clear", "save", "delete", "update",
        "mark", "create", "import", "apply", "touch", "purge", "prune", "bump", "rename",
        "pin", "unpin", "seed", "put", "upsert", "clean", "restore", "move", "copy",
        "enqueue", "reconcile", "vacuum", "checkpoint", "reset", "swap", "replace",
        "merge", "finish", "complete", "start", "stop", "schedule", "set", "write", "delete",
    ];
    if lower
        .split('_')
        .any(|segment| write_segments.contains(&segment) && segment != "write")
    {
        return false;
    }
    true
}

fn looks_like_sql(text: &str) -> bool {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let upper = normalized.to_ascii_uppercase();
    if upper.contains("SELECT ")
        || upper.contains("INSERT INTO ")
        || upper.contains("DELETE FROM ")
        || upper.contains("CREATE TABLE ")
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
    let path_ref = Path::new(path);
    let file_stem = path_ref
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("");
    if matches!(file_stem, "limits" | "policy" | "policies" | "tuning") {
        return true;
    }
    path.split('/').any(|segment| {
        matches!(segment, "limits" | "policy" | "policies")
    })
}

fn const_is_limit(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    const KEYWORDS: &[&str] = &[
        "LIMIT", "PAGE_SIZE", "PAGE_LIMIT", "MAX_ATTEMPTS", "MAX_RETRIES", "TIMEOUT",
        "TTL", "CAP", "CAPACITY", "BACKOFF", "DELAY", "INTERVAL", "MS", "BYTES", "SIZE",
        "CHUNK", "BATCH", "MAX", "BUDGET", "QUOTA", "THROTTLE", "PACE", "WINDOW",
        "COOLDOWN", "RETENTION", "STALE", "DEBOUNCE", "PROBE", "DURATION", "COUNT",
        "DEPTH", "ENTRIES", "ITEMS", "LINES", "CACHE", "PREFETCH", "PERMIT", "CONCURRENCY",
    ];
    KEYWORDS.iter().any(|keyword| upper.contains(keyword))
}

fn type_is_duration(ty: &Type) -> bool {
    matches!(ty, Type::Path(path) if path.path.segments.last().is_some_and(|segment| segment.ident == "Duration"))
}

struct Mega<'a> {
    path: &'a str,
    findings: Vec<Finding>,
    scopes: Vec<String>,
    trait_impl_depth: usize,
    occ: HashMap<(String, String), usize>,
}

impl<'a> Mega<'a> {
    fn new(path: &'a str) -> Self {
        Self {
            path,
            findings: Vec::new(),
            scopes: Vec::new(),
            trait_impl_depth: 0,
            occ: HashMap::new(),
        }
    }

    fn scope_label(&self) -> String {
        if self.scopes.is_empty() {
            "<module>".into()
        } else {
            self.scopes.join("::")
        }
    }

    fn function(&self) -> String {
        self.scopes.last().cloned().unwrap_or_default()
    }

    fn push(&mut self, rule: &'static str, base: String) {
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

    fn scan_macro(&mut self, mac: &syn::Macro) {
        let last = mac
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string())
            .unwrap_or_default();
        if matches!(last.as_str(), "println" | "eprintln" | "print" | "eprint" | "dbg") {
            let full = joined(&mac.path);
            self.push_scope(R6, format!("print macro: {full}!"));
        }
        if last == "matches" {
            let compact = macro_tokens_compact(mac);
            let lower = compact.to_ascii_lowercase();
            if lower.contains("status") && contains_http_number(&compact) {
                self.push_scope(R1, format!("matches!: matches!({compact})"));
            }
        }
    }
}

fn expr_is_default_call(expr: &Expr) -> bool {
    match expr {
        Expr::Call(call) => match &*call.func {
            Expr::Path(path) => path.path.segments.last().is_some_and(|segment| segment.ident == "default")
                && path
                    .path
                    .segments
                    .iter()
                    .any(|segment| segment.ident == "Default"),
            _ => false,
        },
        Expr::Paren(paren) => expr_is_default_call(&paren.expr),
        Expr::Group(group) => expr_is_default_call(&group.expr),
        _ => false,
    }
}

fn r4_spawn_key(path: &syn::Path) -> Option<String> {
    let text = joined(path);
    matches!(
        text.as_str(),
        "tokio::spawn"
            | "tauri::async_runtime::spawn"
            | "std::thread::spawn"
            | "thread::spawn"
            | "std::thread::Builder::new"
            | "thread::Builder::new"
            | "tokio::time::interval"
            | "tokio::time::interval_at"
    )
    .then_some(text)
}

fn r9_client_key(path: &syn::Path) -> Option<String> {
    let text = joined(path);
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

fn r7_call_kind(path: &syn::Path) -> Option<(&'static str, String)> {
    let segs = segments(path);
    let len = segs.len();
    if len >= 2 && segs[len - 2] == "SystemTime" && segs[len - 1] == "now" {
        return Some(("wall", joined(path)));
    }
    if len >= 2 && segs[len - 2] == "Utc" && segs[len - 1] == "now" {
        return Some(("wall", joined(path)));
    }
    if len >= 2 && segs[len - 2] == "OffsetDateTime" && segs[len - 1] == "now_utc" {
        return Some(("wall", joined(path)));
    }
    if len >= 2 && segs[len - 2] == "Uuid" && segs[len - 1] == "new_v4" {
        return Some(("ids", joined(path)));
    }
    if len >= 2 && segs[len - 2] == "getrandom" && segs[len - 1] == "getrandom" {
        return Some(("random", joined(path)));
    }
    if len >= 2 && segs[len - 2] == "RandomState" && segs[len - 1] == "new" {
        return Some(("ids", joined(path)));
    }
    if len >= 2 && segs[len - 2] == "DefaultHasher" && segs[len - 1] == "new" {
        return Some(("ids", joined(path)));
    }
    None
}

fn r7_entry_module(path: &str, kind: &str) -> bool {
    match kind {
        "wall" => matches!(
            path,
            "crates/desktop/src/platform/clock.rs"
                | "crates/provider-pikpak/src/platform/clock.rs"
        ),
        "random" => matches!(
            path,
            "crates/provider-pikpak/src/platform/random.rs"
                | "crates/core/src/shared/ids.rs"
        ),
        "ids" => path == "crates/core/src/shared/ids.rs",
        _ => false,
    }
}

fn r7_duplicate_entry(path: &str, name: &str) -> bool {
    match name {
        "now_ms" => matches!(
            path,
            "crates/core/src/shared/ids.rs" | "crates/desktop/src/platform/clock.rs"
        ),
        _ => path == "crates/core/src/shared/ids.rs",
    }
}

impl<'ast> Visit<'ast> for Mega<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        visit::visit_item_mod(self, item);
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let name = item.sig.ident.to_string();
        self.scopes.push(name.clone());
        if matches!(name.as_str(), "now_ms" | "random_tag" | "new_id")
            && !r7_duplicate_entry(self.path, &name)
        {
            let label = self.scope_label();
            self.push(R7, format!("{label}: fn {name}"));
        }
        if self.path.starts_with("crates/storage-sqlite/src/store/")
            && read_named(&name)
            && body_uses_writer_lane(&item.block)
        {
            let label = self.scope_label();
            self.push(R5, format!("{label}: read-named fn uses writer lane"));
        }
        visit::visit_item_fn(self, item);
        self.scopes.pop();
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let name = item.sig.ident.to_string();
        self.scopes.push(name.clone());
        if self.trait_impl_depth == 0
            && matches!(name.as_str(), "now_ms" | "random_tag" | "new_id")
            && !r7_duplicate_entry(self.path, &name)
        {
            let label = self.scope_label();
            self.push(R7, format!("{label}: fn {name}"));
        }
        if self.path.starts_with("crates/storage-sqlite/src/store/")
            && read_named(&name)
            && body_uses_writer_lane(&item.block)
        {
            let label = self.scope_label();
            self.push(R5, format!("{label}: read-named fn uses writer lane"));
        }
        visit::visit_impl_item_fn(self, item);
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
            BinOp::Eq(_)
                | BinOp::Ne(_)
                | BinOp::Lt(_)
                | BinOp::Le(_)
                | BinOp::Gt(_)
                | BinOp::Ge(_)
        );
        if comparison
            && ((status_like(&binary.left) && http_status_lit(&binary.right))
                || (status_like(&binary.right) && http_status_lit(&binary.left)))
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

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "contains"
            && let Some(Expr::Reference(reference)) = call.args.first()
            && range_http(&call.receiver)
            && status_like(&reference.expr)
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
            call.method.to_string().as_str(),
            "is_success" | "is_client_error" | "is_server_error" | "is_redirection"
        ) && status_like(&call.receiver)
        {
            self.push_scope(
                R1,
                format!("status method: {}.{}()", expr_key(&call.receiver), call.method),
            );
        }
        if !r10_policy_path(self.path)
            && matches!(
                call.method.to_string().as_str(),
                "timeout" | "sleep" | "sleep_until" | "interval"
            )
            && numeric_arg(&call.args)
        {
            self.push_scope(
                R10,
                format!(
                    "literal duration arg: .{}({})",
                    call.method,
                    call.args.iter().map(expr_key).collect::<Vec<_>>().join(",")
                ),
            );
        }
        if !r10_policy_path(self.path)
            && matches!(call.method.to_string().as_str(), "limit" | "page_size")
            && numeric_arg(&call.args)
        {
            self.push_scope(
                R10,
                format!(
                    "literal limit arg: .{}({})",
                    call.method,
                    call.args.iter().map(expr_key).collect::<Vec<_>>().join(",")
                ),
            );
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let path_ref = &path.path;
            let segs = segments(path_ref);
            let last = segs.last().cloned().unwrap_or_default();
            let prev = if segs.len() >= 2 {
                Some(segs[segs.len() - 2].as_str())
            } else {
                None
            };
            let full = joined(path_ref);

            // BE-R4 spawns / intervals.
            if let Some(key) = r4_spawn_key(path_ref) {
                self.push_scope(R4, format!("spawn: {key}"));
            }

            // BE-R9 HTTP client construction.
            if let Some(key) = r9_client_key(path_ref) {
                self.push_scope(R9, format!("client: {key}"));
            }
            if last == "proxied" && call.args.iter().any(expr_is_default_call) {
                self.push_scope(R9, "client: proxied(Default::default(), ..)".into());
            }

            // BE-R6 logging entry points.
            if matches!(last.as_str(), "diag_log" | "log_line")
                && !self.path.starts_with("crates/desktop/src/platform/diag/")
            {
                self.push_scope(R6, format!("diag call: {full}"));
            }

            // BE-R7 wall-clock and id sources.
            if let Some((kind, key)) = r7_call_kind(path_ref)
                && !r7_entry_module(self.path, kind)
            {
                self.push_scope(R7, format!("clock/id call: {key}"));
            }

            // BE-R5 raw connections.
            if segs.len() >= 2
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

            // BE-R10 duration constructors and direct literal timeout/sleep/limit args.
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
                    "timeout" | "sleep" | "sleep_until" | "interval" | "timeout_at" | "recv_timeout"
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
        let scr_status = status_like(&item.expr);
        let arm_http = item.arms.iter().any(|arm| pat_has_http_lit(&arm.pat));
        let arm_status_variant = item
            .arms
            .iter()
            .any(|arm| pat_is_status_variant_with_http(&arm.pat));
        if (scr_status && arm_http) || arm_status_variant {
            self.push_scope(
                R1,
                format!("status match: match {} {{ .. }}", expr_key(&item.expr)),
            );
        }
        visit::visit_expr_match(self, item);
    }

    fn visit_expr_loop(&mut self, item: &'ast syn::ExprLoop) {
        let mut probe = LoopProbe {
            sleep: false,
            markers: BTreeSet::new(),
        };
        loop_probe(&mut probe, &item.body);
        if probe.sleep && !probe.markers.is_empty() {
            self.push_scope(
                R2,
                format!(
                    "sleep-retry loop: loop + sleep + {}",
                    probe.markers.into_iter().collect::<Vec<_>>().join("+")
                ),
            );
        }
        visit::visit_expr_loop(self, item);
    }

    fn visit_expr_for_loop(&mut self, item: &'ast syn::ExprForLoop) {
        let mut probe = LoopProbe {
            sleep: false,
            markers: BTreeSet::new(),
        };
        probe.visit_pat(&item.pat);
        probe.visit_expr(&item.expr);
        loop_probe(&mut probe, &item.body);
        if probe.sleep && !probe.markers.is_empty() {
            self.push_scope(
                R2,
                format!(
                    "sleep-retry loop: for + sleep + {}",
                    probe.markers.into_iter().collect::<Vec<_>>().join("+")
                ),
            );
        }
        visit::visit_expr_for_loop(self, item);
    }

    fn visit_expr_while(&mut self, item: &'ast syn::ExprWhile) {
        let mut probe = LoopProbe {
            sleep: false,
            markers: BTreeSet::new(),
        };
        probe.visit_expr(&item.cond);
        loop_probe(&mut probe, &item.body);
        if probe.sleep && !probe.markers.is_empty() {
            self.push_scope(
                R2,
                format!(
                    "sleep-retry loop: while + sleep + {}",
                    probe.markers.into_iter().collect::<Vec<_>>().join("+")
                ),
            );
        }
        visit::visit_expr_while(self, item);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if path
            .segments
            .iter()
            .any(|segment| segment.ident == "StatusCode")
        {
            self.push_scope(R1, format!("status path: {}", joined(path)));
        }
        visit::visit_path(self, path);
    }
}

fn scan_general_file(path: &str, ast: &syn::File) -> Vec<Finding> {
    let mut scanner = Mega::new(path);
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

struct CommandProbe {
    final_scope: bool,
    legacy_scope: bool,
    helper_scope: bool,
    timed_shell: bool,
    blocking_shell: bool,
    raw_spawn_blocking: usize,
    useless_map_err: usize,
    legacy_timing: bool,
    called: BTreeSet<String>,
}

struct ClosurePathProbe {
    matched: bool,
}

impl<'ast> Visit<'ast> for ClosurePathProbe {
    fn visit_path(&mut self, path: &'ast syn::Path) {
        let segs = segments(path);
        if segs.iter().any(|segment| segment == "IpcError" || segment == "StorageFailed")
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

impl<'ast> Visit<'ast> for CommandProbe {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func
            && let Some(last) = path.path.segments.last()
        {
            let name = last.ident.to_string();
            self.called.insert(name.clone());
            if FINAL_SCOPE_CALLS.contains(&name.as_str()) {
                self.final_scope = true;
            } else if LEGACY_SCOPE_CALLS.contains(&name.as_str()) {
                self.legacy_scope = true;
            } else if HELPER_SCOPE_CALLS.contains(&name.as_str()) {
                self.helper_scope = true;
            } else if name == "timed_command" {
                self.timed_shell = true;
            } else if name == "run_blocking" {
                self.blocking_shell = true;
            } else if name == "spawn_blocking" {
                self.raw_spawn_blocking += 1;
            }
            let segs = segments(&path.path);
            let len = segs.len();
            if len >= 2 && segs[len - 2] == "Instant" && segs[len - 1] == "now" {
                self.legacy_timing = true;
            }
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        match call.method.to_string().as_str() {
            "spawn_blocking" => self.raw_spawn_blocking += 1,
            "diag_report" => self.legacy_timing = true,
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

fn attr_is_command(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "command")
    })
}

fn walk_free_fns<'a>(items: &'a [Item], out: &mut Vec<&'a syn::ItemFn>) {
    for item in items {
        match item {
            Item::Fn(function) if !function.attrs.iter().any(is_cfg_test) => out.push(function),
            Item::Mod(module)
                if !module.attrs.iter().any(is_cfg_test) =>
            {
                if let Some((_, items)) = &module.content {
                    walk_free_fns(items, out);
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

fn probe_function(function: &syn::ItemFn) -> CommandProbe {
    let mut probe = CommandProbe {
        final_scope: false,
        legacy_scope: false,
        helper_scope: false,
        timed_shell: false,
        blocking_shell: false,
        raw_spawn_blocking: 0,
        useless_map_err: 0,
        legacy_timing: false,
        called: BTreeSet::new(),
    };
    probe.visit_block(&function.block);
    probe
}

fn analyze_r3_file(path: &str, ast: &syn::File) -> R3File {
    let mut functions = Vec::new();
    walk_free_fns(&ast.items, &mut functions);
    let probed: Vec<(&syn::ItemFn, String, bool, CommandProbe)> = functions
        .into_iter()
        .map(|function| {
            let name = function.sig.ident.to_string();
            let is_command = attr_is_command(&function.attrs);
            let probe = probe_function(function);
            (function, name, is_command, probe)
        })
        .collect();
    let mut scope_helpers: BTreeSet<String> = HELPER_SCOPE_CALLS
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for (_, name, is_command, probe) in &probed {
            if *is_command || scope_helpers.contains(name) {
                continue;
            }
            let has_scope = probe.final_scope
                || probe.legacy_scope
                || probe.helper_scope
                || probe.called.iter().any(|callee| scope_helpers.contains(callee));
            if has_scope && scope_helpers.insert(name.clone()) {
                changed = true;
            }
        }
    }
    let mut occ = HashMap::new();
    let mut findings = Vec::new();
    let mut commands = Vec::new();
    let mut helpers_with_scope = Vec::new();
    for (_, name, is_command, probe) in &probed {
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
        let delegate_scope = probe.helper_scope
            || probe.called.iter().any(|callee| scope_helpers.contains(callee));
        if !is_command {
            if HELPER_SCOPE_CALLS.contains(&name.as_str()) || name == "require_session" {
                helpers_with_scope.push((name.clone(), delegate_scope || probe.final_scope || probe.legacy_scope));
            }
            continue;
        }
        let has_any_scope = probe.final_scope || probe.legacy_scope || delegate_scope;
        let shape = if probe.timed_shell {
            Shape::S4
        } else if probe.blocking_shell {
            Shape::S3
        } else if probe.final_scope
            && probe.raw_spawn_blocking == 0
            && !probe.legacy_timing
        {
            Shape::S1
        } else if delegate_scope
            && probe.raw_spawn_blocking == 0
            && !probe.legacy_timing
        {
            Shape::S2
        } else {
            Shape::Legacy
        };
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
        commands.push((name.clone(), shape));
    }
    R3File {
        findings,
        commands,
        helpers_with_scope,
    }
}

fn scan_r3_in_file(path: &str, ast: &syn::File) -> Vec<Finding> {
    analyze_r3_file(path, ast).findings
}

fn all_findings() -> &'static [Finding] {
    static ALL: OnceLock<Vec<Finding>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut findings = Vec::new();
        for (rel, source) in sources() {
            let Some(ast) = parse_non_test(rel, source) else {
                continue;
            };
            findings.extend(scan_general_file(rel, &ast));
            if rel.starts_with("crates/desktop/src/commands/") {
                findings.extend(scan_r3_in_file(rel, &ast));
            }
        }
        findings.sort();
        findings.dedup();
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
    let value: Value = serde_json::from_str(text).expect("backend_foundation_allowlist.json is JSON");
    let array = value
        .as_array()
        .expect("backend_foundation_allowlist.json is a JSON array");
    array
        .iter()
        .map(|item| {
            let field = |name: &str| {
                item.get(name)
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("allowlist entry missing string field {name}: {item}"))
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
        R1 => "Stock HTTP status classification; migrate to domain::http::classify_http(&ErrorSignal, write) (BE-R1, BEF-transport)",
        R2 => "Stock sleep-retry loop; migrate to domain::retry::RetryPolicy + core::shared::retry::run_retry (BE-R2, F7)",
        R3 if snippet.contains("spawn_blocking") => "Stock command blocking call; migrate to desktop::ipc::command::run_blocking (BE-R3)",
        R3 if snippet.contains("map_err") => "Stock command wildcard map_err; migrate to desktop::ipc::command::run_blocking (BE-R3)",
        R3 if snippet.contains("timing") => "Stock timed command without shell; migrate to desktop::ipc::command::timed_command (BE-R3)",
        R3 => "Stock command scope check; migrate to desktop::ipc::command::require_scope(window, WindowScope, ..) (BE-R3)",
        R4 => "Stock spawn/interval; route through core::shared::tasks::TaskRegistry (BE-R4)",
        R5 => "Stock SQL/read-lane/connection site; route through SqliteTransferStore::dispatch(StoreLane, job) (BE-R5, BEF-storage)",
        R6 if snippet.contains("print macro") => "Stock direct print macro; route through desktop::platform::diag::log_event / provider_pikpak::diag (BE-R6, F3)",
        R6 => "Stock diag_log/log_line call; route through platform::diag::log_event with DiagEvent (BE-R6, BEF-diag)",
        R7 => "Stock wall-clock/id site; use Clock port and core::shared::ids::{new_id, random_tag, new_operation_id} (BE-R7, F4)",
        R9 => "Stock HTTP client construction; use domain::http::ClientPolicy + Planes::from_policies / scrape::http::client_from_policy (BE-R9, BEF-transport)",
        R10 => "Stock literal duration/limit; name it in domain::limits or a per-crate policy module (BE-R10, BEF-transport)",
        _ => "Stock site frozen until its BE entry point exists",
    }
}

fn entry_from_finding(finding: &Finding) -> AllowEntry {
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
        consent: "2026-12-16".to_string(),
    }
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
    let mut entry_map: BTreeMap<(String, String), &AllowEntry> = BTreeMap::new();
    for entry in entries.iter().filter(|entry| entry.rule == rule) {
        let key = (entry.path.clone(), entry.snippet_hash.clone());
        if entry_map.insert(key, entry).is_some() {
            diff.invalid.push(format!(
                "duplicate allowlist entry (rule={rule}, path={}, hash={})",
                entry.path, entry.snippet_hash
            ));
        }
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
    }
    let mut seen = BTreeSet::new();
    for finding in findings.iter().filter(|finding| finding.rule == rule) {
        let key = (finding.path.clone(), finding.hash.clone());
        if !seen.insert(key.clone()) {
            continue;
        }
        match entry_map.get(&key) {
            Some(entry) => {
                let expected = expected_category(rule, &finding.path);
                if entry.category != expected {
                    diff.invalid.push(format!(
                        "site {path}: {snippet} requires category {expected} (got {})",
                        entry.category,
                        path = finding.path,
                        snippet = finding.snippet
                    ));
                }
            }
            None => diff.added.push(finding.clone()),
        }
    }
    let finding_keys: BTreeSet<(String, String)> = findings
        .iter()
        .filter(|finding| finding.rule == rule)
        .map(|finding| (finding.path.clone(), finding.hash.clone()))
        .collect();
    for entry in entries.iter().filter(|entry| entry.rule == rule) {
        if !finding_keys.contains(&(entry.path.clone(), entry.snippet_hash.clone())) {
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
        message.push_str("Stale allowlist entries (site is gone; the allowlist only shrinks — remove them):\n");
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

#[test]
#[ignore = "regenerates backend_foundation_allowlist.json; requires MYPIKPAK_REGEN_BEF_ALLOWLIST=1"]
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
    let existing_map: BTreeMap<(String, String, String), AllowEntry> = existing
        .into_iter()
        .map(|entry| {
            (
                (
                    entry.rule.clone(),
                    entry.path.clone(),
                    entry.snippet_hash.clone(),
                ),
                entry,
            )
        })
        .collect();
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    for finding in findings {
        let key = (
            finding.rule.to_string(),
            finding.path.clone(),
            finding.hash.clone(),
        );
        if !seen.insert(key.clone()) {
            continue;
        }
        let entry = existing_map
            .get(&key)
            .cloned()
            .unwrap_or_else(|| entry_from_finding(finding));
        entries.push(entry);
    }
    entries.sort_by(|left, right| {
        (&left.rule, &left.path, &left.snippet_hash, &left.snippet).cmp(&(
            &right.rule,
            &right.path,
            &right.snippet_hash,
            &right.snippet,
        ))
    });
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
fn allowlist_entries_are_live() {
    let findings = all_findings();
    let entries = load_allowlist();
    for rule in [R1, R2, R3, R4, R5, R6, R7, R9, R10] {
        let diff = diff_rule(rule, findings, &entries);
        assert!(diff.is_clean(), "{}", render_diff(rule, &diff));
    }
}

#[test]
fn allowlist_has_consent_dates() {
    let entries = load_allowlist();
    let known = [R1, R2, R3, R4, R5, R6, R7, R9, R10];
    for entry in &entries {
        assert!(known.contains(&entry.rule.as_str()), "unknown rule {}", entry.rule);
        assert!(
            !entry.reason.trim().is_empty() && !entry.reason.contains("TODO"),
            "{}: {} missing a concrete reason",
            entry.path,
            entry.snippet
        );
        assert!(
            matches!(entry.category.as_str(), "stock-freeze" | "protocol-status" | "owner"),
            "{}: {} has unknown category {}",
            entry.path,
            entry.snippet,
            entry.category
        );
        let consent = entry.consent.as_str();
        let parts: Vec<&str> = consent.split('-').collect();
        let valid_date = parts.len() == 3
            && parts[0].len() == 4
            && parts[1].len() == 2
            && parts[2].len() == 2
            && parts.iter().all(|part| part.chars().all(|character| character.is_ascii_digit()))
            && {
                let month = parts[1].parse::<u32>().unwrap_or(0);
                let day = parts[2].parse::<u32>().unwrap_or(0);
                (1..=12).contains(&month) && (1..=31).contains(&day)
            };
        assert!(
            valid_date,
            "{}: {} has invalid consent date {:?} (YYYY-MM-DD required)",
            entry.path, entry.snippet, entry.consent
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
    assert!(!removed.stale.is_empty(), "removed site must leave a stale entry");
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
    let clean = diff_rule(R1, &protocol_findings, std::slice::from_ref(&protocol_entry));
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

#[test]
fn be_r2_loops_classified_in_inventory() {
    let text = fs::read_to_string(root().join(INVENTORY_REL))
        .unwrap_or_else(|error| panic!("read {INVENTORY_REL}: {error}"));
    let value: Value = serde_json::from_str(&text).expect("retry inventory is JSON");
    let array = value
        .as_array()
        .expect("retry inventory is a JSON array");
    assert_eq!(array.len(), 26, "retry inventory must list the 26 audit loops");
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
        assert!(entries.insert(site.clone(), class.to_string()).is_none(), "duplicate inventory site {site}");
    }
    let findings = all_findings();
    let loops: Vec<&Finding> = findings
        .iter()
        .filter(|finding| finding.rule == R2)
        .collect();
    assert!(!loops.is_empty(), "R2 guard must find sleep-retry loops");
    for finding in loops {
        let site = format!("{}::{}", finding.path, finding.function);
        assert!(
            entries.contains_key(&site),
            "R2 loop {site} is not classified in {INVENTORY_REL} ({})",
            finding.snippet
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
    assert_eq!(shape_of("timed_cmd"), Some(Shape::S4));
    assert_eq!(shape_of("legacy_cmd"), Some(Shape::Legacy));
    assert!(
        analysis.findings.iter().any(|finding| finding.snippet.contains("raw spawn_blocking")),
        "raw spawn_blocking must be flagged"
    );
    assert!(
        analysis.findings.iter().any(|finding| finding.snippet.contains("raw map_err")),
        "raw map_err must be flagged"
    );
    assert!(
        analysis.findings.iter().any(|finding| finding.snippet.contains("legacy window scope")),
        "legacy scope check must be flagged"
    );

    let mut command_count = 0;
    let mut helpers = HashMap::<String, Vec<(String, bool)>>::new();
    for (rel, source) in sources()
        .iter()
        .filter(|(rel, _)| rel.starts_with("crates/desktop/src/commands/"))
    {
        let Some(ast) = parse_non_test(rel, source) else {
            continue;
        };
        let analysis = analyze_r3_file(rel, &ast);
        command_count += analysis.commands.len();
        for (name, has_scope) in analysis.helpers_with_scope {
            helpers.entry(name).or_default().push((rel.clone(), has_scope));
        }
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
}

// ---------------------------------------------------------------------------
// Seeded violations: every guard must fail on a violation fixture string
// ---------------------------------------------------------------------------

fn assert_seeded_fails(rule: &str, path: &str, source: &str) {
    let findings = scan_source(path, source);
    let relevant: Vec<Finding> = findings
        .into_iter()
        .filter(|finding| finding.rule == rule)
        .collect();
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
        _ => "",
    };
    assert!(
        message.contains(entry_name),
        "failure message for {rule} must name its entry point ({entry_name}): {message}"
    );
}

#[test]
fn seeded_violation_fails_be_r1() {
    assert_seeded_fails(
        R1,
        "crates/provider-pikpak/src/ops/custom.rs",
        "fn f(response: Resp) { if response.status == 429 { } if response.status().is_success() { } }\n",
    );
    assert_seeded_fails(
        R1,
        "crates/provider-pikpak/src/ops/custom.rs",
        "fn f(status: u16) { let _ = matches!(status, 401 | 429 | 500..=599); }\n",
    );
}

#[test]
fn seeded_violation_fails_be_r2() {
    assert_seeded_fails(
        R2,
        "crates/provider-pikpak/src/ops/custom.rs",
        "async fn f(sleeper: S) { let mut attempt = 0; loop { attempt += 1; sleeper.sleep(delay).await; } }\n",
    );
    assert_seeded_fails(
        R2,
        "crates/core/src/custom.rs",
        "async fn f(clock: C) { for retry in 0..3 { clock.sleep(delay).await; } }\n",
    );
}

#[test]
fn seeded_violation_fails_be_r3() {
    assert_seeded_fails(
        R3,
        "crates/desktop/src/commands/fixture.rs",
        "#[tauri::command]\npub async fn bad(window: Window) -> Result<(), IpcError> { tokio::task::spawn_blocking(|| ()).await.map_err(|_| IpcError::from(DomainError::StorageFailed))?; Ok(()) }\n",
    );
}

#[test]
fn seeded_violation_fails_be_r4() {
    assert_seeded_fails(
        R4,
        "crates/desktop/src/wiring/custom.rs",
        "fn f() { tokio::spawn(async {}); tauri::async_runtime::spawn(async {}); std::thread::spawn(|| {}); let _ = tokio::time::interval(d); }\n",
    );
}

#[test]
fn seeded_violation_fails_be_r5() {
    assert_seeded_fails(
        R5,
        "crates/desktop/src/wiring/custom.rs",
        "fn f(conn: &Connection) { let _ = \"select id\n  from files\"; let _ = r\"INSERT INTO t(a) VALUES(1)\"; }\n",
    );
    assert_seeded_fails(
        R5,
        "crates/desktop/src/wiring/custom.rs",
        "fn f() { let _ = rusqlite::Connection::open(path); }\n",
    );
    assert_seeded_fails(
        R5,
        "crates/storage-sqlite/src/store/custom.rs",
        "impl Store { fn list_items(&self) { self.call(move |conn| Ok(())); } }\n",
    );
}

#[test]
fn seeded_violation_fails_be_r6() {
    assert_seeded_fails(
        R6,
        "crates/desktop/src/wiring/custom.rs",
        "fn f() { println!(\"x\"); eprintln!(\"y\"); dbg!(1); wiring::diag_log(level, \"t\", \"m\"); }\n",
    );
}

#[test]
fn seeded_violation_fails_be_r7() {
    assert_seeded_fails(
        R7,
        "crates/desktop/src/commands/custom.rs",
        "fn f() { let _ = std::time::SystemTime::now(); let mut b = [0u8; 8]; let _ = getrandom::getrandom(&mut b); }\n",
    );
    assert_seeded_fails(
        R7,
        "crates/desktop/src/commands/custom.rs",
        "fn now_ms() -> i64 { 0 }\n",
    );
}

#[test]
fn seeded_violation_fails_be_r9() {
    assert_seeded_fails(
        R9,
        "crates/provider-pikpak/src/transport/custom.rs",
        "fn f() { let _ = reqwest::Client::builder(); let _ = reqwest::Client::new(); let _ = proxied(Default::default(), rule); }\n",
    );
}

#[test]
fn seeded_violation_fails_be_r10() {
    assert_seeded_fails(
        R10,
        "crates/desktop/src/wiring/custom.rs",
        "fn f() { let _ = tokio::time::timeout(std::time::Duration::from_secs(5), fut()); tokio::time::sleep(std::time::Duration::from_millis(50)); }\n",
    );
    assert_seeded_fails(
        R10,
        "crates/desktop/src/wiring/custom.rs",
        "const PAGE_LIMIT: usize = 500;\nconst RETRY_TIMEOUT_MS: u64 = 2_000;\n",
    );
}

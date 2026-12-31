//! SAI-R8: the AI subtitles log through one function that takes fixed texts and
//! numbers only, so no line, name or path of a film can reach a log.

use super::{is_cfg_test, item_attrs, sources, support};
use syn::{
    Type,
    visit::{self, Visit},
};

const ROOTS: &[&str] = &[
    "crates/core/src/playback/subtitle_ai/",
    "crates/desktop/src/platform/subtitle_ai/",
    "crates/desktop/src/platform/engine_process/",
];
const LOG_FILE: &str = "crates/desktop/src/platform/subtitle_ai/mod.rs";
const LOG_FUNCTION: &str = "log_step";

/// Names that belong to the log and to nothing else.
const LOG_NAMES: &[&str] = &[
    "diag",
    "diag_event",
    "diag_log",
    "log_event",
    "log_line",
    "log_upload_event",
    "DiagEvent",
    "PlaybackDiag",
    "NoopPlaybackDiag",
];
/// Names of the log that are common words: only a call or an import counts.
const LOG_CALLS: &[&str] = &["record", "record_detail", "report"];

struct LogUse<'a> {
    path: &'a str,
    found: Vec<String>,
}

impl LogUse<'_> {
    fn name(&mut self, name: &syn::Ident, names: &[&str]) {
        if names.iter().any(|log| name == log) {
            self.found.push(name.to_string());
        }
    }
}

impl<'ast> Visit<'ast> for LogUse<'_> {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if item_attrs(item).iter().any(is_cfg_test) {
            return;
        }
        if let syn::Item::Fn(function) = item
            && self.path == LOG_FILE
            && function.sig.ident == LOG_FUNCTION
        {
            self.found.extend(free_text_parameters(&function.sig));
            return;
        }
        visit::visit_item(self, item);
    }
    fn visit_ident(&mut self, name: &'ast syn::Ident) {
        self.name(name, LOG_NAMES);
    }
    fn visit_use_name(&mut self, item: &'ast syn::UseName) {
        self.name(&item.ident, LOG_CALLS);
        visit::visit_use_name(self, item);
    }
    fn visit_use_rename(&mut self, item: &'ast syn::UseRename) {
        self.name(&item.ident, LOG_CALLS);
        visit::visit_use_rename(self, item);
    }
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(function) = &*call.func
            && let Some(last) = function.path.segments.last()
        {
            self.name(&last.ident, LOG_CALLS);
        }
        visit::visit_expr_call(self, call);
    }
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        self.name(&call.method, LOG_CALLS);
        visit::visit_expr_method_call(self, call);
    }
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        // Nothing is parsed inside a macro, so every word of it counts.
        self.found
            .extend(super::macro_words(mac).into_iter().filter(|word| {
                LOG_NAMES.contains(&word.as_str()) || LOG_CALLS.contains(&word.as_str())
            }));
        visit::visit_macro(self, mac);
    }
}

/// `&'static str`, a number, a `bool`, or an `Option` of one.
fn is_fixed_text_or_number(ty: &Type) -> bool {
    match ty {
        Type::Reference(reference) => {
            reference
                .lifetime
                .as_ref()
                .is_some_and(|lifetime| lifetime.ident == "static")
                && matches!(&*reference.elem, Type::Path(inner) if inner.path.is_ident("str"))
        }
        Type::Path(path) => {
            let Some(last) = path.path.segments.last() else {
                return false;
            };
            if last.ident == "Option"
                && let syn::PathArguments::AngleBracketed(arguments) = &last.arguments
            {
                return arguments.args.iter().all(|argument| {
                    matches!(argument, syn::GenericArgument::Type(inner)
                        if is_fixed_text_or_number(inner))
                });
            }
            ["bool", "u8", "u16", "u32", "u64", "usize", "i32", "i64"]
                .iter()
                .any(|name| path.path.is_ident(name))
        }
        _ => false,
    }
}

fn free_text_parameters(signature: &syn::Signature) -> Vec<String> {
    signature
        .inputs
        .iter()
        .filter(|input| {
            !matches!(input, syn::FnArg::Typed(input) if is_fixed_text_or_number(&input.ty))
        })
        .map(|_| format!("{LOG_FUNCTION} takes free text"))
        .collect()
}

fn log_uses(path: &str, source: &str) -> Vec<String> {
    let mut uses = LogUse {
        path,
        found: Vec::new(),
    };
    if ROOTS.iter().any(|root| path.starts_with(root))
        && let Some(ast) = super::parse_non_test(path, source)
    {
        uses.visit_file(&ast);
    }
    uses.found
}

#[test]
fn sai_r8_logs_only_through_the_named_function() {
    for root in ROOTS {
        assert!(
            support::root().join(root).is_dir(),
            "{root} moved, move the guard with it"
        );
    }
    for (path, source) in sources() {
        let found = log_uses(path, source);
        assert!(
            found.is_empty(),
            "SAI-R8: {path} may log only through {LOG_FUNCTION} in {LOG_FILE}: {found:?}"
        );
    }
}

#[test]
fn sai_r8_a_second_place_that_logs_is_refused() {
    let engine = "crates/desktop/src/platform/engine_process/spawn.rs";
    for source in [
        r#"fn f(line: &str) { crate::platform::diag::log_event(l, "sai", &event(line)); }"#,
        "use crate::platform::diag::record;",
        "use super::super::diag as d;",
        "use crate::wiring::log_event as note;",
        r#"fn f(line: &str) { diag_event!(l, "sai", line, "ok"); }"#,
        "fn f(line: &str) { with!({ record(line) }); }",
        "fn f(line: &str) { record(line); }",
        "impl S { fn f(&self, line: &str) { self.sink.record(line); } }",
        "struct S { sink: Arc<dyn PlaybackDiag> }",
        "fn log_step(line: &'static str) { log_event(line); }",
    ] {
        assert!(!log_uses(engine, source).is_empty(), "{source}");
    }
    assert!(
        log_uses(
            engine,
            "fn f(record: Run) { save(record); }\n#[cfg(test)]\nmod tests { fn t() { record(1); } }"
        )
        .is_empty(),
        "a variable with this name and a test are no use of the log"
    );
    assert!(
        log_uses(
            "crates/desktop/src/wiring/subtitle_ai.rs",
            "fn f() { log_event(); }"
        )
        .is_empty(),
        "only the three folders are held"
    );
}

#[test]
fn sai_r8_the_named_function_takes_fixed_texts_and_numbers() {
    let body = "{ crate::platform::diag::log_event(l, \"sai\", &e) }";
    for good in [
        "op: &'static str, code: &'static str",
        "op: &'static str, elapsed_ms: Option<u64>, lines: usize",
    ] {
        let source = format!("pub fn log_step({good}) {body}");
        assert_eq!(log_uses(LOG_FILE, &source), Vec::<String>::new(), "{good}");
    }
    for bad in [
        "op: &str",
        "op: String",
        "op: &'static str, path: &Path",
        "op: impl Display",
        "detail: Option<&str>",
    ] {
        let source = format!("pub fn log_step({bad}) {body}");
        assert!(!log_uses(LOG_FILE, &source).is_empty(), "{bad}");
    }
}

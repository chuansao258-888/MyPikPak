use super::{
    impl_item_attrs, is_cfg_test, item_attrs, joined, macro_tokens_compact, support,
    trait_item_attrs,
};
use syn::{
    Attribute, Expr, Meta, Token,
    punctuated::Punctuated,
    visit::{self, Visit},
};

// Match the actual call sites too. Adding a second call inside an approved
// function must not inherit its exemption.
#[derive(Default)]
struct Calls(Vec<String>);
impl<'ast> Visit<'ast> for Calls {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        self.0.push(match call.func.as_ref() {
            Expr::Path(p) => joined(&p.path),
            _ => "indirect".into(),
        });
        visit::visit_expr_call(self, call);
    }
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.0.push(format!(
            "{}!({})",
            joined(&mac.path),
            macro_tokens_compact(mac)
        ));
    }
}

fn approved(path: &str, owner: &str, name: &str, attr: &Attribute, body: &syn::Block) -> bool {
    let (reason, expected): (&str, &[&str]) = match (path, owner, name) {
        ("crates/core/src/shared/tasks.rs", "", "spawn_blocking") => {
            ("BE-R4 entry point", &["tokio::task::spawn_blocking"])
        }
        (
            "crates/core/src/shared/retry.rs" | "crates/provider-pikpak/src/transport/sleeper.rs",
            "Sleeper for TokioSleeper",
            "sleep",
        ) => (
            "BE-R2 entry point",
            &["Box::pin", "tokio::time::sleep", "Duration::from_millis"],
        ),
        ("crates/core/src/shared/retry.rs", "", "sleep_ms") => (
            "BE-R2 entry point",
            &["tokio::time::sleep", "Duration::from_millis"],
        ),
        ("crates/core/src/shared/retry.rs", "", "sleep_for") => {
            ("BE-R2 entry point", &["tokio::time::sleep"])
        }
        ("crates/core/src/shared/retry.rs", "", "sleep_blocking") => {
            ("BE-R2 entry point", &["std::thread::sleep"])
        }
        ("crates/core/src/shared/retry.rs", "", "pump_for") => (
            "BE-R2 entry point",
            &[
                "crate::shared::clock::monotonic_now",
                "crate::shared::clock::monotonic_now",
                "pump",
                "std::thread::park_timeout",
            ],
        ),
        ("crates/core/src/shared/clock.rs", "", "monotonic_now") => {
            ("BE-R7 entry point", &["tokio::time::Instant::now"])
        }
        ("crates/desktop/src/platform/clock.rs", "", "now_utc")
        | ("crates/provider-pikpak/src/platform/clock.rs", "", "now") => {
            ("BE-R7 entry point", &["SystemTime::now"])
        }
        (
            "crates/desktop/src/platform/clock.rs" | "crates/provider-pikpak/src/platform/clock.rs",
            "",
            "monotonic_now",
        ) => ("BE-R7 entry point", &["std::time::Instant::now"]),
        ("crates/storage-sqlite/src/store/mod.rs", "", "monotonic_now") => {
            ("BE-R7 entry point", &["Instant::now"])
        }
        ("crates/desktop/src/platform/clock.rs", "Clock for MonotonicClock", "unix_ms")
        | ("crates/storage-sqlite/src/store/mod.rs", "", "now_ms") => {
            ("BE-R7 entry point", &["std::time::SystemTime::now"])
        }
        ("crates/desktop/src/platform/clock.rs", "", "local_calendar_date_now") => (
            "BE-R7 entry point",
            &[
                "GetLocalTime",
                "CalendarDate::new",
                "i32::from",
                "std::time::SystemTime::now",
                "CalendarDate::from_local_unix_seconds",
            ],
        ),
        ("crates/provider-pikpak/src/transport/planes/client.rs", "", "client_from_policy") => (
            "BE-R9 entry point",
            &[
                "mypikpak_domain::apply_client_policy!(tuning::apply(reqwest::Client::builder()),policy)",
                "proxied",
            ],
        ),
        ("crates/desktop/src/platform/engine_process/spawn.rs", "", "engine_command") => {
            ("SAI entry point", &["std::process::Command::new"])
        }
        ("crates/desktop/src/wiring/mod.rs", "", "tauri_context") => (
            "third-party tauri::generate_context! expansion logs its panic; BE-R4 desktop assembly entry",
            &["tauri::generate_context!()"],
        ),
        _ => return false,
    };
    let lint = if name == "tauri_context" {
        "clippy::disallowed_macros"
    } else {
        "clippy::disallowed_methods"
    };
    let Ok(args) = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated) else {
        return false;
    };
    let mut calls = Calls::default();
    calls.visit_block(body);
    attr.path().is_ident("allow")
        && args.len() == 2
        && joined(args[0].path()) == lint
        && matches!(&args[1], Meta::NameValue(n) if n.path.is_ident("reason") && matches!(&n.value, Expr::Lit(l) if matches!(&l.lit,syn::Lit::Str(s) if s.value()==reason)))
        && calls.0 == expected
}

fn restricted(attr: &Attribute) -> Option<String> {
    let list = attr.meta.require_list().ok()?;
    let conditional = attr.path().is_ident("cfg_attr");
    if !conditional && !attr.path().is_ident("allow") && !attr.path().is_ident("expect") {
        return None;
    }
    if conditional
        && let Ok(args) = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        && args.first().and_then(support::production_cfg) == Some(false)
    {
        return None;
    }
    let compact: String = list.tokens.to_string().split_whitespace().collect();
    if conditional && !(compact.contains("allow(") || compact.contains("expect(")) {
        return None;
    }
    // `warnings` and the clippy groups that hold the disallowed_* lints switch them
    // off without naming them.
    [
        "clippy::disallowed_",
        "clippy::all",
        "clippy::style",
        "warnings",
    ]
    .into_iter()
    .find_map(|lint| {
        let rest = compact.get(compact.find(lint)? + lint.len()..)?;
        let name = rest
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .next();
        Some(format!("{lint}{}", name.unwrap_or_default()))
    })
}

struct Guard<'a> {
    path: &'a str,
    source: &'a str,
    owner: String,
    depth: usize,
    permitted: Option<*const Attribute>,
    violations: Vec<String>,
}

impl Guard<'_> {
    fn register(&mut self, attrs: &[Attribute], name: &syn::Ident, body: &syn::Block) {
        self.permitted = attrs
            .iter()
            .find(|a| approved(self.path, &self.owner, &name.to_string(), a, body))
            .map(std::ptr::from_ref);
    }
}
impl<'ast> Visit<'ast> for Guard<'_> {
    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        if let Some(lint) = restricted(attr)
            && self.permitted != Some(std::ptr::from_ref(attr))
        {
            let line = self
                .source
                .lines()
                .position(|text| text.contains(lint.as_str()))
                .map_or(1, |n| n + 1);
            self.violations.push(format!(
                "{}:{line}: {lint} requires an exact BE entry point, reason and call site",
                self.path
            ));
        }
    }
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if item_attrs(item).iter().any(is_cfg_test) {
            return;
        }
        if self.depth == 0
            && let syn::Item::Fn(f) = item
        {
            self.register(&f.attrs, &f.sig.ident, &f.block);
        }
        if self.depth == 0
            && let syn::Item::Impl(i) = item
            && let Some((None, p, _)) = &i.trait_
            && let syn::Type::Path(t) = i.self_ty.as_ref()
        {
            self.owner = format!("{} for {}", joined(p), joined(&t.path));
        }
        self.depth += 1;
        visit::visit_item(self, item);
        self.depth -= 1;
        self.permitted = None;
        if self.depth == 0 {
            self.owner.clear();
        }
    }
    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        if impl_item_attrs(item).iter().any(is_cfg_test) {
            return;
        }
        if self.depth == 1
            && !self.owner.is_empty()
            && let syn::ImplItem::Fn(f) = item
        {
            self.register(&f.attrs, &f.sig.ident, &f.block);
        }
        visit::visit_impl_item(self, item);
        self.permitted = None;
    }
    fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
        if !trait_item_attrs(item).iter().any(is_cfg_test) {
            visit::visit_trait_item(self, item);
        }
    }
}

pub(super) fn clippy_allow_violations(path: &str, source: &str) -> Vec<String> {
    let ast = syn::parse_file(source).unwrap();
    let mut guard = Guard {
        path,
        source,
        owner: String::new(),
        depth: 0,
        permitted: None,
        violations: vec![],
    };
    guard.visit_file(&ast);
    guard.violations
}

#[test]
fn approval_is_scoped_to_exact_item_lint_reason_and_calls() {
    let path = "crates/core/src/shared/tasks.rs";
    let valid = r#"#[allow(clippy::disallowed_methods, reason = "BE-R4 entry point")] fn spawn_blocking(){tokio::task::spawn_blocking(f)}"#;
    assert!(clippy_allow_violations(path, valid).is_empty());
    for invalid in [
        valid.replace("fn spawn_blocking", "fn unrelated"),
        valid.replace("BE-R4", "BE-R7"),
        valid.replace("disallowed_methods", "disallowed_macros"),
        valid.replace("allow(", "expect("),
        valid.replace("{tokio", "{tokio::spawn(g);tokio"),
        valid
            .replace("#[allow(", "#[cfg_attr(windows,allow(")
            .replace(")]", "))]"),
        format!("mod nested {{ {valid} }}"),
        "#[allow(warnings)] fn spawn_blocking(){tokio::task::spawn(f)}".into(),
        "#![allow(clippy::all)] fn spawn_blocking(){}".into(),
        "#[expect(clippy::style, reason = \"tidy\")] fn spawn_blocking(){}".into(),
    ] {
        assert!(
            !clippy_allow_violations(path, &invalid).is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn sai_programs_are_started_by_one_function() {
    let path = "crates/desktop/src/platform/engine_process/spawn.rs";
    let valid = r#"#[allow(clippy::disallowed_methods, reason = "SAI entry point")] fn engine_command(program:&Path)->Command{std::process::Command::new(program)}"#;
    assert!(clippy_allow_violations(path, valid).is_empty());
    for (path, source) in [
        (
            "crates/desktop/src/platform/subtitle_ai/whisper.rs",
            valid.to_owned(),
        ),
        (path, valid.replace("engine_command", "other_command")),
        (
            path,
            valid.replace("{std", "{tokio::process::Command::new(program);std"),
        ),
    ] {
        assert_eq!(
            clippy_allow_violations(path, &source).len(),
            1,
            "{path}: {source}"
        );
    }
}

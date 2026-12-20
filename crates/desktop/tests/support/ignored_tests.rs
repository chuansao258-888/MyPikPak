//! An ignored test never runs by accident, so it must say who runs it:
//! `perf: ` (the Performance workflow, with an asserted `budget()`), `tool: `
//! (an explicit write) or `manual: ` (needs something a runner does not have).

use super::{macro_tokens_compact, root, support};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};
use syn::visit::{self, Visit};

const WORKFLOW: &str = ".github/workflows/perf.yml";

#[derive(Default)]
struct Function {
    /// `Some(reason)` when ignored; an ignore without a readable reason is `Some("")`.
    ignored: Option<String>,
    calls: BTreeSet<String>,
}

#[derive(Default)]
struct Functions {
    all: BTreeMap<String, Function>,
    current: Vec<String>,
}

fn ignore_reason(attrs: &[syn::Attribute]) -> Option<String> {
    attrs.iter().find_map(|attr| {
        if attr.path().is_ident("cfg_attr") {
            let tokens = attr.meta.require_list().ok()?.tokens.to_string();
            return tokens
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(|word| word == "ignore")
                .then(String::new);
        }
        if !attr.path().is_ident("ignore") {
            return None;
        }
        if let syn::Meta::NameValue(pair) = &attr.meta
            && let syn::Expr::Lit(value) = &pair.value
            && let syn::Lit::Str(text) = &value.lit
        {
            return Some(text.value());
        }
        Some(String::new())
    })
}

impl Functions {
    fn called(&mut self, name: String) {
        if let Some(function) = self.current.last().and_then(|f| self.all.get_mut(f)) {
            function.calls.insert(name);
        }
    }
}

impl<'ast> Visit<'ast> for Functions {
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        let name = item.sig.ident.to_string();
        let function = self.all.entry(name.clone()).or_default();
        function.ignored = ignore_reason(&item.attrs).or(function.ignored.take());
        self.current.push(name);
        visit::visit_item_fn(self, item);
        self.current.pop();
    }
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path) = call.func.as_ref()
            && let Some(segment) = path.path.segments.last()
        {
            self.called(segment.ident.to_string());
        }
        visit::visit_expr_call(self, call);
    }
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        // Macro bodies are tokens: take every `name(`.
        let text = macro_tokens_compact(mac);
        for (end, _) in text.match_indices('(') {
            let name: String = text[..end]
                .chars()
                .rev()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                self.called(name.chars().rev().collect());
            }
        }
    }
}

impl Functions {
    fn reaches_budget(&self, start: &str) -> bool {
        let (mut seen, mut queue) = (BTreeSet::new(), vec![start.to_owned()]);
        while let Some(name) = queue.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Some(function) = self.all.get(&name) {
                if function.calls.contains("budget") {
                    return true;
                }
                queue.extend(function.calls.iter().cloned());
            }
        }
        false
    }
}

/// Does one `cargo test` line of the workflow run this ignored test?
fn lane_runs(line: &str, path: &str, name: &str) -> bool {
    let Some((_, command)) = line.split_once("cargo test --release ") else {
        return false;
    };
    let (cargo, harness) = command.split_once(" -- ").unwrap_or((command, ""));
    let cargo: Vec<_> = cargo.split_whitespace().collect();
    let value = |flag: &str| {
        let at = cargo.iter().position(|arg| *arg == flag)?;
        cargo.get(at + 1).copied()
    };
    let parts: Vec<_> = path.split('/').collect();
    let (Some(package), Some(kind)) = (parts.get(1), parts.get(2)) else {
        return false;
    };
    let target = match (*kind, value("--test")) {
        ("src", None) => true,
        ("tests", Some(target)) => parts
            .get(3)
            .is_some_and(|root| root.trim_end_matches(".rs") == target),
        ("tests", None) => !cargo.contains(&"--lib"),
        _ => false,
    };
    let filters: Vec<_> = harness
        .split_whitespace()
        .filter(|arg| !arg.starts_with("--"))
        .collect();
    cargo.contains(&"-p")
        && value("-p") == Some(format!("mypikpak-{package}").as_str())
        && target
        && harness.split_whitespace().any(|arg| arg == "--ignored")
        && (filters.is_empty() || filters.iter().any(|filter| name.contains(filter)))
}

fn ignored_test_errors(files: &[(String, String)], workflow: &str) -> Vec<String> {
    let mut errors = Vec::new();
    for (path, source) in files {
        if !source.contains("ignore") {
            continue;
        }
        let mut functions = Functions::default();
        functions.visit_file(&syn::parse_file(source).unwrap_or_else(|e| panic!("{path}: {e}")));
        for (name, function) in &functions.all {
            let Some(reason) = &function.ignored else {
                continue;
            };
            let on_lane = workflow.lines().any(|line| lane_runs(line, path, name));
            let kind = reason
                .split_once(": ")
                .filter(|(_, why)| !why.trim().is_empty())
                .map(|(kind, _)| kind);
            match kind {
                Some("perf") => {
                    if !functions.reaches_budget(name) {
                        errors.push(format!("{path}: {name} never asserts a budget()"));
                    }
                    if !on_lane {
                        errors.push(format!("{path}: {name} is not run by {WORKFLOW}"));
                    }
                }
                Some("tool" | "manual") => {
                    if on_lane {
                        errors.push(format!("{path}: {WORKFLOW} must not run {name}"));
                    }
                }
                _ => errors.push(format!(
                    "{path}: {name} needs #[ignore = \"perf: ...\" | \"tool: ...\" | \"manual: ...\"]"
                )),
            }
        }
    }
    errors
}

#[test]
fn every_ignored_test_says_who_runs_it() {
    let workspace = root();
    let mut files = Vec::new();
    for dir in ["crates", "tools/api-probe"] {
        for file in support::rust_files(&workspace.join(dir)) {
            files.push((
                support::relative(&file, &workspace),
                fs::read_to_string(&file).unwrap(),
            ));
        }
    }
    let workflow = fs::read_to_string(workspace.join(WORKFLOW)).unwrap();
    let errors = ignored_test_errors(&files, &workflow);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn seeded_unowned_unasserted_and_unscheduled_ignored_tests_fail() {
    let workflow = "run: cargo test --release -p mypikpak-foo --test big -- --ignored\n\
                    run: cargo test --release -p mypikpak-bar --lib -- --ignored only_this";
    let check = |path: &str, source: &str| {
        ignored_test_errors(&[(path.to_owned(), source.to_owned())], workflow)
    };
    let asserted = r#"
        #[test] #[ignore = "perf: 1M rows"] fn slow() { measure(); }
        fn measure() { assert!(took <= budget(limit)); }
    "#;
    assert!(check("crates/foo/tests/big.rs", asserted).is_empty());
    // A submodule of the target still belongs to it.
    assert!(check("crates/foo/tests/big/part.rs", asserted).is_empty());
    for (path, source, expected) in [
        ("crates/foo/tests/other.rs", asserted, "not run by"),
        ("crates/bar/src/lib.rs", asserted, "not run by"),
        (
            "crates/foo/tests/big.rs",
            r#"#[test] #[ignore = "perf: 1M rows"] fn slow() { println!("{}", took()); }"#,
            "never asserts",
        ),
        (
            "crates/foo/tests/big.rs",
            "#[test] #[ignore] fn a() {}",
            "needs #[ignore",
        ),
        (
            "crates/foo/tests/big.rs",
            r#"#[test] #[ignore = "flaky"] fn a() {}"#,
            "needs #[ignore",
        ),
        (
            "crates/foo/tests/big.rs",
            "#[test] #[cfg_attr(windows, ignore)] fn a() {}",
            "needs #[ignore",
        ),
        (
            "crates/foo/tests/big.rs",
            r#"#[test] #[ignore = "tool: rewrites a file"] fn a() {}"#,
            "must not run",
        ),
    ] {
        let errors = check(path, source);
        assert!(
            errors.iter().any(|error| error.contains(expected)),
            "{source}: {errors:?}"
        );
    }
    assert!(
        check(
            "crates/bar/src/lib.rs",
            r#"#[test] #[ignore = "manual: needs a device"] fn a() {}"#
        )
        .is_empty()
    );
}

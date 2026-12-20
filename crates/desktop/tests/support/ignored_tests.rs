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
    /// One reason per ignored definition of this name; unreadable reasons are "".
    ignored: Vec<String>,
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
        function.ignored.extend(ignore_reason(&item.attrs));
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

/// How often tools/ci/perf-lane.mjs finds this test: a plain `#[ignore = "perf: .."]`
/// on its own line, then only whole-line attributes, then the function. Any other
/// spelling would be accepted here and never run there.
fn lane_listings(source: &str, name: &str, reason: &str) -> usize {
    let lines: Vec<_> = source.lines().map(str::trim).collect();
    let attribute = format!("#[ignore = \"{reason}\"]");
    let declares = |line: &str| {
        line.split_once("fn ").is_some_and(|(before, rest)| {
            matches!(before.trim(), "" | "async" | "pub" | "pub async")
                && rest
                    .strip_prefix(name)
                    .is_some_and(|tail| tail.starts_with(['(', '<']))
        })
    };
    let whole_attribute =
        |line: &str| line.starts_with("#[") && line.find(']') == Some(line.len() - 1);
    (0..lines.len())
        .filter(|&at| {
            lines[at] == attribute
                && !reason.contains(['"', '\\'])
                && lines[at + 1..]
                    .iter()
                    .find(|line| !whole_attribute(line))
                    .is_some_and(|line| declares(line))
        })
        .count()
}

/// The workflow must reach the runner, which takes its list from the sources and
/// fails when a budget did not run.
fn lane_is_wired(workflow: &str) -> bool {
    let lines: Vec<_> = workflow.lines().map(str::trim).collect();
    lines.contains(&"run: node tools/ci/perf-lane.mjs")
        && lines.contains(&"schedule:")
        && !lines
            .iter()
            .any(|line| line.starts_with("if:") || line.starts_with("continue-on-error"))
}

fn ignored_test_errors(files: &[(String, String)]) -> Vec<String> {
    let mut errors = Vec::new();
    for (path, source) in files {
        if !source.contains("ignore") {
            continue;
        }
        let mut functions = Functions::default();
        functions.visit_file(&syn::parse_file(source).unwrap_or_else(|e| panic!("{path}: {e}")));
        for (name, function) in &functions.all {
            for reason in &function.ignored {
                let kind = reason
                    .split_once(": ")
                    .filter(|(_, why)| !why.trim().is_empty())
                    .map(|(kind, _)| kind);
                let same = function.ignored.iter().filter(|r| *r == reason).count();
                match kind {
                    Some("perf") if !functions.reaches_budget(name) => {
                        errors.push(format!("{path}: {name} never asserts a budget()"));
                    }
                    Some("perf") if lane_listings(source, name, reason) != same => {
                        errors.push(format!(
                            "{path}: {name}: put a plain #[ignore = \"perf: ...\"] on its own line above the fn, or tools/ci/perf-lane.mjs never runs it"
                        ));
                    }
                    Some("perf" | "tool" | "manual") => {}
                    _ => errors.push(format!(
                        "{path}: {name} needs #[ignore = \"perf: ...\" | \"tool: ...\" | \"manual: ...\"]"
                    )),
                }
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
    let errors = ignored_test_errors(&files);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    assert!(
        lane_is_wired(&workflow),
        "{WORKFLOW} must run the perf lane"
    );
}

#[test]
fn seeded_unowned_and_unasserted_ignored_tests_fail() {
    let check = |source: &str| {
        // Spelled out, these fixtures would look like real budgets to the runner.
        let source = source.replace("@PERF", "#[ignore = \"perf: 1M rows\"]");
        ignored_test_errors(&[("crates/foo/tests/big.rs".to_owned(), source)])
    };
    for source in [
        r#"#[test]
           @PERF
           fn slow() { measure(); }
           fn measure() { assert!(took <= budget(limit)); }"#,
        r#"#[ignore = "perf: 1M rows"]
           #[tokio::test]
           async fn slow() { assert!(took <= budget(limit)); }"#,
        r#"#[test] #[ignore = "manual: needs a device"] fn a() {}"#,
        r#"#[test] #[ignore = "tool: rewrites a file"] fn a() {}"#,
        "#[test] fn a() {}",
    ] {
        assert!(check(source).is_empty(), "{source}: {:?}", check(source));
    }
    for (source, expected) in [
        (
            r#"#[test] #[ignore = "perf: 1M rows"] fn slow() { println!("{}", took()); }"#,
            "never asserts",
        ),
        // Spellings the runner does not list.
        (
            r##"#[test]
               #[ignore = r#"perf: 1M rows"#]
               fn slow() { budget(limit); }"##,
            "never runs it",
        ),
        (
            r#"#[test] #[ignore = "perf: 1M rows"] fn slow() { budget(limit); }"#,
            "never runs it",
        ),
        (
            r#"#[test]
               @PERF
               // why
               fn slow() { budget(limit); }"#,
            "never runs it",
        ),
        (
            r#"mod a { #[test] #[ignore = "perf: 1M rows"] fn slow() { budget(limit); } }
               mod b {
               #[test]
               @PERF
               fn slow() { budget(limit); } }"#,
            "never runs it",
        ),
        ("#[test] #[ignore] fn a() {}", "needs #[ignore"),
        (r#"#[test] #[ignore = "flaky"] fn a() {}"#, "needs #[ignore"),
        (
            r#"#[test] #[ignore = "perf: "] fn a() {}"#,
            "needs #[ignore",
        ),
        (
            "#[test] #[cfg_attr(windows, ignore)] fn a() {}",
            "needs #[ignore",
        ),
    ] {
        let errors = check(source);
        assert!(
            errors.iter().any(|error| error.contains(expected)),
            "{source}: {errors:?}"
        );
    }
    let wired = "  schedule:\n        run: node tools/ci/perf-lane.mjs\n";
    assert!(lane_is_wired(wired));
    for broken in [
        wired.replace("run: node", "# run: node"),
        wired.replace("schedule:", "push:"),
        format!("{wired}        continue-on-error: true\n"),
        format!("{wired}        if: false\n"),
    ] {
        assert!(!lane_is_wired(&broken), "{broken}");
    }
}

#[test]
fn budget_reach_follows_calls_and_exact_names() {
    let errors = |body: &str| {
        let source =
            format!("#[test]\n#[ignore = \"perf: rows\"]\nfn slow() {{ first(); }}\n{body}");
        ignored_test_errors(&[("crates/foo/tests/big.rs".to_owned(), source)])
    };
    // Two hops, and a plain call instead of an assert! body.
    assert!(errors("fn first() { second(); } fn second() { let limit = budget(d); }").is_empty());
    // A call cycle without a budget ends, and is reported.
    assert_eq!(
        errors("fn first() { second(); } fn second() { first(); }").len(),
        1
    );
    // `over_budget(` is another function.
    assert_eq!(
        errors("fn first() { assert!(!over_budget(took)); }").len(),
        1
    );
    // A budget in an unrelated function does not count.
    assert_eq!(errors("fn first() {} fn other() { budget(d); }").len(), 1);
    // Ignored tests inside modules are seen.
    assert_eq!(
        ignored_test_errors(&[(
            "crates/foo/src/lib.rs".to_owned(),
            "mod tests { mod deep { #[test] #[ignore] fn a() {} } }".to_owned(),
        )])
        .len(),
        1
    );
}

use super::{CRATES, attr_is_command, is_cfg_test, item_attrs, root, sources, support};
use std::{collections::BTreeSet, path::Path, process::Command};
use syn::visit::{self, Visit};

#[test]
fn backend_registry_matches_cargo_workspace() {
    let output = Command::new(env!("CARGO"))
        .current_dir(root())
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
            "--locked",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "cargo metadata: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let meta: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let workspace = Path::new(meta["workspace_root"].as_str().unwrap());
    let members: BTreeSet<_> = meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pkg| {
            let dir = Path::new(pkg["manifest_path"].as_str().unwrap())
                .parent()
                .unwrap();
            support::relative(dir, workspace)
        })
        .collect();
    let mut expected: BTreeSet<_> = CRATES.iter().map(|name| format!("crates/{name}")).collect();
    expected.insert("tools/api-probe".into());
    assert_eq!(
        members, expected,
        "register each new production crate with backend_foundation"
    );
}

#[derive(Default)]
struct Commands(Vec<String>);
impl<'ast> Visit<'ast> for Commands {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if item_attrs(item).iter().any(is_cfg_test) {
            return;
        }
        if let syn::Item::Fn(f) = item
            && attr_is_command(&f.attrs)
        {
            self.0.push(f.sig.ident.to_string());
        }
        visit::visit_item(self, item);
    }
    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        if !f.attrs.iter().any(is_cfg_test) && attr_is_command(&f.attrs) {
            self.0.push(f.sig.ident.to_string());
        }
        visit::visit_impl_item_fn(self, f);
    }
}

/// What would compile into a crate, or become a command, without these scans seeing it.
struct Hidden<'a> {
    path: &'a str,
    found: Vec<String>,
}
impl<'ast> Visit<'ast> for Hidden<'_> {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if !item_attrs(item).iter().any(is_cfg_test) {
            visit::visit_item(self, item);
        }
    }
    fn visit_use_rename(&mut self, rename: &'ast syn::UseRename) {
        if rename.ident == "command" && rename.rename != "command" {
            self.found
                .push(format!("`command` imported as `{}`", rename.rename));
        }
    }
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        for attr in &module.attrs {
            let target = match &attr.meta {
                syn::Meta::NameValue(pair) if pair.path.is_ident("path") => &pair.value,
                _ => continue,
            };
            let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(target),
                ..
            }) = target
            else {
                continue;
            };
            let mut depth: Vec<_> = self.path.split('/').collect();
            depth.pop();
            for part in target.value().split(['/', '\\']) {
                match part {
                    "." => {}
                    ".." => {
                        depth.pop();
                    }
                    _ => depth.push("child"),
                }
            }
            // crates/<name>/src/<file>
            if depth.len() < 4 || depth.get(2) != Some(&"src") {
                self.found
                    .push(format!("#[path] module outside src: {}", target.value()));
            }
        }
        visit::visit_item_mod(self, module);
    }
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if mac.path.is_ident("include") {
            self.found.push(format!("include!({})", mac.tokens));
        }
    }
}

fn hidden_production_code(path: &str, source: &str) -> Vec<String> {
    let mut hidden = Hidden {
        path,
        found: Vec::new(),
    };
    if let Some(ast) = super::parse_non_test(path, source) {
        hidden.visit_file(&ast);
    }
    hidden.found
}

#[test]
fn no_production_code_hides_from_the_source_scan() {
    for (path, source) in sources() {
        let hidden = hidden_production_code(path, source);
        assert!(hidden.is_empty(), "{path}: {hidden:?}");
    }
    let check = |source| hidden_production_code("crates/desktop/src/wiring/mod.rs", source);
    for source in [
        "use tauri::command as handler;",
        "#[path = \"../../aux/leak.rs\"] mod leak;",
        "mod inner { include!(\"leak.rs\"); }",
    ] {
        assert_eq!(check(source).len(), 1, "{source}");
    }
    for source in [
        "use tauri::command;",
        "#[path = \"../state_impl.rs\"] mod state;",
        "#[cfg(test)] #[path = \"../../tests/budget.rs\"] mod budget;",
    ] {
        assert!(check(source).is_empty(), "{source}: {:?}", check(source));
    }
}

fn outside_commands(path: &str, source: &str) -> Vec<String> {
    if path.starts_with("crates/desktop/src/commands/") || !source.contains("command") {
        return vec![];
    }
    let mut commands = Commands::default();
    if let Some(ast) = super::parse_non_test(path, source) {
        commands.visit_file(&ast);
    }
    commands.0
}

#[test]
fn tauri_command_shell_scans_every_production_module() {
    for (path, source) in sources() {
        let commands = outside_commands(path, source);
        assert!(
            commands.is_empty(),
            "BE-R3 move {commands:?} in {path} to desktop/src/commands for IPC checks"
        );
    }
}

#[test]
fn mixed_cfg_and_misleading_filenames_cannot_hide_commands() {
    let mut files=vec![
        ("src/lib.rs".into(),r#"#[cfg(test)] mod tests; #[cfg(any(test,feature="test-support"))] mod feature_tests;"#.into()),
        ("src/tests.rs".into(),String::new()),
        ("src/feature_tests.rs".into(),String::new()),
        ("src/orphan_tests.rs".into(),String::new()),
    ];
    support::exclude_test_modules(&mut files);
    assert_eq!(
        files
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["src/lib.rs", "src/feature_tests.rs", "src/orphan_tests.rs"]
    );
    let fixture = r#"
        #[cfg(all(test,windows))] #[tauri::command] fn only_test(){}
        #[cfg(not(not(test)))] #[tauri::command] fn double_negative(){}
        #[cfg(not(test))] #[tauri::command] fn release(){}
        #[cfg(any(test,feature="test-support"))] mod mixed { #[command] fn visible(){} }
        #[cfg(feature="latest")] #[tauri::command] fn latest(){}
        #[cfg_attr(not(test), tauri::command)] fn conditional(){}
        #[cfg_attr(test, tauri::command)] fn conditional_test(){}
        impl Api { #[tauri::command] fn method(){} }
    "#;
    assert_eq!(
        outside_commands("crates/desktop/src/new_tests.rs", fixture),
        ["release", "visible", "latest", "conditional", "method"]
    );
    assert!(outside_commands("crates/desktop/src/commands/new.rs", fixture).is_empty());
}

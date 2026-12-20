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
    "#;
    assert_eq!(
        outside_commands("crates/desktop/src/new_tests.rs", fixture),
        ["release", "visible", "latest"]
    );
    assert!(outside_commands("crates/desktop/src/commands/new.rs", fixture).is_empty());
}

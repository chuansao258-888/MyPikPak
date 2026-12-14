//! ACL-1 (BRW-B12 gap, ruling 2026-12-10): a command exported to the UI but
//! missing from the `build.rs` manifest or every capability is rejected with
//! `permission_denied` in every real build, invisible to mock-IPC e2e.
//! This guard fails listing each missing command so the three silent
//! rejections (`drive_subscribe_changes`, `drive_force_sync`,
//! `play_history_snapshot`) can never regress.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

fn exported_commands(export_rs: &str) -> BTreeSet<String> {
    export_rs
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("crate::commands::")?;
            let rest = rest.split("::<tauri::Wry>").next()?;
            let command = rest.rsplit("::").next()?;
            (!command.is_empty() && command.chars().all(|c| c.is_lowercase() || c == '_'))
                .then(|| command.to_owned())
        })
        .collect()
}

fn manifest_commands(build_rs: &str) -> BTreeSet<String> {
    build_rs
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            let rest = trimmed.strip_prefix('"')?;
            let command = rest
                .strip_suffix(',')?
                .strip_suffix('"')
                .or(rest.strip_suffix('"'))?;
            (!command.is_empty()
                && command
                    .chars()
                    .all(|c| c.is_lowercase() || c == '_' || c == '-'))
            .then(|| command.to_owned())
        })
        .collect()
}

fn capability_permissions(manifest_dir: &Path) -> BTreeSet<String> {
    let mut permissions = BTreeSet::new();
    for name in ["workspace", "viewer", "login", "clip-popup"] {
        let path = manifest_dir
            .join("capabilities")
            .join(format!("{name}.json"));
        let raw = fs::read_to_string(&path).expect("capability file readable");
        let value: serde_json::Value = serde_json::from_str(&raw).expect("capability JSON valid");
        for permission in value["permissions"].as_array().unwrap_or(&Vec::new()) {
            if let Some(text) = permission.as_str()
                && let Some(allow) = text.rsplit("allow-").next()
                && !allow.is_empty()
                && allow != text
            {
                permissions.insert(allow.replace('-', "_"));
            }
        }
    }
    permissions
}

#[test]
fn acl1_every_exported_command_is_in_manifest_and_a_capability() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let exported = exported_commands(
        &fs::read_to_string(manifest_dir.join("src/ipc/export.rs"))
            .expect("ipc/export.rs readable"),
    );
    assert!(
        exported.len() >= 100,
        "export.rs parse found only {} commands; the extraction is broken",
        exported.len()
    );
    let manifest = manifest_commands(
        &fs::read_to_string(manifest_dir.join("build.rs")).expect("build.rs readable"),
    );
    let permissions = capability_permissions(manifest_dir);

    let missing_manifest: Vec<&String> =
        exported.iter().filter(|c| !manifest.contains(*c)).collect();
    let missing_capability: Vec<&String> = exported
        .iter()
        .filter(|c| !permissions.contains(*c))
        .collect();
    assert!(
        missing_manifest.is_empty() && missing_capability.is_empty(),
        "ACL-1: exported commands missing from build.rs AppManifest::commands: \
         {missing_manifest:?}; missing from every capability (allow-<kebab> permission): \
         {missing_capability:?}"
    );
}

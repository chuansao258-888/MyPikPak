use std::{fs, path::Path};

use mypikpak_desktop::wiring::production_state;
use mypikpak_domain::{
    drive::{DriveListQuery, FilterCategory, SortDirection, SortField},
    error::DomainError,
};
use mypikpak_provider_pikpak::ApiResponse;
use serde_json::json;

use crate::kit::{CATALOG, build_real_state, confirm_all_operations, confirm_operations, timed};

#[test]
fn production_setup_snapshot_is_unchanged() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let app = tauri::test::mock_app();
        let state =
            production_state("prod-snapshot-test".into(), dir.path(), app.handle(), None).unwrap();
        let snapshot = state.capability_snapshot();
        let expected_catalog: serde_json::Value = serde_json::from_str(CATALOG).unwrap();
        let expected_ids: Vec<_> = expected_catalog["operations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|op| op["operationId"].as_str().unwrap().to_owned())
            .collect();
        let actual_ids: Vec<_> = snapshot
            .operations
            .iter()
            .map(|op| op.operation_id.0.clone())
            .collect();
        assert_eq!(actual_ids, expected_ids);
        assert!(snapshot.operations.iter().all(|op| !op.enabled));
        assert!(matches!(
            timed(state.session.start_login()).await,
            Err(DomainError::UnsupportedCapability)
        ));
    });
}

#[test]
fn unimplemented_ports_stay_disabled() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let catalog = confirm_all_operations();
        let h = build_real_state(&catalog, false, vec![]);
        assert_eq!(
            h.state.require_capability("search.query"),
            Err(DomainError::UnsupportedCapability)
        );
        assert_eq!(
            h.state.require_capability("desktop.update.check"),
            Err(DomainError::UnsupportedCapability)
        );
        let snap = h.state.capability_snapshot();
        for op_id in ["search.query", "desktop.update.check"] {
            let entry = snap
                .operations
                .iter()
                .find(|op| op.operation_id.0 == op_id)
                .unwrap();
            assert!(!entry.enabled, "{op_id} must stay disabled");
        }
    });
}

#[test]
fn content_and_object_ports_are_not_called_by_api_reads() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let catalog = confirm_operations(&["auth.session.login", "drive.list.children"]);
        let h = build_real_state(
            &catalog,
            true,
            vec![Ok(ApiResponse {
                status: 200,
                body: json!({ "files": [], "next_page_token": "" }),
            })],
        );
        let sid = timed(h.state.session.restore_or_get_session())
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        let _ = timed(h.state.drive.list_directory(
            &sid,
            DriveListQuery {
                parent_id: None,
                sort_field: SortField::Name,
                sort_direction: SortDirection::Asc,
                folders_first: true,
                filter_category: FilterCategory::All,
                cursor: None,
            },
        ))
        .await
        .unwrap();
        assert_eq!(h.api.count(), 1);
        assert_eq!(h.content.count(), 0);
        assert_eq!(h.objects.count(), 0);
    });
}

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn assembly_has_no_runtime_switch() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files);

    let mut with_catalog_calls = 0usize;
    let mut prod_state_release_calls = 0usize;
    let mut prod_state_any_calls = 0usize;
    // Modules that only compile under #[cfg(test)] may hold fake port impls. The
    // declaration decides that, never the file name (G26-B2).
    let mut production: Vec<(String, String)> = files
        .iter()
        .map(|file| {
            (
                crate::support::relative(file, &src_dir),
                fs::read_to_string(file).unwrap(),
            )
        })
        .collect();
    crate::support::exclude_test_modules(&mut production);

    for file in &files {
        let rel = file
            .strip_prefix(&src_dir)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let src = fs::read_to_string(file).unwrap();

        if rel != "wiring/pikpak.rs" && rel != "wiring/mod.rs" {
            assert!(
                !src.contains("build_pikpak_state_with_catalog"),
                "{rel} must not reference build_pikpak_state_with_catalog"
            );
        } else if rel == "wiring/mod.rs" {
            assert!(
                !src.contains("build_pikpak_state_with_catalog("),
                "wiring/mod.rs must not call build_pikpak_state_with_catalog"
            );
        } else {
            with_catalog_calls += src.matches("build_pikpak_state_with_catalog(").count();
        }

        if rel == "wiring/setup.rs" {
            prod_state_release_calls += src
                .matches("production_state(instance, &data_dir, app.handle(), ports)")
                .count();
        }
        if rel != "wiring/setup.rs" && rel != "wiring/mod.rs" {
            assert!(
                !src.contains("production_state("),
                "{rel} must not call production_state"
            );
        } else if rel == "wiring/setup.rs" {
            prod_state_any_calls += src.matches("production_state(").count();
        }

        assert!(
            !src.contains("Some(PikPakPorts"),
            "{rel} must not construct Some(PikPakPorts"
        );
        if rel != "wiring/pikpak.rs" && rel != "wiring/pikpak_real.rs" && rel != "wiring/mod.rs" {
            assert!(
                !src.contains("PikPakPorts {"),
                "{rel} must not construct PikPakPorts literal"
            );
        }
        if production.iter().any(|(name, _)| *name == rel) {
            for trait_name in [
                "impl AuthRemote for",
                "impl ApiTransport for",
                "impl ContentTransport for",
                "impl ObjectStorage for",
            ] {
                assert!(
                    !src.contains(trait_name),
                    "{rel} must not contain `{trait_name}`"
                );
            }
        }
    }
    // 1 definition (`fn build_pikpak_state_with_catalog(`) + 1 call inside build_pikpak_state
    assert_eq!(with_catalog_calls, 2);
    // setup.rs: one production_state call (the release/not() dispatch). The
    // debug real-vs-fake choice lives in development.rs (build_pikpak_state),
    // so setup() stays a pure compile-time dispatch.
    assert_eq!(prod_state_any_calls, 1);
    assert_eq!(prod_state_release_calls, 1);

    let pikpak = fs::read_to_string(src_dir.join("wiring/pikpak.rs")).unwrap();
    let assembly = fs::read_to_string(src_dir.join("wiring/assembly/mod.rs")).unwrap();
    let setup = fs::read_to_string(src_dir.join("wiring/setup.rs")).unwrap();

    for (name, src) in [("pikpak.rs", &pikpak), ("assembly.rs", &assembly)] {
        assert!(
            !src.contains("env::var") && !src.contains("std::env"),
            "{name} must not read environment variables"
        );
        assert!(
            !src.contains("MYPIKPAK_"),
            "{name} must not have MYPIKPAK_ switches"
        );
    }
    // setup.rs may only read the four pre-existing path/data-dir env vars.
    let allowed_setup_envs = [
        "var_os(\"MYPIKPAK_FAKE_DATA_DIR\")",
        "var_os(\"APPDATA\")",
        "var_os(\"XDG_DATA_HOME\")",
        "var_os(\"HOME\")",
    ];
    let total_env_reads = setup.matches("env::var").count();
    let allowed_reads: usize = allowed_setup_envs
        .iter()
        .map(|pat| setup.matches(pat).count())
        .sum();
    assert_eq!(
        total_env_reads, allowed_reads,
        "setup.rs must not read any new environment variable"
    );
    // Only the trailing inline `#[cfg(test)] mod` is excluded; any other
    // cfg(test) position keeps the whole file in scope (fails safe).
    let setup_production = setup
        .find("#[cfg(test)]")
        .filter(|&at| {
            setup[at + "#[cfg(test)]".len()..]
                .trim_start()
                .starts_with("mod ")
        })
        .map_or(setup.as_str(), |at| &setup[..at]);
    assert!(
        !setup_production.contains("static ") && !pikpak.contains("static "),
        "PikPakPorts must not be stored in a global static"
    );
}

#[test]
fn ports_debug_has_no_secret() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let h = build_real_state(CATALOG, false, vec![]);
        let rendered = format!("{:?}", h.ports);
        assert!(!rendered.contains("SENTINEL"));
        assert!(rendered.contains("PikPakPorts"));
    });
}

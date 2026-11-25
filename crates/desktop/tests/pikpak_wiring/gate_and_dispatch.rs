use std::path::PathBuf;

use mypikpak_core::{
    cloud::{ArchiveListInput, CloudCreateInput, CloudCreateLine},
    transfers::Destination,
};
use mypikpak_domain::{
    cloud::CloudTaskKind,
    drive::{DriveListQuery, EntryId, FilterCategory, SortDirection, SortField},
    error::DomainError,
    share::ShareExpiration,
    transfers::{OperationId, PrivatePath},
};
use mypikpak_provider_pikpak::ApiResponse;
use serde_json::json;

use crate::kit::{
    CATALOG, build_real_state, confirm_all_operations, confirm_operations, nothing_confirmed, timed,
};

#[test]
fn real_adapters_with_the_current_catalog_enable_exactly_the_confirmed_wired_operations() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let h = build_real_state(CATALOG, false, vec![]);
        let snapshot = h.state.capability_snapshot();
        assert!(!snapshot.operations.is_empty());
        let enabled: Vec<_> = snapshot
            .operations
            .iter()
            .filter(|op| op.enabled)
            .map(|op| op.operation_id.0.as_str())
            .collect();
        // The enabled set is derived from the shipped catalog: every CONFIRMED
        // row whose adapter is wired in the real build. Flipping a new operation
        // to CONFIRMED (after live verification) needs no edit here.
        let catalog: serde_json::Value = serde_json::from_str(CATALOG).unwrap();
        let expected: Vec<String> = catalog["operations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|op| {
                (
                    op["operationId"].as_str().unwrap().to_owned(),
                    op["status"].as_str().unwrap() == "CONFIRMED",
                )
            })
            .filter(|(id, confirmed)| *confirmed && !UNWIRED_OPERATIONS.contains(&id.as_str()))
            .map(|(id, _)| id)
            .collect();
        assert_eq!(
            enabled, expected,
            "enabled set must equal CONFIRMED wired operations"
        );
    });
}

#[test]
fn disabled_commands_send_no_request() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        // 1. login (no operation confirmed)
        let unauthed = build_real_state(&nothing_confirmed(), false, vec![]);
        assert!(matches!(
            timed(unauthed.state.session.start_login()).await,
            Err(DomainError::UnsupportedCapability)
        ));
        assert_eq!(unauthed.auth.count(), 0);
        assert_eq!(unauthed.api.count(), 0);

        // Seed a committed session (only auth.session.login confirmed) so every
        // workspace command reaches its capability gate instead of failing on SessionChanged.
        let h = build_real_state(&confirm_operations(&["auth.session.login"]), true, vec![]);
        let sid = timed(h.state.session.restore_or_get_session())
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        // 2. drive list
        assert_eq!(
            timed(h.state.drive.list_directory(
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
            .await,
            Err(DomainError::UnsupportedCapability)
        );
        // 3. rename
        assert_eq!(
            timed(h.state.drive.rename_entry(
                &sid,
                "req-rename-1",
                EntryId("e-1".into()),
                "new-name".into(),
            ))
            .await,
            Err(DomainError::UnsupportedCapability)
        );
        // 4. trash remove
        assert_eq!(
            timed(
                h.state
                    .trash
                    .move_to_trash(&sid, "req-trash-1", vec![EntryId("e-1".into())])
            )
            .await,
            Err(DomainError::UnsupportedCapability)
        );
        // 5. share create
        assert_eq!(
            timed(h.state.share.create(
                &sid,
                "req-share-1",
                vec!["e-1".into()],
                ShareExpiration::Forever,
                false,
            ))
            .await,
            Err(DomainError::UnsupportedCapability)
        );
        // 6. download enqueue
        let dest = Destination {
            label: "Downloads".into(),
            path: PrivatePath(PathBuf::from("C:/Downloads").to_string_lossy().into_owned()),
            key: "c:\\downloads".into(),
        };
        assert!(matches!(
            timed(h.state.transfer.enqueue_download(
                &sid,
                "req-dl-1",
                vec![EntryId("e-1".into())],
                dest,
            ))
            .await,
            Err(DomainError::UnsupportedCapability)
        ));
        // 7. cloud create
        assert!(matches!(
            timed(h.state.cloud.create_tasks(
                &sid,
                CloudCreateInput {
                    request_id: "req-cloud-1".into(),
                    target_folder_id: None,
                    lines: vec![CloudCreateLine {
                        index: 0,
                        kind: CloudTaskKind::Magnet,
                        text: Some(
                            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into(),
                        ),
                        torrent_display_name: None,
                        operation_id: OperationId("op-cloud-1".into()),
                    }],
                },
            ))
            .await,
            Err(DomainError::UnsupportedCapability)
        ));
        // 8. archive list
        assert_eq!(
            timed(h.state.cloud.list_entries(
                &sid,
                ArchiveListInput {
                    archive_file_id: "e-arc-1".into(),
                    inner_path: String::new(),
                    cursor: None,
                    password: None,
                },
            ))
            .await,
            Err(DomainError::UnsupportedCapability)
        );
        // 9. account summary (degrades cleanly when disabled; sends 0 requests)
        let summary = timed(h.state.account.get_security_summary(&sid))
            .await
            .unwrap();
        assert!(!summary.summary_available);
        // 10. playback open
        assert_eq!(
            timed(
                h.state
                    .playback
                    .open(&sid, "viewer-1", EntryId("e-1".into()))
            )
            .await,
            Err(DomainError::UnsupportedCapability)
        );
        // 11. search (disabled capability + no remote, local index not built)
        assert_eq!(
            h.state.require_capability("search.query"),
            Err(DomainError::UnsupportedCapability)
        );
        let search_page = timed(h.state.search.query(&sid, "needle", None, None))
            .await
            .unwrap();
        assert!(search_page.hits.is_empty());
        assert_eq!(
            search_page.coverage,
            mypikpak_domain::search::SearchCoverage::NOT_BUILT
        );

        assert_eq!(h.api.count(), 0);
        assert_eq!(h.content.count(), 0);
        assert_eq!(h.objects.count(), 0);
    });
}

const UNWIRED_OPERATIONS: &[&str] = &[
    "search.query",
    "media.stream.refresh",
    "media.subtitle.fetch",
    "desktop.update.check",
];

#[test]
fn one_confirmed_operation_enables_only_itself() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let parsed: serde_json::Value = serde_json::from_str(CATALOG).unwrap();
        let all_ids: Vec<&str> = parsed["operations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|op| op["operationId"].as_str().unwrap())
            .collect();
        assert!(!all_ids.is_empty());
        for target in all_ids {
            let catalog = confirm_operations(&[target]);
            let h = build_real_state(&catalog, false, vec![]);
            let snapshot = h.state.capability_snapshot();
            let enabled: Vec<_> = snapshot
                .operations
                .iter()
                .filter(|op| op.enabled)
                .map(|op| op.operation_id.0.as_str())
                .collect();
            let expected = if UNWIRED_OPERATIONS.contains(&target) {
                vec![]
            } else {
                vec![target]
            };
            assert_eq!(enabled, expected, "for confirmed op {target}");
        }
    });
}

#[test]
fn confirmed_operation_reaches_the_injected_transport() {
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
        let page = timed(h.state.drive.list_directory(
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
        assert!(page.items.is_empty());
        assert_eq!(h.api.count(), 1);
        assert_eq!(h.api.recorded()[0].path, "/drive/v1/files");
    });
}

#[test]
fn login_stays_disabled_until_confirmed() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let disabled = build_real_state(&nothing_confirmed(), false, vec![]);
        assert!(matches!(
            timed(disabled.state.session.start_login()).await,
            Err(DomainError::UnsupportedCapability)
        ));
        assert_eq!(disabled.auth.count(), 0);

        let confirmed =
            build_real_state(&confirm_operations(&["auth.session.login"]), false, vec![]);
        let started = timed(confirmed.state.session.start_login()).await.unwrap();
        timed(confirmed.state.session.run_login(&started.attempt_id)).await;
        assert_eq!(confirmed.auth.count(), 1);
    });
}

#[test]
fn every_wired_operation_uses_one_adapter_kind() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        // Static check: assembly.rs must not hardcode AdapterKind::Fake or
        // AdapterKind::Real inside the wired-operation list.
        let assembly_src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wiring/assembly.rs"),
        )
        .unwrap();
        let start = assembly_src.find("let mut wired = Vec::new();").unwrap();
        let end = assembly_src
            .find("CapabilityService::new(catalog, &wired)")
            .unwrap();
        let wired_section = &assembly_src[start..end];
        assert!(
            !wired_section.contains("AdapterKind::Fake")
                && !wired_section.contains("AdapterKind::Real"),
            "wired list in assembly.rs must use `adapter_kind`, not a hardcoded AdapterKind"
        );

        // Under Real with nothing confirmed, no operation bypasses the gate.
        let unconfirmed = build_real_state(&nothing_confirmed(), false, vec![]);
        let unconfirmed_snap = unconfirmed.state.capability_snapshot();
        assert!(unconfirmed_snap.operations.iter().all(|op| !op.enabled));

        // Under Real with all operations CONFIRMED, every wired operation is enabled
        // and only unwired operations stay disabled.
        let all_confirmed = confirm_all_operations();
        let confirmed = build_real_state(&all_confirmed, false, vec![]);
        let snap = confirmed.state.capability_snapshot();
        let enabled: Vec<_> = snap
            .operations
            .iter()
            .filter(|op| op.enabled)
            .map(|op| op.operation_id.0.as_str())
            .collect();
        let expected_enabled: Vec<_> = snap
            .operations
            .iter()
            .map(|op| op.operation_id.0.as_str())
            .filter(|id| !UNWIRED_OPERATIONS.contains(id))
            .collect();
        assert_eq!(enabled, expected_enabled);
    });
}

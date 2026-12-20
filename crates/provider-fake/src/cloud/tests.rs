use mypikpak_core::cloud::ports::{
    ArchiveListRequest, ArchivePage, ArchiveRemote, CloudCreateRequest, CloudListRequest,
    CloudListScope, CloudPage, CloudTaskResult, ExtractRequest,
};
use mypikpak_domain::{
    cloud::{ArchiveExtractState, CloudTaskId, CloudTaskKind, CloudTaskState, SecretPassword},
    error::DomainError,
    transfers::OperationId,
};

use super::fixtures::{
    ARCHIVE_ENTRIES, ARCHIVE_PAGE_WIDTH, CLOUD_PAGE_WIDTH, CLOUD_TASKS, DISAPPEARING_TASK,
    FAKE_ARCHIVE_PASSWORD, archive_records, fixture_tasks,
};
use super::{ArchiveScenario, CloudScenario, FakeArchive, FakeCloud};

const ACCOUNT: &str = "synthetic-a";

fn create_request(
    operation: &str,
    kind: CloudTaskKind,
    text: Option<&str>,
    torrent: Option<&str>,
) -> CloudCreateRequest {
    CloudCreateRequest {
        operation: OperationId(operation.into()),
        kind,
        text: text.map(str::to_string),
        torrent_display: torrent.map(str::to_string),
        target_folder_id: None,
    }
}

fn list(api: &FakeCloud, scope: CloudListScope, cursor: Option<&str>) -> CloudPage {
    api.list(
        ACCOUNT,
        CloudListRequest {
            scope,
            cursor: cursor.map(str::to_string),
        },
    )
    .unwrap()
}

#[test]
fn scenario_names_round_trip_and_unknown_values_fall_back() {
    let cloud = [
        CloudScenario::Normal,
        CloudScenario::RejectLines,
        CloudScenario::CreateLostReceipt,
        CloudScenario::ReconcileConfirmed,
        CloudScenario::ReconcileUnknown,
        CloudScenario::ReconcileFailed,
        CloudScenario::ActiveDisappearsCompleted,
        CloudScenario::ActiveDisappearsUnknown,
        CloudScenario::ListDuplicateToken,
        CloudScenario::ListCircularToken,
        CloudScenario::RemoveRejected,
    ];
    for scenario in cloud {
        assert_eq!(CloudScenario::parse(scenario.name()), scenario);
    }
    assert_eq!(CloudScenario::parse("missing"), CloudScenario::Normal);
    let archive = [
        ArchiveScenario::ZipPlain,
        ArchiveScenario::ZipEncrypted,
        ArchiveScenario::WrongPassword,
        ArchiveScenario::TimeoutBeforeExtractId,
        ArchiveScenario::ExtractCompleted,
        ArchiveScenario::ExtractCorrupted,
        ArchiveScenario::UnsupportedFormat,
    ];
    for scenario in archive {
        assert_eq!(ArchiveScenario::parse(scenario.name()), scenario);
    }
    assert_eq!(ArchiveScenario::parse("missing"), ArchiveScenario::ZipPlain);
}

#[test]
fn scopes_and_cursors_are_deterministic_and_account_scoped() {
    let api = FakeCloud::default();
    let active = list(&api, CloudListScope::Active, None);
    assert_eq!(active.tasks.len(), 2);
    assert!(active.next_cursor.is_none());
    assert!(active.tasks.iter().all(|task| task.state.is_active()));
    let completed = list(&api, CloudListScope::Completed, None);
    assert_eq!(completed.tasks.len(), 2);
    assert_eq!(completed.tasks[0].task_id.0, "fixture-cloud-3");
    assert_eq!(
        completed.tasks[1].error_code.as_deref(),
        Some("cloud_source_invalid")
    );
    let first = list(&api, CloudListScope::All, None);
    assert_eq!(first.tasks.len(), CLOUD_PAGE_WIDTH);
    assert_eq!(first.next_cursor.as_deref(), Some("3"));
    let second = list(&api, CloudListScope::All, first.next_cursor.as_deref());
    assert_eq!(second.tasks.len(), 1);
    assert!(second.next_cursor.is_none());
    let other = api
        .list(
            "synthetic-b",
            CloudListRequest {
                scope: CloudListScope::Active,
                cursor: None,
            },
        )
        .unwrap();
    assert_eq!(other.tasks.len(), 1);
    assert_eq!(api.counters(), (0, 5, 0, 0, 0));
    assert_eq!(
        api.list_filters(),
        vec![
            Some("PHASE_TYPE_PENDING,PHASE_TYPE_RUNNING,PHASE_TYPE_ERROR".to_string()),
            Some("PHASE_TYPE_COMPLETE".to_string()),
            None,
            None,
            Some("PHASE_TYPE_PENDING,PHASE_TYPE_RUNNING,PHASE_TYPE_ERROR".to_string()),
        ]
    );
}

#[test]
fn created_tasks_replay_by_operation_and_lost_receipts_reconcile() {
    let api = FakeCloud::new(CloudScenario::CreateLostReceipt);
    let request = create_request("op-cloud-1", CloudTaskKind::Url, Some("https://a/b"), None);
    assert_eq!(
        api.create(request.clone()).err(),
        Some(DomainError::OutcomeUnknown)
    );
    assert_eq!(api.create(request).err(), Some(DomainError::OutcomeUnknown));
    assert_eq!(api.counters().0, 2);
    assert_eq!(list(&api, CloudListScope::Active, None).tasks.len(), 3);
    let result = api.result(&OperationId("op-cloud-1".into())).unwrap();
    match result {
        CloudTaskResult::Confirmed(receipt) => assert_eq!(receipt.task_id.0, "cloud-task-1"),
        other => panic!("unexpected reconcile result: {other:?}"),
    }
    api.remove("synthetic-a", &CloudTaskId("cloud-task-1".into()), false)
        .unwrap();
    assert_eq!(list(&api, CloudListScope::Active, None).tasks.len(), 2);
    assert_eq!(
        api.remove("synthetic-a", &CloudTaskId("cloud-task-1".into()), false)
            .err(),
        Some(DomainError::TaskNotFound)
    );
    assert_eq!(
        api.create(create_request(
            "op-torrent",
            CloudTaskKind::Torrent,
            Some("https://not-allowed"),
            Some("包.torrent")
        ))
        .err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(
        api.create(create_request(
            "op-empty",
            CloudTaskKind::Magnet,
            Some(" "),
            None
        ))
        .err(),
        Some(DomainError::InvalidInput)
    );
}

#[test]
fn rejecting_and_unknown_or_failed_reconcile_scenarios_are_distinct() {
    let rejecting = FakeCloud::new(CloudScenario::RejectLines);
    assert_eq!(
        rejecting
            .create(create_request(
                "op-1",
                CloudTaskKind::Magnet,
                Some("magnet:?xt=urn:btih:REJECT"),
                None
            ))
            .err(),
        Some(DomainError::InvalidInput)
    );
    assert!(
        rejecting
            .create(create_request(
                "op-2",
                CloudTaskKind::Magnet,
                Some("magnet:?xt=urn:btih:keep"),
                None
            ))
            .is_ok()
    );
    let unknown = FakeCloud::new(CloudScenario::ReconcileUnknown);
    assert_eq!(
        unknown
            .create(create_request(
                "op-3",
                CloudTaskKind::Url,
                Some("https://a/b"),
                None
            ))
            .err(),
        Some(DomainError::OutcomeUnknown)
    );
    assert_eq!(
        unknown.result(&OperationId("op-3".into())).unwrap(),
        CloudTaskResult::Unknown
    );
    let failed = FakeCloud::new(CloudScenario::ReconcileFailed);
    assert_eq!(
        failed
            .create(create_request(
                "op-4",
                CloudTaskKind::Url,
                Some("https://a/b"),
                None
            ))
            .err(),
        Some(DomainError::OutcomeUnknown)
    );
    assert_eq!(
        failed.result(&OperationId("op-4".into())).unwrap(),
        CloudTaskResult::Absent
    );
}

#[test]
fn vanishing_active_tasks_resolve_by_id_only_after_the_first_listing() {
    for (scenario, expected) in [
        (
            CloudScenario::ActiveDisappearsCompleted,
            Some(CloudTaskState::Completed),
        ),
        (CloudScenario::ActiveDisappearsUnknown, None),
    ] {
        let api = FakeCloud::new(scenario);
        let first = list(&api, CloudListScope::Active, None);
        assert!(
            first
                .tasks
                .iter()
                .any(|task| task.task_id.0 == DISAPPEARING_TASK)
        );
        let second = list(&api, CloudListScope::Active, None);
        assert!(
            second
                .tasks
                .iter()
                .all(|task| task.task_id.0 != DISAPPEARING_TASK)
        );
        let probed = api.task(ACCOUNT, &CloudTaskId(DISAPPEARING_TASK.into()));
        match expected {
            Some(state) => assert_eq!(probed.unwrap().state, state),
            None => assert_eq!(probed.err(), Some(DomainError::TaskNotFound)),
        }
    }
}

#[test]
fn cyclic_and_duplicate_cursors_repeat_the_same_token() {
    let duplicate = FakeCloud::new(CloudScenario::ListDuplicateToken);
    let first = list(&duplicate, CloudListScope::Active, None);
    assert_eq!(first.next_cursor.as_deref(), Some("dup"));
    let second = list(
        &duplicate,
        CloudListScope::Active,
        first.next_cursor.as_deref(),
    );
    assert_eq!(second.next_cursor.as_deref(), Some("dup"));
    let circular = FakeCloud::new(CloudScenario::ListCircularToken);
    let a = list(&circular, CloudListScope::Active, None);
    assert_eq!(a.next_cursor.as_deref(), Some("a"));
    let b = list(&circular, CloudListScope::Active, a.next_cursor.as_deref());
    assert_eq!(b.next_cursor.as_deref(), Some("b"));
    let again = list(&circular, CloudListScope::Active, b.next_cursor.as_deref());
    assert_eq!(again.next_cursor.as_deref(), Some("a"));
    assert_eq!(
        circular
            .list(
                ACCOUNT,
                CloudListRequest {
                    scope: CloudListScope::Active,
                    cursor: Some("unknown".into()),
                },
            )
            .err(),
        Some(DomainError::InvalidInput)
    );
}

fn archive_page(
    api: &FakeArchive,
    archive: &str,
    inner: &str,
    cursor: Option<&str>,
    password: Option<&str>,
) -> Result<ArchivePage, DomainError> {
    api.list_entries(
        ACCOUNT,
        ArchiveListRequest {
            archive_file_id: archive.into(),
            inner_path: inner.into(),
            cursor: cursor.map(str::to_string),
            password: password.map(|value| SecretPassword::new(value.into())),
        },
    )
}

#[test]
fn archive_listing_pages_and_returns_raw_paths_for_the_service_to_filter() {
    let api = FakeArchive::default();
    let first = archive_page(&api, "fixture-archive-1", "", None, None).unwrap();
    assert_eq!(first.archive_name, "归档包.zip");
    assert!(!first.encrypted);
    assert!(!first.uses_default_destination);
    assert_eq!(first.entries.len(), ARCHIVE_PAGE_WIDTH);
    assert_eq!(first.entries[0].path, "docs");
    assert!(first.entries[0].is_directory);
    assert_eq!(first.next_cursor.as_deref(), Some("4"));
    let mut paths = Vec::new();
    let mut cursor = first.next_cursor;
    while let Some(token) = cursor {
        let page = archive_page(&api, "fixture-archive-1", "", Some(&token), None).unwrap();
        cursor = page.next_cursor;
        paths.extend(page.entries.into_iter().map(|entry| entry.path));
    }
    assert_eq!(paths.len(), 5);
    for malicious in [
        "../escape.bin",
        "/abs.bin",
        "C:evil.exe",
        "back\\\\slash.bin",
    ] {
        assert!(
            paths.contains(&malicious.to_string()),
            "missing {malicious}"
        );
    }
    let docs = archive_page(&api, "fixture-archive-1", "docs", None, None).unwrap();
    assert_eq!(docs.entries.len(), 3);
    assert!(
        docs.entries
            .iter()
            .any(|entry| entry.path == "docs/../../evil.sh")
    );
    assert_eq!(
        archive_page(&api, "fixture-archive-1", "missing", None, None).err(),
        Some(DomainError::DriveNotFound)
    );
    assert_eq!(
        archive_page(&api, "fixture-archive-9", "", None, None).err(),
        Some(DomainError::DriveNotFound)
    );
}

#[test]
fn encrypted_archives_require_the_fixed_synthetic_password() {
    let api = FakeArchive::new(ArchiveScenario::ZipEncrypted);
    assert_eq!(
        archive_page(&api, "fixture-archive-2", "", None, None).err(),
        Some(DomainError::ArchivePasswordRequired)
    );
    assert_eq!(
        archive_page(&api, "fixture-archive-2", "", None, Some("nope")).err(),
        Some(DomainError::ArchivePasswordIncorrect)
    );
    let page = archive_page(
        &api,
        "fixture-archive-2",
        "",
        None,
        Some(FAKE_ARCHIVE_PASSWORD),
    )
    .unwrap();
    assert!(page.encrypted);
    assert_eq!(page.entries.len(), 1);
    let wrong = FakeArchive::new(ArchiveScenario::WrongPassword);
    assert_eq!(
        archive_page(&wrong, "fixture-archive-1", "", None, None).err(),
        Some(DomainError::ArchivePasswordRequired)
    );
    assert_eq!(
        archive_page(
            &wrong,
            "fixture-archive-1",
            "",
            None,
            Some(FAKE_ARCHIVE_PASSWORD)
        )
        .err(),
        Some(DomainError::ArchivePasswordIncorrect)
    );
}

fn extract_request(operation: &str, archive: &str, password: Option<&str>) -> ExtractRequest {
    ExtractRequest {
        operation: OperationId(operation.into()),
        archive_file_id: archive.into(),
        target_folder_id: Some("fixture-folder-travel".into()),
        selected_paths: vec!["docs".into(), "readme.txt".into()],
        password: password.map(|value| SecretPassword::new(value.into())),
    }
}

#[tokio::test]
async fn extract_progresses_and_terminal_failures_are_visible() {
    let account = ACCOUNT.to_string();
    let api = FakeArchive::default();
    let receipt = api
        .start_extract(ACCOUNT, extract_request("op-x", "fixture-archive-1", None))
        .unwrap();
    assert_eq!(receipt.extract_id, "extract-op-x");
    let operation = OperationId("op-x".into());
    let first = api.get_extract_status(&account, &operation).await.unwrap();
    assert_eq!(first.state, ArchiveExtractState::Extracting);
    assert_eq!((first.completed_count, first.total_count), (1, 2));
    let second = api.get_extract_status(&account, &operation).await.unwrap();
    assert_eq!(second.state, ArchiveExtractState::Completed);
    assert_eq!(second.completed_count, 2);
    assert_eq!(
        api.get_extract_status(&account, &OperationId("missing".into()))
            .await
            .err(),
        Some(DomainError::TaskNotFound)
    );

    let corrupted = FakeArchive::new(ArchiveScenario::ExtractCorrupted);
    corrupted
        .start_extract(ACCOUNT, extract_request("op-c", "fixture-archive-1", None))
        .unwrap();
    let status = corrupted
        .get_extract_status(&account, &OperationId("op-c".into()))
        .await
        .unwrap();
    assert_eq!(status.state, ArchiveExtractState::FailedCorrupted);

    let lost = FakeArchive::new(ArchiveScenario::TimeoutBeforeExtractId);
    assert_eq!(
        lost.start_extract(ACCOUNT, extract_request("op-l", "fixture-archive-1", None))
            .err(),
        Some(DomainError::OutcomeUnknown)
    );
    assert_eq!(
        lost.get_extract_status(&account, &OperationId("op-l".into()))
            .await
            .unwrap()
            .state,
        ArchiveExtractState::Extracting
    );
    assert_eq!(lost.counters(), (0, 1, 1));
}

#[test]
fn unsupported_and_wrong_password_extractions_never_start() {
    let unsupported = FakeArchive::new(ArchiveScenario::UnsupportedFormat);
    assert_eq!(
        unsupported
            .list_entries(
                ACCOUNT,
                ArchiveListRequest {
                    archive_file_id: "fixture-archive-1".into(),
                    inner_path: String::new(),
                    cursor: None,
                    password: None,
                },
            )
            .err(),
        Some(DomainError::ArchiveUnsupported)
    );
    let wrong = FakeArchive::new(ArchiveScenario::WrongPassword);
    assert_eq!(
        wrong
            .start_extract(
                ACCOUNT,
                extract_request("op-w", "fixture-archive-1", Some(FAKE_ARCHIVE_PASSWORD))
            )
            .err(),
        Some(DomainError::ArchivePasswordIncorrect)
    );
    assert_eq!(wrong.counters(), (0, 1, 0));
}

#[test]
fn synthetic_cloud_fixtures_parse_every_row() {
    assert_eq!(
        fixture_tasks().count(),
        CLOUD_TASKS.lines().count() - 1,
        "every cloud task row must parse into a task"
    );
    assert_eq!(
        archive_records().count(),
        ARCHIVE_ENTRIES.lines().count() - 1,
        "every archive row must parse into an entry"
    );
}

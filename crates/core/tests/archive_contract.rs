#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod cloud_common;

use cloud_common::{CloudFixture, TestClock, entry, row_has_secret};
use mypikpak_core::cloud::{
    ArchiveIssueInput, ArchiveListInput, ExtractInput, state::MAX_ARCHIVE_PATHS,
};
use mypikpak_core::ledger::SubmissionStatus;
use mypikpak_domain::{
    cloud::{ArchiveExtractState, SecretPassword},
    error::DomainError,
    transfers::OperationId,
};

fn list_input(
    archive: &str,
    inner: &str,
    cursor: Option<&str>,
    password: Option<SecretPassword>,
) -> ArchiveListInput {
    ArchiveListInput {
        archive_file_id: archive.into(),
        inner_path: inner.into(),
        cursor: cursor.map(str::to_string),
        password,
    }
}

fn extract_input(
    operation: &OperationId,
    paths: &[&str],
    password: Option<SecretPassword>,
) -> ExtractInput {
    ExtractInput {
        operation_id: operation.clone(),
        archive_file_id: "fixture-archive".into(),
        target_folder_id: Some("fixture-folder".into()),
        selected_paths: paths.iter().map(|path| (*path).into()).collect(),
        password,
    }
}

#[tokio::test]
async fn listing_pages_and_filters_malicious_entry_paths() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().archive_entries = vec![
        entry("readme.txt", false, 10),
        entry("../escape.bin", false, 1),
        entry("docs", true, 0),
        entry("/abs.bin", false, 1),
        entry("docs/guide.pdf", false, 20),
    ];
    let first = fixture
        .service
        .list_entries(&fixture.sid, list_input("fixture-archive", "", None, None))
        .await
        .unwrap();
    assert_eq!(first.archive_name, "archive.zip");
    assert!(!first.encrypted);
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].path, "readme.txt");
    assert_eq!(first.next_cursor.as_deref(), Some("2"));

    let second = fixture
        .service
        .list_entries(
            &fixture.sid,
            list_input("fixture-archive", "", first.next_cursor.as_deref(), None),
        )
        .await
        .unwrap();
    assert_eq!(second.entries.len(), 1);
    assert_eq!(second.entries[0].path, "docs");
    assert!(second.entries[0].is_directory);
    assert_eq!(second.next_cursor.as_deref(), Some("4"));

    let third = fixture
        .service
        .list_entries(
            &fixture.sid,
            list_input("fixture-archive", "", second.next_cursor.as_deref(), None),
        )
        .await
        .unwrap();
    assert_eq!(third.entries.len(), 1);
    assert_eq!(third.entries[0].path, "docs/guide.pdf");
    assert!(third.next_cursor.is_none());
    assert_eq!(fixture.peer.archive_counters().0, 3);
}

#[tokio::test]
async fn archive_passwords_stay_in_the_call_stack() {
    let fixture = CloudFixture::new().await;
    {
        let mut state = fixture.peer.state.lock().unwrap();
        state.archive_entries = vec![entry("secret.txt", false, 5)];
        state.archive_encrypted = true;
        state.archive_password = Some("s3cret".into());
        state.archive_name = "加密包.zip".into();
    }
    assert_eq!(
        fixture
            .service
            .list_entries(&fixture.sid, list_input("fixture-archive", "", None, None))
            .await
            .err(),
        Some(DomainError::ArchivePasswordRequired)
    );
    assert_eq!(
        fixture
            .service
            .list_entries(
                &fixture.sid,
                list_input(
                    "fixture-archive",
                    "",
                    None,
                    Some(SecretPassword::new("nope".into()))
                ),
            )
            .await
            .err(),
        Some(DomainError::ArchivePasswordIncorrect)
    );
    let page = fixture
        .service
        .list_entries(
            &fixture.sid,
            list_input(
                "fixture-archive",
                "",
                None,
                Some(SecretPassword::new("s3cret".into())),
            ),
        )
        .await
        .unwrap();
    assert!(page.encrypted);
    assert_eq!(page.archive_name, "加密包.zip");
    assert_eq!(page.entries.len(), 1);

    let operation = fixture
        .service
        .issue_operation_id(
            &fixture.sid,
            ArchiveIssueInput {
                archive_file_id: "fixture-archive".into(),
                target_folder_id: Some("fixture-folder".into()),
                selected_paths: vec!["secret.txt".into()],
            },
        )
        .await
        .unwrap();
    let started = fixture
        .service
        .start_extract(
            &fixture.sid,
            ExtractInput {
                operation_id: operation.clone(),
                archive_file_id: "fixture-archive".into(),
                target_folder_id: Some("fixture-folder".into()),
                selected_paths: vec!["secret.txt".into()],
                password: Some(SecretPassword::new("s3cret".into())),
            },
        )
        .await
        .unwrap();
    assert_eq!(started.state, ArchiveExtractState::Extracting);
    assert_eq!(
        started.extract_id.as_deref(),
        Some(format!("extract-{}", operation.0).as_str())
    );
    assert!(!format!("{started:?}").contains("s3cret"));
    assert_eq!(
        format!("{:?}", SecretPassword::new("s3cret".into())),
        "SecretPassword(***)"
    );
    for row in fixture.ledger().rows() {
        assert!(!row_has_secret(&row, "s3cret"));
    }
}

#[tokio::test]
async fn operation_issue_binds_archive_target_and_selection_but_not_password() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().archive_entries =
        vec![entry("a.txt", false, 1), entry("docs", true, 0)];
    let operation = fixture
        .service
        .issue_operation_id(
            &fixture.sid,
            ArchiveIssueInput {
                archive_file_id: "fixture-archive".into(),
                target_folder_id: Some("fixture-folder".into()),
                selected_paths: vec!["a.txt".into(), "docs".into()],
            },
        )
        .await
        .unwrap();
    assert!(operation.0.starts_with("extract-"));
    let row = fixture.row(&operation.0).unwrap();
    assert_eq!(row.status, SubmissionStatus::Pending);
    assert_eq!(row.key, "fixture-archive");

    let conflict = fixture
        .service
        .start_extract(&fixture.sid, extract_input(&operation, &["a.txt"], None))
        .await
        .unwrap_err();
    assert_eq!(conflict, DomainError::RequestConflict);
    assert_eq!(fixture.peer.archive_counters().1, 0);

    let started = fixture
        .service
        .start_extract(
            &fixture.sid,
            extract_input(&operation, &["docs", "a.txt"], None),
        )
        .await
        .unwrap();
    assert_eq!(started.state, ArchiveExtractState::Extracting);
    assert_eq!(fixture.peer.archive_counters().1, 1);
    let row = fixture.row(&operation.0).unwrap();
    assert_eq!(row.status, SubmissionStatus::Confirmed);
    assert_eq!(row.attempts, 0);
    assert_eq!(
        row.extract_id.as_deref(),
        Some(format!("extract-{}", operation.0).as_str())
    );

    let replay = fixture
        .service
        .start_extract(
            &fixture.sid,
            extract_input(&operation, &["a.txt", "docs"], None),
        )
        .await
        .unwrap();
    assert_eq!(replay.state, ArchiveExtractState::Extracting);
    assert_eq!(replay.extract_id, row.extract_id);
    assert_eq!(
        fixture.peer.archive_counters().1,
        1,
        "confirmed extracts never resubmit"
    );
}

#[tokio::test]
async fn lost_extract_receipts_never_resubmit_and_status_reconciles() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().archive_entries = vec![entry("readme.txt", false, 1)];
    fixture.peer.state.lock().unwrap().extract_lost_after_effect = true;
    let operation = fixture
        .service
        .issue_operation_id(
            &fixture.sid,
            ArchiveIssueInput {
                archive_file_id: "fixture-archive".into(),
                target_folder_id: Some("fixture-folder".into()),
                selected_paths: vec!["readme.txt".into()],
            },
        )
        .await
        .unwrap();
    let lost = fixture
        .service
        .start_extract(
            &fixture.sid,
            extract_input(&operation, &["readme.txt"], None),
        )
        .await
        .unwrap();
    assert_eq!(lost.state, ArchiveExtractState::OutcomeUnknown);
    assert!(lost.extract_id.is_none());
    let row = fixture.row(&operation.0).unwrap();
    assert_eq!(row.status, SubmissionStatus::OutcomeUnknown);
    assert_eq!(row.attempts, 0);

    let retry = fixture
        .service
        .start_extract(
            &fixture.sid,
            extract_input(&operation, &["readme.txt"], None),
        )
        .await
        .unwrap();
    assert_eq!(retry.state, ArchiveExtractState::OutcomeUnknown);
    assert_eq!(fixture.peer.archive_counters().1, 1);

    let status = fixture
        .service
        .get_extract_status(&fixture.sid, &operation)
        .await
        .unwrap();
    assert_eq!(status.state, ArchiveExtractState::Extracting);
    assert_eq!((status.completed_count, status.total_count), (0, 1));
    assert!(status.extract_id.is_none());
    assert_eq!(
        fixture.row(&operation.0).unwrap().status,
        SubmissionStatus::Confirmed
    );
    let completed = fixture
        .service
        .get_extract_status(&fixture.sid, &operation)
        .await
        .unwrap();
    assert_eq!(completed.state, ArchiveExtractState::Completed);
    assert_eq!(completed.completed_count, 1);
    assert_eq!(
        completed.result_folder_id.as_deref(),
        Some(format!("extract-folder-{}", operation.0).as_str())
    );
    assert_eq!(
        completed
            .refresh_archive_id
            .as_ref()
            .map(|id| id.0.as_str()),
        Some("fixture-archive")
    );
    let repeated = fixture
        .service
        .get_extract_status(&fixture.sid, &operation)
        .await
        .unwrap();
    assert!(repeated.refresh_archive_id.is_none());
    assert_eq!(fixture.peer.archive_counters(), (0, 1, 3));
}

#[tokio::test]
async fn explicit_rejection_releases_the_attempt_for_a_new_password() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().archive_entries = vec![entry("secret.txt", false, 1)];
    fixture.peer.state.lock().unwrap().extract_error = Some(DomainError::ArchivePasswordIncorrect);
    let operation = fixture
        .service
        .issue_operation_id(
            &fixture.sid,
            ArchiveIssueInput {
                archive_file_id: "fixture-archive".into(),
                target_folder_id: Some("fixture-folder".into()),
                selected_paths: vec!["secret.txt".into()],
            },
        )
        .await
        .unwrap();
    assert_eq!(
        fixture
            .service
            .start_extract(
                &fixture.sid,
                extract_input(
                    &operation,
                    &["secret.txt"],
                    Some(SecretPassword::new("bad".into()))
                )
            )
            .await
            .err(),
        Some(DomainError::ArchivePasswordIncorrect)
    );
    let row = fixture.row(&operation.0).unwrap();
    assert_eq!(row.status, SubmissionStatus::Pending);
    assert_eq!(row.attempts, 0);

    fixture.peer.state.lock().unwrap().extract_error = None;
    let started = fixture
        .service
        .start_extract(
            &fixture.sid,
            extract_input(
                &operation,
                &["secret.txt"],
                Some(SecretPassword::new("good".into())),
            ),
        )
        .await
        .unwrap();
    assert_eq!(started.state, ArchiveExtractState::Extracting);
    assert_eq!(fixture.peer.archive_counters().1, 2);
}

#[tokio::test]
async fn terminal_extract_failures_only_settle_unconfirmed_rows() {
    let lost = CloudFixture::new().await;
    {
        let mut state = lost.peer.state.lock().unwrap();
        state.archive_entries = vec![entry("a.txt", false, 1)];
        state.extract_lost_after_effect = true;
        state.extract_initial = Some(ArchiveExtractState::FailedCorrupted);
        state.extract_final = Some(ArchiveExtractState::FailedCorrupted);
    }
    let operation = lost
        .service
        .issue_operation_id(
            &lost.sid,
            ArchiveIssueInput {
                archive_file_id: "fixture-archive".into(),
                target_folder_id: Some("fixture-folder".into()),
                selected_paths: vec!["a.txt".into()],
            },
        )
        .await
        .unwrap();
    let started = lost
        .service
        .start_extract(&lost.sid, extract_input(&operation, &["a.txt"], None))
        .await
        .unwrap();
    assert_eq!(started.state, ArchiveExtractState::OutcomeUnknown);
    let status = lost
        .service
        .get_extract_status(&lost.sid, &operation)
        .await
        .unwrap();
    assert_eq!(status.state, ArchiveExtractState::FailedCorrupted);
    assert_eq!(
        lost.row(&operation.0).unwrap().status,
        SubmissionStatus::Failed
    );

    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().archive_entries = vec![entry("a.txt", false, 1)];
    let operation = fixture
        .service
        .issue_operation_id(
            &fixture.sid,
            ArchiveIssueInput {
                archive_file_id: "fixture-archive".into(),
                target_folder_id: Some("fixture-folder".into()),
                selected_paths: vec!["a.txt".into()],
            },
        )
        .await
        .unwrap();
    fixture
        .service
        .start_extract(&fixture.sid, extract_input(&operation, &["a.txt"], None))
        .await
        .unwrap();
    {
        let mut state = fixture.peer.state.lock().unwrap();
        state.extract_initial = Some(ArchiveExtractState::FailedCorrupted);
        state.extract_final = Some(ArchiveExtractState::FailedCorrupted);
    }
    let status = fixture
        .service
        .get_extract_status(&fixture.sid, &operation)
        .await
        .unwrap();
    assert_eq!(status.state, ArchiveExtractState::FailedCorrupted);
    assert_eq!(
        fixture.row(&operation.0).unwrap().status,
        SubmissionStatus::Confirmed,
        "an accepted extract keeps its confirmed submission record"
    );
    assert_eq!(
        fixture
            .service
            .get_extract_status(&fixture.sid, &OperationId("missing".into()))
            .await
            .err(),
        Some(DomainError::TaskNotFound)
    );
}

#[tokio::test]
async fn archive_inputs_are_validated_and_capability_gated() {
    let fixture = CloudFixture::new().await;
    assert_eq!(
        fixture
            .service
            .list_entries(&fixture.sid, list_input("bad\narchive", "", None, None))
            .await
            .err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(
        fixture
            .service
            .list_entries(
                &fixture.sid,
                list_input("fixture-archive", "../etc", None, None)
            )
            .await
            .err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(
        fixture
            .service
            .list_entries(
                &fixture.sid,
                list_input("fixture-archive", "", Some("bad\ncursor"), None)
            )
            .await
            .err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(
        fixture
            .service
            .issue_operation_id(
                &fixture.sid,
                ArchiveIssueInput {
                    archive_file_id: "fixture-archive".into(),
                    target_folder_id: Some("fixture-folder".into()),
                    selected_paths: vec!["/abs".into()],
                },
            )
            .await
            .err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(
        fixture
            .service
            .issue_operation_id(
                &fixture.sid,
                ArchiveIssueInput {
                    archive_file_id: "fixture-archive".into(),
                    target_folder_id: Some("fixture-folder".into()),
                    selected_paths: (0..MAX_ARCHIVE_PATHS + 1)
                        .map(|index| format!("file-{index}"))
                        .collect(),
                },
            )
            .await
            .err(),
        Some(DomainError::InvalidInput)
    );
    let operation = OperationId("extract-unknown".into());
    assert_eq!(
        fixture
            .service
            .start_extract(&fixture.sid, extract_input(&operation, &["../evil"], None))
            .await
            .err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(
        fixture
            .service
            .start_extract(&fixture.sid, extract_input(&operation, &["ok.txt"], None))
            .await
            .err(),
        Some(DomainError::TaskNotFound)
    );
    assert_eq!(fixture.peer.archive_counters(), (0, 0, 0));

    let disabled = CloudFixture::build(true, false, true, TestClock::manual()).await;
    assert_eq!(
        disabled
            .service
            .list_entries(&disabled.sid, list_input("fixture-archive", "", None, None))
            .await
            .err(),
        Some(DomainError::UnsupportedCapability)
    );
    assert_eq!(
        disabled
            .service
            .get_extract_status(&disabled.sid, &OperationId("extract-x".into()))
            .await
            .err(),
        Some(DomainError::UnsupportedCapability)
    );
    assert_eq!(disabled.peer.archive_counters(), (0, 0, 0));

    fixture.logout().await;
    assert_eq!(
        fixture
            .service
            .list_entries(&fixture.sid, list_input("fixture-archive", "", None, None))
            .await
            .err(),
        Some(DomainError::SessionChanged)
    );
    assert_eq!(fixture.peer.archive_counters(), (0, 0, 0));
}

#[tokio::test]
async fn extract_issue_twice_same_ms_returns_distinct_operation_ids() {
    let fixture = CloudFixture::new().await;
    let input = || ArchiveIssueInput {
        archive_file_id: "fixture-archive".into(),
        target_folder_id: Some("fixture-folder".into()),
        selected_paths: vec!["readme.txt".into()],
    };
    let first = fixture
        .service
        .issue_operation_id(&fixture.sid, input())
        .await
        .unwrap();
    let second = fixture
        .service
        .issue_operation_id(&fixture.sid, input())
        .await
        .unwrap();
    assert_ne!(
        first, second,
        "two issues in the same millisecond must get distinct operation ids"
    );
    assert!(fixture.row(&first.0).is_some());
    assert!(fixture.row(&second.0).is_some());
}

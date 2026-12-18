#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! The default (provider-chosen) extraction destination through core.

mod cloud_common;

use cloud_common::{CloudFixture, entry};
use mypikpak_core::cloud::{ArchiveIssueInput, ArchiveListInput, ExtractInput};
use mypikpak_domain::{cloud::ArchiveExtractState, error::DomainError, transfers::OperationId};

fn start_input(operation: &OperationId, target: Option<&str>) -> ExtractInput {
    ExtractInput {
        operation_id: operation.clone(),
        archive_file_id: "fixture-archive".into(),
        target_folder_id: target.map(str::to_string),
        selected_paths: vec!["a.txt".into()],
        password: None,
    }
}

#[tokio::test]
async fn default_destination_is_carried_and_bound_to_the_operation() {
    let fixture = CloudFixture::new().await;
    {
        let mut state = fixture.peer.state.lock().unwrap();
        state.archive_entries = vec![entry("a.txt", false, 1)];
        state.archive_default_destination = true;
    }
    let listing = fixture
        .service
        .list_entries(
            &fixture.sid,
            ArchiveListInput {
                archive_file_id: "fixture-archive".into(),
                inner_path: String::new(),
                cursor: None,
                password: None,
            },
        )
        .await
        .unwrap();
    assert!(listing.uses_default_destination);
    let operation = fixture
        .service
        .issue_operation_id(
            &fixture.sid,
            ArchiveIssueInput {
                archive_file_id: "fixture-archive".into(),
                target_folder_id: None,
                selected_paths: vec!["a.txt".into()],
            },
        )
        .await
        .unwrap();
    // A start naming a folder does not match the issued default destination.
    assert_eq!(
        fixture
            .service
            .start_extract(
                &fixture.sid,
                start_input(&operation, Some("fixture-folder"))
            )
            .await
            .err(),
        Some(DomainError::RequestConflict)
    );
    assert_eq!(fixture.peer.archive_counters().1, 0);
    let started = fixture
        .service
        .start_extract(&fixture.sid, start_input(&operation, None))
        .await
        .unwrap();
    assert_eq!(started.state, ArchiveExtractState::Extracting);
    assert_eq!(fixture.peer.archive_counters().1, 1);
}

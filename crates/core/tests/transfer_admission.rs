#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "transfer_common.rs"]
mod common;

use common::{Fixture, file_item, file_item_without_identity, folder_item};
use mypikpak_core::transfers::ports::TransferStore;
use mypikpak_domain::{drive::EntryCategory, error::DomainError, transfers::TransferState};

#[tokio::test]
async fn replay_returns_original_ids_with_zero_provider_calls() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "replay.bin", EntryCategory::Other, 100_000);
    let session = f.login("synthetic-a").await;
    let first = f.enqueue(&session, "req-1", &["e1"]).await.unwrap();
    let id = first.accepted_transfer_ids[0].clone();
    f.wait_state(&session, &id, TransferState::Completed).await;
    let resolves = f.remote.resolve_count();
    let opens = f.remote.open_count();
    let replayed = f.enqueue(&session, "req-1", &["e1"]).await.unwrap();
    assert_eq!(replayed.accepted_transfer_ids, first.accepted_transfer_ids);
    assert!(replayed.partial_failures.is_empty());
    assert_eq!(replayed.snapshot.tasks.len(), 1);
    assert_eq!(replayed.snapshot.tasks[0].state, TransferState::Completed);
    assert_eq!(f.remote.resolve_count(), resolves);
    assert_eq!(f.remote.open_count(), opens);
    assert_eq!(f.store.task_count(), 1);
}

#[tokio::test]
async fn same_request_id_with_different_payload_conflicts() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "one.bin", EntryCategory::Other, 1024);
    f.remote
        .add_file("e2", "two.bin", EntryCategory::Other, 1024);
    let session = f.login("synthetic-a").await;
    f.enqueue(&session, "req-1", &["e1"]).await.unwrap();
    assert_eq!(
        f.enqueue(&session, "req-1", &["e2"]).await.err(),
        Some(DomainError::RequestConflict)
    );
    let other_destination = mypikpak_core::transfers::Destination {
        label: "其他".into(),
        path: mypikpak_domain::transfers::PrivatePath("synthetic-other".into()),
        key: "grant-other".into(),
    };
    assert_eq!(
        f.service
            .enqueue_download(
                &session,
                "req-1",
                vec![mypikpak_domain::drive::EntryId("e1".into())],
                other_destination
            )
            .await
            .err(),
        Some(DomainError::RequestConflict)
    );
    assert_eq!(f.store.task_count(), 1);
}

#[tokio::test]
async fn request_ids_are_scoped_per_account_and_entries_are_deduplicated() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "shared.bin", EntryCategory::Other, 1024);
    // Hold the first download: once it finished, its file would be skipped (next test).
    let (entered, _release) = f.remote.gate_first_chunk();
    let session_a = f.login("synthetic-a").await;
    let a = f.enqueue(&session_a, "req-1", &["e1", "e1"]).await.unwrap();
    assert_eq!(a.accepted_transfer_ids.len(), 1);
    entered.await.unwrap();
    f.logout(&session_a).await;
    let session_b = f.login("synthetic-b").await;
    let b = f.enqueue(&session_b, "req-1", &["e1"]).await.unwrap();
    assert_eq!(b.accepted_transfer_ids.len(), 1);
    assert_ne!(a.accepted_transfer_ids[0], b.accepted_transfer_ids[0]);
    assert_eq!(f.store.task_count(), 2);
}

/// FB-24: the rule is about the final path, whoever downloaded the file.
#[tokio::test]
async fn a_file_another_account_already_finished_is_skipped() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "shared.bin", EntryCategory::Other, 1024);
    let session_a = f.login("synthetic-a").await;
    let a = f.enqueue(&session_a, "req-1", &["e1"]).await.unwrap();
    let id = a.accepted_transfer_ids[0].clone();
    f.wait_state(&session_a, &id, TransferState::Completed)
        .await;
    f.logout(&session_a).await;
    let session_b = f.login("synthetic-b").await;
    let b = f.enqueue(&session_b, "req-1", &["e1"]).await.unwrap();
    assert!(b.accepted_transfer_ids.is_empty());
    assert_eq!(b.skipped_existing_count, 1);
    assert_eq!(f.store.task_count(), 1);
}

#[tokio::test]
async fn folder_expansion_persists_one_task_per_file_with_relative_directories() {
    let f = Fixture::new();
    f.remote.add_file("c1", "a.bin", EntryCategory::Doc, 4096);
    f.remote.add_file("c2", "b.bin", EntryCategory::Doc, 8192);
    f.remote.add_folder(
        "fold",
        "旅行照片",
        vec![
            file_item("c1", "a.bin", EntryCategory::Doc, 4_096),
            folder_item("sub", "海岸与灯塔"),
        ],
    );
    f.remote.add_folder(
        "sub",
        "海岸与灯塔",
        vec![file_item("c2", "b.bin", EntryCategory::Doc, 8_192)],
    );
    let session = f.login("synthetic-a").await;
    let outcome = f.enqueue(&session, "req-1", &["fold"]).await.unwrap();
    assert_eq!(outcome.accepted_transfer_ids.len(), 2);
    assert!(outcome.partial_failures.is_empty());
    for id in &outcome.accepted_transfer_ids {
        f.wait_state(&session, id, TransferState::Completed).await;
    }
    let snapshot = f.service.snapshot(&session).await.unwrap();
    let mut dirs: Vec<String> = Vec::new();
    for task in &snapshot.tasks {
        let stored = f.store.task(&task.transfer_id).unwrap();
        dirs.push(stored.relative_dir.clone());
        let final_path = stored.final_file.unwrap().path.0;
        assert!(final_path.starts_with("synthetic-destination/旅行照片"));
        assert_eq!(
            f.fs.final_entry(&final_path).unwrap().0,
            stored.total_bytes.unwrap()
        );
    }
    dirs.sort();
    assert_eq!(dirs, ["旅行照片", "旅行照片/海岸与灯塔"]);
}

#[tokio::test]
async fn folder_child_failure_rejects_the_whole_folder_and_keeps_other_entries() {
    let f = Fixture::new();
    f.remote
        .add_file("ok", "ok.bin", EntryCategory::Other, 1024);
    f.remote.add_file("c1", "a.bin", EntryCategory::Doc, 4096);
    f.remote.add_file("c2", "b.bin", EntryCategory::Doc, 4096);
    // TRF-D05 / DLE-PR-1: only a row the listing could not identify is
    // resolved at enqueue time, and that is where a child failure still
    // rejects the whole folder. Rows with an identity fail in their own task.
    f.remote.add_folder(
        "fold",
        "broken",
        vec![
            file_item_without_identity("c1", "a.bin", EntryCategory::Doc, 4_096),
            file_item_without_identity("c2", "b.bin", EntryCategory::Doc, 4_096),
        ],
    );
    f.remote
        .resolve_fail_once
        .lock()
        .unwrap()
        .insert("c2".into(), DomainError::NetworkFailed);
    let session = f.login("synthetic-a").await;
    let outcome = f.enqueue(&session, "req-1", &["fold", "ok"]).await.unwrap();
    assert_eq!(outcome.accepted_transfer_ids.len(), 1);
    assert_eq!(outcome.partial_failures.len(), 1);
    assert_eq!(outcome.partial_failures[0].entry_id.0, "fold");
    assert_eq!(outcome.partial_failures[0].code, "network_failed");
    assert_eq!(f.store.task_count(), 1);
    let record = f
        .store
        .find_request("synthetic-a", "req-1")
        .unwrap()
        .unwrap();
    let rejected: Vec<_> = record
        .items
        .iter()
        .filter(|item| item.outcome == mypikpak_domain::transfers::RequestItemOutcome::Rejected)
        .collect();
    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].error_code.as_deref(), Some("network_failed"));
    let resolves = f.remote.resolve_count();
    let replayed = f.enqueue(&session, "req-1", &["fold", "ok"]).await.unwrap();
    assert_eq!(replayed.partial_failures.len(), 1);
    assert_eq!(
        replayed.partial_failures[0].name,
        outcome.partial_failures[0].name
    );
    assert_eq!(f.remote.resolve_count(), resolves);
}

#[tokio::test]
async fn empty_folder_is_a_successful_empty_result() {
    let f = Fixture::new();
    f.remote.add_folder("fold", "空归档夹", vec![]);
    let session = f.login("synthetic-a").await;
    let outcome = f.enqueue(&session, "req-1", &["fold"]).await.unwrap();
    assert!(outcome.accepted_transfer_ids.is_empty());
    assert!(outcome.partial_failures.is_empty());
    assert_eq!(f.store.task_count(), 0);
}

#[tokio::test]
async fn folder_limits_reject_the_whole_folder() {
    let f = Fixture::new();
    let mut children = Vec::new();
    for index in 0..5001 {
        let id = format!("bulk-{index}");
        f.remote
            .add_file(&id, &format!("{id}.bin"), EntryCategory::Other, 16);
        children.push(file_item(
            &id,
            &format!("{id}.bin"),
            EntryCategory::Other,
            16,
        ));
    }
    f.remote.add_folder("bulk", "bulk", children);
    let session = f.login("synthetic-a").await;
    let outcome = f.enqueue(&session, "req-1", &["bulk"]).await.unwrap();
    assert!(outcome.accepted_transfer_ids.is_empty());
    assert_eq!(outcome.partial_failures[0].code, "transfer_folder_limit");
    assert_eq!(f.store.task_count(), 0);

    let f2 = Fixture::new();
    for depth in 1..=33 {
        let id = format!("level-{depth}");
        let child = if depth == 33 {
            f2.remote
                .add_file("leaf", "leaf.bin", EntryCategory::Other, 16);
            file_item("leaf", "leaf.bin", EntryCategory::Other, 16)
        } else {
            folder_item(&format!("level-{}", depth + 1), "nested")
        };
        f2.remote.add_folder(&id, "nested", vec![child]);
    }
    let session2 = f2.login("synthetic-a").await;
    let outcome2 = f2.enqueue(&session2, "req-1", &["level-1"]).await.unwrap();
    assert!(outcome2.accepted_transfer_ids.is_empty());
    assert_eq!(outcome2.partial_failures[0].code, "transfer_folder_limit");
}

#[tokio::test]
async fn duplicate_folder_cursor_is_rejected_as_invalid_response() {
    let f = Fixture::new();
    for index in 1..=3 {
        let id = format!("c{index}");
        f.remote
            .add_file(&id, &format!("{id}.bin"), EntryCategory::Other, 16);
    }
    f.remote.add_folder(
        "fold",
        "dup",
        (1..=3)
            .map(|index| {
                file_item(
                    &format!("c{index}"),
                    &format!("c{index}.bin"),
                    EntryCategory::Other,
                    16,
                )
            })
            .collect(),
    );
    f.remote
        .duplicate_folder_cursor
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let session = f.login("synthetic-a").await;
    let outcome = f.enqueue(&session, "req-1", &["fold"]).await.unwrap();
    assert!(outcome.accepted_transfer_ids.is_empty());
    assert_eq!(outcome.partial_failures[0].code, "drive_invalid_response");
}

#[tokio::test]
async fn reserved_device_names_are_rejected_and_unsafe_characters_are_sanitized_on_disk() {
    let f = Fixture::new();
    f.remote.add_file("bad", "CON", EntryCategory::Other, 16);
    f.remote
        .add_file("odd", "ab?.bin", EntryCategory::Other, 16);
    let session = f.login("synthetic-a").await;
    let outcome = f.enqueue(&session, "req-1", &["bad", "odd"]).await.unwrap();
    assert_eq!(outcome.accepted_transfer_ids.len(), 1);
    assert_eq!(outcome.partial_failures.len(), 1);
    assert_eq!(outcome.partial_failures[0].entry_id.0, "bad");
    assert_eq!(outcome.partial_failures[0].code, "invalid_input");
    let id = outcome.accepted_transfer_ids[0].clone();
    f.wait_state(&session, &id, TransferState::Completed).await;
    let stored = f.store.task(&id).unwrap();
    assert_eq!(stored.display_name, "ab?.bin");
    let final_path = stored.final_file.unwrap().path.0;
    assert!(final_path.ends_with("ab_.bin"));
}

#[tokio::test]
async fn concurrent_same_request_enqueues_share_one_admission() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "single.bin", EntryCategory::Other, 100_000);
    let session = f.login("synthetic-a").await;
    let (first, second) = tokio::join!(
        f.enqueue(&session, "req-1", &["e1"]),
        f.enqueue(&session, "req-1", &["e1"])
    );
    let first = first.unwrap();
    let second = second.unwrap();
    assert_eq!(first.accepted_transfer_ids, second.accepted_transfer_ids);
    assert_eq!(f.store.task_count(), 1);
    f.wait_state(
        &session,
        &first.accepted_transfer_ids[0],
        TransferState::Completed,
    )
    .await;
    assert_eq!(f.remote.resolve_count(), 2);
}

#[tokio::test]
async fn stale_session_enqueue_is_rejected_without_provider_or_store_writes() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "stale.bin", EntryCategory::Other, 16);
    let session = f.login("synthetic-a").await;
    f.logout(&session).await;
    assert_eq!(
        f.enqueue(&session, "req-1", &["e1"]).await.err(),
        Some(DomainError::SessionChanged)
    );
    assert_eq!(f.remote.resolve_count(), 0);
    assert_eq!(f.store.task_count(), 0);
}

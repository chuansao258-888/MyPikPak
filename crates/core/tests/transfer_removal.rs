#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "transfer_common.rs"]
mod common;

use common::{Fixture, sample_identity, sample_task, view_of};
use mypikpak_core::transfers::RevealStatus;
use mypikpak_domain::{
    drive::EntryCategory,
    error::DomainError,
    transfers::{FinalFile, PrivatePath, TransferId, TransferState},
};

const DEST: &str = "synthetic-destination";

#[tokio::test]
async fn remove_with_local_delete_verifies_identity_before_touching_files() {
    let f = Fixture::new();
    let mut ghost = sample_task("ghost", "A", 1_000);
    ghost.state = TransferState::Completed;
    ghost.final_file = Some(FinalFile {
        path: PrivatePath(format!("{DEST}/ghost.bin")),
        identity: Some(sample_identity("ghost")),
    });
    f.store.put_task(ghost);
    let session = f.login("A").await;
    f.remote
        .add_file("e1", "keep.bin", EntryCategory::Other, 1_024);
    f.remote
        .add_file("e2", "replaced.bin", EntryCategory::Other, 1_024);
    let outcome = f.enqueue(&session, "req-1", &["e1", "e2"]).await.unwrap();
    for id in &outcome.accepted_transfer_ids {
        f.wait_state(&session, id, TransferState::Completed).await;
    }
    let intruder = sample_identity("intruder");
    f.fs.put_final(
        &format!("{DEST}/replaced.bin"),
        4_096,
        Some(intruder.clone()),
    );

    let removed = f
        .service
        .remove(
            &session,
            vec![outcome.accepted_transfer_ids[0].clone()],
            true,
        )
        .await
        .unwrap();
    assert!(removed.missing_local_file_names.is_empty());
    assert!(removed.failed_file_deletes.is_empty());
    assert_eq!(f.fs.final_entry(&format!("{DEST}/keep.bin")), None);

    let rejected = f
        .service
        .remove(
            &session,
            vec![outcome.accepted_transfer_ids[1].clone()],
            true,
        )
        .await
        .unwrap();
    assert_eq!(rejected.failed_file_deletes.len(), 1);
    assert_eq!(
        rejected.failed_file_deletes[0].code,
        "transfer_source_mismatch"
    );
    assert_eq!(rejected.snapshot.tasks.len(), 2);
    assert!(rejected.snapshot.tasks.iter().any(|task| {
        task.transfer_id == outcome.accepted_transfer_ids[1]
            && task.state == TransferState::Completed
    }));
    assert_eq!(
        f.fs.final_entry(&format!("{DEST}/replaced.bin")),
        Some((4_096, Some(intruder)))
    );
    assert!(
        !f.store
            .task(&outcome.accepted_transfer_ids[1])
            .unwrap()
            .removal_intent
    );

    let missing = f
        .service
        .remove(&session, vec![TransferId("ghost".into())], true)
        .await
        .unwrap();
    assert_eq!(
        missing.missing_local_file_names,
        vec!["ghost.bin".to_string()]
    );
    assert!(missing.failed_file_deletes.is_empty());
    assert!(
        missing
            .snapshot
            .tasks
            .iter()
            .all(|task| task.transfer_id != TransferId("ghost".into()))
    );
}

#[tokio::test]
async fn delete_local_without_identity_keeps_file_and_reports_unconfirmed() {
    let f = Fixture::new();
    f.fs.set_identity_unavailable(true);
    let session = f.login("A").await;
    f.remote
        .add_file("e1", "opaque.bin", EntryCategory::Other, 512);
    let outcome = f.enqueue(&session, "req-1", &["e1"]).await.unwrap();
    let id = outcome.accepted_transfer_ids[0].clone();
    let snapshot = f.wait_state(&session, &id, TransferState::Completed).await;
    assert!(!view_of(&snapshot, &id).can_delete_local_file);
    let removed = f.service.remove(&session, vec![id], true).await.unwrap();
    assert_eq!(removed.failed_file_deletes.len(), 1);
    assert_eq!(removed.failed_file_deletes[0].code, "ownership_unconfirmed");
    assert!(removed.snapshot.tasks.is_empty(), "the record is gone");
    assert_eq!(f.fs.file_count(), 1, "the unverified file is untouched");
}

#[tokio::test]
async fn remove_rejects_active_tasks_atomically() {
    let f = Fixture::new();
    let session = f.login("A").await;
    f.remote
        .add_file("e1", "done.bin", EntryCategory::Other, 512);
    f.remote
        .add_file("e2", "busy.bin", EntryCategory::Other, 200_000);
    let first = f.enqueue(&session, "req-1", &["e1"]).await.unwrap();
    f.wait_state(
        &session,
        &first.accepted_transfer_ids[0],
        TransferState::Completed,
    )
    .await;
    let (entered, release) = f.remote.gate_first_chunk();
    let second = f.enqueue(&session, "req-2", &["e2"]).await.unwrap();
    entered.await.unwrap();
    f.wait_state(
        &session,
        &second.accepted_transfer_ids[0],
        TransferState::Running,
    )
    .await;
    assert_eq!(
        f.service
            .remove(
                &session,
                vec![
                    first.accepted_transfer_ids[0].clone(),
                    second.accepted_transfer_ids[0].clone()
                ],
                false,
            )
            .await
            .err(),
        Some(DomainError::InvalidInput)
    );
    let snapshot = f.service.snapshot(&session).await.unwrap();
    assert_eq!(snapshot.tasks.len(), 2);
    release.send(()).unwrap();
    f.wait_state(
        &session,
        &second.accepted_transfer_ids[0],
        TransferState::Completed,
    )
    .await;
    f.service
        .remove(
            &session,
            vec![
                first.accepted_transfer_ids[0].clone(),
                second.accepted_transfer_ids[0].clone(),
            ],
            false,
        )
        .await
        .unwrap();
    assert!(f.service.snapshot(&session).await.unwrap().tasks.is_empty());
}

#[tokio::test]
async fn reveal_reports_replaced_targets_and_rejects_unfinished_tasks() {
    let f = Fixture::new();
    let mut paused = sample_task("p1", "A", 100);
    paused.state = TransferState::Paused;
    f.store.put_task(paused);
    let session = f.login("A").await;
    f.remote
        .add_file("e1", "keep.bin", EntryCategory::Other, 512);
    let outcome = f.enqueue(&session, "req-1", &["e1"]).await.unwrap();
    let id = outcome.accepted_transfer_ids[0].clone();
    f.wait_state(&session, &id, TransferState::Completed).await;
    let revealed = f.service.reveal(&session, &id).await.unwrap();
    assert_eq!(revealed.status, RevealStatus::Revealed);
    assert_eq!(revealed.target_name, "keep.bin");

    f.fs.put_final(
        &format!("{DEST}/keep.bin"),
        999,
        Some(sample_identity("intruder")),
    );
    assert_eq!(
        f.service.reveal(&session, &id).await.unwrap().status,
        RevealStatus::MissingOrReplaced
    );

    assert_eq!(
        f.service
            .reveal(&session, &TransferId("p1".into()))
            .await
            .err(),
        Some(DomainError::TransferNotFound)
    );
}

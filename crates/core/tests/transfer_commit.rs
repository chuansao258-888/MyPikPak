#[path = "transfer_common.rs"]
mod common;

use common::{Fixture, sample_identity, sample_task, view_of};
use mypikpak_core::transfers::{ControlAction, RevealStatus};
use mypikpak_domain::{
    drive::EntryCategory,
    error::DomainError,
    transfers::{
        CommitIntent, FileIdentity, FinalFile, PrivatePath, StagingFile, StagingState, TransferId,
        TransferState,
    },
};

const DEST: &str = "synthetic-destination";

#[tokio::test]
async fn granted_commit_settles_for_old_account_across_session_switch() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "settled.bin", EntryCategory::Other, 512);
    let session_a = f.login("A").await;
    let (entered, release) = f.fs.gate_finalize();
    let id = f
        .enqueue(&session_a, "req", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    entered.await.unwrap();
    assert!(f.store.task(&id).unwrap().commit.is_some());
    let pending = f
        .control(&session_a, ControlAction::Pause, std::slice::from_ref(&id))
        .await
        .unwrap();
    assert_eq!(pending.skipped_count, 1);
    f.logout(&session_a).await;
    let session_b = f.login("B").await;
    release.send(()).unwrap();
    assert!(
        f.service
            .snapshot(&session_b)
            .await
            .unwrap()
            .tasks
            .is_empty()
    );
    assert_eq!(f.store.task(&id).unwrap().state, TransferState::Completed);
    assert!(f.fs.final_entry(&format!("{DEST}/settled.bin")).is_some());
    f.logout(&session_b).await;
    let new_session_a = f.login("A").await;
    assert_eq!(
        view_of(&f.service.snapshot(&new_session_a).await.unwrap(), &id).state,
        TransferState::Completed
    );
}

fn staging_of(id: &str, identity: Option<FileIdentity>) -> StagingFile {
    StagingFile {
        path: PrivatePath(format!("staging://{id}/o-{id}")),
        owner: format!("o-{id}"),
        identity,
    }
}

fn put_staged_task(f: &Fixture, id: &str, state: TransferState, bytes: u64, total: u64) {
    let mut task = sample_task(id, "A", total);
    task.state = state;
    task.transferred_bytes = bytes;
    let staging = staging_of(id, Some(sample_identity("staged")));
    f.fs.put_staging(
        &staging.path.0,
        &staging.owner,
        bytes,
        staging.identity.clone(),
    );
    task.staging = Some(staging);
    task.staging_state = StagingState::Owned;
    f.store.put_task(task);
}

fn set_commit_intent(f: &Fixture, id: &str, candidate: &str) {
    let mut task = f.store.task(&TransferId(id.into())).unwrap();
    let staging = task.staging.clone().unwrap();
    task.staging_state = StagingState::Committing;
    task.commit = Some(CommitIntent {
        candidate: candidate.into(),
        expected_size: task.total_bytes.unwrap(),
        source_path: staging.path.clone(),
        source_identity: staging.identity.clone(),
    });
    f.store.put_task(task);
}

#[tokio::test]
async fn crash_during_download_restores_paused_at_min_of_db_and_staging() {
    let f = Fixture::new();
    put_staged_task(&f, "t1", TransferState::Running, 65_536, 100_000);
    f.fs.put_staging(
        "staging://t1/o-t1",
        "o-t1",
        40_000,
        Some(sample_identity("staged")),
    );
    let session = f.login("A").await;
    let snapshot = f.service.snapshot(&session).await.unwrap();
    let view = view_of(&snapshot, &TransferId("t1".into()));
    assert_eq!(view.state, TransferState::Paused);
    assert_eq!(view.transferred_bytes, 40_000);

    f.remote
        .add_file("entry-t1", "t1.bin", EntryCategory::Other, 100_000);
    f.control(&session, ControlAction::Resume, &[TransferId("t1".into())])
        .await
        .unwrap();
    f.wait_state(&session, &TransferId("t1".into()), TransferState::Completed)
        .await;
    assert_eq!(
        f.remote.open_log.lock().unwrap().as_slice(),
        &[("entry-t1".into(), 40_000)]
    );
    assert_eq!(
        f.fs.final_entry(&format!("{DEST}/t1.bin")).unwrap().0,
        100_000
    );
}

#[tokio::test]
async fn crash_with_missing_staging_resets_progress_to_zero() {
    let f = Fixture::new();
    put_staged_task(&f, "t1", TransferState::Running, 65_536, 100_000);
    f.fs.remove_staging("staging://t1/o-t1");
    let session = f.login("A").await;
    let snapshot = f.service.snapshot(&session).await.unwrap();
    let view = view_of(&snapshot, &TransferId("t1".into()));
    assert_eq!(view.state, TransferState::Paused);
    assert_eq!(view.transferred_bytes, 0);
    let stored = f.store.task(&TransferId("t1".into())).unwrap();
    assert_eq!(stored.staging_state, StagingState::None);
    assert!(stored.staging.is_none());
}

#[tokio::test]
async fn crash_after_cross_volume_prepare_discards_the_orphan_temp() {
    let f = Fixture::new();
    put_staged_task(&f, "t1", TransferState::Running, 60_000, 100_000);
    f.fs.put_prepared(
        "prepared://o-t1",
        "o-t1",
        DEST,
        60_000,
        Some(sample_identity("staged")),
    );
    let session = f.login("A").await;
    let snapshot = f.service.snapshot(&session).await.unwrap();
    let view = view_of(&snapshot, &TransferId("t1".into()));
    assert_eq!(view.state, TransferState::Paused);
    assert_eq!(view.transferred_bytes, 60_000);
    assert_eq!(f.fs.prepared_count(), 0);
    assert_eq!(f.fs.staging_bytes("staging://t1/o-t1"), Some(60_000));
}

#[tokio::test]
async fn crash_during_commit_refinalizes_the_recorded_candidate() {
    let f = Fixture::new();
    put_staged_task(&f, "t1", TransferState::Running, 100_000, 100_000);
    set_commit_intent(&f, "t1", "t1.bin");
    let session = f.login("A").await;
    let snapshot = f.service.snapshot(&session).await.unwrap();
    let view = view_of(&snapshot, &TransferId("t1".into()));
    assert_eq!(view.state, TransferState::Completed);
    assert!(view.can_delete_local_file);
    assert_eq!(
        f.fs.final_entry(&format!("{DEST}/t1.bin")),
        Some((100_000, Some(sample_identity("staged"))))
    );
    assert_eq!(f.fs.staging_count(), 0);
    assert!(
        f.store
            .task(&TransferId("t1".into()))
            .unwrap()
            .completed_at_ms
            .is_some()
    );
}

#[tokio::test]
async fn crash_after_finalize_adopts_the_candidate_by_identity() {
    let f = Fixture::new();
    put_staged_task(&f, "t1", TransferState::Running, 100_000, 100_000);
    set_commit_intent(&f, "t1", "t1.bin");
    f.fs.put_final(
        &format!("{DEST}/t1.bin"),
        100_000,
        Some(sample_identity("staged")),
    );
    let session = f.login("A").await;
    let snapshot = f.service.snapshot(&session).await.unwrap();
    assert_eq!(
        view_of(&snapshot, &TransferId("t1".into())).state,
        TransferState::Completed
    );
    assert!(f.fs.finalize_log().is_empty());
    assert_eq!(f.fs.staging_count(), 0);
    assert_eq!(f.fs.file_count(), 1);
}

#[tokio::test]
async fn third_party_candidate_is_kept_and_the_commit_is_numbered_around_it() {
    let f = Fixture::new();
    put_staged_task(&f, "t1", TransferState::Running, 100_000, 100_000);
    set_commit_intent(&f, "t1", "t1.bin");
    let intruder = sample_identity("intruder");
    f.fs.put_final(&format!("{DEST}/t1.bin"), 5_000, Some(intruder.clone()));
    let session = f.login("A").await;
    let snapshot = f.service.snapshot(&session).await.unwrap();
    assert_eq!(
        view_of(&snapshot, &TransferId("t1".into())).state,
        TransferState::Completed
    );
    assert_eq!(
        f.fs.final_entry(&format!("{DEST}/t1.bin")),
        Some((5_000, Some(intruder)))
    );
    assert_eq!(
        f.fs.final_entry(&format!("{DEST}/t1(1).bin")),
        Some((100_000, Some(sample_identity("staged"))))
    );
}

#[tokio::test]
async fn numbered_intent_candidate_is_authoritative_on_recovery() {
    let f = Fixture::new();
    put_staged_task(&f, "t1", TransferState::Running, 100_000, 100_000);
    set_commit_intent(&f, "t1", "t1(2).bin");
    f.fs.put_final(
        &format!("{DEST}/t1(2).bin"),
        100_000,
        Some(sample_identity("staged")),
    );
    let session = f.login("A").await;
    let snapshot = f.service.snapshot(&session).await.unwrap();
    assert_eq!(
        view_of(&snapshot, &TransferId("t1".into())).state,
        TransferState::Completed
    );
    assert!(f.fs.finalize_log().is_empty());
    assert_eq!(f.fs.file_count(), 1);
}

#[tokio::test]
async fn commit_recovery_without_source_falls_back_to_paused() {
    let f = Fixture::new();
    put_staged_task(&f, "t1", TransferState::Running, 100_000, 100_000);
    set_commit_intent(&f, "t1", "t1.bin");
    f.fs.remove_staging("staging://t1/o-t1");
    let session = f.login("A").await;
    let snapshot = f.service.snapshot(&session).await.unwrap();
    let view = view_of(&snapshot, &TransferId("t1".into()));
    assert_eq!(view.state, TransferState::Paused);
    assert_eq!(view.transferred_bytes, 0);
    let stored = f.store.task(&TransferId("t1".into())).unwrap();
    assert!(stored.commit.is_none());
    assert_eq!(stored.staging_state, StagingState::None);
}

#[tokio::test]
async fn crash_with_completed_record_cleans_leftover_staging() {
    let f = Fixture::new();
    let mut task = sample_task("t1", "A", 100_000);
    task.state = TransferState::Completed;
    task.transferred_bytes = 100_000;
    task.completed_at_ms = Some(1_700_000_000_000);
    task.final_file = Some(FinalFile {
        path: PrivatePath(format!("{DEST}/t1.bin")),
        identity: Some(sample_identity("final")),
    });
    let staging = staging_of("t1", Some(sample_identity("staged")));
    f.fs.put_staging(
        &staging.path.0,
        &staging.owner,
        100_000,
        staging.identity.clone(),
    );
    task.staging = Some(staging);
    task.staging_state = StagingState::Owned;
    f.fs.put_final(
        &format!("{DEST}/t1.bin"),
        100_000,
        Some(sample_identity("final")),
    );
    f.store.put_task(task);

    let session = f.login("A").await;
    let snapshot = f.service.snapshot(&session).await.unwrap();
    assert_eq!(
        view_of(&snapshot, &TransferId("t1".into())).state,
        TransferState::Completed
    );
    assert_eq!(f.fs.staging_count(), 0);
    assert_eq!(f.fs.file_count(), 1);
}

#[tokio::test]
async fn removal_intent_crash_windows_settle_deterministically() {
    let f = Fixture::new();

    let mut interrupted = sample_task("r1", "A", 100_000);
    interrupted.state = TransferState::Paused;
    interrupted.removal_intent = true;
    let staging = staging_of("r1", None);
    f.fs.put_staging(&staging.path.0, &staging.owner, 40_000, None);
    f.fs.put_prepared("prepared://o-r1", "o-r1", DEST, 40_000, None);
    interrupted.staging = Some(staging);
    interrupted.staging_state = StagingState::Owned;
    f.store.put_task(interrupted);

    let mut missing = sample_task("r2", "A", 1_000);
    missing.state = TransferState::Completed;
    missing.removal_intent = true;
    missing.final_file = Some(FinalFile {
        path: PrivatePath(format!("{DEST}/r2.bin")),
        identity: Some(sample_identity("r2")),
    });
    f.store.put_task(missing);

    let mut replaced = sample_task("r3", "A", 1_000);
    replaced.state = TransferState::Completed;
    replaced.removal_intent = true;
    replaced.final_file = Some(FinalFile {
        path: PrivatePath(format!("{DEST}/r3.bin")),
        identity: Some(sample_identity("r3")),
    });
    f.fs.put_final(
        &format!("{DEST}/r3.bin"),
        2_000,
        Some(sample_identity("intruder")),
    );
    f.store.put_task(replaced);

    let mut intact = sample_task("r4", "A", 1_000);
    intact.state = TransferState::Completed;
    intact.removal_intent = true;
    intact.final_file = Some(FinalFile {
        path: PrivatePath(format!("{DEST}/r4.bin")),
        identity: Some(sample_identity("r4")),
    });
    f.fs.put_final(
        &format!("{DEST}/r4.bin"),
        1_000,
        Some(sample_identity("r4")),
    );
    f.store.put_task(intact);

    let session = f.login("A").await;
    let snapshot = f.service.snapshot(&session).await.unwrap();
    assert_eq!(snapshot.tasks.len(), 1);
    assert_eq!(snapshot.tasks[0].transfer_id, TransferId("r4".into()));
    for id in ["r1", "r2", "r3"] {
        assert_eq!(
            f.store.task(&TransferId(id.into())).unwrap().state,
            TransferState::Removed
        );
    }
    assert!(
        !f.store
            .task(&TransferId("r4".into()))
            .unwrap()
            .removal_intent
    );
    assert_eq!(f.fs.staging_count(), 0);
    assert_eq!(f.fs.prepared_count(), 0);
    assert_eq!(
        f.fs.final_entry(&format!("{DEST}/r3.bin")).unwrap().0,
        2_000
    );
    assert_eq!(
        f.fs.final_entry(&format!("{DEST}/r4.bin")).unwrap().0,
        1_000
    );
}

#[tokio::test]
async fn live_commit_numbers_around_an_existing_file_without_touching_it() {
    let f = Fixture::new();
    let intruder = sample_identity("intruder");
    f.fs.put_final(&format!("{DEST}/video.bin"), 5_000, Some(intruder.clone()));
    let session = f.login("A").await;
    f.remote
        .add_file("e1", "video.bin", EntryCategory::Video, 1_024);
    let outcome = f.enqueue(&session, "req-1", &["e1"]).await.unwrap();
    let id = outcome.accepted_transfer_ids[0].clone();
    f.wait_state(&session, &id, TransferState::Completed).await;
    assert_eq!(
        f.fs.final_entry(&format!("{DEST}/video.bin")),
        Some((5_000, Some(intruder)))
    );
    assert_eq!(
        f.fs.final_entry(&format!("{DEST}/video(1).bin")).unwrap().0,
        1_024
    );
    assert_eq!(
        f.fs.finalize_log(),
        vec![format!("{DEST}/video.bin"), format!("{DEST}/video(1).bin")]
    );
    assert_eq!(f.fs.staging_count(), 0);
}

#[tokio::test]
async fn live_cross_volume_commit_consumes_the_prepared_temp() {
    let f = Fixture::new();
    f.fs.set_cross_volume(true);
    let session = f.login("A").await;
    f.remote
        .add_file("e1", "video.bin", EntryCategory::Video, 2_048);
    let outcome = f.enqueue(&session, "req-1", &["e1"]).await.unwrap();
    f.wait_state(
        &session,
        &outcome.accepted_transfer_ids[0],
        TransferState::Completed,
    )
    .await;
    assert_eq!(f.fs.prepared_count(), 0);
    assert_eq!(f.fs.staging_count(), 0);
    assert_eq!(
        f.fs.final_entry(&format!("{DEST}/video.bin")).unwrap().0,
        2_048
    );
}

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
async fn delete_local_requires_a_verifiable_completed_identity() {
    let f = Fixture::new();
    f.fs.set_identity_unavailable(true);
    let session = f.login("A").await;
    f.remote
        .add_file("e1", "opaque.bin", EntryCategory::Other, 512);
    let outcome = f.enqueue(&session, "req-1", &["e1"]).await.unwrap();
    let id = outcome.accepted_transfer_ids[0].clone();
    let snapshot = f.wait_state(&session, &id, TransferState::Completed).await;
    assert!(!view_of(&snapshot, &id).can_delete_local_file);
    assert_eq!(
        f.service
            .remove(&session, vec![id.clone()], true)
            .await
            .err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(f.fs.file_count(), 1);
    f.service.remove(&session, vec![id], false).await.unwrap();
    assert_eq!(f.fs.file_count(), 1);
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

#[tokio::test]
async fn recovery_only_loads_the_active_account() {
    let f = Fixture::new();
    let mut a = sample_task("a1", "A", 100);
    a.state = TransferState::Paused;
    f.store.put_task(a);
    let mut b = sample_task("b1", "B", 100);
    b.state = TransferState::Paused;
    f.store.put_task(b);
    let session = f.login("A").await;
    let snapshot = f.service.snapshot(&session).await.unwrap();
    assert_eq!(snapshot.tasks.len(), 1);
    assert_eq!(snapshot.tasks[0].transfer_id, TransferId("a1".into()));
}

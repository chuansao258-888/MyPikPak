#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::{ACCOUNT, accepted_item, insert, open_store, request, task};
use mypikpak_core::transfers::ports::{StorageError, TransferStore};
use mypikpak_domain::transfers::{
    CommitIntent, FileIdentity, FinalFile, PrivatePath, StagingFile, StagingState, TransferId,
    TransferState,
};
use rusqlite::Connection;

fn staging(owner: &str) -> StagingFile {
    StagingFile {
        path: PrivatePath(format!("synthetic-staging/{owner}")),
        owner: owner.to_string(),
        identity: Some(FileIdentity {
            volume_serial: "vol-1".into(),
            file_index: format!("index-{owner}"),
        }),
    }
}

#[test]
fn staging_owner_is_unique() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    let record = request(
        "req-1",
        "digest-1",
        vec![accepted_item("e1", "t1"), accepted_item("e2", "t2")],
    );
    insert(
        &store,
        &record,
        &[task("t1", "req-1", "e1"), task("t2", "req-1", "e2")],
    );
    store
        .record_staging(&TransferId("t1".into()), &staging("owner-1"))
        .unwrap();
    assert_eq!(
        store.record_staging(&TransferId("t2".into()), &staging("owner-1")),
        Err(StorageError::Failed)
    );
    store
        .record_staging(&TransferId("t2".into()), &staging("owner-2"))
        .unwrap();
}

#[test]
fn staging_roundtrip_and_clear() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    insert(
        &store,
        &request("req-1", "digest-1", vec![accepted_item("e1", "t1")]),
        &[task("t1", "req-1", "e1")],
    );
    let id = TransferId("t1".into());
    store.record_staging(&id, &staging("owner-1")).unwrap();
    let loaded = &store.load_account(ACCOUNT).unwrap()[0];
    assert_eq!(loaded.staging_state, StagingState::Owned);
    assert_eq!(loaded.staging.as_ref().unwrap().owner, "owner-1");
    assert_eq!(
        loaded
            .staging
            .as_ref()
            .unwrap()
            .identity
            .as_ref()
            .unwrap()
            .file_index,
        "index-owner-1"
    );
    store.clear_staging(&id).unwrap();
    let loaded = &store.load_account(ACCOUNT).unwrap()[0];
    assert_eq!(loaded.staging_state, StagingState::Absent);
    assert!(loaded.staging.is_none());
}

#[test]
fn commit_intent_roundtrip_and_revert() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    insert(
        &store,
        &request("req-1", "digest-1", vec![accepted_item("e1", "t1")]),
        &[task("t1", "req-1", "e1")],
    );
    let id = TransferId("t1".into());
    store.record_staging(&id, &staging("owner-1")).unwrap();
    let intent = CommitIntent {
        candidate: "e1.bin".into(),
        expected_size: 1024,
        source_path: PrivatePath("synthetic-prepared/owner-1".into()),
        source_identity: Some(FileIdentity {
            volume_serial: "vol-2".into(),
            file_index: "index-prepared".into(),
        }),
    };
    store.record_commit_intent(&id, &intent).unwrap();
    let loaded = &store.load_account(ACCOUNT).unwrap()[0];
    assert_eq!(loaded.staging_state, StagingState::Committing);
    let commit = loaded.commit.as_ref().unwrap();
    assert_eq!(commit.candidate, "e1.bin");
    assert_eq!(commit.expected_size, 1024);
    assert_eq!(
        commit.source_identity.as_ref().unwrap().volume_serial,
        "vol-2"
    );
    store.clear_commit(&id).unwrap();
    let loaded = &store.load_account(ACCOUNT).unwrap()[0];
    assert_eq!(loaded.staging_state, StagingState::Owned);
    assert!(loaded.commit.is_none());
}

#[test]
fn committing_without_candidate_violates_check() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    let store = open_store(&dir);
    insert(
        &store,
        &request("req-1", "digest-1", vec![accepted_item("e1", "t1")]),
        &[task("t1", "req-1", "e1")],
    );
    drop(store);
    let conn = Connection::open(&path).unwrap();
    let result = conn.execute(
        "UPDATE transfers SET staging_state = 'committing' WHERE transfer_id = 't1'",
        [],
    );
    assert!(result.is_err());
}

#[test]
fn removal_intent_roundtrip_and_mark_removed_keeps_items() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    insert(
        &store,
        &request("req-1", "digest-1", vec![accepted_item("e1", "t1")]),
        &[task("t1", "req-1", "e1")],
    );
    let id = TransferId("t1".into());
    store.set_removal_intent(&id).unwrap();
    assert!(store.load_account(ACCOUNT).unwrap()[0].removal_intent);
    store.clear_intent(&id).unwrap();
    assert!(!store.load_account(ACCOUNT).unwrap()[0].removal_intent);

    store.set_removal_intent(&id).unwrap();
    store.record_staging(&id, &staging("owner-1")).unwrap();
    store.mark_removed(&id).unwrap();
    let loaded = &store.load_account(ACCOUNT).unwrap()[0];
    assert_eq!(loaded.state, TransferState::Removed);
    assert!(!loaded.removal_intent);
    assert!(loaded.staging.is_none());
    let record = store.find_request(ACCOUNT, "req-1").unwrap().unwrap();
    assert_eq!(record.items[0].transfer_id, Some(id));
}

#[test]
fn completed_record_keeps_staging_until_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    insert(
        &store,
        &request("req-1", "digest-1", vec![accepted_item("e1", "t1")]),
        &[task("t1", "req-1", "e1")],
    );
    let id = TransferId("t1".into());
    store.record_staging(&id, &staging("owner-1")).unwrap();
    store
        .mark_completed(
            &id,
            &FinalFile {
                path: PrivatePath("synthetic-destination/e1.bin".into()),
                identity: Some(FileIdentity {
                    volume_serial: "vol-1".into(),
                    file_index: "index-final".into(),
                }),
            },
        )
        .unwrap();
    let loaded = &store.load_account(ACCOUNT).unwrap()[0];
    assert_eq!(loaded.state, TransferState::Completed);
    assert!(loaded.completed_at_ms.is_some());
    assert_eq!(
        loaded
            .final_file
            .as_ref()
            .unwrap()
            .identity
            .as_ref()
            .unwrap()
            .file_index,
        "index-final"
    );
    assert!(
        loaded.staging.is_some(),
        "crash window 5 needs the staging record"
    );
    store.clear_staging(&id).unwrap();
    assert!(store.load_account(ACCOUNT).unwrap()[0].staging.is_none());
}

#[test]
fn checkpoint_beyond_total_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    insert(
        &store,
        &request("req-1", "digest-1", vec![accepted_item("e1", "t1")]),
        &[task("t1", "req-1", "e1")],
    );
    let id = TransferId("t1".into());
    store.checkpoint_progress(&id, 512).unwrap();
    assert_eq!(
        store.load_account(ACCOUNT).unwrap()[0].transferred_bytes,
        512
    );
    assert_eq!(
        store.checkpoint_progress(&id, 2048),
        Err(StorageError::Failed)
    );
    assert_eq!(
        store.load_account(ACCOUNT).unwrap()[0].transferred_bytes,
        512
    );
}

#[test]
fn reset_progress_and_source_identity_update() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    insert(
        &store,
        &request("req-1", "digest-1", vec![accepted_item("e1", "t1")]),
        &[task("t1", "req-1", "e1")],
    );
    let id = TransferId("t1".into());
    store.record_staging(&id, &staging("owner-1")).unwrap();
    store.checkpoint_progress(&id, 512).unwrap();
    store.reset_progress(&id).unwrap();
    let loaded = &store.load_account(ACCOUNT).unwrap()[0];
    assert_eq!(loaded.transferred_bytes, 0);
    assert_eq!(loaded.staging_state, StagingState::None);
    assert!(loaded.staging.is_none());
    store
        .set_source_metadata(&id, "identity-new", 1024)
        .unwrap();
    assert_eq!(
        store.load_account(ACCOUNT).unwrap()[0].source_identity,
        "identity-new"
    );
}

#[test]
fn save_task_state_updates_state_error_and_progress() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    insert(
        &store,
        &request("req-1", "digest-1", vec![accepted_item("e1", "t1")]),
        &[task("t1", "req-1", "e1")],
    );
    let id = TransferId("t1".into());
    store
        .save_task_state(
            &id,
            TransferState::Failed,
            Some("network_failed"),
            Some(256),
        )
        .unwrap();
    let loaded = &store.load_account(ACCOUNT).unwrap()[0];
    assert_eq!(loaded.state, TransferState::Failed);
    assert_eq!(loaded.error_code.as_deref(), Some("network_failed"));
    assert_eq!(loaded.transferred_bytes, 256);
    store
        .save_task_state(&id, TransferState::Queued, None, None)
        .unwrap();
    let loaded = &store.load_account(ACCOUNT).unwrap()[0];
    assert_eq!(loaded.state, TransferState::Queued);
    assert!(loaded.error_code.is_none());
    assert_eq!(loaded.transferred_bytes, 256);
    assert_eq!(
        store.save_task_state(
            &TransferId("missing".into()),
            TransferState::Paused,
            None,
            None
        ),
        Err(StorageError::Failed)
    );
}

#[test]
fn save_task_states_commits_all_rows_or_none() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    insert(
        &store,
        &request(
            "req-1",
            "digest-1",
            vec![accepted_item("e1", "t1"), accepted_item("e2", "t2")],
        ),
        &[task("t1", "req-1", "e1"), task("t2", "req-1", "e2")],
    );
    let t1 = TransferId("t1".into());
    let t2 = TransferId("t2".into());
    store
        .save_task_states(&[
            (t1.clone(), TransferState::Paused, None, None),
            (t2.clone(), TransferState::Paused, None, None),
        ])
        .unwrap();
    assert!(
        store
            .load_account(ACCOUNT)
            .unwrap()
            .iter()
            .all(|task| task.state == TransferState::Paused)
    );

    let missing = TransferId("missing".into());
    assert_eq!(
        store.save_task_states(&[
            (t1.clone(), TransferState::Queued, None, None),
            (missing, TransferState::Queued, None, None),
        ]),
        Err(StorageError::Failed)
    );
    assert!(
        store
            .load_account(ACCOUNT)
            .unwrap()
            .iter()
            .all(|task| task.state == TransferState::Paused)
    );
}

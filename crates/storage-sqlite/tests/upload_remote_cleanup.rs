#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "common/uploads.rs"]
mod uploads;

use mypikpak_core::transfers::ports::{StorageError, TransferStore, UploadRemoteCleanup};
use mypikpak_domain::transfers::{OperationId, TransferId, TransferState, UploadTaskRecord};
use mypikpak_storage_sqlite::SqliteTransferStore;
use uploads::{admit, record};

/// A running upload of `account` that has its server task and placeholder.
fn running(store: &SqliteTransferStore, account: &str, id: &str) -> UploadTaskRecord {
    let mut task = admit(
        store,
        UploadTaskRecord {
            transfer_id: TransferId(id.into()),
            account: account.into(),
            request_id: format!("req-{id}"),
            operation: OperationId(format!("op-{id}")),
            ..record()
        },
    );
    task.state = TransferState::Running;
    task.attempt = 1;
    task.remote_task_id = Some(format!("task-{id}"));
    task.remote_file_id = Some(format!("file-{id}"));
    store.save_upload(&task, TransferState::Queued, 0).unwrap();
    task
}

/// The removed row (without its remote ids) and the marker that keeps them.
fn removed(task: &UploadTaskRecord) -> (UploadTaskRecord, UploadRemoteCleanup) {
    let cleanup = UploadRemoteCleanup {
        transfer_id: task.transfer_id.clone(),
        account: task.account.clone(),
        remote_task_id: task.remote_task_id.clone().unwrap(),
        remote_file_id: task.remote_file_id.clone().unwrap(),
        task_delete_sent: false,
        unanswered_starts: 0,
    };
    let row = UploadTaskRecord {
        state: TransferState::Removed,
        remote_task_id: None,
        remote_file_id: None,
        ..task.clone()
    };
    (row, cleanup)
}

fn remove(store: &SqliteTransferStore, task: &UploadTaskRecord) -> UploadRemoteCleanup {
    let (row, cleanup) = removed(task);
    store
        .save_removed_upload(&row, TransferState::Running, 1, &cleanup)
        .unwrap();
    cleanup
}

#[test]
fn upload_remote_cleanups_load_clear_and_isolate_accounts() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("upload-cleanup.sqlite")).unwrap();
    assert!(store.load_upload_remote_cleanups("a").unwrap().is_empty());

    let first = remove(&store, &running(&store, "a", "t-1"));
    let second = remove(&store, &running(&store, "b", "t-2"));
    assert_eq!(
        store.load_upload_remote_cleanups("a").unwrap(),
        vec![first.clone()]
    );
    assert_eq!(
        store.load_upload_remote_cleanups("b").unwrap(),
        vec![second.clone()]
    );

    store
        .clear_upload_remote_cleanup(&first.transfer_id)
        .unwrap();
    assert!(store.load_upload_remote_cleanups("a").unwrap().is_empty());
    assert_eq!(
        store.load_upload_remote_cleanups("b").unwrap(),
        vec![second]
    );
}

/// K1: the mark survives a restart and touches only its own cleanup.
#[test]
fn lc35_k1_task_delete_mark_is_durable_and_needs_an_open_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("upload-cleanup.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let marked = remove(&store, &running(&store, "a", "t-1"));
    let other = remove(&store, &running(&store, "a", "t-2"));
    store
        .mark_upload_cleanup_task_sent(&marked.transfer_id)
        .unwrap();
    drop(store);

    let store = SqliteTransferStore::open(&path).unwrap();
    assert_eq!(
        store.load_upload_remote_cleanups("a").unwrap(),
        vec![
            UploadRemoteCleanup {
                task_delete_sent: true,
                ..marked
            },
            other
        ]
    );
    assert_eq!(
        store.mark_upload_cleanup_task_sent(&TransferId("closed".into())),
        Err(StorageError::Failed),
        "without an open cleanup the task delete must not go out"
    );
}

/// S8: the count survives a restart and touches only its own cleanup.
#[test]
fn lc35_s8_unanswered_starts_are_counted_in_the_marker() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("upload-cleanup.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let counted = remove(&store, &running(&store, "a", "t-1"));
    let other = remove(&store, &running(&store, "a", "t-2"));
    for _ in 0..2 {
        store
            .bump_unanswered_upload_cleanup(&counted.transfer_id)
            .unwrap();
    }
    drop(store);

    let store = SqliteTransferStore::open(&path).unwrap();
    assert_eq!(
        store.load_upload_remote_cleanups("a").unwrap(),
        vec![
            UploadRemoteCleanup {
                unanswered_starts: 2,
                ..counted
            },
            other
        ]
    );
    assert_eq!(
        store.bump_unanswered_upload_cleanup(&TransferId("closed".into())),
        Err(StorageError::Failed)
    );
}

/// K3: a stop between the row and its marker is impossible, because they are
/// one transaction: when one write fails, neither is there.
#[test]
fn lc35_k3_removed_row_and_marker_are_one_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("upload-cleanup.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let task = running(&store, "a", "t-1");
    let (row, cleanup) = removed(&task);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let stored = || -> (String, Option<String>, Option<String>) {
        conn.query_row(
            "SELECT state, remote_task_id, remote_file_id FROM upload_tasks WHERE upload_id = 't-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
    };
    let before = stored();
    assert_eq!(
        before,
        (
            "running".into(),
            Some("task-t-1".into()),
            Some("file-t-1".into())
        )
    );
    conn.execute_batch(
        "CREATE TRIGGER stop_marker BEFORE INSERT ON upload_remote_cleanups \
         BEGIN SELECT RAISE(ABORT, 'stop'); END;",
    )
    .unwrap();
    assert_eq!(
        store.save_removed_upload(&row, TransferState::Running, 1, &cleanup),
        Err(StorageError::Failed)
    );
    assert_eq!(stored(), before, "no removed row without its marker");
    conn.execute_batch("DROP TRIGGER stop_marker;").unwrap();

    assert_eq!(
        store.save_removed_upload(&row, TransferState::Running, 7, &cleanup),
        Err(StorageError::Failed),
        "another attempt owns the row"
    );
    assert_eq!(stored(), before);
    assert!(
        store.load_upload_remote_cleanups("a").unwrap().is_empty(),
        "no marker without its removed row"
    );

    store
        .save_removed_upload(&row, TransferState::Running, 1, &cleanup)
        .unwrap();
    assert_eq!(stored(), ("removed".into(), None, None));
    assert_eq!(
        store.load_upload_remote_cleanups("a").unwrap(),
        vec![cleanup]
    );
}

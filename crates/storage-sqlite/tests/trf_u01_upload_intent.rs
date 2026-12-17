#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::transfers::ports::TransferStore;
use mypikpak_domain::transfers::{
    OperationId, PrivatePath, SourceFingerprint, SourceGrantId, TransferId, TransferRequestRecord,
    TransferState, UploadAdmission, UploadAdmissionItem, UploadCandidate, UploadCandidateKind,
    UploadId, UploadReceipt, UploadTaskRecord,
};
use mypikpak_storage_sqlite::{
    SqliteTransferStore,
    migrations::{self, MIGRATIONS},
};
use rusqlite::Connection;

fn record() -> UploadTaskRecord {
    UploadTaskRecord {
        transfer_id: TransferId("up-intent".into()),
        account: "acct".into(),
        request_id: "req".into(),
        item_key: "g1:0".into(),
        grant_id: SourceGrantId("g1".into()),
        source: PrivatePath("private-source".into()),
        fingerprint: SourceFingerprint {
            size_bytes: 4 * 65536,
            modified_at_unix_ms: 1,
            identity: Some("identity".into()),
            content_hash: None,
        },
        target: None,
        target_label: "Root".into(),
        relative_dir: String::new(),
        name: "file.bin".into(),
        operation: OperationId("op-intent".into()),
        state: TransferState::Queued,
        bytes: 0,
        attempt: 0,
        error: None,
        created_at: 1,
        completed_at: None,
        receipt: None,
        needs_reprobe: false,
        create_issued: false,
        remote_file_id: None,
        remote_task_id: None,
    }
}

fn admitted(store: &SqliteTransferStore) -> UploadTaskRecord {
    let task = record();
    let header = TransferRequestRecord {
        account_scope: task.account.clone(),
        request_id: task.request_id.clone(),
        request_digest: "digest".into(),
        created_at_ms: 1,
        items: Vec::new(),
    };
    let admission = UploadAdmission {
        request_id: header.request_id.clone(),
        expanded_file_count: 1,
        empty_directory_count: 0,
        items: vec![UploadAdmissionItem {
            candidate: UploadCandidate {
                source_grant_id: task.grant_id.clone(),
                kind: UploadCandidateKind::File,
                display_name: task.name.clone(),
                relative_dir: task.relative_dir.clone(),
                file_count: 1,
                total_bytes: task.fingerprint.size_bytes,
            },
            upload_id: Some(UploadId(task.transfer_id.0.clone())),
            error_code: None,
            empty_directory: false,
        }],
    };
    store
        .admit_upload(&header, &admission, std::slice::from_ref(&task))
        .unwrap();
    task
}

#[test]
fn migration_0010_is_pinned_after_0009() {
    // TRF-D02 added 0011, so 0010 is no longer the last entry; the pinned
    // ordering (0010 directly after 0009, with that SQL) is what must hold.
    let at = MIGRATIONS
        .iter()
        .position(|entry| entry.version == 10)
        .expect("migration 0010 is present");
    assert_eq!(MIGRATIONS[at - 1].version, 9);
    assert_eq!(
        migrations::checksum(MIGRATIONS[at].sql),
        migrations::checksum(include_str!("../migrations/0010_upload_create_intent.sql"))
    );
}

#[test]
fn create_intent_columns_apply_on_a_populated_database_idempotently() {
    let mut db = Connection::open_in_memory().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    migrations::apply(&mut db, &MIGRATIONS[..9]).unwrap();
    db.execute("INSERT INTO transfer_requests VALUES ('a','r','d',1)", [])
        .unwrap();
    db.execute(
        "INSERT INTO cloud_operation_ledger(account_scope,operation_id,kind,request_id,operation_key,request_digest,status,attempts,created_at,updated_at)
         VALUES ('a','op-1','upload','r','k1','d','pending',0,1,1)",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO upload_tasks(upload_id,account_scope,request_id,item_key,source_grant_id,source_path,target_label,source_size,source_modified_at,display_name,total_bytes,state,operation_id,created_at,updated_at)
         VALUES ('up-1','a','r','k1','g1','/tmp/a','Root',64,1,'a.bin',64,'queued','op-1',1,1)",
        [],
    )
    .unwrap();
    for _ in 0..2 {
        migrations::apply(&mut db, MIGRATIONS).unwrap();
    }
    let (issued, file_id, task_id): (i64, Option<String>, Option<String>) = db
        .query_row(
            "SELECT create_issued, remote_file_id, remote_task_id FROM upload_tasks WHERE upload_id='up-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((issued, file_id, task_id), (0, None, None));
    // The column is boolean-fenced like `needs_reprobe`.
    assert!(
        db.execute(
            "UPDATE upload_tasks SET create_issued = 2 WHERE upload_id='up-1'",
            [],
        )
        .is_err()
    );
}

#[test]
fn create_intent_and_remote_refs_round_trip_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("intent.sqlite");
    let mut store = SqliteTransferStore::open(&path).unwrap();
    let mut task = admitted(&store);

    task.state = TransferState::Running;
    task.attempt = 1;
    store.save_upload(&task, TransferState::Queued, 0).unwrap();

    // TRF-U01: the intent, then the references the create returned.
    task.create_issued = true;
    store.save_upload(&task, TransferState::Running, 1).unwrap();
    task.remote_file_id = Some("entry-1".into());
    task.remote_task_id = Some("task-1".into());
    store.save_upload(&task, TransferState::Running, 1).unwrap();
    drop(store);

    store = SqliteTransferStore::open(&path).unwrap();
    let loaded = store
        .load_uploads("acct")
        .unwrap()
        .into_iter()
        .next()
        .expect("reloaded upload");
    assert!(loaded.create_issued);
    assert_eq!(loaded.remote_file_id.as_deref(), Some("entry-1"));
    assert_eq!(loaded.remote_task_id.as_deref(), Some("task-1"));

    // An instant-hit receipt has its own columns and survives the reload.
    task.receipt = Some(UploadReceipt {
        remote_entry_id: mypikpak_domain::drive::EntryId("entry-1".into()),
        final_name: "file.bin".into(),
    });
    store.save_upload(&task, TransferState::Running, 1).unwrap();
    drop(store);

    store = SqliteTransferStore::open(&path).unwrap();
    let loaded = store
        .load_uploads("acct")
        .unwrap()
        .into_iter()
        .next()
        .expect("reloaded upload");
    assert_eq!(
        loaded
            .receipt
            .as_ref()
            .map(|receipt| receipt.final_name.clone()),
        Some("file.bin".into())
    );
    assert!(loaded.create_issued);
    assert_eq!(loaded.remote_file_id.as_deref(), Some("entry-1"));
}

/// TRF-U03: `record_upload_multipart_part` stores the caller's confirmed-parts
/// total (clamped to the file size) verbatim; a stored larger value is never a
/// floor.
#[test]
fn multipart_part_total_is_persisted_without_a_max() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("parts.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let mut task = admitted(&store);
    let id = task.transfer_id.clone();
    task.state = TransferState::Running;
    task.attempt = 1;
    store.save_upload(&task, TransferState::Queued, 0).unwrap();
    store
        .save_upload_multipart_session(&id, "uid-1", "entry-1", 65536)
        .unwrap();

    store
        .record_upload_multipart_part(&id, 1, "\"etag-1\"", 65536)
        .unwrap();
    assert_eq!(part_total(&store, &id), 65536);
    store
        .record_upload_multipart_part(&id, 2, "\"etag-2\"", 131072)
        .unwrap();
    assert_eq!(part_total(&store, &id), 131072);
    // A restarted session re-acks from scratch: the row follows it down.
    store
        .record_upload_multipart_part(&id, 1, "\"etag-1b\"", 65536)
        .unwrap();
    assert_eq!(part_total(&store, &id), 65536);
}

fn part_total(store: &SqliteTransferStore, id: &TransferId) -> u64 {
    store
        .load_uploads("acct")
        .unwrap()
        .into_iter()
        .find(|record| record.transfer_id == *id)
        .expect("upload row")
        .bytes
}

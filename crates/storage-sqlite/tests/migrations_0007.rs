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
    TransferState, UploadAdmission, UploadTaskRecord,
};
use mypikpak_storage_sqlite::{
    SqliteTransferStore,
    migrations::{self, MIGRATIONS, Migration},
};
use rusqlite::Connection;

#[test]
fn migration_0007_checksum_is_fixed() {
    let expected = migrations::checksum(include_str!(
        "../migrations/0007_upload_multipart_checkpoints.sql"
    ));
    assert_eq!(migrations::checksum(MIGRATIONS[6].sql), expected);
    assert_eq!(MIGRATIONS[6].version, 7);
}

#[test]
fn migration_0007_applies_on_a_populated_0005_database_idempotently() {
    let mut db = Connection::open_in_memory().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    migrations::apply(&mut db, &MIGRATIONS[..6]).unwrap();
    db.execute("INSERT INTO transfer_requests VALUES ('a','r','d',1)", [])
        .unwrap();
    for _ in 0..2 {
        migrations::apply(&mut db, &MIGRATIONS[..7]).unwrap();
    }
    assert_eq!(
        db.query_row("SELECT MAX(version) FROM schema_migrations", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        7
    );
    assert_eq!(
        db.query_row("SELECT request_id FROM transfer_requests", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "r"
    );
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM upload_multipart_checkpoints",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM upload_multipart_done_parts",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn tampered_0007_is_rejected() {
    let mut db = Connection::open_in_memory().unwrap();
    migrations::apply(&mut db, MIGRATIONS).unwrap();
    let tampered: &'static str = Box::leak(
        MIGRATIONS[6]
            .sql
            .replace(
                "upload_multipart_checkpoints",
                "upload_multipart_checkp0ints",
            )
            .into_boxed_str(),
    );
    let broken = [
        Migration {
            version: 1,
            sql: MIGRATIONS[0].sql,
        },
        Migration {
            version: 2,
            sql: MIGRATIONS[1].sql,
        },
        Migration {
            version: 3,
            sql: MIGRATIONS[2].sql,
        },
        Migration {
            version: 4,
            sql: MIGRATIONS[3].sql,
        },
        Migration {
            version: 5,
            sql: MIGRATIONS[4].sql,
        },
        Migration {
            version: 6,
            sql: MIGRATIONS[5].sql,
        },
        Migration {
            version: 7,
            sql: tampered,
        },
    ];
    assert!(migrations::apply(&mut db, &broken).is_err());
}

#[test]
fn check_constraints_reject_invalid_part_bytes_and_part_numbers() {
    let mut db = Connection::open_in_memory().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    migrations::apply(&mut db, MIGRATIONS).unwrap();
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
         VALUES ('up-1','a','r','k1','g1','/tmp/a','Root',100,1,'a.bin',100,'queued','op-1',1,1)",
        [],
    )
    .unwrap();

    assert!(
        db.execute(
            "INSERT INTO upload_multipart_checkpoints VALUES ('up-1','uid-1','rf-1',0,1)",
            [],
        )
        .is_err()
    );
    assert!(
        db.execute(
            "INSERT INTO upload_multipart_checkpoints VALUES ('up-1','uid-1','rf-1',8388608,1)",
            [],
        )
        .is_ok()
    );
    assert!(
        db.execute(
            "INSERT INTO upload_multipart_done_parts VALUES ('up-1', 0, '\"e0\"')",
            [],
        )
        .is_err()
    );
    assert!(
        db.execute(
            "INSERT INTO upload_multipart_done_parts VALUES ('up-1', 10001, '\"e1\"')",
            [],
        )
        .is_err()
    );
    assert!(
        db.execute(
            "INSERT INTO upload_multipart_done_parts VALUES ('up-1', 1, '\"e1\"')",
            [],
        )
        .is_ok()
    );
}

#[test]
fn multipart_checkpoint_round_trip_and_clear() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cp.sqlite3");
    let store = SqliteTransferStore::open(&path).unwrap();
    let transfer_id = TransferId("up-1".into());

    let header = TransferRequestRecord {
        account_scope: "acct".into(),
        request_id: "req-1".into(),
        request_digest: "digest-1".into(),
        created_at_ms: 100,
        items: vec![],
    };
    let admission = UploadAdmission {
        request_id: "req-1".into(),
        expanded_file_count: 1,
        empty_directory_count: 0,
        items: vec![],
    };
    let task = UploadTaskRecord {
        transfer_id: transfer_id.clone(),
        account: "acct".into(),
        item_key: "item-1".into(),
        grant_id: SourceGrantId("grant-1".into()),
        source: PrivatePath("/tmp/file.bin".into()),
        fingerprint: SourceFingerprint {
            size_bytes: 32 * 1024 * 1024,
            modified_at_unix_ms: 123,
            identity: Some("id-1".into()),
            content_hash: None,
        },
        target: None,
        target_label: "Root".into(),
        relative_dir: String::new(),
        name: "file.bin".into(),
        operation: OperationId("op-1".into()),
        state: TransferState::Queued,
        bytes: 0,
        attempt: 0,
        error: None,
        receipt: None,
        created_at: 100,
        completed_at: None,
        needs_reprobe: false,
        create_issued: false,
        remote_file_id: None,
        remote_task_id: None,
        request_id: "req-1".into(),
    };
    store.admit_upload(&header, &admission, &[task]).unwrap();

    assert_eq!(
        store
            .load_upload_multipart_checkpoint(&transfer_id)
            .unwrap(),
        None
    );

    store
        .save_upload_multipart_session(&transfer_id, "uid-1", "rf-1", 8 * 1024 * 1024)
        .unwrap();
    // Record out of order: part 3 then part 1.
    store
        .record_upload_multipart_part(&transfer_id, 3, "\"etag-3\"", 8 * 1024 * 1024)
        .unwrap();
    store
        .record_upload_multipart_part(&transfer_id, 1, "\"etag-1\"", 16 * 1024 * 1024)
        .unwrap();

    let cp = store
        .load_upload_multipart_checkpoint(&transfer_id)
        .unwrap()
        .expect("checkpoint should exist");
    assert_eq!(cp.transfer_id, transfer_id);
    assert_eq!(cp.upload_id, "uid-1");
    assert_eq!(cp.remote_file_id, "rf-1");
    assert_eq!(cp.part_bytes, 8 * 1024 * 1024);
    assert_eq!(
        cp.done_parts
            .iter()
            .map(|p| (p.part_number, p.etag.as_str()))
            .collect::<Vec<_>>(),
        vec![(1, "\"etag-1\""), (3, "\"etag-3\"")]
    );

    // Clearing removes both checkpoint and done parts.
    store
        .clear_upload_multipart_checkpoint(&transfer_id)
        .unwrap();
    assert_eq!(
        store
            .load_upload_multipart_checkpoint(&transfer_id)
            .unwrap(),
        None
    );
}

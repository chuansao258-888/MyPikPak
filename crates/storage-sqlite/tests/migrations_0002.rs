#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::transfers::ports::StorageError;
use mypikpak_storage_sqlite::migrations::{self, MIGRATIONS, Migration};
use rusqlite::Connection;

#[test]
fn appends_0002_to_a_populated_0001_database() {
    let mut db = Connection::open_in_memory().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    migrations::apply(&mut db, &MIGRATIONS[..1]).unwrap();
    db.execute(
        "INSERT INTO transfer_requests VALUES ('test-account','download','digest',1)",
        [],
    )
    .unwrap();
    let expected_names = [
        "cloud_operation_ledger",
        "upload_request_items",
        "upload_tasks",
    ];
    for _ in 0..2 {
        migrations::apply(&mut db, MIGRATIONS).unwrap();
        let version: u32 = db
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(version, MIGRATIONS.last().unwrap().version as u32);
        for name in expected_names {
            let count: u32 = db
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    [name],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, 1);
        }
    }
    assert_eq!(
        db.query_row("SELECT request_id FROM transfer_requests", [], |row| row
            .get::<_, String>(
            0
        ))
        .unwrap(),
        "download"
    );
    assert!(db.execute("INSERT INTO cloud_operation_ledger (account_scope,operation_id,kind,request_id,operation_key,
        request_digest,status,created_at,updated_at) VALUES ('a','o','upload','r','k','d','completed',1,1)", []).is_err());
    assert!(db.execute("INSERT INTO upload_request_items VALUES ('a','missing','i','g','empty_directory',NULL,NULL,
        'Folder','','directory',0,0,0,1)", []).is_err());
}

#[test]
fn failed_0002_rolls_back_all_its_objects() {
    let mut db = Connection::open_in_memory().unwrap();
    let broken = format!("{} CREATE TABLE malformed(", MIGRATIONS[1].sql);
    let broken = Box::leak(broken.into_boxed_str());
    let migrations = [
        Migration {
            version: 1,
            sql: MIGRATIONS[0].sql,
        },
        Migration {
            version: 2,
            sql: broken,
        },
    ];
    assert_eq!(
        migrations::apply(&mut db, &migrations),
        Err(StorageError::MigrationFailed)
    );
    let survivors: u32 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
        WHERE type='table' AND (name LIKE 'upload_%' OR name='cloud_operation_ledger')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(survivors, 0);
    migrations::apply(&mut db, MIGRATIONS).unwrap();
}

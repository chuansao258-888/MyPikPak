#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::transfers::ports::StorageError;
use mypikpak_storage_sqlite::{SqliteTransferStore, migrations};
use rusqlite::Connection;

const MIGRATION_0001_CHECKSUM: &str = "a29065387a977d0d";
const MIGRATION_0002_CHECKSUM: &str = "9e3373bf4aa87c93";
const MIGRATION_0004_CHECKSUM: &str = "dfd3d9fd96198d08";
const MIGRATION_0005_CHECKSUM: &str = "5cc5423006674836";

#[test]
fn checksum_of_0001_is_fixed() {
    assert_eq!(
        migrations::checksum(migrations::MIGRATIONS[0].sql),
        MIGRATION_0001_CHECKSUM
    );
}

#[test]
fn migrations_apply_in_order_and_are_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    {
        let store = SqliteTransferStore::open(&path).unwrap();
        store.health().unwrap();
    }
    {
        let store = SqliteTransferStore::open(&path).unwrap();
        store.health().unwrap();
    }
    let conn = Connection::open(&path).unwrap();
    let rows: Vec<(i64, String)> = conn
        .prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            (1, MIGRATION_0001_CHECKSUM.to_string()),
            (2, MIGRATION_0002_CHECKSUM.to_string()),
            (3, migrations::checksum(migrations::MIGRATIONS[2].sql)),
            (4, MIGRATION_0004_CHECKSUM.to_string()),
            (5, MIGRATION_0005_CHECKSUM.to_string()),
            (6, migrations::checksum(migrations::MIGRATIONS[5].sql)),
            (7, migrations::checksum(migrations::MIGRATIONS[6].sql)),
            (8, migrations::checksum(migrations::MIGRATIONS[7].sql)),
            (9, migrations::checksum(migrations::MIGRATIONS[8].sql)),
            (10, migrations::checksum(migrations::MIGRATIONS[9].sql)),
            (11, migrations::checksum(migrations::MIGRATIONS[10].sql)),
            (12, migrations::checksum(migrations::MIGRATIONS[11].sql)),
            (13, migrations::checksum(migrations::MIGRATIONS[12].sql)),
            (14, migrations::checksum(migrations::MIGRATIONS[13].sql)),
            (15, migrations::checksum(migrations::MIGRATIONS[14].sql)),
            (16, migrations::checksum(migrations::MIGRATIONS[15].sql)),
            (17, migrations::checksum(migrations::MIGRATIONS[16].sql)),
            (18, migrations::checksum(migrations::MIGRATIONS[17].sql)),
            (19, migrations::checksum(migrations::MIGRATIONS[18].sql)),
            (20, migrations::checksum(migrations::MIGRATIONS[19].sql)),
            (21, migrations::checksum(migrations::MIGRATIONS[20].sql)),
            (22, migrations::checksum(migrations::MIGRATIONS[21].sql)),
            (23, migrations::checksum(migrations::MIGRATIONS[22].sql)),
            (24, migrations::checksum(migrations::MIGRATIONS[23].sql)),
            (25, migrations::checksum(migrations::MIGRATIONS[24].sql)),
            (26, migrations::checksum(migrations::MIGRATIONS[25].sql)),
            (27, migrations::checksum(migrations::MIGRATIONS[26].sql)),
            (28, migrations::checksum(migrations::MIGRATIONS[27].sql)),
            (29, migrations::checksum(migrations::MIGRATIONS[28].sql)),
            (30, migrations::checksum(migrations::MIGRATIONS[29].sql)),
            (31, migrations::checksum(migrations::MIGRATIONS[30].sql)),
            (32, migrations::checksum(migrations::MIGRATIONS[31].sql)),
            (33, migrations::checksum(migrations::MIGRATIONS[32].sql)),
            (34, migrations::checksum(migrations::MIGRATIONS[33].sql)),
            (35, migrations::checksum(migrations::MIGRATIONS[34].sql)),
            (36, migrations::checksum(migrations::MIGRATIONS[35].sql)),
            (37, migrations::checksum(migrations::MIGRATIONS[36].sql)),
            (38, migrations::checksum(migrations::MIGRATIONS[37].sql)),
            (39, migrations::checksum(migrations::MIGRATIONS[38].sql)),
            (40, migrations::checksum(migrations::MIGRATIONS[39].sql)),
            (41, migrations::checksum(migrations::MIGRATIONS[40].sql)),
        ]
    );
}

/// A database that applied 32 before 31 existed accepts 31 on the next start:
/// `apply` matches by number.
#[test]
fn lup_merge_0031_inserts_before_applied_0032() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = Connection::open(dir.path().join("merge.sqlite3")).unwrap();
    let early: Vec<migrations::Migration> = migrations::MIGRATIONS
        .iter()
        .filter(|m| m.version <= 32 && m.version != 31)
        .map(|m| migrations::Migration {
            version: m.version,
            sql: m.sql,
        })
        .collect();
    migrations::apply(&mut conn, &early).unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    let versions: Vec<i64> = conn
        .prepare("SELECT version FROM schema_migrations ORDER BY version")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(versions.last(), Some(&41));
    assert!(versions.contains(&32));
    assert!(versions.contains(&31));
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
}

#[test]
fn dup_01_migration_adds_column_and_index() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, &migrations::MIGRATIONS[..19]).unwrap();
    conn.execute_batch(
        "INSERT INTO search_index_generations(account_scope, generation, state, started_at)
         VALUES ('a', 1, 'active', 0);
         INSERT INTO search_index_entries(account_scope, generation, entry_id, display_name,
             folded_name, entry_kind, category, size_bytes)
         VALUES ('a', 1, 'old', 'old', 'old', 'file', 'doc', 10);",
    )
    .unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    let hash: Option<String> = conn
        .query_row(
            "SELECT content_hash FROM search_index_entries WHERE entry_id = 'old'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hash, None);
    let indexed = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='index' AND name='idx_search_entries_content_hash'",
            [],
            |_| Ok(()),
        )
        .is_ok();
    assert!(indexed);
}

#[test]
fn tampered_checksum_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    drop(SqliteTransferStore::open(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE schema_migrations SET checksum = 'deadbeefdeadbeef' WHERE version = 1",
        [],
    )
    .unwrap();
    drop(conn);
    assert_eq!(
        SqliteTransferStore::open(&path).err(),
        Some(StorageError::MigrationFailed)
    );
}

#[test]
fn database_newer_than_program_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    drop(SqliteTransferStore::open(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO schema_migrations(version, checksum, applied_at) VALUES (99, 'x', 0)",
        [],
    )
    .unwrap();
    drop(conn);
    assert_eq!(
        SqliteTransferStore::open(&path).err(),
        Some(StorageError::MigrationFailed)
    );
}

#[test]
fn version_gap_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    drop(SqliteTransferStore::open(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE schema_migrations SET version = 99 WHERE version = 1",
        [],
    )
    .unwrap();
    drop(conn);
    assert_eq!(
        SqliteTransferStore::open(&path).err(),
        Some(StorageError::MigrationFailed)
    );
}

#[test]
fn failed_migration_rolls_back_completely() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.sqlite3");
    let mut conn = Connection::open(&path).unwrap();
    let broken = [migrations::Migration {
        version: 1,
        sql: "CREATE TABLE partial_table(x); CREATE TABLE broken(",
    }];
    assert_eq!(
        migrations::apply(&mut conn, &broken),
        Err(StorageError::MigrationFailed)
    );
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'partial_table'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    let applied: i64 = conn
        .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(applied, 0);
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
}

#[test]
fn duplicate_migration_versions_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = Connection::open(dir.path().join("dup.sqlite3")).unwrap();
    let duplicated = [
        migrations::Migration {
            version: 1,
            sql: "SELECT 1",
        },
        migrations::Migration {
            version: 1,
            sql: "SELECT 1",
        },
    ];
    assert_eq!(
        migrations::apply(&mut conn, &duplicated),
        Err(StorageError::MigrationFailed)
    );
}

#[test]
fn journal_mode_is_wal_and_foreign_keys_enforced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    let store = SqliteTransferStore::open(&path).unwrap();
    store.health().unwrap();
    let conn = Connection::open(&path).unwrap();
    let mode: String = conn
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let orphan = conn.execute(
        "INSERT INTO transfers(transfer_id, account_scope, request_id, source_entry_id,
           source_identity, display_name, category, state, destination_path, destination_label,
           created_at, updated_at)
         VALUES ('t-orphan', 'synthetic-a', 'missing-request', 'e', 'i', 'n', 'video', 'queued',
                 'synthetic-destination', '下载', 0, 0)",
        [],
    );
    assert!(orphan.is_err());
}

#[test]
fn schema_has_no_credential_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    drop(SqliteTransferStore::open(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(tables.contains(&"transfers".to_string()));
    for table in tables {
        let columns: Vec<String> = conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .unwrap()
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for column in columns {
            let lower = column.to_ascii_lowercase();
            for forbidden in ["token", "credential", "password", "secret", "cookie"] {
                assert!(
                    !lower.contains(forbidden),
                    "column {column} in {table} looks credential-bearing"
                );
            }
        }
    }
}

#[test]
fn segment_checkpoints_persist_across_reopen_and_clear_on_completion() {
    use mypikpak_core::transfers::ports::{SegmentCheckpoint, TransferStore};
    use mypikpak_domain::{
        drive::EntryCategory,
        transfers::{
            FinalFile, PrivatePath, RequestItem, RequestItemOutcome, StagingState, TransferId,
            TransferRequestRecord, TransferState, TransferTask,
        },
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("segments.sqlite3");
    let tid = TransferId("t-seg".into());
    {
        let store = SqliteTransferStore::open(&path).unwrap();
        let req = TransferRequestRecord {
            account_scope: "acc".into(),
            request_id: "req-1".into(),
            request_digest: "d".into(),
            created_at_ms: 1,
            items: vec![RequestItem {
                item_key: "k".into(),
                source_entry_id: mypikpak_domain::drive::EntryId("e1".into()),
                outcome: RequestItemOutcome::Accepted,
                transfer_id: Some(tid.clone()),
                error_code: None,
            }],
        };
        let task = TransferTask {
            transfer_id: tid.clone(),
            account_scope: "acc".into(),
            request_id: "req-1".into(),
            source_entry_id: mypikpak_domain::drive::EntryId("e1".into()),
            source_identity: "id".into(),
            display_name: "big.bin".into(),
            category: EntryCategory::Other,
            relative_dir: String::new(),
            total_bytes: Some(1000),
            transferred_bytes: 0,
            state: TransferState::Running,
            staging_state: StagingState::None,
            staging: None,
            destination_path: PrivatePath("dest".into()),
            destination_label: "下载".into(),
            commit: None,
            final_file: None,
            removal_intent: false,
            error_code: None,
            created_at_ms: 1,
            updated_at_ms: 1,
            completed_at_ms: None,
        };
        store.insert_request_and_tasks(&req, &[task]).unwrap();
        store
            .save_segments(
                &tid,
                &[
                    SegmentCheckpoint {
                        segment_index: 0,
                        start_offset: 0,
                        end_offset: 500,
                        downloaded_bytes: 0,
                    },
                    SegmentCheckpoint {
                        segment_index: 1,
                        start_offset: 500,
                        end_offset: 1000,
                        downloaded_bytes: 0,
                    },
                ],
            )
            .unwrap();
        store.checkpoint_segment(&tid, 0, 250, 250).unwrap();
        store.checkpoint_segment(&tid, 1, 100, 350).unwrap();
    }

    let reopened = SqliteTransferStore::open(&path).unwrap();
    let loaded = reopened.load_segments(&tid).unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].downloaded_bytes, 250);
    assert_eq!(loaded[1].downloaded_bytes, 100);
    reopened
        .mark_completed(
            &tid,
            &FinalFile {
                path: PrivatePath("dest/big.bin".into()),
                identity: None,
            },
        )
        .unwrap();
    assert!(reopened.load_segments(&tid).unwrap().is_empty());
}

#[test]
fn migration_0018_preserves_existing_rows_with_unknown_dimensions() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, &migrations::MIGRATIONS[..17]).unwrap();
    conn.execute("INSERT INTO search_index_generations (account_scope,generation,state,started_at) VALUES ('a',1,'active',0)", []).unwrap();
    conn.execute("INSERT INTO search_index_entries (account_scope,generation,entry_id,display_name,folded_name,entry_kind,category,starred,shared,uploaded) VALUES ('a',1,'e','image','image','file','image',0,0,0)", []).unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    let dimensions: (Option<u32>, Option<u32>) = conn
        .query_row(
            "SELECT width,height FROM search_index_entries WHERE entry_id='e'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(dimensions, (None, None));
}

#[test]
fn col_2b_migration_18_to_19_backfills() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, &migrations::MIGRATIONS[..18]).unwrap();
    conn.execute("INSERT INTO local_collections(account_scope,collection_id,parent_id,name,created_at,updated_at) VALUES ('a','b',NULL,'b',2,0),('a','a',NULL,'a',1,0),('a','c','a','c',1,0),('a','other',NULL,'other',1,0)", []).unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    let values: Vec<(String, Option<String>, i64)> = conn
        .prepare(
            "SELECT collection_id,parent_id,sort_key FROM local_collections ORDER BY collection_id",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        values,
        vec![
            ("a".into(), None, 1024),
            ("b".into(), None, 3072),
            ("c".into(), Some("a".into()), 1024),
            ("other".into(), None, 2048)
        ]
    );
    let indexes: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='index'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(indexes.contains(&"idx_local_collections_parent_sort".into()));
    assert!(indexes.contains(&"idx_local_collection_items_entry".into()));
}

#[test]
fn migration_0023_drops_redundant_indexes() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, &migrations::MIGRATIONS[..22]).unwrap();
    let expected = migrations::checksum(include_str!(
        "../migrations/0023_drop_redundant_indexes.sql"
    ));
    assert_eq!(
        migrations::checksum(migrations::MIGRATIONS[22].sql),
        expected
    );
    for name in [
        "transfer_segments_by_transfer",
        "search_index_entries_filter",
    ] {
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index' AND name=?1)",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        assert!(exists, "index {name} must exist before migration 0023");
    }
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    for name in [
        "transfer_segments_by_transfer",
        "search_index_entries_filter",
    ] {
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index' AND name=?1)",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!exists, "migration 0023 must drop index {name}");
    }
}

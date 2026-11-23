use mypikpak_core::transfers::ports::StorageError;
use mypikpak_storage_sqlite::{SqliteTransferStore, migrations};
use rusqlite::Connection;

const MIGRATION_0001_CHECKSUM: &str = "a29065387a977d0d";
const MIGRATION_0002_CHECKSUM: &str = "9e3373bf4aa87c93";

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
        ]
    );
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
        "INSERT INTO schema_migrations(version, checksum, applied_at) VALUES (3, 'x', 0)",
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
        "UPDATE schema_migrations SET version = 5 WHERE version = 1",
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

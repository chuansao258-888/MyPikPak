#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::transfers::ports::StorageError;
use mypikpak_storage_sqlite::migrations::{self, MIGRATIONS, Migration};
use rusqlite::{Connection, params};

fn tables(db: &Connection) -> Vec<String> {
    let mut statement = db
        .prepare(
            "SELECT name FROM sqlite_master
             WHERE type='table'
               AND ((name LIKE 'search%' AND name NOT LIKE 'search_index_fts_%') OR name='user_preferences')
             ORDER BY name",
        )
        .unwrap();
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|row| row.unwrap())
        .collect()
}

#[test]
fn appends_0004_to_a_populated_older_database_idempotently() {
    let mut db = Connection::open_in_memory().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    migrations::apply(&mut db, &MIGRATIONS[..3]).unwrap();
    db.execute(
        "INSERT INTO transfer_requests VALUES ('test-account','download','digest',1)",
        [],
    )
    .unwrap();
    for _ in 0..2 {
        migrations::apply(&mut db, &MIGRATIONS[..5]).unwrap();
        let version: u32 = db
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(version, 5);
        assert_eq!(
            tables(&db),
            [
                "search_history",
                "search_index_entries",
                "search_index_fts",
                "search_index_generations",
                "user_preferences"
            ]
        );
    }
    assert_eq!(
        db.query_row("SELECT request_id FROM transfer_requests", [], |row| row
            .get::<_, String>(
            0
        ))
        .unwrap(),
        "download",
        "0001/0002 content is never rewritten"
    );
}

#[test]
fn rejects_rewriting_applied_migrations_and_out_of_order_history() {
    let mut db = Connection::open_in_memory().unwrap();
    migrations::apply(&mut db, MIGRATIONS).unwrap();
    // A tampered 0004 checksum is unrecoverable.
    let tampered = MIGRATIONS[3]
        .sql
        .replace("search_history", "search_hist0ry");
    let tampered: &'static str = Box::leak(tampered.into_boxed_str());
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
            sql: tampered,
        },
    ];
    assert!(matches!(
        migrations::apply(&mut db, &broken),
        Err(StorageError::MigrationFailed)
    ));
    // History that does not start with the applied prefix is refused.
    let mut db2 = Connection::open_in_memory().unwrap();
    migrations::apply(&mut db2, MIGRATIONS).unwrap();
    let shifted = [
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
    ];
    assert!(matches!(
        migrations::apply(&mut db2, &shifted),
        Err(StorageError::MigrationFailed)
    ));
}

#[test]
fn schema_constraints_fence_generations_coverage_and_preferences() {
    let mut db = Connection::open_in_memory().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    migrations::apply(&mut db, MIGRATIONS).unwrap();
    let insert = |state: &str, coverage: &str, generation: i64| {
        db.execute(
            "INSERT INTO search_index_generations(account_scope, generation, state, coverage, coverage_reason, started_at)
             VALUES ('a', ?1, ?2, ?3, NULL, 10)",
            params![generation, state, coverage],
        )
    };
    assert!(
        insert("queued", "complete", 1).is_err(),
        "state enum is closed"
    );
    assert!(
        insert("active", "mostly", 2).is_err(),
        "coverage enum is closed"
    );
    assert!(
        db.execute(
            "INSERT INTO search_index_generations(account_scope, generation, state, coverage, started_at)
             VALUES ('a', 0, 'active', 'complete', 10)",
            []
        )
        .is_err(),
        "generations start at 1"
    );
    assert!(insert("active", "complete", 3).is_ok());
    assert!(
        insert("active", "partial", 4).is_err(),
        "exactly one active generation per account"
    );
    // Another account may keep its own active generation.
    assert_eq!(
        db.execute(
            "INSERT INTO search_index_generations(account_scope, generation, state, coverage, started_at)
             VALUES ('b', 3, 'active', 'complete', 10)",
            []
        )
        .unwrap(),
        1
    );
    // Entries cascade with their generation only.
    db.execute(
        "INSERT INTO search_index_entries(account_scope, generation, entry_id, display_name,
           folded_name, entry_kind, category)
         VALUES ('a', 3, 'e1', '海边日记', '海边日记', 'file', 'video')",
        [],
    )
    .unwrap();
    assert!(
        db.execute(
            "INSERT INTO search_index_entries(account_scope, generation, entry_id, display_name,
               folded_name, entry_kind, category)
             VALUES ('a', 9, 'ghost', 'x', 'x', 'file', 'doc')",
            []
        )
        .is_err(),
        "FK to generations is enforced"
    );
    assert!(
        db.execute(
            "INSERT INTO search_index_entries(account_scope, generation, entry_id, display_name,
               folded_name, entry_kind, category, size_bytes)
             VALUES ('a', 3, 'e2', 'x', 'x', 'file', 'doc', -1)",
            []
        )
        .is_err(),
        "negative sizes are rejected"
    );
    assert_eq!(
        db.execute(
            "DELETE FROM search_index_generations WHERE account_scope='a' AND generation=3",
            []
        )
        .unwrap(),
        1
    );
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM search_index_entries", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        0,
        "entry rows cascade with the generation"
    );
    // Preferences: scope keys and value size are checked at the boundary.
    assert!(
        db.execute(
            "INSERT INTO user_preferences VALUES ('session','k','{}',1,2)",
            []
        )
        .is_err()
    );
    assert!(
        db.execute(
            "INSERT INTO user_preferences VALUES ('device','k','{}',1,2)",
            []
        )
        .is_ok()
    );
    assert!(
        db.execute(
            "INSERT INTO user_preferences VALUES ('account:a','k','{}',1,2)",
            []
        )
        .is_ok()
    );
    assert!(
        db.execute(
            "INSERT INTO user_preferences VALUES ('device','big',?1,1,2)",
            ["x".repeat(16_385)],
        )
        .is_err()
    );
}

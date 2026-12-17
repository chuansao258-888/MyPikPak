#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_storage_sqlite::migrations::{self, MIGRATIONS, Migration};
use rusqlite::{Connection, params};

const EXPECTED_0005_CHECKSUM: &str = "5cc5423006674836";

#[test]
fn migration_0005_checksum_is_fixed() {
    assert_eq!(
        migrations::checksum(MIGRATIONS[4].sql),
        EXPECTED_0005_CHECKSUM
    );
}

#[test]
fn migration_0005_applies_on_a_populated_0004_database_idempotently() {
    let mut db = Connection::open_in_memory().unwrap();
    migrations::apply(&mut db, &MIGRATIONS[..4]).unwrap();
    db.execute("INSERT INTO transfer_requests VALUES ('a','r','d',1)", [])
        .unwrap();
    for _ in 0..2 {
        migrations::apply(&mut db, &MIGRATIONS[..5]).unwrap();
    }
    assert_eq!(
        db.query_row("SELECT MAX(version) FROM schema_migrations", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        5
    );
    assert_eq!(
        db.query_row("SELECT request_id FROM transfer_requests", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "r"
    );
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM play_history", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn tampered_0005_is_rejected() {
    let mut db = Connection::open_in_memory().unwrap();
    migrations::apply(&mut db, MIGRATIONS).unwrap();
    let tampered: &'static str = Box::leak(
        MIGRATIONS[4]
            .sql
            .replace("play_history", "play_hist0ry")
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
            sql: tampered,
        },
    ];
    assert!(migrations::apply(&mut db, &broken).is_err());
}

#[test]
fn check_constraints_reject_bad_category_status_negative_and_resumable_without_duration() {
    let mut db = Connection::open_in_memory().unwrap();
    migrations::apply(&mut db, MIGRATIONS).unwrap();
    let mut n = 0;
    let mut insert = |category: &str, status: &str, position: i64, duration: i64| {
        // Distinct entry ids so only the CHECK under test can fail.
        n += 1;
        db.execute(
        "INSERT INTO play_history(account_scope,entry_id,entry_name,category,status,position_ms,duration_ms,session_epoch,updated_at) VALUES ('a',?5,'n',?1,?2,?3,?4,0,1)",
        params![category, status, position, duration, format!("e{n}", n = n)],
    )
    };
    assert!(insert("doc", "resumable", 0, 1).is_err());
    assert!(insert("video", "bad", 0, 1).is_err());
    assert!(insert("video", "resumable", -1, 1).is_err());
    assert!(insert("video", "resumable", 0, 0).is_err());
    assert!(insert("audio", "resumable", 0, 0).is_err());
    // M8-R27: images are the exception — they may hold a resumable 0/0 row.
    assert!(insert("image", "resumable", 0, 0).is_ok());
    assert!(insert("video", "unavailable", 0, 0).is_ok());
}

#[test]
fn no_url_path_or_subtitle_columns_exist() {
    let mut db = Connection::open_in_memory().unwrap();
    migrations::apply(&mut db, MIGRATIONS).unwrap();
    let mut statement = db.prepare("PRAGMA table_info(play_history)").unwrap();
    let names: Vec<String> = statement
        .query_map([], |row| row.get(1))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert!(
        !names
            .iter()
            .any(|name| name.contains("url") || name.contains("path") || name.contains("subtitle"))
    );
}

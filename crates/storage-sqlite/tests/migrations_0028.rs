#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_storage_sqlite::migrations::{self, MIGRATIONS};
use rusqlite::Connection;
use rusqlite::params;

#[test]
fn migration_0028_subtitle_jobs_check() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, MIGRATIONS).unwrap();

    // Every declared state is insertable.
    for state in ["pending", "running", "done", "none", "failed"] {
        conn.execute(
            "INSERT INTO library_subtitle_jobs(account_scope,folder_id,state,attempts,updated_at) VALUES('a',?1,?2,0,0)",
            params![state, state],
        )
        .unwrap();
    }
    // (account_scope, folder_id) is the primary key.
    let duplicate = conn.execute(
        "INSERT INTO library_subtitle_jobs(account_scope,folder_id,state,attempts,updated_at) VALUES('a','pending','pending',0,0)",
        [],
    );
    assert!(duplicate.is_err(), "duplicate folder must be rejected");

    // An unknown state fails the CHECK constraint.
    let invalid = conn.execute(
        "INSERT INTO library_subtitle_jobs(account_scope,folder_id,state,attempts,updated_at) VALUES('a','bad','queued',0,0)",
        [],
    );
    assert!(invalid.is_err(), "unknown state must be rejected");

    let indexed: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index' AND name='idx_library_subtitle_pending')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(indexed, "pending-lane index must exist");
}

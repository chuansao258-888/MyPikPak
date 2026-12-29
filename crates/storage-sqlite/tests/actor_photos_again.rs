#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_storage_sqlite::migrations::{self, MIGRATIONS};
use rusqlite::Connection;

/// LC-99: photos stored by an older build go once; the performer, the avatar the user
/// has in the drive and the photos stored afterwards stay.
#[test]
fn lc99_photos_of_an_older_build_go_once() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, &MIGRATIONS[..35]).unwrap();
    conn.execute_batch(
        "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name,work_count,avatar_entry_id) VALUES
           (1,'a','actor','One','one',2,'drive-entry'),
           (2,'a','actor','Two','two',1,NULL);
         INSERT INTO library_actor_photos VALUES
           ('a','one','ok',5,2,x'01'),('a','two','ok',5,1,x'02'),('b','three','none',5,1,NULL);",
    )
    .unwrap();

    migrations::apply(&mut conn, MIGRATIONS).unwrap();
    let count = |conn: &Connection, sql: &str| -> i64 {
        conn.query_row(sql, [], |row| row.get(0)).unwrap()
    };
    let photos = "SELECT count(*) FROM library_actor_photos";
    assert_eq!(count(&conn, photos), 0);
    let kept = "SELECT count(*) FROM library_entities WHERE kind='actor' AND work_count>0";
    assert_eq!(count(&conn, kept), 2);
    let avatar = "SELECT count(*) FROM library_entities WHERE avatar_entry_id='drive-entry'";
    assert_eq!(count(&conn, avatar), 1);

    conn.execute_batch("INSERT INTO library_actor_photos VALUES('a','two','ok',9,1,x'03');")
        .unwrap();
    migrations::apply(&mut conn, MIGRATIONS).unwrap();
    assert_eq!(count(&conn, photos), 1, "the next start keeps new photos");
}

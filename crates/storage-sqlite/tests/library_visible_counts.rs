#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_storage_sqlite::migrations::{self, MIGRATIONS};
use rusqlite::Connection;
use std::time::{Duration, Instant};
#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

fn database(version: usize) -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, &MIGRATIONS[..version]).unwrap();
    conn.execute_batch("INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES(1,'a','actor','A','a'),(2,'b','actor','B','b'); INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,discovered_at,updated_at) VALUES('a','w','r','scraped',1,1,1); INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES('a','w',1,'actor',0);").unwrap();
    conn
}
fn assert_counts(c: &Connection) {
    let wrong: i64 = c.query_row("SELECT count(*) FROM library_entities e WHERE work_count<>(SELECT count(*) FROM library_work_entities we JOIN library_works w ON w.account_scope=we.account_scope AND w.folder_id=we.folder_id AND w.visible=1 WHERE we.account_scope=e.account_scope AND we.entity_id=e.entity_id)", [], |r| r.get(0)).unwrap();
    assert_eq!(wrong, 0);
}
fn steps(sql: &[&str]) {
    let c = database(35);
    assert_counts(&c);
    for statement in sql {
        c.execute_batch(statement).unwrap();
        assert_counts(&c);
    }
}
#[test]
fn lc90_r1_hide() {
    steps(&["UPDATE library_works SET visible=0 WHERE account_scope='a'"]);
}
#[test]
fn lc90_r1_show() {
    steps(&[
        "UPDATE library_works SET visible=0",
        "UPDATE library_works SET visible=1",
    ]);
}
#[test]
fn lc90_r1_link() {
    steps(&[
        "DELETE FROM library_work_entities",
        "INSERT INTO library_work_entities VALUES('a','w',1,'actor',0)",
    ]);
}
#[test]
fn lc90_r1_unlink() {
    steps(&["DELETE FROM library_work_entities"]);
}
#[test]
fn lc90_r1_delete_work_before_links() {
    steps(&[
        "DELETE FROM library_works",
        "DELETE FROM library_work_entities",
    ]);
}
#[test]
fn lc90_r1_delete_links_before_work() {
    steps(&[
        "DELETE FROM library_work_entities",
        "DELETE FROM library_works",
    ]);
}
#[test]
fn lc90_r1_repeated_upsert() {
    steps(&[
        "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,discovered_at,updated_at) VALUES('a','w','r','scraped',1,1,1) ON CONFLICT(account_scope,folder_id) DO UPDATE SET visible=excluded.visible",
        "INSERT OR IGNORE INTO library_work_entities VALUES('a','w',1,'actor',0)",
    ]);
}
#[test]
fn lc90_r1_migration_recounts() {
    let mut c = database(34);
    c.execute("UPDATE library_works SET visible=0", []).unwrap();
    migrations::apply(&mut c, MIGRATIONS).unwrap();
    assert_counts(&c);
}
#[test]
#[ignore = "perf: LC-90 hide and show budget"]
fn lc90_r2_hide_20k_works() {
    let c = database(35);
    c.execute_batch("DELETE FROM library_work_entities; DELETE FROM library_works; BEGIN; WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<8) INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) SELECT i+10,'a','actor',printf('n%d',i),printf('n%d',i) FROM n; WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<20000) INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,discovered_at,updated_at) SELECT 'a',printf('w%d',i),'r','scraped',1,i,1 FROM n; INSERT INTO library_work_entities SELECT 'a',w.folder_id,e.entity_id,'actor',0 FROM library_works w JOIN library_entities e ON e.account_scope='a' AND e.entity_id BETWEEN 11 AND 18; COMMIT;").unwrap();
    let start = Instant::now();
    c.execute("UPDATE library_works SET visible=0", []).unwrap();
    let hide = start.elapsed();
    let start = Instant::now();
    c.execute("UPDATE library_works SET visible=1", []).unwrap();
    let show = start.elapsed();
    assert_counts(&c);
    assert!(
        hide <= budget_support::budget(Duration::from_secs(1)),
        "{hide:?}"
    );
    assert!(
        show <= budget_support::budget(Duration::from_secs(1)),
        "{show:?}"
    );
}

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::collections::{
    CollectionItemsStore, CollectionSnapshotStore, CollectionTreeStore,
};
use mypikpak_domain::error::DomainError;
use mypikpak_storage_sqlite::{SqliteTransferStore, migrations};
use rusqlite::{Connection, params};
use std::time::{Duration, Instant};

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}
fn ordered(conn: &Connection, parent: Option<&str>) -> Vec<(String, i64)> {
    conn.prepare("SELECT collection_id,sort_key FROM local_collections WHERE account_scope='a' AND parent_id IS ?1 ORDER BY sort_key,collection_id").unwrap()
        .query_map([parent], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<Result<_,_>>().unwrap()
}

#[test]
fn col_2b_move_rejects_cycle_and_foreign_anchor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("move.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let root = store.create("a", None, "root", 1).unwrap();
    let child = store
        .create("a", Some(&root.collection_id), "child", 2)
        .unwrap();
    let sibling = store.create("a", None, "sibling", 3).unwrap();
    let foreign = store.create("b", None, "foreign", 4).unwrap();
    assert_eq!(
        store.move_collection("a", &root.collection_id, Some(&child.collection_id), None),
        Err(DomainError::InvalidInput)
    );
    assert_eq!(
        store.move_collection("a", &root.collection_id, None, Some(&foreign.collection_id)),
        Err(DomainError::InvalidInput)
    );
    assert_eq!(
        store.move_collection("a", &root.collection_id, None, Some(&sibling.collection_id)),
        Ok(())
    );
}

#[test]
fn col_2b_move_reorders_with_null_and_middle_anchor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("order.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let a = store.create("a", None, "a", 1).unwrap();
    let b = store.create("a", None, "b", 2).unwrap();
    let c = store.create("a", None, "c", 3).unwrap();
    store
        .move_collection("a", &c.collection_id, None, Some(&b.collection_id))
        .unwrap();
    assert_eq!(
        ordered(&Connection::open(path).unwrap(), None)
            .iter()
            .map(|x| x.0.as_str())
            .collect::<Vec<_>>(),
        vec![
            a.collection_id.as_str(),
            c.collection_id.as_str(),
            b.collection_id.as_str()
        ]
    );
    store
        .move_collection("a", &a.collection_id, None, None)
        .unwrap();
    assert_eq!(
        ordered(
            &Connection::open(dir.path().join("order.sqlite")).unwrap(),
            None
        )
        .last()
        .unwrap()
        .0,
        a.collection_id
    );
}

#[test]
fn col_2b_move_carries_subtree() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("subtree.sqlite")).unwrap();
    let a = store.create("a", None, "a", 1).unwrap();
    let b = store.create("a", None, "b", 2).unwrap();
    let child = store
        .create("a", Some(&a.collection_id), "child", 3)
        .unwrap();
    store
        .move_collection("a", &a.collection_id, Some(&b.collection_id), None)
        .unwrap();
    let tree = store.list_tree("a").unwrap();
    assert_eq!(
        tree.iter()
            .find(|n| n.collection_id == child.collection_id)
            .unwrap()
            .parent_id
            .as_deref(),
        Some(a.collection_id.as_str())
    );
    assert_eq!(
        tree.iter()
            .find(|n| n.collection_id == a.collection_id)
            .unwrap()
            .parent_id
            .as_deref(),
        Some(b.collection_id.as_str())
    );
}

#[test]
fn col_2b_renumber_when_gap_exhausted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gap.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let a = store.create("a", None, "a", 1).unwrap();
    let b = store.create("a", None, "b", 2).unwrap();
    let c = store.create("a", None, "c", 3).unwrap();
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE local_collections SET sort_key=100 WHERE collection_id=?1",
        [a.collection_id.as_str()],
    )
    .unwrap();
    conn.execute(
        "UPDATE local_collections SET sort_key=101 WHERE collection_id=?1",
        [b.collection_id.as_str()],
    )
    .unwrap();
    store
        .move_collection("a", &c.collection_id, None, Some(&b.collection_id))
        .unwrap();
    assert_eq!(
        ordered(&conn, None).iter().map(|x| x.1).collect::<Vec<_>>(),
        vec![1024, 1536, 2048]
    );
}

#[test]
fn col_2b_move_same_parent_up_and_down() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("same.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let a = store.create("a", None, "a", 1).unwrap();
    let b = store.create("a", None, "b", 2).unwrap();
    let c = store.create("a", None, "c", 3).unwrap();
    store
        .move_collection("a", &c.collection_id, None, Some(&a.collection_id))
        .unwrap();
    store
        .move_collection("a", &c.collection_id, None, None)
        .unwrap();
    assert_eq!(
        ordered(&Connection::open(path).unwrap(), None)
            .iter()
            .map(|x| x.0.as_str())
            .collect::<Vec<_>>(),
        vec![
            a.collection_id.as_str(),
            b.collection_id.as_str(),
            c.collection_id.as_str()
        ]
    );
}

#[test]
fn col_2b_cross_parent_move_keeps_source_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cross.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let a = store.create("a", None, "a", 1).unwrap();
    let b = store.create("a", None, "b", 2).unwrap();
    let c = store.create("a", None, "c", 3).unwrap();
    let target = store.create("a", None, "target", 4).unwrap();
    let before = ordered(&Connection::open(&path).unwrap(), None);
    store
        .move_collection("a", &b.collection_id, Some(&target.collection_id), None)
        .unwrap();
    let after = ordered(&Connection::open(&path).unwrap(), None);
    assert_eq!(
        after,
        before
            .iter()
            .filter(|x| x.0 != b.collection_id)
            .cloned()
            .collect::<Vec<_>>()
    );
    assert_ne!(a.collection_id, c.collection_id);
}

#[test]
fn col_2b_renumber_only_target_parent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("parents.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let source = store.create("a", None, "source", 1).unwrap();
    let moved = store
        .create("a", Some(&source.collection_id), "moved", 2)
        .unwrap();
    let sibling = store
        .create("a", Some(&source.collection_id), "sibling", 3)
        .unwrap();
    let target = store.create("a", None, "target", 4).unwrap();
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE local_collections SET sort_key=4 WHERE collection_id=?1",
        [sibling.collection_id.as_str()],
    )
    .unwrap();
    store
        .move_collection("a", &moved.collection_id, None, Some(&target.collection_id))
        .unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT sort_key FROM local_collections WHERE collection_id=?1",
            [sibling.collection_id.as_str()],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        4
    );
}

#[test]
fn col_2b_ties_ordered_by_id() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ties.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    store.create("a", None, "a", 1).unwrap();
    store.create("a", None, "b", 2).unwrap();
    let conn = Connection::open(&path).unwrap();
    conn.execute("UPDATE local_collections SET sort_key=9", [])
        .unwrap();
    let expected: Vec<String> = conn
        .prepare("SELECT collection_id FROM local_collections ORDER BY sort_key,collection_id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        ordered(&conn, None)
            .into_iter()
            .map(|x| x.0)
            .collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn col_2a_restore_keeps_sort_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("restore.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let root = store.create("a", None, "root", 1).unwrap();
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE local_collections SET sort_key=9876 WHERE collection_id=?1",
        [root.collection_id.as_str()],
    )
    .unwrap();
    let snapshot = store.delete("a", &root.collection_id).unwrap();
    assert_eq!(snapshot.root.sort_key, 9876);
    store.restore("a", snapshot).unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT sort_key FROM local_collections WHERE collection_id=?1",
            [root.collection_id.as_str()],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        9876
    );
}

#[test]
fn col_2c_descendant_items_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("items.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let root = store.create("a", None, "root", 1).unwrap();
    let child = store
        .create("a", Some(&root.collection_id), "child", 2)
        .unwrap();
    let leaf = store
        .create("a", Some(&child.collection_id), "leaf", 3)
        .unwrap();
    store
        .set_memberships(
            "a",
            &ids(&["same", "direct"]),
            std::slice::from_ref(&root.collection_id),
            &[],
            10,
        )
        .unwrap();
    store
        .set_memberships(
            "a",
            &ids(&["same", "child-only"]),
            std::slice::from_ref(&child.collection_id),
            &[],
            8,
        )
        .unwrap();
    store
        .set_memberships(
            "a",
            &ids(&["same", "leaf-only"]),
            std::slice::from_ref(&leaf.collection_id),
            &[],
            4,
        )
        .unwrap();
    let conn = Connection::open(&path).unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    for index in 0..1996 {
        tx.execute("INSERT INTO local_collection_items(account_scope,collection_id,entry_id,added_at) VALUES ('a',?1,?2,?3)",params![child.collection_id,format!("bulk-{index}"),index]).unwrap();
    }
    tx.commit().unwrap();
    let items = store.list_items("a", &root.collection_id, true).unwrap();
    assert_eq!(items.len(), 2000);
    assert!(
        items
            .iter()
            .position(|item| item.entry_id == "child-only")
            .unwrap()
            >= 2
    );
    assert_eq!(
        items
            .iter()
            .find(|item| item.entry_id == "same")
            .unwrap()
            .added_at_ms,
        4
    );
    assert_eq!(
        store
            .list_items("a", &root.collection_id, false)
            .unwrap()
            .len(),
        2
    );
}

#[test]
#[ignore = "perf: 20k collection rows"]
fn col_2c_descendant_query_under_300ms_on_20k() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("perf.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let conn = Connection::open(&path).unwrap();
    conn.execute("INSERT INTO local_collections(account_scope,collection_id,parent_id,name,created_at,updated_at,sort_key) VALUES ('a','root',NULL,'root',0,0,1024)",[]).unwrap();
    for index in 0_i64..200 {
        let parent = if index == 0 {
            "root".to_owned()
        } else if index < 6 {
            format!("n{}", index - 1)
        } else {
            format!("n{}", index % 6)
        };
        conn.execute("INSERT INTO local_collections(account_scope,collection_id,parent_id,name,created_at,updated_at,sort_key) VALUES ('a',?1,?2,'n',0,0,?3)",params![format!("n{index}"),parent,index*1024+1024]).unwrap();
    }
    for index in 0..20_000 {
        let collection = format!("n{}", index % 200);
        conn.execute("INSERT INTO local_collection_items(account_scope,collection_id,entry_id,added_at) VALUES ('a',?1,?2,?3)",params![collection,format!("entry{index}"),index]).unwrap();
    }
    drop(conn);
    let start = Instant::now();
    let result = store.list_items("a", "root", true).unwrap();
    let elapsed = start.elapsed();
    eprintln!(
        "col_2c_descendant_query_under_300ms_on_20k: {} rows in {:.2?}",
        result.len(),
        elapsed
    );
    assert_eq!(result.len(), 20_000);
    assert!(elapsed < budget(Duration::from_millis(300)), "{elapsed:?}");
}

#[test]
fn col_2b_backfill_is_deterministic() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, &migrations::MIGRATIONS[..18]).unwrap();
    conn.execute("INSERT INTO local_collections(account_scope,collection_id,parent_id,name,created_at,updated_at) VALUES ('a','z',NULL,'z',1,0),('a','a',NULL,'a',1,0),('a','child', 'a','child',1,0),('b','a',NULL,'a',1,0)",[]).unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    let rows:Vec<(String,String,i64)>=conn.prepare("SELECT account_scope,collection_id,sort_key FROM local_collections ORDER BY account_scope,parent_id,sort_key,collection_id").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap().collect::<Result<_,_>>().unwrap();
    assert_eq!(
        rows,
        vec![
            ("a".into(), "a".into(), 1024),
            ("a".into(), "z".into(), 2048),
            ("a".into(), "child".into(), 1024),
            ("b".into(), "a".into(), 1024)
        ]
    );
}

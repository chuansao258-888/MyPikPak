use mypikpak_core::collections::CollectionStore;
use mypikpak_domain::error::DomainError;
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

#[test]
fn col_1a_migration_0014_tree_crud_cycle_guard_and_isolation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("collections.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    assert_eq!(
        store.create("a", None, "  ", 1),
        Err(DomainError::InvalidInput)
    );
    assert_eq!(
        store.create("a", Some("unknown"), "x", 1),
        Err(DomainError::InvalidInput)
    );
    let root = store.create("a", None, " root ", 1).unwrap();
    let child = store
        .create("a", Some(&root.collection_id), "child", 2)
        .unwrap();
    let grandchild = store
        .create("a", Some(&child.collection_id), "grandchild", 3)
        .unwrap();
    let other = store.create("a", None, "other", 4).unwrap();
    let foreign = store.create("b", None, "foreign", 5).unwrap();
    assert_eq!(
        store.create("a", Some(&foreign.collection_id), "bad", 1),
        Err(DomainError::InvalidInput)
    );
    assert_eq!(
        store
            .rename("a", &root.collection_id, "renamed", 6)
            .unwrap()
            .name,
        "renamed"
    );
    let entries = ids(&["e1", "e2"]);
    store
        .set_memberships(
            "a",
            &entries,
            &[
                root.collection_id.clone(),
                child.collection_id.clone(),
                grandchild.collection_id.clone(),
            ],
            &[],
            7,
        )
        .unwrap();
    store
        .set_memberships(
            "a",
            &ids(&["e1"]),
            std::slice::from_ref(&other.collection_id),
            std::slice::from_ref(&root.collection_id),
            8,
        )
        .unwrap();
    store
        .set_memberships(
            "b",
            &ids(&["e1"]),
            std::slice::from_ref(&foreign.collection_id),
            &[],
            9,
        )
        .unwrap();
    assert_eq!(
        store
            .list_tree("a")
            .unwrap()
            .iter()
            .find(|n| n.collection_id == root.collection_id)
            .unwrap()
            .item_count,
        1
    );
    assert_eq!(
        store.entry_memberships("a", &ids(&["e1"])).unwrap()[0]
            .collection_ids
            .len(),
        3
    );
    assert!(
        store
            .set_memberships(
                "a",
                &entries,
                &[other.collection_id.clone(), "unknown".into()],
                &[],
                10
            )
            .is_err()
    );
    assert_eq!(
        store.list_items("a", &other.collection_id).unwrap().len(),
        1
    );
    let conn = Connection::open(&path).unwrap();
    conn.execute("INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at) VALUES ('a',1,'active','complete',1)", []).unwrap();
    conn.execute("INSERT INTO search_index_entries(account_scope,generation,entry_id,display_name,folded_name,entry_kind,category) VALUES ('a',1,'e1','old','old','file','video')", []).unwrap();
    assert_eq!(
        store.list_items("a", &child.collection_id).unwrap()[0]
            .entry
            .as_ref()
            .unwrap()
            .name,
        "old"
    );
    conn.execute(
        "UPDATE search_index_entries SET display_name=?1 WHERE account_scope='a' AND entry_id='e1'",
        params!["new"],
    )
    .unwrap();
    let items = store.list_items("a", &child.collection_id).unwrap();
    assert_eq!(items[0].entry.as_ref().unwrap().name, "new");
    assert!(items[1].entry.is_none());
    store
        .remove_items("a", &child.collection_id, &ids(&["e1"]))
        .unwrap();
    assert_eq!(
        store.list_items("a", &child.collection_id).unwrap().len(),
        1
    );
    store.delete("a", &root.collection_id).unwrap();
    assert_eq!(store.list_tree("a").unwrap().len(), 1);
    assert!(
        store
            .list_items("a", &grandchild.collection_id)
            .unwrap()
            .is_empty()
    );
    store.purge_entries("a", &ids(&["e1"])).unwrap();
    assert!(
        store
            .list_items("a", &other.collection_id)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.list_items("b", &foreign.collection_id).unwrap().len(),
        1
    );
}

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
use mypikpak_domain::collections::{
    DeletedCollectionItem, DeletedCollectionNode, DeletedCollectionSnapshot,
};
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
            .direct_item_count,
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
        store
            .list_items("a", &other.collection_id, false)
            .unwrap()
            .len(),
        1
    );
    let conn = Connection::open(&path).unwrap();
    conn.execute("INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at) VALUES ('a',1,'active','complete',1)", []).unwrap();
    conn.execute("INSERT INTO search_index_entries(account_scope,generation,entry_id,display_name,folded_name,entry_kind,category) VALUES ('a',1,'e1','old','old','file','video')", []).unwrap();
    assert_eq!(
        store.list_items("a", &child.collection_id, false).unwrap()[0]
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
    let items = store.list_items("a", &child.collection_id, false).unwrap();
    assert_eq!(items[0].entry.as_ref().unwrap().name, "new");
    assert!(items[1].entry.is_none());
    store
        .remove_items("a", &child.collection_id, &ids(&["e1"]))
        .unwrap();
    assert_eq!(
        store
            .list_items("a", &child.collection_id, false)
            .unwrap()
            .len(),
        1
    );
    store.delete("a", &root.collection_id).unwrap();
    assert_eq!(store.list_tree("a").unwrap().len(), 1);
    assert!(
        store
            .list_items("a", &grandchild.collection_id, false)
            .unwrap()
            .is_empty()
    );
    store.purge_entries("a", &ids(&["e1"])).unwrap();
    assert!(
        store
            .list_items("a", &other.collection_id, false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .list_items("b", &foreign.collection_id, false)
            .unwrap()
            .len(),
        1
    );
}

mod collections {
    use super::*;

    #[test]
    fn col_2g_memberships_preserve_input_order_and_empty() {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteTransferStore::open(&dir.path().join("memberships.sqlite")).unwrap();
        let first = store.create("a", None, "first", 1).unwrap();
        let second = store.create("a", None, "second", 2).unwrap();
        let requested = ids(&["entry-2", "unassigned", "entry-1", "entry-2"]);
        store
            .set_memberships(
                "a",
                &ids(&["entry-1", "entry-2"]),
                &[second.collection_id.clone(), first.collection_id.clone()],
                &[],
                3,
            )
            .unwrap();

        let memberships = store.entry_memberships("a", &requested).unwrap();
        let mut expected_collection_ids =
            vec![first.collection_id.clone(), second.collection_id.clone()];
        expected_collection_ids.sort();

        assert_eq!(
            memberships
                .iter()
                .map(|membership| membership.entry_id.as_str())
                .collect::<Vec<_>>(),
            ["entry-2", "unassigned", "entry-1", "entry-2"]
        );
        assert_eq!(memberships[0].collection_ids, expected_collection_ids);
        assert!(memberships[1].collection_ids.is_empty());
        assert_eq!(memberships[2].collection_ids, expected_collection_ids);
        assert_eq!(memberships[3].collection_ids, expected_collection_ids);
    }
}

#[test]
fn col_2a_snapshot_restore_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("snapshot.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let parent = store.create("a", None, "parent", 1).unwrap();
    let root = store
        .create("a", Some(&parent.collection_id), "root", 2)
        .unwrap();
    let child = store
        .create("a", Some(&root.collection_id), "child", 3)
        .unwrap();
    let grandchild = store
        .create("a", Some(&child.collection_id), "grandchild", 4)
        .unwrap();
    let entries = ids(&["shared", "only-grandchild"]);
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
            9,
        )
        .unwrap();
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE local_collections SET created_at=11,updated_at=21 WHERE collection_id=?1",
        [&root.collection_id],
    )
    .unwrap();
    conn.execute(
        "UPDATE local_collections SET created_at=12,updated_at=22 WHERE collection_id=?1",
        [&child.collection_id],
    )
    .unwrap();
    conn.execute(
        "UPDATE local_collections SET created_at=13,updated_at=23 WHERE collection_id=?1",
        [&grandchild.collection_id],
    )
    .unwrap();
    conn.execute("UPDATE local_collection_items SET added_at=101 WHERE collection_id=?1 AND entry_id='shared'", [&root.collection_id]).unwrap();
    conn.execute("UPDATE local_collection_items SET added_at=102 WHERE collection_id=?1 AND entry_id='shared'", [&child.collection_id]).unwrap();
    conn.execute("UPDATE local_collection_items SET added_at=103 WHERE collection_id=?1 AND entry_id='shared'", [&grandchild.collection_id]).unwrap();
    let expected_nodes = vec![
        (
            root.collection_id.clone(),
            Some(parent.collection_id.clone()),
            "root".to_owned(),
            11,
            21,
        ),
        (
            child.collection_id.clone(),
            Some(root.collection_id.clone()),
            "child".to_owned(),
            12,
            22,
        ),
        (
            grandchild.collection_id.clone(),
            Some(child.collection_id.clone()),
            "grandchild".to_owned(),
            13,
            23,
        ),
    ];
    let mut expected_items = vec![
        (root.collection_id.clone(), "only-grandchild".to_owned(), 9),
        (root.collection_id.clone(), "shared".to_owned(), 101),
        (child.collection_id.clone(), "only-grandchild".to_owned(), 9),
        (child.collection_id.clone(), "shared".to_owned(), 102),
        (
            grandchild.collection_id.clone(),
            "only-grandchild".to_owned(),
            9,
        ),
        (grandchild.collection_id.clone(), "shared".to_owned(), 103),
    ];
    expected_items.sort();
    let snapshot = store.delete("a", &root.collection_id).unwrap();
    assert_eq!(snapshot.root.id, root.collection_id);
    assert_eq!(
        snapshot
            .descendants
            .iter()
            .map(|n| n.id.clone())
            .collect::<Vec<_>>(),
        vec![
            child.collection_id.clone(),
            grandchild.collection_id.clone()
        ]
    );
    store.restore("a", snapshot).unwrap();
    let actual_nodes = conn.prepare("SELECT collection_id,parent_id,name,created_at,updated_at FROM local_collections WHERE account_scope='a' AND collection_id<>?1 ORDER BY created_at").unwrap().query_map([parent.collection_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap().collect::<Result<Vec<(String,Option<String>,String,i64,i64)>,_>>().unwrap();
    assert_eq!(actual_nodes, expected_nodes);
    let actual_items = conn.prepare("SELECT collection_id,entry_id,added_at FROM local_collection_items WHERE account_scope='a' ORDER BY collection_id,entry_id").unwrap().query_map([], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap().collect::<Result<Vec<(String,String,i64)>,_>>().unwrap();
    assert_eq!(actual_items, expected_items);
}

#[test]
fn col_2a_restore_conflict_is_all_or_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("conflict.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let parent = store.create("a", None, "parent", 1).unwrap();
    let root = store
        .create("a", Some(&parent.collection_id), "root", 2)
        .unwrap();
    let child = store
        .create("a", Some(&root.collection_id), "child", 3)
        .unwrap();
    store
        .set_memberships(
            "a",
            &ids(&["entry"]),
            std::slice::from_ref(&child.collection_id),
            &[],
            4,
        )
        .unwrap();
    let snapshot = store.delete("a", &root.collection_id).unwrap();
    store.delete("a", &parent.collection_id).unwrap();
    let conn = Connection::open(&path).unwrap();
    let tables = || {
        let nodes = conn.prepare("SELECT collection_id,parent_id,name,created_at,updated_at FROM local_collections ORDER BY collection_id").unwrap().query_map([], |r| Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
        let items = conn.prepare("SELECT collection_id,entry_id,added_at FROM local_collection_items ORDER BY collection_id,entry_id").unwrap().query_map([], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
        (nodes, items)
    };
    let before_parent = tables();
    assert_eq!(
        store.restore("a", snapshot.clone()),
        Err(DomainError::InvalidInput)
    );
    assert_eq!(tables(), before_parent);
    let snapshot = mypikpak_domain::collections::DeletedCollectionSnapshot {
        root: mypikpak_domain::collections::DeletedCollectionNode {
            parent_id: None,
            ..snapshot.root
        },
        ..snapshot
    };
    let conflict_id = snapshot.descendants[0].id.clone();
    conn.execute("INSERT INTO local_collections(account_scope,collection_id,parent_id,name,created_at,updated_at) VALUES ('a',?1,NULL,'conflict',30,31)", [&conflict_id]).unwrap();
    let before_conflict = tables();
    assert_eq!(store.restore("a", snapshot), Err(DomainError::InvalidInput));
    assert_eq!(tables(), before_conflict);
}

#[test]
fn col_2a_restore_rejects_malformed_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("malformed-snapshot.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let existing = store.create("a", None, "existing", 1).unwrap();
    store
        .set_memberships(
            "a",
            &ids(&["existing-entry"]),
            std::slice::from_ref(&existing.collection_id),
            &[],
            2,
        )
        .unwrap();
    let conn = Connection::open(&path).unwrap();
    let tables = || {
        let nodes = conn
            .prepare("SELECT account_scope,collection_id,parent_id,name,created_at,updated_at FROM local_collections ORDER BY account_scope,collection_id")
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let items = conn
            .prepare("SELECT account_scope,collection_id,entry_id,added_at FROM local_collection_items ORDER BY account_scope,collection_id,entry_id")
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        (nodes, items)
    };
    let base = DeletedCollectionSnapshot {
        root: DeletedCollectionNode {
            id: "restore-root".into(),
            parent_id: None,
            name: "root".into(),
            created_at: 10,
            updated_at: 11,
            sort_key: 0,
        },
        descendants: vec![DeletedCollectionNode {
            id: "restore-child".into(),
            parent_id: Some("restore-root".into()),
            name: "child".into(),
            created_at: 12,
            updated_at: 13,
            sort_key: 0,
        }],
        items: vec![DeletedCollectionItem {
            collection_id: "restore-child".into(),
            entry_id: "restored-entry".into(),
            added_at: 14,
        }],
    };
    let mut duplicate_descendant_id = base.clone();
    duplicate_descendant_id
        .descendants
        .push(duplicate_descendant_id.descendants[0].clone());
    let mut root_as_descendant = base.clone();
    root_as_descendant.descendants[0].id = root_as_descendant.root.id.clone();
    let mut missing_parent = base.clone();
    missing_parent.descendants[0].parent_id = Some("missing-parent".into());
    let mut detached_cycle = base.clone();
    detached_cycle.descendants[0].parent_id = Some("cycle-node".into());
    detached_cycle.descendants.push(DeletedCollectionNode {
        id: "cycle-node".into(),
        parent_id: Some("restore-child".into()),
        name: "cycle".into(),
        created_at: 15,
        updated_at: 16,
        sort_key: 3072,
    });
    let mut root_parent_in_snapshot = base.clone();
    root_parent_in_snapshot.root.parent_id = Some("restore-child".into());
    let mut invalid_root_name = base.clone();
    invalid_root_name.root.name = " \t ".into();
    let mut invalid_descendant_name = base.clone();
    invalid_descendant_name.descendants[0].name = "".into();
    let mut item_for_unknown_collection = base.clone();
    item_for_unknown_collection.items[0].collection_id = "unknown-collection".into();
    let mut duplicate_item = base.clone();
    duplicate_item.items.push(duplicate_item.items[0].clone());

    let malformed = [
        ("duplicate descendant id", duplicate_descendant_id),
        ("root id among descendants", root_as_descendant),
        ("descendant parent outside snapshot", missing_parent),
        ("unreachable descendant cycle", detached_cycle),
        ("root parent inside snapshot", root_parent_in_snapshot),
        ("invalid root name", invalid_root_name),
        ("invalid descendant name", invalid_descendant_name),
        ("item outside snapshot", item_for_unknown_collection),
        ("duplicate membership", duplicate_item),
    ];
    for (case, snapshot) in malformed {
        let before = tables();
        assert_eq!(
            store.restore("a", snapshot),
            Err(DomainError::InvalidInput),
            "malformed snapshot case: {case}"
        );
        assert_eq!(tables(), before, "tables changed for case: {case}");
    }
}

#[test]
fn col_2a_delete_is_one_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("atomic.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let root = store.create("a", None, "root", 1).unwrap();
    let child = store
        .create("a", Some(&root.collection_id), "child", 2)
        .unwrap();
    store
        .set_memberships(
            "a",
            &ids(&["entry"]),
            std::slice::from_ref(&child.collection_id),
            &[],
            3,
        )
        .unwrap();
    let conn = Connection::open(&path).unwrap();
    conn.execute("CREATE TRIGGER fail_collection_delete BEFORE DELETE ON local_collections BEGIN SELECT RAISE(ABORT,'forced'); END", []).unwrap();
    assert_eq!(
        store.delete("a", &root.collection_id),
        Err(DomainError::StorageFailed)
    );
    assert_eq!(store.list_tree("a").unwrap().len(), 2);
    assert_eq!(
        store
            .list_items("a", &child.collection_id, false)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn col_2a_delete_preview_counts_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("preview.sqlite")).unwrap();
    let root = store.create("a", None, "root", 1).unwrap();
    let child = store
        .create("a", Some(&root.collection_id), "child", 2)
        .unwrap();
    store
        .set_memberships(
            "a",
            &ids(&["same", "one"]),
            std::slice::from_ref(&root.collection_id),
            &[],
            3,
        )
        .unwrap();
    store
        .set_memberships(
            "a",
            &ids(&["same", "two"]),
            std::slice::from_ref(&child.collection_id),
            &[],
            4,
        )
        .unwrap();
    assert_eq!(
        store.delete_preview("a", &root.collection_id).unwrap(),
        mypikpak_domain::collections::CollectionDeletePreview {
            descendants: 1,
            distinct_items: 3
        }
    );
}

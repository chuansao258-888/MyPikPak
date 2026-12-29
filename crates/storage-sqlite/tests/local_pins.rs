#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use std::{sync::mpsc, time::Duration};

use common::search::{A, B, coverage, open, row};
use mypikpak_core::{
    drive::LocalPinStore,
    search::ports::{IndexedEntry, SearchIndexStore},
};
use mypikpak_domain::drive::{EntryCategory, EntryKind, LocalPin};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};

const PACK_FROM_SHARED: &str = "Pack From Shared";
const MY_PACK: &str = "My Pack";

fn root_folder(id: &str, name: &str) -> IndexedEntry {
    let mut entry = row(id, name, Some(1));
    entry.parent_id = None;
    entry.entry_kind = EntryKind::Folder;
    entry.category = EntryCategory::Folder;
    entry
}

fn activate(store: &SqliteTransferStore, account: &str, entries: &[IndexedEntry]) {
    let generation = store.begin_generation(account, 1).unwrap();
    store.insert_batch(account, generation, entries).unwrap();
    store
        .activate_generation(
            account,
            generation,
            coverage(true),
            1,
            entries.len() as u64,
            2,
        )
        .unwrap();
}

fn pin_names(store: &SqliteTransferStore, account: &str) -> Vec<String> {
    store
        .list(account)
        .unwrap()
        .into_iter()
        .map(|pin| pin.name)
        .collect()
}

fn user_pin(id: &str, name: &str, pinned_at: i64) -> LocalPin {
    LocalPin {
        entry_id: id.into(),
        parent_id: None,
        name: name.into(),
        entry_kind: EntryKind::Folder,
        category: EntryCategory::Folder,
        pinned_at,
    }
}

#[test]
fn pin_1a_migration_0013_crud_and_account_isolation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pins.sqlite3");
    let store = SqliteTransferStore::open(&path).unwrap();
    for (account, id, timestamp) in [("a", "one", 1), ("a", "two", 2), ("b", "one", 3)] {
        store
            .pin(
                account,
                &LocalPin {
                    entry_id: id.into(),
                    parent_id: None,
                    name: id.into(),
                    entry_kind: EntryKind::File,
                    category: EntryCategory::Other,
                    pinned_at: timestamp,
                },
            )
            .unwrap();
    }
    store.rename("a", "one", "renamed").unwrap();
    store.move_to("a", "one", Some("folder")).unwrap();
    let rows = store.list("a").unwrap();
    assert_eq!(rows[1].parent_id.as_deref(), Some("folder"));
    let pins: Vec<(String, String)> = rows.into_iter().map(|p| (p.entry_id, p.name)).collect();
    assert_eq!(
        pins,
        [
            ("two".into(), "two".into()),
            ("one".into(), "renamed".into())
        ]
    );
    store.unpin("a", "one").unwrap();
    assert_eq!(store.list("a").unwrap().len(), 1);
    assert_eq!(store.list("b").unwrap()[0].name, "one");
}

#[test]
fn lc113_the_two_folders_are_pinned_once_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    activate(
        &store,
        A,
        &[
            root_folder("shared", PACK_FROM_SHARED),
            root_folder("mine", MY_PACK),
        ],
    );

    assert!(store.apply_defaults(A).unwrap().changed);
    let first = store.list(A).unwrap();
    assert_eq!(
        first
            .iter()
            .map(|pin| pin.name.as_str())
            .collect::<Vec<_>>(),
        vec![PACK_FROM_SHARED, MY_PACK]
    );
    assert_eq!(first[0].entry_id, "shared");
    assert_eq!(first[1].entry_id, "mine");
    assert!(first.iter().all(|pin| pin.parent_id.is_none()));
    assert!(
        first
            .iter()
            .all(|pin| pin.entry_kind == EntryKind::Folder && pin.category == EntryCategory::Folder)
    );
    assert!(first[0].pinned_at > first[1].pinned_at);

    assert!(!store.apply_defaults(A).unwrap().changed);
    assert_eq!(store.list(A).unwrap(), first);
}

#[test]
fn lc113_an_unpinned_default_stays_unpinned() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    activate(
        &store,
        A,
        &[
            root_folder("shared", PACK_FROM_SHARED),
            root_folder("mine", MY_PACK),
        ],
    );

    assert!(store.apply_defaults(A).unwrap().changed);
    store.unpin(A, "shared").unwrap();
    assert!(!store.apply_defaults(A).unwrap().changed);
    assert_eq!(pin_names(&store, A), vec![MY_PACK]);
}

#[test]
fn lc113_a_folder_that_appears_later_is_pinned_then() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    assert_eq!(
        store.apply_defaults(A).unwrap(),
        mypikpak_core::drive::DefaultPins {
            changed: false,
            pending: true
        }
    );
    activate(&store, A, &[root_folder("shared", PACK_FROM_SHARED)]);
    assert_eq!(
        store.apply_defaults(A).unwrap(),
        mypikpak_core::drive::DefaultPins {
            changed: true,
            pending: true
        }
    );
    assert_eq!(pin_names(&store, A), vec![PACK_FROM_SHARED]);

    let generation = store.begin_generation(A, 2).unwrap();
    store
        .insert_batch(A, generation, &[root_folder("mine", MY_PACK)])
        .unwrap();
    store
        .activate_generation(A, generation, coverage(true), 1, 1, 3)
        .unwrap();

    assert_eq!(
        store.apply_defaults(A).unwrap(),
        mypikpak_core::drive::DefaultPins {
            changed: true,
            pending: false
        }
    );
    assert_eq!(pin_names(&store, A), vec![PACK_FROM_SHARED, MY_PACK]);
    assert_eq!(
        store.apply_defaults(A).unwrap(),
        mypikpak_core::drive::DefaultPins {
            changed: false,
            pending: false
        }
    );
}

#[test]
fn lc113_a_pin_of_the_user_keeps_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    activate(
        &store,
        A,
        &[
            root_folder("shared", PACK_FROM_SHARED),
            root_folder("mine", MY_PACK),
        ],
    );
    store
        .pin(A, &user_pin("user-first", "User folder", 20))
        .unwrap();
    store
        .pin(A, &user_pin("shared", PACK_FROM_SHARED, 7))
        .unwrap();

    assert!(store.apply_defaults(A).unwrap().changed);
    let pins = store.list(A).unwrap();
    assert_eq!(
        pins.iter()
            .map(|pin| (pin.entry_id.as_str(), pin.pinned_at))
            .collect::<Vec<_>>(),
        vec![("user-first", 20), ("shared", 7), ("mine", 6),]
    );
    assert!(!store.apply_defaults(A).unwrap().changed);
}

#[test]
fn lc113_only_folders_in_the_root_with_the_exact_name() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut root_file = row("file", PACK_FROM_SHARED, Some(1));
    root_file.category = EntryCategory::Other;
    let mut nested = root_folder("nested", PACK_FROM_SHARED);
    nested.parent_id = Some("parent".into());
    let mut lower_case = root_folder("lower", "pack from shared");
    lower_case.display_name = "pack from shared".into();
    let mut trailing = root_folder("trailing", "Pack From Shared ");
    trailing.display_name = "Pack From Shared ".into();
    activate(
        &store,
        A,
        &[
            root_file,
            nested,
            lower_case,
            trailing,
            root_folder("other", "Other"),
        ],
    );

    assert!(!store.apply_defaults(A).unwrap().changed);
    assert!(store.list(A).unwrap().is_empty());
}

#[test]
fn lc113_with_both_marks_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    let store = open(&dir);
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO local_pin_defaults(account_scope, name) VALUES (?1, ?2), (?1, ?3)",
        params![A, PACK_FROM_SHARED, MY_PACK],
    )
    .unwrap();
    drop(conn);

    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate_store = store.clone();
    let gate = std::thread::spawn(move || {
        gate_store
            .gate_write_tx_for_test(entered_tx, release_rx)
            .unwrap();
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the writer gate starts");

    let (result_tx, result_rx) = mpsc::channel();
    let probe_store = store.clone();
    let probe = std::thread::spawn(move || {
        let _ = result_tx.send(probe_store.apply_defaults(A));
    });
    let result = result_rx.recv_timeout(Duration::from_secs(2));
    release_tx.send(()).unwrap();
    probe.join().unwrap();
    gate.join().unwrap();

    assert!(
        !result
            .expect("the marked read never waits for the writer")
            .unwrap()
            .changed
    );
    assert!(store.list(A).unwrap().is_empty());
}

#[test]
fn lc113_the_folder_lookup_uses_its_index() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let path = dir.path().join("mypikpak.sqlite3");
    drop(store);
    let conn = Connection::open(path).unwrap();
    let plan: Vec<String> = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT e.entry_id
             FROM search_index_generations g
             CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_folder
             WHERE g.account_scope = ?1
               AND g.state = 'active'
               AND e.account_scope = g.account_scope
               AND e.generation = g.generation
               AND e.parent_id IS NULL
               AND e.entry_kind = 'folder'
               AND e.display_name = ?2
             ORDER BY e.entry_id
             LIMIT 1",
        )
        .unwrap()
        .query_map(params![A, PACK_FROM_SHARED], |row| row.get(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(
        plan.iter()
            .any(|line| line.contains("idx_search_entries_folder")),
        "plan: {plan:?}"
    );
}

#[test]
fn lc113_accounts_are_apart() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    activate(&store, A, &[root_folder("shared-a", PACK_FROM_SHARED)]);
    activate(&store, B, &[root_folder("shared-b", PACK_FROM_SHARED)]);

    assert!(store.apply_defaults(A).unwrap().changed);
    assert!(store.apply_defaults(B).unwrap().changed);
    assert_eq!(store.list(A).unwrap()[0].entry_id.as_str(), "shared-a");
    assert_eq!(store.list(B).unwrap()[0].entry_id.as_str(), "shared-b");

    store.unpin(A, "shared-a").unwrap();
    assert!(!store.apply_defaults(A).unwrap().changed);
    assert!(store.list(A).unwrap().is_empty());
    assert_eq!(store.list(B).unwrap().len(), 1);
}

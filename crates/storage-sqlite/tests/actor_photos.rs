#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::{library::LibraryStore, transfers::ports::StorageError};
use mypikpak_domain::library::EntitySort;
use mypikpak_storage_sqlite::SqliteTransferStore;
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

const DAY_MS: i64 = 86_400_000;
const NOW: i64 = 1_000 * DAY_MS;

fn store() -> (tempfile::TempDir, PathBuf, SqliteTransferStore) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite3");
    let store = SqliteTransferStore::open(&path).unwrap();
    (dir, path, store)
}

#[test]
fn aph_r3_missing_predicate_matrix_and_save_rules() {
    let (_dir, path, store) = store();
    store
        .save_actor_photo("a", "fresh", "none", NOW - 29 * DAY_MS, 1, None)
        .unwrap();
    store
        .save_actor_photo("a", "stale", "none", NOW - 31 * DAY_MS, 1, None)
        .unwrap();
    store
        .save_actor_photo("a", "changed", "none", NOW - 100, 1, None)
        .unwrap();
    store
        .save_actor_photo("a", "has_ok", "ok", 50, 1, Some(&[1, 2, 3]))
        .unwrap();
    assert!(!store.has_actor_photo("a", "fresh").unwrap());
    assert!(store.has_actor_photo("a", "has_ok").unwrap());
    // A late `none` never replaces an `ok` row.
    store
        .save_actor_photo("a", "has_ok", "none", 500, 1, None)
        .unwrap();
    assert_eq!(
        store.actor_photo("a", "has_ok").unwrap(),
        Some(vec![1, 2, 3])
    );
    // An older checked_at never replaces a newer one.
    store
        .save_actor_photo("a", "has_ok", "ok", 40, 1, Some(&[9]))
        .unwrap();
    assert_eq!(
        store.actor_photo("a", "has_ok").unwrap(),
        Some(vec![1, 2, 3])
    );
    // The size check: 49152 bytes is the stored maximum, 49153 is refused.
    assert!(
        store
            .save_actor_photo("a", "max", "ok", 10, 1, Some(&vec![1; 49_152]))
            .is_ok()
    );
    assert!(
        store
            .save_actor_photo("a", "max", "ok", 11, 1, Some(&vec![1; 49_153]))
            .is_err()
    );

    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name,work_count,avatar_entry_id) VALUES
           (1,'a','actor','Zero','zero',0,NULL),
           (2,'a','actor','Cloud','cloud',2,'drive-entry'),
           (3,'a','actor','Missing','missing',1,NULL),
           (4,'a','actor','Fresh','fresh',1,NULL),
           (5,'a','actor','Stale','stale',1,NULL),
           (6,'a','actor','Changed','changed',2,NULL),
           (7,'a','actor','HasOk','has_ok',1,NULL);",
    )
    .unwrap();
    drop(conn);

    // Missing: zero works and cloud avatars are excluded; fresh `none` is
    // excluded; stale `none` and a changed work_count are missing again;
    // `ok` stays even after a late `none`.
    assert_eq!(store.missing_photo_count("a", NOW).unwrap(), 3);
    let missing = store.missing_photo_actors("a", NOW, 500).unwrap();
    assert_eq!(
        missing
            .iter()
            .map(|actor| actor.name.as_str())
            .collect::<Vec<_>>(),
        ["Changed", "Missing", "Stale"]
    );
}

#[test]
fn aph_r1_photo_at_joins_and_missing_count_page() {
    let (_dir, path, store) = store();
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name,work_count) VALUES
           (1,'a','actor','Missing','missing',1),
           (2,'a','actor','Ada','ada',1),
           (3,'a','series','Ser','ser',1);
         INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES
           ('a','w1','r','scraped',1,'SSIS-001',1,1);
         INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES
           ('a','w1',2,'actor',0),('a','w1',3,'series',0);",
    )
    .unwrap();
    drop(conn);
    store
        .save_actor_photo("a", "ada", "ok", 1234, 1, Some(&[7, 8]))
        .unwrap();

    assert_eq!(store.missing_photo_count("a", NOW).unwrap(), 1);
    let page = store
        .entities_page("a", "actor", EntitySort::Count, None, None, 10)
        .unwrap();
    assert_eq!(page.missing_photos, Some(1));
    let ada = page.items.iter().find(|item| item.entity_id == 2).unwrap();
    assert_eq!(ada.photo_at, Some(1234));
    let series = store
        .entities_page("a", "series", EntitySort::Count, None, None, 10)
        .unwrap();
    assert_eq!(series.missing_photos, None);
    assert_eq!(series.items[0].photo_at, None);

    let queried = store
        .entities_page("a", "actor", EntitySort::Count, None, Some("ad"), 10)
        .unwrap();
    assert_eq!(queried.missing_photos, None);
    let first = store
        .entities_page("a", "actor", EntitySort::Count, None, None, 1)
        .unwrap();
    let cursor = first.next_cursor.expect("second actor page exists");
    let second = store
        .entities_page("a", "actor", EntitySort::Count, Some(&cursor), None, 10)
        .unwrap();
    assert_eq!(second.missing_photos, None);

    let single = store.work_detail("a", "w1").unwrap();
    assert_eq!(single.actors[0].photo_at, Some(1234));
    assert_eq!(single.series.as_ref().unwrap().photo_at, None);
    let batch = store.work_details("a", &["w1".into()]).unwrap();
    assert_eq!(batch[0].actors[0].photo_at, None);
}

#[test]
fn aph_r4_photo_work_codes_effective_code_newest_first_and_prune() {
    let (_dir, path, store) = store();
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name,work_count) VALUES
           (1,'a','actor','Ada','ada',5),
           (2,'a','actor','Gone','gone',0);
         INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,manual_code,code_kind,release_date,discovered_at,updated_at) VALUES
           ('a','w1','r','scraped',1,'SSIS-001',NULL,'censored','2025-01-01',1,1),
           ('a','w2','r','scraped',1,'SSIS-002','MAN-2','censored','2025-02-01',2,1),
           ('a','w3','r','scraped',1,'SSIS-003',NULL,'censored','2025-03-01',3,1),
           ('a','w4','r','scraped',1,'SSIS-004',NULL,'censored','2025-04-01',4,1),
           ('a','w5','r','scraped',0,'SSIS-005',NULL,'censored','2025-05-01',5,1),
           ('a','w6','r','no_code',1,NULL,NULL,NULL,NULL,6,1),
           ('a','w7','r','no_code',1,NULL,NULL,NULL,'2025-06-01',7,1),
           ('a','w8','r','no_code',1,NULL,NULL,NULL,'2025-07-01',8,1),
           ('a','w9','r','no_code',1,NULL,NULL,NULL,'2025-08-01',9,1);
         INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES
           ('a','w1',1,'actor',0),('a','w2',1,'actor',1),('a','w3',1,'actor',2),
           ('a','w4',1,'actor',3),('a','w5',1,'actor',4),('a','w6',1,'actor',5),
           ('a','w7',1,'actor',6),('a','w8',1,'actor',7),('a','w9',1,'actor',8);",
    )
    .unwrap();
    drop(conn);
    let codes = store.photo_work_codes("a", &[1]).unwrap();
    assert_eq!(
        codes
            .iter()
            .map(|row| row.code.as_str())
            .collect::<Vec<_>>(),
        ["SSIS-004", "SSIS-003", "MAN-2"]
    );
    assert!(
        codes
            .iter()
            .all(|row| row.code_kind.as_deref() == Some("censored"))
    );

    store
        .save_actor_photo("a", "gone", "ok", 10, 0, Some(&[1]))
        .unwrap();
    store.prune_actor_photos("a").unwrap();
    assert_eq!(store.actor_photo("a", "gone").unwrap(), None);
}

/// F-05 / STU-B05: the prune and the saves of a run queue behind user writes.
#[test]
fn aph_r9_the_prune_and_the_saves_let_a_user_write_pass() {
    let (_dir, path, store) = store();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO library_actor_photos(account_scope,folded_name,state,checked_at,work_count,image)
             VALUES ('a','gone','ok',10,1,X'01');
             INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name,work_count)
             VALUES (1,'a','actor','New','new',1);",
        )
        .unwrap();
    let store = Arc::new(store);
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate_store = Arc::clone(&store);
    let gate = thread::spawn(move || {
        gate_store
            .submit_background_for_test(move |_| {
                entered_tx.send(()).map_err(|_| StorageError::Failed)?;
                release_rx
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(|_| StorageError::Failed)
            })
            .unwrap();
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the gate must hold the writer");

    let prune_store = Arc::clone(&store);
    let prune = thread::spawn(move || prune_store.prune_actor_photos("a"));
    thread::sleep(Duration::from_millis(50));
    let save_store = Arc::clone(&store);
    let save =
        thread::spawn(move || save_store.save_actor_photo("a", "new", "ok", 20, 1, Some(&[2])));
    thread::sleep(Duration::from_millis(50));
    let user_store = Arc::clone(&store);
    let user = thread::spawn(move || {
        let (seen_tx, seen_rx) = mpsc::channel();
        user_store
            .submit_foreground_for_test(move |conn| {
                let names = conn
                    .prepare(
                        "SELECT folded_name FROM library_actor_photos INDEXED BY idx_library_actor_photos_state ORDER BY folded_name",
                    )
                    .and_then(|mut stmt| {
                        stmt.query_map([], |row| row.get::<_, String>(0))?
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .map_err(|_| StorageError::Failed)?;
                seen_tx.send(names).map_err(|_| StorageError::Failed)
            })
            .unwrap();
        seen_rx.recv_timeout(Duration::from_secs(5)).unwrap()
    });
    thread::sleep(Duration::from_millis(50));
    release_tx.send(()).unwrap();

    assert_eq!(
        user.join().unwrap(),
        ["gone"],
        "the user write queued last must run before the prune and the save"
    );
    prune.join().unwrap().unwrap();
    save.join().unwrap().unwrap();
    gate.join().unwrap();
    assert_eq!(store.actor_photo("a", "gone").unwrap(), None);
    assert_eq!(store.actor_photo("a", "new").unwrap(), Some(vec![2]));
}

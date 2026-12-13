#[allow(dead_code)]
#[path = "common/search.rs"]
mod search;
use mypikpak_core::{
    library::LibraryStore,
    search::ports::{IndexPatch, IndexedEntry, SearchIndexStore},
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    library::{FacetFilter, WorkSort, WorkState},
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};

fn row(
    id: &str,
    parent: Option<&str>,
    kind: EntryKind,
    category: EntryCategory,
    name: &str,
) -> IndexedEntry {
    let mut e = search::row(id, name, None);
    e.parent_id = parent.map(str::to_owned);
    e.entry_kind = kind;
    e.category = category;
    e
}
fn fixture(two_roots: bool) -> (tempfile::TempDir, SqliteTransferStore, i64) {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).unwrap();
    let g = store.begin_generation(search::A, 1).unwrap();
    let mut entries = vec![
        row(
            "root-a",
            None,
            EntryKind::Folder,
            EntryCategory::Folder,
            "Root A",
        ),
        row(
            "work-a",
            Some("root-a"),
            EntryKind::Folder,
            EntryCategory::Folder,
            "ABP-123 Film",
        ),
        row(
            "video-a",
            Some("work-a"),
            EntryKind::File,
            EntryCategory::Video,
            "ABP-123.mp4",
        ),
    ];
    if two_roots {
        entries.extend([
            row(
                "root-b",
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                "Root B",
            ),
            row(
                "work-b",
                Some("root-b"),
                EntryKind::Folder,
                EntryCategory::Folder,
                "HEYZO-010120-001",
            ),
            row(
                "video-b",
                Some("work-b"),
                EntryKind::File,
                EntryCategory::Video,
                "video.mp4",
            ),
        ]);
    }
    store.insert_batch(search::A, g, &entries).unwrap();
    store
        .activate_generation(
            search::A,
            g,
            search::coverage(true),
            1,
            entries.len() as u64,
            2,
        )
        .unwrap();
    set_coverage(&dir, g, "root-a", true);
    set_coverage(&dir, g, "work-a", true);
    if two_roots {
        set_coverage(&dir, g, "root-b", true);
        set_coverage(&dir, g, "work-b", true);
    }
    (dir, store, g)
}
fn set_coverage(dir: &tempfile::TempDir, g: i64, id: &str, complete: bool) {
    let c = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
    c.execute("INSERT OR REPLACE INTO search_folder_coverage(account_scope,generation,parent_id,complete,last_reconciled_at) VALUES(?1,?2,?3,?4,1)",params![search::A,g,id,complete]).unwrap();
}
fn import(store: &SqliteTransferStore, ids: &[&str]) {
    LibraryStore::import_roots(
        store,
        search::A,
        &ids.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        10,
    )
    .unwrap();
    LibraryStore::sync_now(store, search::A).unwrap();
}

#[test]
fn lib_b02_discovery_reads_index_only() {
    let (_dir, store, _) = fixture(false);
    import(&store, &["root-a"]);
    let page = LibraryStore::works_page(
        &store,
        search::A,
        &FacetFilter::default(),
        WorkSort::Added,
        None,
        10,
    )
    .unwrap();
    assert_eq!(page.0.len(), 1);
    assert_eq!(page.0[0].folder_id, "work-a");
}

#[test]
fn lib_b02_sync_diff_insert_missing_outside() {
    let (dir, store, g) = fixture(false);
    import(&store, &["root-a"]);
    store
        .apply_active_patches(search::A, &[IndexPatch::Delete("video-a".into())], None)
        .unwrap();
    LibraryStore::sync_now(&store, search::A).unwrap();
    let page = LibraryStore::works_page(
        &store,
        search::A,
        &FacetFilter::default(),
        WorkSort::Added,
        None,
        10,
    )
    .unwrap();
    assert!(page.0.is_empty());
    let c = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
    let state: String = c
        .query_row(
            "SELECT state FROM library_works WHERE folder_id='work-a'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(state, "outside");
    set_coverage(&dir, g, "root-a", true);
}

#[test]
fn lib_b02_moved_folder_keeps_metadata() {
    let (dir, store, _) = fixture(true);
    import(&store, &["root-a", "root-b"]);
    let c = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
    c.execute("UPDATE library_works SET state='scraped',scraped_at=100,source='test-source',title='kept title' WHERE folder_id='work-a'", []).unwrap();
    LibraryStore::set_manual_code(&store, search::A, "work-a", Some("MANUAL-9"), 20).unwrap();
    {
        let c = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
        c.execute("UPDATE library_works SET title='Retained title',state='scraped' WHERE folder_id='work-a'",[]).unwrap();
    }
    store
        .apply_active_patches(
            search::A,
            &[IndexPatch::Move {
                entry_id: "work-a".into(),
                parent_id: Some("root-b".into()),
                display_name: None,
                folded_name: None,
            }],
            None,
        )
        .unwrap();
    LibraryStore::sync_now(&store, search::A).unwrap();
    let page = LibraryStore::works_page(
        &store,
        search::A,
        &FacetFilter::default(),
        WorkSort::Added,
        None,
        10,
    )
    .unwrap();
    let moved = page.0.iter().find(|w| w.folder_id == "work-a").unwrap();
    assert_eq!(moved.root_id, "root-b");
    assert_eq!(moved.manual_code.as_deref(), Some("MANUAL-9"));
    assert_eq!(moved.title.as_deref(), Some("Retained title"));
}

#[test]
fn lib_b02_partial_coverage_keeps_state() {
    let (dir, store, g) = fixture(false);
    import(&store, &["root-a"]);
    {
        let c = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
        c.execute(
            "UPDATE library_works SET state='failed' WHERE folder_id='work-a'",
            [],
        )
        .unwrap();
    }
    store
        .apply_active_patches(search::A, &[IndexPatch::Delete("video-a".into())], None)
        .unwrap();
    set_coverage(&dir, g, "work-a", false);
    LibraryStore::sync_now(&store, search::A).unwrap();
    let p = LibraryStore::works_page(
        &store,
        search::A,
        &FacetFilter::default(),
        WorkSort::Added,
        None,
        10,
    )
    .unwrap();
    assert_eq!(p.0[0].state, WorkState::Failed);

    let (dir, store, _g) = fixture(false);
    import(&store, &["root-a"]);
    let next = store.begin_generation(search::A, 2).unwrap();
    let next_entries = [
        row(
            "root-a",
            None,
            EntryKind::Folder,
            EntryCategory::Folder,
            "Root A",
        ),
        row(
            "sibling",
            Some("root-a"),
            EntryKind::Folder,
            EntryCategory::Folder,
            "sibling",
        ),
    ];
    store.insert_batch(search::A, next, &next_entries).unwrap();
    store
        .activate_generation(search::A, next, search::coverage(true), 1, 2, 2)
        .unwrap();
    set_coverage(&dir, next, "root-a", true);
    set_coverage(&dir, next, "sibling", false);
    LibraryStore::sync_now(&store, search::A).unwrap();
    let c = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
    let state: String = c
        .query_row(
            "SELECT state FROM library_works WHERE folder_id='work-a'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(state, "missing");
}

#[test]
fn lib_b02_building_generation_not_used() {
    let (_dir, store, _) = fixture(false);
    import(&store, &["root-a"]);
    let building = store.begin_generation(search::A, 3).unwrap();
    store
        .insert_batch(
            search::A,
            building,
            &[row(
                "work-building",
                Some("root-a"),
                EntryKind::Folder,
                EntryCategory::Folder,
                "IPX-999",
            )],
        )
        .unwrap();
    LibraryStore::sync_now(&store, search::A).unwrap();
    let page = LibraryStore::works_page(
        &store,
        search::A,
        &FacetFilter::default(),
        WorkSort::Added,
        None,
        10,
    )
    .unwrap();
    assert_eq!(page.0.len(), 1);
    assert_eq!(page.0[0].folder_id, "work-a");
}

#[test]
fn lib_b02_patch_recomputes_only_affected_chain() {
    let (_dir, store, _) = fixture(true);
    import(&store, &["root-a", "root-b"]);
    store
        .apply_active_patches(search::A, &[IndexPatch::Delete("video-a".into())], None)
        .unwrap();
    let result = LibraryStore::sync_parents(&store, search::A, &["root-a".into()]).unwrap();
    assert_eq!(result.0, 0);
    let all = LibraryStore::works_page(
        &store,
        search::A,
        &FacetFilter::default(),
        WorkSort::Added,
        None,
        10,
    )
    .unwrap();
    assert_eq!(
        all.0
            .iter()
            .map(|w| w.folder_id.as_str())
            .collect::<Vec<_>>(),
        ["work-b"]
    );
}

#[test]
fn lib_b02_move_out_and_back() {
    let (dir, store, _) = fixture(true);
    import(&store, &["root-a", "root-b"]);
    let c = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
    c.execute("UPDATE library_works SET state='scraped',scraped_at=1,source='manual',title='kept title' WHERE folder_id='work-a'", []).unwrap();
    store
        .apply_active_patches(
            search::A,
            &[IndexPatch::Move {
                entry_id: "work-a".into(),
                parent_id: Some("root-b".into()),
                display_name: None,
                folded_name: None,
            }],
            None,
        )
        .unwrap();
    LibraryStore::sync_now(&store, search::A).unwrap();
    let state: String = c
        .query_row(
            "SELECT state FROM library_works WHERE folder_id='work-a'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(state, "scraped");
    store
        .apply_active_patches(
            search::A,
            &[IndexPatch::Move {
                entry_id: "work-a".into(),
                parent_id: Some("root-a".into()),
                display_name: None,
                folded_name: None,
            }],
            None,
        )
        .unwrap();
    LibraryStore::sync_now(&store, search::A).unwrap();
    let page = LibraryStore::works_page(
        &store,
        search::A,
        &FacetFilter::default(),
        WorkSort::Added,
        None,
        10,
    )
    .unwrap();
    assert!(page.0.iter().any(|w| w.folder_id == "work-a"
        && w.root_id == "root-a"
        && w.state == WorkState::Scraped
        && w.title.as_deref() == Some("kept title")));
}

#[test]
fn lib_b02_root_itself_with_videos_is_a_work() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).unwrap();
    let g = store.begin_generation(search::A, 1).unwrap();
    store
        .insert_batch(
            search::A,
            g,
            &[
                row(
                    "root",
                    None,
                    EntryKind::Folder,
                    EntryCategory::Folder,
                    "FC2-PPV-1234567",
                ),
                row(
                    "video",
                    Some("root"),
                    EntryKind::File,
                    EntryCategory::Video,
                    "movie.mp4",
                ),
            ],
        )
        .unwrap();
    store
        .activate_generation(search::A, g, search::coverage(true), 1, 2, 2)
        .unwrap();
    set_coverage(&dir, g, "root", true);
    import(&store, &["root"]);
    let p = LibraryStore::works_page(
        &store,
        search::A,
        &FacetFilter::default(),
        WorkSort::Added,
        None,
        10,
    )
    .unwrap();
    assert_eq!(p.0[0].folder_id, "root");
}

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[allow(dead_code)]
#[path = "common/search.rs"]
mod search;
use mypikpak_core::{
    library::{
        LibraryStore,
        ports::{
            CoverResolver, HttpRequest, HttpResponse, LibraryFuture, NfoItem, ScrapeHttp,
            ScrapeSource,
        },
        scrape::queue::{ScrapeRouter, Sources},
    },
    search::ports::{IndexPatch, IndexedEntry, SearchIndexStore},
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    error::DomainError,
    library::{
        CoverSource, FacetFilter, NfoMetadata, ScrapeCandidate, ScrapeDiff, ScrapeOutcome,
        ScrapeSourceKind, WorkSort, WorkState,
    },
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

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
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("mypikpak.sqlite3");
    let store = SqliteTransferStore::open(&db).unwrap();
    let g = store.begin_generation(search::A, 1).unwrap();
    let mut entries = vec![row(
        "root-a",
        None,
        EntryKind::Folder,
        EntryCategory::Folder,
        "Root A",
    )];
    for i in 0..2_000 {
        entries.push(row(
            &format!("work-{i:04}"),
            Some("root-a"),
            EntryKind::Folder,
            EntryCategory::Folder,
            &format!("ABP-{i:04}"),
        ));
        entries.push(row(
            &format!("video-{i:04}"),
            Some(&format!("work-{i:04}")),
            EntryKind::File,
            EntryCategory::Video,
            "v.mp4",
        ));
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
    {
        let c = Connection::open(&db).unwrap();
        c.execute("INSERT INTO search_folder_coverage(account_scope,generation,parent_id,complete,last_reconciled_at) VALUES(?1,?2,'root-a',1,1)", params![search::A, g]).unwrap();
        for i in 0..2_000 {
            c.execute("INSERT INTO search_folder_coverage(account_scope,generation,parent_id,complete,last_reconciled_at) VALUES(?1,?2,?3,1,1)", params![search::A, g, format!("work-{i:04}")]).unwrap();
        }
    }
    import(&store, &["root-a"]);
    {
        let c = Connection::open(&db).unwrap();
        let stored: i64 = c
            .query_row(
                "SELECT count(*) FROM library_works WHERE visible=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, 2_000);
        c.execute("UPDATE library_works SET updated_at=5", [])
            .unwrap();
    }
    store
        .apply_active_patches(search::A, &[IndexPatch::Delete("video-0000".into())], None)
        .unwrap();
    let stats = LibraryStore::sync_parents(&store, search::A, &["root-a".into()]).unwrap();
    assert_eq!(stats.discovered, 1_999);
    assert_eq!(stats.added, 0);
    assert_eq!(stats.rows_written, 1);
    {
        let c = Connection::open(&db).unwrap();
        let touched: i64 = c
            .query_row(
                "SELECT count(*) FROM library_works WHERE updated_at<>5",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(touched, 1);
        let state: String = c
            .query_row(
                "SELECT state FROM library_works WHERE folder_id='work-0000'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(state, "outside");
    }
    // A follow-up full sync sees nothing new to write: only changed rows.
    let stats = LibraryStore::sync_now(&store, search::A).unwrap();
    assert_eq!(stats.discovered, 1_999);
    assert_eq!(stats.rows_written, 0);
}

#[test]
fn lib_b02_missing_requires_complete_last_parent() {
    let decide = |parent_coverage: Option<bool>, keep_parent: bool| -> String {
        let (dir, store, g) = fixture(false);
        import(&store, &["root-a"]);
        {
            let c = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
            c.execute(
                "UPDATE library_works SET state='scraped',scraped_at=9 WHERE folder_id='work-a'",
                [],
            )
            .unwrap();
        }
        let next = store.begin_generation(search::A, 2).unwrap();
        let mut next_entries = vec![row(
            "other",
            None,
            EntryKind::Folder,
            EntryCategory::Folder,
            "Other",
        )];
        if keep_parent {
            next_entries.push(row(
                "root-a",
                None,
                EntryKind::Folder,
                EntryCategory::Folder,
                "Root A",
            ));
        }
        store.insert_batch(search::A, next, &next_entries).unwrap();
        store
            .activate_generation(
                search::A,
                next,
                search::coverage(true),
                1,
                next_entries.len() as u64,
                2,
            )
            .unwrap();
        if let Some(complete) = parent_coverage
            && keep_parent
        {
            set_coverage(&dir, next, "root-a", complete);
        }
        let _ = g;
        LibraryStore::sync_now(&store, search::A).unwrap();
        let c = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
        c.query_row(
            "SELECT state FROM library_works WHERE folder_id='work-a'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    // Last parent present and completely covered → missing.
    assert_eq!(decide(Some(true), true), "missing");
    // Last parent present but incompletely covered → state unchanged.
    assert_eq!(decide(Some(false), true), "scraped");
    // Last parent absent from the active generation → state unchanged.
    assert_eq!(decide(None, false), "scraped");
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

fn pacopacomama_fixture() -> (tempfile::TempDir, SqliteTransferStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).unwrap();
    let g = store.begin_generation(search::A, 1).unwrap();
    let entries = [
        row(
            "root",
            None,
            EntryKind::Folder,
            EntryCategory::Folder,
            "Root",
        ),
        row(
            "work",
            Some("root"),
            EntryKind::Folder,
            EntryCategory::Folder,
            "pacopacomama 010121_001",
        ),
        row(
            "video",
            Some("work"),
            EntryKind::File,
            EntryCategory::Video,
            "movie.mp4",
        ),
    ];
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
    set_coverage(&dir, g, "root", true);
    set_coverage(&dir, g, "work", true);
    import(&store, &["root"]);
    (dir, store)
}

#[test]
fn migration_0027_code_kind_backfill() {
    // R6: 0027 adds a nullable `code_kind`; the next discover recomputes it
    // from the folder + largest video for rows that predate the column, while
    // D2Pass keeps its original `_` separator in `code`.
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).unwrap();
    let g = store.begin_generation(search::A, 1).unwrap();
    let entries = [
        row(
            "root",
            None,
            EntryKind::Folder,
            EntryCategory::Folder,
            "Root",
        ),
        row(
            "work",
            Some("root"),
            EntryKind::Folder,
            EntryCategory::Folder,
            "1PON-010121_001",
        ),
        row(
            "video",
            Some("work"),
            EntryKind::File,
            EntryCategory::Video,
            "movie.mp4",
        ),
    ];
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
    set_coverage(&dir, g, "root", true);
    set_coverage(&dir, g, "work", true);
    import(&store, &["root"]);
    let db = dir.path().join("mypikpak.sqlite3");
    // Simulate a row that existed before 0027.
    Connection::open(&db)
        .unwrap()
        .execute(
            "UPDATE library_works SET code_kind=NULL WHERE folder_id='work'",
            [],
        )
        .unwrap();
    LibraryStore::sync_now(&store, search::A).unwrap();
    let stored: (String, String) = Connection::open(&db)
        .unwrap()
        .query_row(
            "SELECT code,code_kind FROM library_works WHERE folder_id='work'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored.0, "010121_001");
    assert_eq!(stored.1, "d2pass_one_pondo");

    // CRX-1: a manual code is the effective code, so its kind wins even when
    // the discovered folder extracts a different family.
    Connection::open(&db)
        .unwrap()
        .execute(
            "UPDATE library_works SET manual_code='010121-001',code_kind=NULL WHERE folder_id='work'",
            [],
        )
        .unwrap();
    LibraryStore::sync_now(&store, search::A).unwrap();
    let stored: (String, Option<String>) = Connection::open(&db)
        .unwrap()
        .query_row(
            "SELECT code,code_kind FROM library_works WHERE folder_id='work'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored.0, "010121_001");
    assert_eq!(stored.1.as_deref(), Some("carib"));

    // CRX-1 rename case: the folder now extracts a censored code, but the
    // retained effective code still decides the kind (and repairs a stale one).
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).unwrap();
    let g = store.begin_generation(search::A, 1).unwrap();
    let entries = [
        row(
            "root",
            None,
            EntryKind::Folder,
            EntryCategory::Folder,
            "Root",
        ),
        row(
            "work",
            Some("root"),
            EntryKind::Folder,
            EntryCategory::Folder,
            "carib-010121-001",
        ),
        row(
            "video",
            Some("work"),
            EntryKind::File,
            EntryCategory::Video,
            "movie.mp4",
        ),
    ];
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
    set_coverage(&dir, g, "root", true);
    set_coverage(&dir, g, "work", true);
    import(&store, &["root"]);
    let db = dir.path().join("mypikpak.sqlite3");
    Connection::open(&db)
        .unwrap()
        .execute(
            "UPDATE library_works SET code_kind='censored' WHERE folder_id='work'",
            [],
        )
        .unwrap();
    store
        .apply_active_patches(
            search::A,
            &[IndexPatch::Rename {
                entry_id: "work".into(),
                display_name: "ABP-123".into(),
                folded_name: "abp-123".into(),
                modified_at_ms: None,
            }],
            None,
        )
        .unwrap();
    LibraryStore::sync_now(&store, search::A).unwrap();
    let stored: (String, Option<String>) = Connection::open(&db)
        .unwrap()
        .query_row(
            "SELECT code,code_kind FROM library_works WHERE folder_id='work'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored.0, "010121-001");
    assert_eq!(stored.1.as_deref(), Some("carib"));
}

#[test]
fn nfo_import_recomputes_code_kind() {
    let (_dir, store, _) = fixture(false);
    import(&store, &["root-a"]);
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work-a").unwrap(),
        Some("censored".to_owned())
    );
    let item = NfoItem {
        folder_id: "work-a".into(),
        entry_id: "video-a".into(),
        modified_at: None,
        size: None,
    };
    let metadata = NfoMetadata {
        code: "010121-001".into(),
        title: "NFO Title".into(),
        ..Default::default()
    };
    LibraryStore::update_nfo_import(&store, search::A, &item, Some(&metadata)).unwrap();
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work-a").unwrap(),
        Some("carib".to_owned())
    );
    assert_eq!(
        LibraryStore::work_metadata(&store, search::A, "work-a")
            .unwrap()
            .code,
        "010121-001"
    );
    LibraryStore::sync_now(&store, search::A).unwrap();
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work-a").unwrap(),
        Some("carib".to_owned())
    );
}

#[test]
fn sc_b4_manual_code_without_separator_is_stored_canonical() {
    let (dir, store, _) = fixture(false);
    import(&store, &["root-a"]);
    LibraryStore::set_manual_code(&store, search::A, "work-a", Some("  stars299 "), 20).unwrap();
    let db = dir.path().join("mypikpak.sqlite3");
    let stored = |db: &std::path::Path| -> (Option<String>, Option<String>, Option<String>) {
        Connection::open(db)
            .unwrap()
            .query_row(
                "SELECT manual_code,code,code_kind FROM library_works WHERE folder_id='work-a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
    };
    let (manual, code, kind) = stored(&db);
    assert_eq!(manual.as_deref(), Some("STARS-299"));
    assert_eq!(code.as_deref(), Some("STARS-299"));
    assert_eq!(kind.as_deref(), Some("censored"));
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work-a").unwrap(),
        Some("censored".to_owned())
    );
}

#[test]
fn manual_code_updates_code_kind() {
    // CR-7: the manual code is the effective code, so saving it must store its
    // own family; the router reads the same column (CR-1).
    let (dir, store, _) = fixture(false);
    import(&store, &["root-a"]);
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work-a").unwrap(),
        Some("censored".to_owned()),
        "ABP-123 folder starts censored"
    );
    LibraryStore::set_manual_code(&store, search::A, "work-a", Some("010121-001"), 20).unwrap();
    let db = dir.path().join("mypikpak.sqlite3");
    let stored = |db: &std::path::Path| -> (Option<String>, Option<String>) {
        Connection::open(db)
            .unwrap()
            .query_row(
                "SELECT manual_code,code_kind FROM library_works WHERE folder_id='work-a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    let (manual, kind) = stored(&db);
    assert_eq!(manual.as_deref(), Some("010121-001"));
    assert_eq!(kind.as_deref(), Some("carib"));
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work-a").unwrap(),
        Some("carib".to_owned())
    );
    // CRX-7: clearing the manual code restores the discovered kind immediately.
    LibraryStore::set_manual_code(&store, search::A, "work-a", None, 21).unwrap();
    assert_eq!(stored(&db), (None, Some("censored".to_owned())));
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work-a").unwrap(),
        Some("censored".to_owned())
    );

    let (_dir, store) = pacopacomama_fixture();
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work").unwrap(),
        Some("d2pass_pacopacomama".to_owned())
    );
    LibraryStore::set_manual_code(&store, search::A, "work", Some("010121-001"), 20).unwrap();
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work").unwrap(),
        Some("carib".to_owned())
    );
    LibraryStore::set_manual_code(&store, search::A, "work", None, 21).unwrap();
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work").unwrap(),
        Some("d2pass_pacopacomama".to_owned())
    );
}

struct CountingSource {
    id: &'static str,
    hit: bool,
    calls: AtomicUsize,
}
impl CountingSource {
    fn new(id: &'static str, hit: bool) -> Self {
        Self {
            id,
            hit,
            calls: AtomicUsize::new(0),
        }
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}
impl ScrapeSource for CountingSource {
    fn lookup<'a>(
        &'a self,
        _: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if !self.hit {
                return Ok(vec![]);
            }
            Ok(vec![ScrapeCandidate {
                candidate_id: self.id.into(),
                source: ScrapeSourceKind::Pacopacomama,
                metadata: NfoMetadata {
                    code: code.into(),
                    ..Default::default()
                },
                cover: CoverSource::NoOfficialCover,
                diff: ScrapeDiff::default(),
            }])
        })
    }
}
struct NoHttp;
impl ScrapeHttp for NoHttp {
    fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        Box::pin(async { Err(DomainError::NetworkFailed) })
    }
}
struct NoCover;
impl CoverResolver for NoCover {
    fn resolve<'a>(
        &'a self,
        _: &'a dyn ScrapeHttp,
        _: &'a dyn LibraryStore,
        _: &'a mut ScrapeCandidate,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn image<'a>(&'a self, _: &'a dyn ScrapeHttp, _: &'a str) -> LibraryFuture<'a, Vec<u8>> {
        Box::pin(async { Err(DomainError::SourceUnreadable) })
    }
}

#[tokio::test]
async fn manual_code_clear_routes_preview_by_discovered_kind() {
    let (_dir, store) = pacopacomama_fixture();
    LibraryStore::set_manual_code(&store, search::A, "work", Some("010121-001"), 20).unwrap();
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work").unwrap(),
        Some("carib".to_owned())
    );
    LibraryStore::set_manual_code(&store, search::A, "work", None, 21).unwrap();
    assert_eq!(
        LibraryStore::work_code_kind(&store, search::A, "work").unwrap(),
        Some("d2pass_pacopacomama".to_owned())
    );
    let dmm = Arc::new(CountingSource::new("dmm", false));
    let javdb = Arc::new(CountingSource::new("javdb", false));
    let one = Arc::new(CountingSource::new("1pondo", false));
    let ten = Arc::new(CountingSource::new("10musume", false));
    let paco = Arc::new(CountingSource::new("paco", true));
    let carib = Arc::new(CountingSource::new("carib", false));
    let tokyo = Arc::new(CountingSource::new("tokyohot", false));
    let sources = Sources {
        primary: Arc::new(ScrapeRouter {
            dmm: dmm.clone(),
            javlibrary: Arc::new(CountingSource::new("javlibrary", false)),
            javdb: javdb.clone(),
            one_pondo: one.clone(),
            ten_musume: ten.clone(),
            pacopacomama: paco.clone(),
            carib: carib.clone(),
            carib_pr: Arc::new(CountingSource::new("carib_pr", false)),
            tokyo_hot: tokyo.clone(),
            fc2: Arc::new(CountingSource::new("fc2", false)),
            h4610: Arc::new(CountingSource::new("h4610", false)),
            maker: Arc::new(CountingSource::new("maker", false)),
        }),
        fallback: None,
        covers: Arc::new(NoCover),
    };
    let outcome = sources
        .preview(&NoHttp, &store, search::A, "work")
        .await
        .unwrap();
    assert!(matches!(outcome, ScrapeOutcome::Matched(_)));
    assert_eq!(one.calls(), 0);
    assert_eq!(ten.calls(), 0);
    assert_eq!(paco.calls(), 1);
}

fn video_file(id: &str, name: &str, size: Option<u64>) -> (String, String, Option<u64>) {
    (id.to_owned(), name.to_owned(), size)
}

fn custom_folder(
    folder_id: &str,
    folder_name: &str,
    videos: Vec<(String, String, Option<u64>)>,
) -> (tempfile::TempDir, SqliteTransferStore, i64) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("mypikpak.sqlite3");
    let store = SqliteTransferStore::open(&db).unwrap();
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
            folder_id,
            Some("root-a"),
            EntryKind::Folder,
            EntryCategory::Folder,
            folder_name,
        ),
    ];
    for (id, name, size) in videos {
        let mut entry = row(
            &id,
            Some(folder_id),
            EntryKind::File,
            EntryCategory::Video,
            &name,
        );
        entry.size_bytes = size;
        entries.push(entry);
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
    set_coverage(&dir, g, folder_id, true);
    (dir, store, g)
}

fn ambiguous_folder(
    folder_id: &str,
    folder_name: &str,
) -> (tempfile::TempDir, SqliteTransferStore, i64) {
    let videos = (0..20_u64)
        .map(|i| {
            (
                format!("video-{i:02}"),
                format!("MPT-{:03}.mp4", 100 + i),
                Some(1_000_000 + i),
            )
        })
        .collect();
    custom_folder(folder_id, folder_name, videos)
}

fn stored_work(
    dir: &tempfile::TempDir,
    folder_id: &str,
) -> (Option<String>, Option<String>, String) {
    Connection::open(dir.path().join("mypikpak.sqlite3"))
        .unwrap()
        .query_row(
            "SELECT code,code_kind,state FROM library_works WHERE account_scope=?1 AND folder_id=?2",
            params![search::A, folder_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
}

fn stored_manual_code(dir: &tempfile::TempDir, folder_id: &str) -> Option<String> {
    Connection::open(dir.path().join("mypikpak.sqlite3"))
        .unwrap()
        .query_row(
            "SELECT manual_code FROM library_works WHERE account_scope=?1 AND folder_id=?2",
            params![search::A, folder_id],
            |row| row.get(0),
        )
        .unwrap()
}

fn set_stored_code(dir: &tempfile::TempDir, folder_id: &str, code: &str, state: &str) {
    Connection::open(dir.path().join("mypikpak.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE library_works SET code=?3,code_kind='censored',state=?4 WHERE account_scope=?1 AND folder_id=?2",
            params![search::A, folder_id, code, state],
        )
        .unwrap();
}

#[test]
fn lib_b69_flat_folder_twenty_numbers_full_sync_and_upgrade() {
    let (dir, store, _g) = ambiguous_folder("flat", "Flat folder");
    import(&store, &["root-a"]);
    assert_eq!(
        stored_work(&dir, "flat"),
        (None, None, "no_code".to_owned())
    );
    let second = LibraryStore::sync_now(&store, search::A).unwrap();
    assert_eq!(second.rows_written, 0, "a second sync changes nothing");
    set_stored_code(&dir, "flat", "MPT-102", "unscraped");
    let upgraded = LibraryStore::sync_now(&store, search::A).unwrap();
    assert_eq!(
        upgraded.rows_written, 1,
        "an older stored number is cleared"
    );
    assert_eq!(
        stored_work(&dir, "flat"),
        (None, None, "no_code".to_owned())
    );
    let again = LibraryStore::sync_now(&store, search::A).unwrap();
    assert_eq!(again.rows_written, 0, "the upgraded row stays cleared");
}

#[test]
fn lib_b69_flat_folder_twenty_numbers_patch_sync_upgrade() {
    let (dir, store, _g) = ambiguous_folder("flat", "Flat folder");
    import(&store, &["root-a"]);
    set_stored_code(&dir, "flat", "MPT-102", "unscraped");
    let upgraded = LibraryStore::sync_parents(&store, search::A, &["root-a".into()]).unwrap();
    assert_eq!(
        upgraded.rows_written, 1,
        "patch sync clears the older number"
    );
    assert_eq!(
        stored_work(&dir, "flat"),
        (None, None, "no_code".to_owned())
    );
    let again = LibraryStore::sync_parents(&store, search::A, &["root-a".into()]).unwrap();
    assert_eq!(again.rows_written, 0, "a second patch sync changes nothing");
}

#[test]
fn lib_b69_advert_below_ten_percent_is_ignored() {
    let videos = vec![
        video_file("film", "ABC-123.mp4", Some(2 * 1024 * 1024 * 1024)),
        video_file("advert", "SALE-001.mp4", Some(5 * 1024 * 1024)),
    ];
    let (dir, store, _g) = custom_folder("work", "Film", videos);
    import(&store, &["root-a"]);
    assert_eq!(
        stored_work(&dir, "work"),
        (
            Some("ABC-123".to_owned()),
            Some("censored".to_owned()),
            "unscraped".to_owned()
        )
    );
    LibraryStore::set_manual_code(&store, search::A, "work", Some("MAN-001"), 20).unwrap();
    LibraryStore::set_manual_code(&store, search::A, "work", None, 21).unwrap();
    assert_eq!(
        stored_work(&dir, "work").0.as_deref(),
        Some("ABC-123"),
        "clearing the manual code restores the discovered number with the same rule"
    );
}

#[test]
fn lib_b69_folder_name_wins_over_many_video_numbers() {
    let (dir, store, _g) = ambiguous_folder("named", "MPT-102 collection");
    import(&store, &["root-a"]);
    assert_eq!(
        stored_work(&dir, "named"),
        (
            Some("MPT-102".to_owned()),
            Some("censored".to_owned()),
            "unscraped".to_owned()
        )
    );
}

#[test]
fn lib_b69_parts_share_a_number_and_solo_video_is_unchanged() {
    let parts = vec![
        video_file("va", "ABC-123-A.mp4", Some(900)),
        video_file("vb", "ABC-123-B.mp4", Some(800)),
    ];
    let (dir, store, _g) = custom_folder("parts", "Parts", parts);
    import(&store, &["root-a"]);
    assert_eq!(
        stored_work(&dir, "parts"),
        (
            Some("ABC-123".to_owned()),
            Some("censored".to_owned()),
            "unscraped".to_owned()
        )
    );
    let solo = vec![video_file("va", "ABC-123-A.mp4", Some(900))];
    let (dir, store, _g) = custom_folder("solo", "Solo", solo);
    import(&store, &["root-a"]);
    assert_eq!(
        stored_work(&dir, "solo"),
        (None, None, "no_code".to_owned())
    );
}

#[test]
fn lib_b69_manual_code_is_never_touched() {
    let (dir, store, _g) = ambiguous_folder("flat", "Flat folder");
    import(&store, &["root-a"]);
    LibraryStore::set_manual_code(&store, search::A, "flat", Some("MAN-001"), 20).unwrap();
    LibraryStore::sync_now(&store, search::A).unwrap();
    assert_eq!(stored_manual_code(&dir, "flat").as_deref(), Some("MAN-001"));
    let (code, kind, state) = stored_work(&dir, "flat");
    assert_eq!(code.as_deref(), Some("MAN-001"));
    assert_eq!(kind.as_deref(), Some("censored"));
    assert_ne!(state, "no_code");
    let second = LibraryStore::sync_now(&store, search::A).unwrap();
    assert_eq!(second.rows_written, 0, "the manual work stays untouched");
    LibraryStore::set_manual_code(&store, search::A, "flat", None, 21).unwrap();
    assert_eq!(stored_manual_code(&dir, "flat"), None);
    assert_eq!(
        stored_work(&dir, "flat"),
        (None, None, "no_code".to_owned()),
        "a folder with several numbers is without a number at once"
    );
    assert_eq!(
        LibraryStore::sync_now(&store, search::A)
            .unwrap()
            .rows_written,
        0
    );
}

/// D-0: only several numbers clear; a name without one keeps the stored number.
fn assert_lost_number_is_kept(sync: impl Fn(&SqliteTransferStore)) {
    let videos = vec![
        video_file("va", "movie.mp4", Some(900)),
        video_file("vb", "clip.mp4", Some(800)),
    ];
    let (dir, store, _g) = custom_folder("renamed", "ABC-123", videos);
    import(&store, &["root-a"]);
    let before = stored_work(&dir, "renamed");
    assert_eq!(before.0.as_deref(), Some("ABC-123"));
    Connection::open(dir.path().join("mypikpak.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE search_index_entries SET display_name='Holiday',folded_name='holiday' WHERE entry_id='renamed'",
            [],
        )
        .unwrap();
    sync(&store);
    assert_eq!(stored_work(&dir, "renamed"), before);
}

#[test]
fn lib_b69_name_without_number_keeps_code_in_full_sync() {
    assert_lost_number_is_kept(|store| {
        LibraryStore::sync_now(store, search::A).unwrap();
    });
}

#[test]
fn lib_b69_name_without_number_keeps_code_in_patch_sync() {
    assert_lost_number_is_kept(|store| {
        LibraryStore::sync_parents(store, search::A, &["root-a".into()]).unwrap();
    });
}

#[test]
fn lib_b69_nfo_and_scraped_data_keep_code_and_state() {
    let (dir, store, _g) = ambiguous_folder("with-nfo", "NFO folder");
    import(&store, &["root-a"]);
    set_stored_code(&dir, "with-nfo", "MPT-102", "nfo");
    let db = dir.path().join("mypikpak.sqlite3");
    Connection::open(&db)
        .unwrap()
        .execute(
            "UPDATE library_works SET nfo_entry_id='nfo-1' WHERE account_scope=?1 AND folder_id='with-nfo'",
            [search::A],
        )
        .unwrap();
    let nfo = LibraryStore::sync_now(&store, search::A).unwrap();
    assert_eq!(nfo.rows_written, 0, "an NFO work stays untouched");
    assert_eq!(
        stored_work(&dir, "with-nfo"),
        (
            Some("MPT-102".to_owned()),
            Some("censored".to_owned()),
            "nfo".to_owned()
        )
    );
    assert_eq!(
        LibraryStore::sync_now(&store, search::A)
            .unwrap()
            .rows_written,
        0
    );

    let (dir, store, _g) = ambiguous_folder("scraped", "Scraped folder");
    import(&store, &["root-a"]);
    set_stored_code(&dir, "scraped", "MPT-102", "scraped");
    Connection::open(dir.path().join("mypikpak.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE library_works SET scraped_at=100 WHERE account_scope=?1 AND folder_id='scraped'",
            [search::A],
        )
        .unwrap();
    let scraped = LibraryStore::sync_now(&store, search::A).unwrap();
    assert_eq!(scraped.rows_written, 0, "a scraped work stays untouched");
    assert_eq!(
        stored_work(&dir, "scraped"),
        (
            Some("MPT-102".to_owned()),
            Some("censored".to_owned()),
            "scraped".to_owned()
        )
    );
    assert_eq!(
        LibraryStore::sync_now(&store, search::A)
            .unwrap()
            .rows_written,
        0
    );
}

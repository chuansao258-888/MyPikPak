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
use mypikpak_core::{library::LibraryStore, search::ports::SearchIndexStore};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    library::{FacetFilter, WorkSort},
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};
use std::sync::Arc;

fn index(dir: &tempfile::TempDir, account: &str) -> Arc<SqliteTransferStore> {
    let store = search::open(dir);
    let g = store.begin_generation(account, 1).unwrap();
    let mut root = search::row("root", "Root", None);
    root.entry_kind = EntryKind::Folder;
    root.category = EntryCategory::Folder;
    let mut child = search::row("child", "ABP-123 Film", None);
    child.parent_id = Some("root".into());
    child.entry_kind = EntryKind::Folder;
    child.category = EntryCategory::Folder;
    let mut video = search::row("video", "ABP-123.mp4", None);
    video.parent_id = Some("child".into());
    video.category = EntryCategory::Video;
    store
        .insert_batch(account, g, &[root, child, video])
        .unwrap();
    store
        .activate_generation(account, g, search::coverage(true), 1, 3, 2)
        .unwrap();
    coverage(
        &dir.path().join("mypikpak.sqlite3"),
        account,
        g,
        &["root", "child"],
    );
    store
}
fn coverage(path: &std::path::Path, account: &str, g: i64, ids: &[&str]) {
    let c = Connection::open(path).unwrap();
    for id in ids {
        c.execute("INSERT OR REPLACE INTO search_folder_coverage(account_scope,generation,parent_id,complete,last_reconciled_at) VALUES(?1,?2,?3,1,1)",params![account,g,id]).unwrap();
    }
}

#[test]
fn lib_b01_roots_per_account_and_merge_children() {
    let dir = tempfile::tempdir().unwrap();
    let a = index(&dir, search::A);
    index(&dir, search::B);
    let root = vec!["root".to_owned()];
    LibraryStore::import_roots(&*a, search::A, &root, 10).unwrap();
    assert_eq!(LibraryStore::roots(&*a, search::A).unwrap().len(), 1);
    assert!(LibraryStore::roots(&*a, search::B).unwrap().is_empty());
}

#[test]
fn lib_b01_parent_import_merges_children() {
    let dir = tempfile::tempdir().unwrap();
    let store = index(&dir, search::A);
    LibraryStore::import_roots(&*store, search::A, &["child".into()], 10).unwrap();
    let result = LibraryStore::import_roots(&*store, search::A, &["root".into()], 20).unwrap();
    assert_eq!(result, (1, 1, 0));
    let roots = LibraryStore::roots(&*store, search::A).unwrap();
    assert_eq!(
        roots.iter().map(|r| r.root_id.as_str()).collect::<Vec<_>>(),
        ["root"]
    );
    LibraryStore::sync_now(&*store, search::A).unwrap();
    let page = LibraryStore::works_page(
        &*store,
        search::A,
        &FacetFilter::default(),
        WorkSort::Added,
        None,
        20,
    )
    .unwrap();
    assert_eq!(page.0[0].root_id, "root");
}

#[test]
fn lib_b27_merge_count_single_query() {
    let dir = tempfile::tempdir().unwrap();
    let store = index(&dir, search::A);
    LibraryStore::import_roots(&*store, search::A, &["child".into()], 10).unwrap();
    let count =
        LibraryStore::merge_count(&*store, search::A, &["root".into(), "root".into()]).unwrap();
    assert_eq!(count, 1);
}

#[test]
fn lib_b01_remove_root_keeps_cloud() {
    let dir = tempfile::tempdir().unwrap();
    let store = index(&dir, search::A);
    LibraryStore::import_roots(&*store, search::A, &["root".into()], 10).unwrap();
    LibraryStore::sync_now(&*store, search::A).unwrap();
    LibraryStore::remove_root(&*store, search::A, "root").unwrap();
    assert!(LibraryStore::roots(&*store, search::A).unwrap().is_empty());
    let c = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
    let count: i64 = c
        .query_row(
            "SELECT count(*) FROM search_index_entries WHERE account_scope=?1 AND entry_id='video'",
            [search::A],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::page_snapshot::PageSnapshotStore;
use mypikpak_core::search::SearchIndexStore;
use mypikpak_storage_sqlite::SqliteTransferStore;

fn store() -> (tempfile::TempDir, SqliteTransferStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("snapshots.sqlite")).unwrap();
    (dir, store)
}

#[test]
fn stubb04_snapshot_round_trips_per_account() {
    let (_dir, store) = store();
    store
        .save("acct-a", "trash:first:all:desc", r#"{"items":[]}"#)
        .unwrap();
    assert_eq!(
        store.load("acct-a", "trash:first:all:desc").unwrap(),
        Some(r#"{"items":[]}"#.to_string())
    );
    // STU-B06: another account never sees it.
    assert_eq!(store.load("acct-b", "trash:first:all:desc").unwrap(), None);
    assert_eq!(
        store.load("acct-a", "shares:first:all:created").unwrap(),
        None
    );
}

#[test]
fn stubb04_overwrite_replaces_the_last_first_page() {
    let (_dir, store) = store();
    store.save("acct-a", "cloud:first", "first").unwrap();
    store.save("acct-a", "cloud:first", "second").unwrap();
    assert_eq!(
        store.load("acct-a", "cloud:first").unwrap(),
        Some("second".to_string())
    );
}

#[test]
fn stubb06_snapshot_clears_with_the_accounts_local_data() {
    let (_dir, store) = store();
    store.save("acct-a", "trash:first:all:desc", "a").unwrap();
    store.save("acct-b", "trash:first:all:desc", "b").unwrap();
    SearchIndexStore::clear_account(&store, "acct-a").unwrap();
    assert_eq!(store.load("acct-a", "trash:first:all:desc").unwrap(), None);
    assert_eq!(
        store.load("acct-b", "trash:first:all:desc").unwrap(),
        Some("b".to_string())
    );
}

#[test]
fn stubb04_oversized_snapshot_is_rejected() {
    let (_dir, store) = store();
    let oversized = "x".repeat(mypikpak_core::page_snapshot::PAGE_SNAPSHOT_MAX_BYTES + 1);
    assert_eq!(
        store.save("acct-a", "cloud:first", &oversized),
        Err(mypikpak_domain::error::DomainError::InvalidInput)
    );
    assert_eq!(store.load("acct-a", "cloud:first").unwrap(), None);
}

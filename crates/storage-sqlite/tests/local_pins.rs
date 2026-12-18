#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::drive::LocalPinStore;
use mypikpak_domain::drive::{EntryCategory, EntryKind, LocalPin};
use mypikpak_storage_sqlite::SqliteTransferStore;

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

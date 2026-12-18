#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::drive::FolderDisplayStore;
use mypikpak_domain::drive::{FolderDisplayModeUpdate, SortDirection, SortField, ViewType};
use mypikpak_storage_sqlite::{
    SqliteTransferStore,
    migrations::{self, MIGRATIONS},
};
use rusqlite::Connection;

#[test]
fn migration_0009_creates_folder_display_modes_idempotently() {
    let mut db = Connection::open_in_memory().unwrap();
    migrations::apply(&mut db, &MIGRATIONS[..8]).unwrap();
    migrations::apply(&mut db, MIGRATIONS).unwrap();
    migrations::apply(&mut db, MIGRATIONS).unwrap();
    assert_eq!(
        db.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        MIGRATIONS.last().unwrap().version
    );
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM schema_migrations WHERE version = 9",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM folder_display_modes", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        0
    );
}

#[test]
fn display_modes_save_load_overwrite_and_account_isolation() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).unwrap();

    store
        .set(
            "acct-a",
            &FolderDisplayModeUpdate {
                folder_key: "folder:alpha".into(),
                sort_field: Some(SortField::Name),
                sort_direction: Some(SortDirection::Asc),
                pin_folders_top: Some(false),
                view_type: None,
                order_setting_global: None,
                view_setting_global: None,
                updated_at_ms: 100,
            },
        )
        .unwrap();
    // Partial update (view only) preserves earlier sort fields.
    let overwritten = store
        .set(
            "acct-a",
            &FolderDisplayModeUpdate {
                folder_key: "folder:alpha".into(),
                sort_field: None,
                sort_direction: None,
                pin_folders_top: None,
                view_type: Some(ViewType::List),
                order_setting_global: None,
                view_setting_global: None,
                updated_at_ms: 200,
            },
        )
        .unwrap();
    assert_eq!(overwritten.sort_field, Some(SortField::Name));
    assert_eq!(overwritten.sort_direction, Some(SortDirection::Asc));
    assert_eq!(overwritten.pin_folders_top, Some(false));
    assert_eq!(overwritten.view_type, Some(ViewType::List));

    // Per-account isolation.
    store
        .set(
            "acct-b",
            &FolderDisplayModeUpdate {
                folder_key: "folder:alpha".into(),
                sort_field: Some(SortField::SizeBytes),
                sort_direction: Some(SortDirection::Desc),
                pin_folders_top: Some(true),
                view_type: Some(ViewType::Grid),
                order_setting_global: None,
                view_setting_global: None,
                updated_at_ms: 300,
            },
        )
        .unwrap();

    let list_a = store.list("acct-a").unwrap();
    let list_b = store.list("acct-b").unwrap();
    assert_eq!(list_a.len(), 1);
    assert_eq!(list_b.len(), 1);
    assert_eq!(list_a[0].sort_field, Some(SortField::Name));
    assert_eq!(list_b[0].sort_field, Some(SortField::SizeBytes));

    // Clear account A leaves account B untouched.
    store.clear_account("acct-a").unwrap();
    assert!(store.list("acct-a").unwrap().is_empty());
    assert_eq!(store.list("acct-b").unwrap().len(), 1);
}

#[test]
fn display_modes_evict_above_2000_keeps_1000_most_recent_and_global() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).unwrap();

    store
        .set(
            "acct-a",
            &FolderDisplayModeUpdate {
                folder_key: "global".into(),
                sort_field: Some(SortField::ModifiedAt),
                sort_direction: Some(SortDirection::Desc),
                pin_folders_top: Some(true),
                view_type: Some(ViewType::Grid),
                order_setting_global: Some(true),
                view_setting_global: Some(false),
                updated_at_ms: 1,
            },
        )
        .unwrap();

    for i in 1..=2_000 {
        store
            .set(
                "acct-a",
                &FolderDisplayModeUpdate {
                    folder_key: format!("folder:f{i:04}"),
                    sort_field: Some(SortField::Name),
                    sort_direction: Some(SortDirection::Asc),
                    pin_folders_top: Some(true),
                    view_type: None,
                    order_setting_global: None,
                    view_setting_global: None,
                    updated_at_ms: 10 + i,
                },
            )
            .unwrap();
    }

    let entries = store.list("acct-a").unwrap();
    // 1 global + 1000 most recent non-global rows.
    assert_eq!(entries.len(), 1_001);
    assert!(entries.iter().any(|e| e.folder_key == "global"));
    assert!(entries.iter().any(|e| e.folder_key == "folder:f2000"));
    assert!(entries.iter().any(|e| e.folder_key == "folder:f1001"));
    assert!(!entries.iter().any(|e| e.folder_key == "folder:f1000"));
}

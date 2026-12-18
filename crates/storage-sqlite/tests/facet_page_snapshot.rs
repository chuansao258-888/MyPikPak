#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::search::{A, B, open};
use mypikpak_core::search::ports::SearchIndexStore;
use mypikpak_domain::drive::{
    DriveEntry, DriveFacet, DriveFacetQuery, EntryCategory, EntryId, EntryKind, FilterCategory,
    SortDirection, SortField,
};

fn query(facet: DriveFacet) -> DriveFacetQuery {
    DriveFacetQuery {
        facet,
        filter_category: FilterCategory::All,
        sort_field: SortField::ModifiedAt,
        sort_direction: SortDirection::Desc,
        cursor: None,
    }
}

fn entry(id: &str, name: &str) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(id.into()),
        name: name.into(),
        kind: EntryKind::File,
        category: EntryCategory::Video,
        size_bytes: Some(1024),
        content_hash: None,
        modified_at: Some("2026-12-01T10:00:00.000Z".into()),
        created_at: Some("2026-11-01T09:00:00.000Z".into()),
        starred: false,
    }
}

#[test]
fn stu_b01_saved_first_page_round_trips_for_the_same_account_and_query() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let entries = vec![entry("e1", "海边日记.mp4"), entry("e2", "拍摄清单.pdf")];
    store
        .save_facet_page_snapshot(A, &query(DriveFacet::Recent), &entries)
        .unwrap();

    let loaded = store
        .load_facet_page_snapshot(A, &query(DriveFacet::Recent))
        .unwrap()
        .unwrap();
    assert_eq!(loaded, entries);

    // A different facet or sort is a different snapshot.
    assert!(
        store
            .load_facet_page_snapshot(A, &query(DriveFacet::Starred))
            .unwrap()
            .is_none()
    );
    let mut by_name = query(DriveFacet::Recent);
    by_name.sort_field = SortField::Name;
    assert!(
        store
            .load_facet_page_snapshot(A, &by_name)
            .unwrap()
            .is_none()
    );
}

#[test]
fn stu_b06_snapshot_never_crosses_account_scopes() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    store
        .save_facet_page_snapshot(
            A,
            &query(DriveFacet::Recent),
            &[entry("a1", "account-a.mp4")],
        )
        .unwrap();
    store
        .save_facet_page_snapshot(
            B,
            &query(DriveFacet::Recent),
            &[entry("b1", "account-b.mp4")],
        )
        .unwrap();

    let loaded_a = store
        .load_facet_page_snapshot(A, &query(DriveFacet::Recent))
        .unwrap()
        .unwrap();
    let loaded_b = store
        .load_facet_page_snapshot(B, &query(DriveFacet::Recent))
        .unwrap()
        .unwrap();
    assert_eq!(loaded_a[0].id.0, "a1");
    assert_eq!(loaded_b[0].id.0, "b1");
}

#[test]
fn stu_b06_snapshot_is_cleared_with_the_accounts_local_data() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    store
        .save_facet_page_snapshot(
            A,
            &query(DriveFacet::Recent),
            &[entry("a1", "account-a.mp4")],
        )
        .unwrap();
    store
        .save_facet_page_snapshot(
            B,
            &query(DriveFacet::Recent),
            &[entry("b1", "account-b.mp4")],
        )
        .unwrap();

    store.clear_account(A).unwrap();

    assert!(
        store
            .load_facet_page_snapshot(A, &query(DriveFacet::Recent))
            .unwrap()
            .is_none()
    );
    // The other account's local data and snapshot are untouched.
    assert!(
        store
            .load_facet_page_snapshot(B, &query(DriveFacet::Recent))
            .unwrap()
            .is_some()
    );
}

#[test]
fn stu_b01_snapshot_holds_no_urls_or_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    store
        .save_facet_page_snapshot(A, &query(DriveFacet::Starred), &[entry("s1", "老照片.jpg")])
        .unwrap();
    let conn = rusqlite::Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();
    let mut statement = conn
        .prepare("SELECT * FROM drive_facet_page_snapshots WHERE account_scope = ?1")
        .unwrap();
    let columns = statement.column_count();
    let mut rows = statement.query([A]).unwrap();
    while let Some(row) = rows.next().unwrap() {
        for index in 0..columns {
            let value: rusqlite::types::Value = row.get(index).unwrap();
            if let rusqlite::types::Value::Text(text) = value {
                assert!(!text.contains("http://") && !text.contains("https://"));
                assert!(!text.to_ascii_lowercase().contains("token"));
            }
        }
    }
}

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! FB-03: created/renamed entries are patched on the foreground writer lane and
//! appear in the very next localOnly directory page in sort order.

mod search_common;

use std::sync::Arc;

use mypikpak_core::search::{IndexedEntry, SearchIndexStore};
use mypikpak_domain::{
    drive::{
        DriveEntry, DriveListQuery, EntryCategory, EntryId, EntryKind, SortDirection, SortField,
    },
    search::{CoverageCompleteness, CoverageSource, SearchCoverage},
};
use search_common::incremental::{Harness, ProgrammableSource};

fn folder(id: &str, name: &str, modified: &str) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(id.into()),
        name: name.into(),
        kind: EntryKind::Folder,
        category: EntryCategory::Folder,
        size_bytes: None,
        content_hash: None,
        modified_at: Some(modified.into()),
        created_at: None,
        starred: false,
    }
}

fn indexed_folder(id: &str, name: &str, modified_ms: i64) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: None,
        display_name: name.into(),
        folded_name: name.to_lowercase(),
        entry_kind: EntryKind::Folder,
        category: EntryCategory::Folder,
        size_bytes: None,
        content_hash: None,
        modified_at_ms: Some(modified_ms),
        created_at_ms: None,
        starred: false,
        shared: None,
        uploaded: None,
    }
}

fn name_query(cursor: Option<String>) -> DriveListQuery {
    DriveListQuery {
        parent_id: None,
        cursor,
        filter_category: mypikpak_domain::drive::FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        folders_first: true,
    }
}

#[tokio::test]
async fn new_folder_upsert_is_immediately_visible_in_sort_order_and_cursors_keep_working() {
    let h = Harness::new(Arc::new(ProgrammableSource::default()));
    let sid = h.login("fb03-account").await;
    let generation = h.store.begin_generation("fb03-account", 1).unwrap();
    let entries: Vec<_> = (0..250)
        .map(|i| indexed_folder(&format!("id-{i:03}"), &format!("Folder {i:03}"), i as i64))
        .collect();
    h.store
        .insert_batch("fb03-account", generation, &entries)
        .unwrap();
    h.store
        .activate_generation(
            "fb03-account",
            generation,
            SearchCoverage {
                source: CoverageSource::Local,
                completeness: CoverageCompleteness::Complete,
                reason: None,
            },
            1,
            entries.len() as u64,
            2,
        )
        .unwrap();

    let created = folder("created-a", "A Created", "2026-12-19T00:00:00Z");
    h.service
        .upsert_local_entry_for_session(&sid, None, &created)
        .unwrap();

    let first = h
        .service
        .local_folder_page_for_session(&sid, &name_query(None))
        .unwrap();
    assert_eq!(first.items.first().unwrap().id.0, "created-a");
    assert_eq!(first.items.len(), 200);
    let mut seen: Vec<String> = first.items.iter().map(|e| e.id.0.clone()).collect();
    let mut cursor = first.next_cursor.clone();
    assert!(cursor.is_some(), "cursor chain must stay intact");
    while let Some(next) = cursor.take() {
        let page = h
            .service
            .local_folder_page_for_session(&sid, &name_query(Some(next)))
            .unwrap();
        seen.extend(page.items.iter().map(|e| e.id.0.clone()));
        cursor = page.next_cursor.clone();
    }
    assert_eq!(seen.len(), 251);
    let unique: std::collections::HashSet<_> = seen.iter().collect();
    assert_eq!(unique.len(), 251, "no duplicate rows across pages");
    assert_eq!(seen[0], "created-a");

    let renamed = folder("created-a", "A Renamed", "2026-12-19T00:01:00Z");
    h.service
        .rename_local_entry_for_session(&sid, &renamed)
        .unwrap();
    let page = h
        .service
        .local_folder_page_for_session(&sid, &name_query(None))
        .unwrap();
    assert!(
        page.items.iter().any(|entry| entry.name == "A Renamed"),
        "renamed entry must be visible immediately"
    );
    assert!(
        page.items.iter().all(|entry| entry.name != "A Created"),
        "old name must be replaced"
    );
}

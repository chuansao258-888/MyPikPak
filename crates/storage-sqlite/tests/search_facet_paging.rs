#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! BRW-B17 / BRW-B17a: SQL facet paging must reproduce the Rust sorter exactly.
//!
//! The reference path is the pre-B17 read (`facet_entries` + `filter_entries` +
//! `sort_entries(..., folders_first = true)`); the new path is `facet_page`.
//! Both run over the same randomized rows across every facet, filter, sort
//! field and direction, including natural-number and Unicode case names.

mod common;

use std::sync::Arc;

use mypikpak_core::search::ports::{FacetPageRequest, IndexedEntry, IndexedRow, SearchIndexStore};
use mypikpak_domain::{
    drive::{
        DriveEntry, DriveFacet, EntryCategory, EntryId, EntryKind, FilterCategory, SortDirection,
        SortField,
    },
    drive_sort::sort_entries,
    time::format_rfc3339_utc_ms,
};
use mypikpak_storage_sqlite::SqliteTransferStore;

const ACCOUNT: &str = "synthetic-a";
const CLOCK_MS: i64 = 1_700_000_000_000;

/// Names chosen to break naive byte ordering: natural numbers (`file2` <
/// `file10`), case variants and non-ASCII lowercasing (`Ä`/`ä` vs `a`).
const NAMES: &[&str] = &[
    "file2",
    "file10",
    "FILE02",
    "file1",
    "File20",
    "file010",
    "Ä",
    "a",
    "ä",
    "A",
    "Zoo",
    "alpha",
    "Über",
    "übel",
    "folder 2",
    "folder 10",
    "folder02",
    "10",
    "2",
    "02",
    "apple",
    "Apple",
    "appleseed",
    "banana",
    "BANANA",
    "äpfel",
    "Apfel",
];

fn build_rows(count: usize) -> Vec<IndexedEntry> {
    (0..count)
        .map(|index| {
            let base = NAMES[index % NAMES.len()];
            let name = if index % 4 == 0 {
                format!("{base}2")
            } else {
                base.to_owned()
            };
            let kind = if index % 7 == 0 {
                EntryKind::Folder
            } else {
                EntryKind::File
            };
            let category = match kind {
                EntryKind::Folder => EntryCategory::Folder,
                EntryKind::File => [
                    EntryCategory::Video,
                    EntryCategory::Image,
                    EntryCategory::Audio,
                    EntryCategory::Doc,
                    EntryCategory::Archive,
                    EntryCategory::Other,
                ][index % 6],
            };
            IndexedEntry {
                width: None,
                height: None,
                entry_id: format!("id-{index:04}"),
                parent_id: None,
                folded_name: name.chars().flat_map(char::to_lowercase).collect(),
                display_name: name,
                entry_kind: kind,
                category,
                size_bytes: (index % 11 != 0).then_some((index * 17 % 5_000) as u64),
                content_hash: None,
                modified_at_ms: (index % 9 != 0).then_some(CLOCK_MS - (index * 13 % 3_000) as i64),
                created_at_ms: Some(CLOCK_MS - (index * 29 % 10_000) as i64),
                starred: index % 3 == 0,
                shared: Some(false),
                uploaded: Some(false),
            }
        })
        .collect()
}

fn to_entry(row: IndexedRow) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(row.entry_id),
        name: row.display_name,
        kind: row.entry_kind,
        category: row.category,
        size_bytes: row.size_bytes,
        content_hash: row.content_hash,
        modified_at: row.modified_at_ms.map(format_rfc3339_utc_ms),
        created_at: row.created_at_ms.map(format_rfc3339_utc_ms),
        starred: row.starred,
    }
}

fn apply_filter(items: &mut Vec<DriveEntry>, filter: FilterCategory) {
    items.retain(|entry| match filter {
        FilterCategory::All => true,
        FilterCategory::Folder => entry.kind == EntryKind::Folder,
        FilterCategory::Video => entry.category == EntryCategory::Video,
        FilterCategory::File => entry.kind == EntryKind::File,
    });
}

#[test]
fn brw_b17_sql_facet_paging_matches_rust_order() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("index.sqlite")).unwrap());
    let rows = build_rows(240);
    let generation = store.begin_generation(ACCOUNT, 1).unwrap();
    store.insert_batch(ACCOUNT, generation, &rows).unwrap();
    store
        .activate_generation(
            ACCOUNT,
            generation,
            common::search::coverage(true),
            1,
            rows.len() as u64,
            2,
        )
        .unwrap();

    // Half the rows predate the Recent cutoff.
    let cutoff = CLOCK_MS - 5_000;
    for facet in [DriveFacet::Recent, DriveFacet::Starred] {
        for filter in [
            FilterCategory::All,
            FilterCategory::Folder,
            FilterCategory::Video,
            FilterCategory::File,
        ] {
            for field in [SortField::Name, SortField::ModifiedAt, SortField::SizeBytes] {
                for direction in [SortDirection::Asc, SortDirection::Desc] {
                    let created_after = (facet == DriveFacet::Recent).then_some(cutoff);
                    let mut reference: Vec<DriveEntry> = store
                        .facet_entries(ACCOUNT, facet, created_after)
                        .unwrap()
                        .into_iter()
                        .map(to_entry)
                        .collect();
                    apply_filter(&mut reference, filter);
                    sort_entries(&mut reference, field, direction, true);
                    let expected: Vec<String> =
                        reference.iter().map(|entry| entry.id.0.clone()).collect();

                    let mut actual = Vec::new();
                    let mut offset = 0;
                    let mut expected_generation = None;
                    loop {
                        let page = store
                            .facet_page(
                                ACCOUNT,
                                &FacetPageRequest {
                                    facet,
                                    created_after_ms: created_after,
                                    filter_category: filter,
                                    sort_field: field,
                                    sort_direction: direction,
                                    offset,
                                    limit: 37,
                                    expected_generation,
                                },
                            )
                            .unwrap();
                        actual.extend(page.rows.iter().map(|row| row.entry_id.clone()));
                        offset += page.rows.len();
                        if !page.has_more {
                            break;
                        }
                        expected_generation = page.generation;
                    }

                    assert_eq!(
                        actual, expected,
                        "SQL order differs for {facet:?} {filter:?} {field:?} {direction:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn brw_b17_stale_generation_cursor_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("index.sqlite")).unwrap());
    let rows = build_rows(12);
    let generation = store.begin_generation(ACCOUNT, 1).unwrap();
    store.insert_batch(ACCOUNT, generation, &rows).unwrap();
    store
        .activate_generation(
            ACCOUNT,
            generation,
            common::search::coverage(true),
            1,
            rows.len() as u64,
            2,
        )
        .unwrap();
    let request = |expected_generation| FacetPageRequest {
        facet: DriveFacet::Recent,
        created_after_ms: Some(CLOCK_MS - 5_000),
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        offset: 0,
        limit: 5,
        expected_generation,
    };
    assert_eq!(
        store
            .facet_page(ACCOUNT, &request(Some(generation + 1)))
            .unwrap_err(),
        mypikpak_domain::error::DomainError::InvalidCursor
    );
}

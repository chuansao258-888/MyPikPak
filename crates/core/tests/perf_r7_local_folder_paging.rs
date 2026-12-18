#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use mypikpak_core::search::{IndexedEntry, SearchIndexStore};
use mypikpak_domain::{
    drive::{DriveListQuery, EntryCategory, EntryKind, SortDirection, SortField},
    error::DomainError,
    search::{CoverageCompleteness, CoverageSource, SearchCoverage},
};
use search_common::incremental::{Harness, ProgrammableSource};
use std::sync::Arc;

#[tokio::test]
async fn perf_l05_paged_local_folder_matches_full_sort_without_dups_or_gaps() {
    let h = Harness::new(Arc::new(ProgrammableSource::default()));
    let sid = h.login("paging-account").await;
    h.wait_until_settled(&sid).await;
    let generation = h.store.begin_generation("paging-account", 1).unwrap();
    let entries: Vec<_> = (0..1001)
        .map(|i| IndexedEntry {
            width: None,
            height: None,
            entry_id: format!("id-{i:04}"),
            parent_id: None,
            display_name: format!("file-{i:04}"),
            folded_name: format!("file-{i:04}"),
            entry_kind: EntryKind::File,
            category: EntryCategory::Image,
            size_bytes: Some(i),
            content_hash: None,
            modified_at_ms: Some(i as i64),
            created_at_ms: None,
            starred: false,
            shared: None,
            uploaded: None,
        })
        .collect();
    h.store
        .insert_batch("paging-account", generation, &entries)
        .unwrap();
    h.store
        .activate_generation(
            "paging-account",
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
    let mut query = DriveListQuery {
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        ..Default::default()
    };
    let mut ids = Vec::new();
    loop {
        let page = h
            .service
            .local_folder_page_for_session(&sid, &query)
            .unwrap();
        ids.extend(page.items.into_iter().map(|entry| entry.id.0));
        query.cursor = page.next_cursor;
        if query.cursor.is_none() {
            break;
        }
    }
    assert_eq!(
        ids,
        (0..1001).map(|i| format!("id-{i:04}")).collect::<Vec<_>>()
    );
    query.cursor = Some("lf1:999999:200".into());
    assert_eq!(
        h.service.local_folder_page_for_session(&sid, &query),
        Err(DomainError::InvalidCursor)
    );
}

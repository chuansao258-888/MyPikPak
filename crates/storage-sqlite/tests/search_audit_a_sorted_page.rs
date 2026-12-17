#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! SRC-B07a: a multi-generation query must page every generation in ONE
//! effective order, so pagination never loses a hit or repeats one.

mod common;

use common::search::{A, build, open, row};
use mypikpak_core::search::ports::SearchIndexStore;
use mypikpak_domain::{
    drive::{SortDirection, SortField},
    search::{SearchSortKey, SearchSortSpec},
};
use std::collections::HashSet;

/// The audit reproduction: an old active generation with 5,001 hits (one over the
/// bounded candidate limit, so it can only page newest-first) plus a fresh
/// building generation with 51 hits (small enough to be user-sorted), asked for
/// in name order.
#[test]
fn src_b07a_multi_generation_fallback_uniform_order_no_missing_or_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);

    let old: Vec<_> = (0..5_001i64)
        .map(|index| {
            row(
                &format!("o-{index:05}"),
                &format!("海边-o-{index:05}"),
                Some(index),
            )
        })
        .collect();
    let active_gen = build(&store, A, &old);

    let building_gen = store.begin_generation(A, 10).unwrap();
    let fresh: Vec<_> = (5_001..5_052)
        .map(|index| {
            row(
                &format!("b-{index:05}"),
                &format!("海边-b-{index:05}"),
                Some(index),
            )
        })
        .collect();
    store
        .commit_build_page(A, building_gen, &fresh, None, None, 1, 51)
        .unwrap();

    let spec = SearchSortSpec {
        field: SortField::Name,
        direction: SortDirection::Asc,
        folders_first: true,
    };
    let generations = [building_gen, active_gen];
    let total = 5_052usize;

    let mut expected: Vec<(i64, String)> = Vec::with_capacity(total);
    for entry in old.iter().chain(fresh.iter()) {
        expected.push((
            entry.modified_at_ms.expect("row time"),
            entry.entry_id.clone(),
        ));
    }
    expected.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));

    let mut after: Option<SearchSortKey> = None;
    let mut seen: Vec<String> = Vec::new();
    let mut page_one: Vec<String> = Vec::new();
    let mut applied: Vec<bool> = Vec::new();
    let mut pages = 0usize;
    loop {
        pages += 1;
        assert!(pages <= 200, "paging must terminate");
        let (rows, sort_applied) = store
            .query_generations_sorted(A, &generations, "海边", None, spec, after.as_ref(), 50)
            .unwrap();
        applied.push(sort_applied);
        let ids: Vec<String> = rows.iter().map(|row| row.entry_id.clone()).collect();
        if pages == 1 {
            page_one = ids.clone();
        }
        let Some(last) = rows.last() else {
            break;
        };
        after = Some(SearchSortKey {
            kind: last.entry_kind,
            category: last.category,
            name: last.display_name.clone(),
            size_bytes: last.size_bytes,
            modified_at_ms: last.modified_at_ms,
            entry_id: last.entry_id.clone(),
        });
        seen.extend(ids);
    }

    assert_eq!(
        seen.len(),
        total,
        "SRC-B07a: every hit is returned exactly once, neither lost nor repeated"
    );
    assert_eq!(
        seen.iter().cloned().collect::<HashSet<_>>().len(),
        total,
        "SRC-B07a: no hit repeats across pages"
    );
    assert_eq!(
        seen,
        expected
            .iter()
            .map(|(_, entry_id)| entry_id.clone())
            .collect::<Vec<_>>(),
        "SRC-B07a: the whole result is in the single fallback order"
    );
    assert_eq!(
        page_one.first().expect("page 1 is not empty"),
        "b-05051",
        "SRC-B07a: the newest hit is on page 1"
    );
    assert!(
        applied.iter().all(|value| !value),
        "SRC-B07a: the degraded mode is reported for every page"
    );
}

/// A single bounded generation keeps its user sort across pages (GAP-SRC-1 and
/// BRW-B12 stay intact after the mode unification).
#[test]
fn src_b07a_bounded_multi_generation_query_keeps_the_user_sort_across_pages() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let active_gen = build(
        &store,
        A,
        &[
            row("a-1", "海边-a1", Some(10)),
            row("a-2", "海边-a2", Some(20)),
        ],
    );
    let building_gen = store.begin_generation(A, 30).unwrap();
    store
        .commit_build_page(
            A,
            building_gen,
            &[
                row("b-1", "海边-b1", Some(30)),
                row("b-2", "海边-b2", Some(40)),
            ],
            None,
            None,
            1,
            2,
        )
        .unwrap();

    let spec = SearchSortSpec {
        field: SortField::Name,
        direction: SortDirection::Desc,
        folders_first: false,
    };
    let generations = [building_gen, active_gen];
    let (page_one, applied_one) = store
        .query_generations_sorted(A, &generations, "海边", None, spec, None, 3)
        .unwrap();
    assert!(
        applied_one,
        "both generations are bounded, so the sort holds"
    );
    let ids: Vec<&str> = page_one.iter().map(|row| row.entry_id.as_str()).collect();
    assert_eq!(ids, vec!["b-2", "b-1", "a-2"]);

    let last = page_one.last().expect("page 1");
    let after = SearchSortKey {
        kind: last.entry_kind,
        category: last.category,
        name: last.display_name.clone(),
        size_bytes: last.size_bytes,
        modified_at_ms: last.modified_at_ms,
        entry_id: last.entry_id.clone(),
    };
    let (page_two, applied_two) = store
        .query_generations_sorted(A, &generations, "海边", None, spec, Some(&after), 3)
        .unwrap();
    assert!(applied_two);
    assert_eq!(
        page_two
            .iter()
            .map(|row| row.entry_id.as_str())
            .collect::<Vec<_>>(),
        vec!["a-1"]
    );
}

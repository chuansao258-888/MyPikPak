#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use std::collections::HashSet;

use common::search::{A, build, open, row};
use mypikpak_core::search::ports::SearchIndexStore;
use mypikpak_domain::{
    drive::{SortDirection, SortField},
    search::{SearchSortKey, SearchSortSpec},
};

fn ids(
    store: &std::sync::Arc<mypikpak_storage_sqlite::SqliteTransferStore>,
    generation: i64,
    keyword: &str,
) -> Vec<String> {
    store
        .query_page(A, generation, keyword, None, None, 50)
        .unwrap()
        .into_iter()
        .map(|row| row.entry_id)
        .collect()
}

#[test]
fn sc_c2_bare_and_separated_find_the_same_rows() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let entries = [
        row("dash", "STARS-299 clip", Some(40)),
        row("compact", "stars299 clip", Some(30)),
        row("under", "STARS_299 clip", Some(20)),
        row("padded", "stars00299 clip", Some(10)),
        row("decoy-time", "STARS-300 clip", Some(5)),
        row("decoy-other", "AB-299 clip", Some(1)),
    ];
    let generation = build(&store, A, &entries);

    let bare = ids(&store, generation, "stars299");
    let separated = ids(&store, generation, "stars-299");
    assert_eq!(bare, separated, "both forms find the same rows");
    assert_eq!(bare, vec!["dash", "compact", "under", "padded"]);
    let unique: HashSet<&String> = bare.iter().collect();
    assert_eq!(unique.len(), 4);
}

#[test]
fn sc_c2_pages_without_gaps_or_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let active = [
        row("e1", "page-01 STARS-299", Some(10)),
        row("e2", "page-02 stars299", Some(30)),
        row("e3", "page-03 STARS_299", Some(20)),
        row("e4", "page-04 stars00299", Some(40)),
    ];
    let active_gen = build(&store, A, &active);
    let building_gen = store.begin_generation(A, 50).unwrap();
    let building = [
        row("e5", "page-05 STARS-299", Some(25)),
        row("e6", "page-06 stars299", Some(15)),
        row("e7", "page-07 STARS_299", Some(35)),
    ];
    store
        .commit_build_page(A, building_gen, &building, None, None, 1, 3)
        .unwrap();
    let generations = [building_gen, active_gen];

    for (sort, expected) in [
        (
            SearchSortSpec {
                field: SortField::Name,
                direction: SortDirection::Asc,
                folders_first: true,
            },
            vec!["e1", "e2", "e3", "e4", "e5", "e6", "e7"],
        ),
        (
            SearchSortSpec {
                field: SortField::ModifiedAt,
                direction: SortDirection::Desc,
                folders_first: false,
            },
            vec!["e4", "e7", "e2", "e5", "e3", "e6", "e1"],
        ),
    ] {
        let mut after: Option<SearchSortKey> = None;
        let mut seen: Vec<String> = Vec::new();
        let mut pages = 0usize;
        loop {
            pages += 1;
            assert!(pages <= 10, "paging must terminate");
            let (rows, _sort_applied) = store
                .query_generations_sorted(
                    A,
                    &generations,
                    "stars299",
                    None,
                    sort,
                    after.as_ref(),
                    2,
                )
                .unwrap();
            assert!(rows.len() <= 2, "page size is 2");
            for page_row in &rows {
                seen.push(page_row.entry_id.clone());
            }
            if rows.len() < 2 {
                break;
            }
            let last = rows.last().expect("non-empty page");
            after = Some(SearchSortKey {
                kind: last.entry_kind,
                category: last.category,
                name: last.display_name.clone(),
                size_bytes: last.size_bytes,
                modified_at_ms: last.modified_at_ms,
                entry_id: last.entry_id.clone(),
            });
        }
        assert_eq!(seen, expected, "sort {sort:?} pages without gaps");
        assert_eq!(
            seen.iter().collect::<HashSet<_>>().len(),
            seen.len(),
            "sort {sort:?} repeats no row"
        );
        assert_eq!(pages, 4, "seven rows at page size two take four pages");
    }
}

#[test]
fn sc_c2_wildcards_stay_literal() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let entries = [
        row("dash", "STARS-299", Some(40)),
        row("under", "STARS_299", Some(30)),
        row("padded", "stars00299", Some(20)),
        row("compact", "stars299", Some(10)),
        row("underscore-decoy", "starsx299", Some(15)),
        row("percent-decoy", "stars%299", Some(12)),
        row("percent-name", "100% done", Some(5)),
        row("percent-lookalike", "100x done", Some(4)),
    ];
    let generation = build(&store, A, &entries);

    for keyword in ["stars299", "stars_299"] {
        let mut got = ids(&store, generation, keyword);
        got.sort();
        assert_eq!(
            got,
            vec!["compact", "dash", "padded", "under"],
            "keyword {keyword:?} matches only the four real variants"
        );
    }
    assert_eq!(ids(&store, generation, "stars%299"), ["percent-decoy"]);
    assert_eq!(ids(&store, generation, "100%"), ["percent-name"]);
}

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use mypikpak_core::search::{IndexPatch, IndexedEntry, fold_name, keyword_variants};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    search::TextRange,
};
use search_common::{Fixture, entry};

#[test]
fn sc_c1_variants_table() {
    let cases: &[(&str, &[&str])] = &[
        (
            "stars299",
            &["stars299", "stars-299", "stars_299", "stars00299"],
        ),
        (
            "STARS-299",
            &[
                "STARS-299",
                "stars299",
                "stars-299",
                "stars_299",
                "stars00299",
            ],
        ),
        (
            "stars_299",
            &["stars_299", "stars299", "stars-299", "stars00299"],
        ),
        (
            "stars00299",
            &["stars00299", "stars299", "stars-299", "stars_299"],
        ),
        ("abc1234", &["abc1234", "abc-1234", "abc_1234"]),
        ("x264", &["x264"]),
        ("1080p", &["1080p"]),
        ("stars 299 extra", &["stars 299 extra"]),
        ("stars", &["stars"]),
        ("299", &["299"]),
        ("a-b-123", &["a-b-123"]),
        ("第299话", &["第299话"]),
        ("stars299ch", &["stars299ch"]),
        ("stars299-c", &["stars299-c"]),
        ("ab1234x", &["ab1234x"]),
    ];
    for (input, expected) in cases {
        let got = keyword_variants(input);
        let want: Vec<String> = expected.iter().map(|value| (*value).to_owned()).collect();
        assert_eq!(got, want, "{input}");
        assert!(got.len() <= 5, "{input}: at most five variants");
    }
    let five = keyword_variants("stars-00299");
    assert_eq!(
        five,
        vec![
            "stars-00299".to_owned(),
            "stars299".to_owned(),
            "stars-299".to_owned(),
            "stars_299".to_owned(),
            "stars00299".to_owned(),
        ]
    );
}

#[tokio::test]
async fn sc_c3_highlight_covers_the_variant_that_matched() {
    let fixture = Fixture::new();
    let session = fixture.login("synthetic-a").await;
    for (id, name, modified) in [
        ("both", "stars299 and STARS-299", "2026-11-26T00:00:00Z"),
        ("under", "前 stars_299 stars299", "2026-11-25T00:00:00Z"),
        ("padded", "stars00299 stars299", "2026-11-24T00:00:00Z"),
        ("dash", "STARS-299 stars299", "2026-11-23T00:00:00Z"),
        ("decoy", "STARS-300 clip", "2026-11-22T00:00:00Z"),
    ] {
        fixture.source.add(
            "synthetic-a",
            "__root__",
            entry(id, name, EntryKind::File, Some(modified)),
            false,
            false,
        );
    }
    assert_eq!(
        fixture.settled_build(&session).await,
        mypikpak_domain::search::SearchIndexPhase::Active
    );

    let page = fixture
        .service
        .query(&session, "stars299", None, None)
        .await
        .unwrap();
    let ids: Vec<&str> = page.hits.iter().map(|hit| hit.entry.id.as_str()).collect();
    assert_eq!(ids.len(), 4, "four variants hit, decoy excluded: {ids:?}");
    assert!(!ids.contains(&"decoy"));

    let ranges = |id: &str| {
        page.hits
            .iter()
            .find(|hit| hit.entry.id == id)
            .unwrap_or_else(|| panic!("missing hit {id}"))
            .matched_ranges
            .clone()
    };
    assert_eq!(
        ranges("both"),
        vec![
            TextRange { start: 0, end: 8 },
            TextRange { start: 13, end: 22 },
        ],
        "typed and separator variants both highlight, ascending and disjoint"
    );
    assert_eq!(
        ranges("under"),
        vec![
            TextRange { start: 2, end: 11 },
            TextRange { start: 12, end: 20 },
        ],
        "underscore variant highlights after the leading CJK char and space"
    );
    assert_eq!(
        ranges("padded"),
        vec![
            TextRange { start: 0, end: 10 },
            TextRange { start: 11, end: 19 },
        ],
        "padded variant highlights its own length"
    );
    assert_eq!(
        ranges("dash"),
        vec![
            TextRange { start: 0, end: 9 },
            TextRange { start: 10, end: 18 },
        ],
        "separator variant highlights its own length"
    );
}

#[tokio::test]
async fn sc_c3_l2_rows_match_variants() {
    let fixture = Fixture::new();
    let session = fixture.login("synthetic-a").await;
    let l2_entry = |id: &str, name: &str, modified_at_ms: i64| IndexedEntry {
        width: None,
        height: None,
        entry_id: id.to_owned(),
        parent_id: None,
        display_name: name.to_owned(),
        folded_name: fold_name(name),
        entry_kind: EntryKind::File,
        category: EntryCategory::Video,
        size_bytes: Some(10),
        content_hash: None,
        modified_at_ms: Some(modified_at_ms),
        created_at_ms: Some(modified_at_ms),
        starred: false,
        shared: None,
        uploaded: None,
    };
    fixture.service.apply_changes(
        &"synthetic-a".to_owned(),
        vec![IndexPatch::ReconcileParent {
            parent_id: None,
            entries: vec![
                l2_entry("dash", "STARS-299", 40),
                l2_entry("compact", "stars299", 30),
                l2_entry("under", "STARS_299", 20),
                l2_entry("padded", "stars00299", 10),
                l2_entry("decoy", "STARS-300", 50),
            ],
        }],
    );

    let page = fixture
        .service
        .query(&session, "stars299", None, None)
        .await
        .unwrap();
    let ids: Vec<&str> = page.hits.iter().map(|hit| hit.entry.id.as_str()).collect();
    assert_eq!(ids, vec!["dash", "compact", "under", "padded"]);
    assert_eq!(
        page.hits[0].matched_ranges,
        vec![TextRange { start: 0, end: 9 }]
    );
}

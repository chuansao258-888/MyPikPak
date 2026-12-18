#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! R59-B-F2: one unreadable row never loses a page; only a malformed envelope
//! stays a `drive_invalid_response`. Each skip is counted and named by field.

mod drive_read_common;

use drive_read_common::{Clock, Fake, SharedFake, file, page};
use mypikpak_core::drive::DriveRemote;
use mypikpak_domain::{
    drive::{
        DriveFacet, DriveFacetQuery, DriveListQuery, FilterCategory, SortDirection, SortField,
    },
    error::DomainError,
};
use mypikpak_provider_pikpak::{ApiResponse, PikPakDrive};
use serde_json::json;
use std::sync::{Arc, Mutex};

// The provider diag ring is process-global; listing tests record into it, so
// serialize them against the ring assertions.
static DIAG_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct FixedClockSec(u64);
impl mypikpak_provider_pikpak::auth::ClockSec for FixedClockSec {
    fn now_secs(&self) -> u64 {
        self.0
    }
}

fn recent_query(cursor: Option<&str>) -> DriveFacetQuery {
    DriveFacetQuery {
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor: cursor.map(str::to_owned),
    }
}

fn drive(fake: &SharedFake) -> PikPakDrive<SharedFake, Clock> {
    PikPakDrive::with_sleeper_and_clock(
        fake.clone(),
        Clock(Arc::new(Mutex::new(Vec::new()))),
        Arc::new(FixedClockSec(1_769_817_600)),
    )
}

fn ids(items: &[mypikpak_domain::drive::DriveEntry]) -> Vec<&str> {
    items.iter().map(|entry| entry.id.0.as_str()).collect()
}

#[tokio::test]
async fn recent_page_two_with_one_bad_row_keeps_the_rest_and_reports_the_skip() {
    let _serial = DIAG_LOCK.lock().await;
    let fake = Fake::make(vec![
        page(vec![file("a", "A.txt", json!(1))], Some("p2")),
        page(
            vec![
                file("c", "C.txt", json!(3)),
                json!({"name": "no-id.txt", "kind": "drive#file"}),
                file("b", "B.txt", json!("2")),
            ],
            None,
        ),
    ]);
    let drive = drive(&fake);
    let first = drive
        .list_facet(&"acct".into(), &recent_query(None))
        .await
        .unwrap();
    let cursor = first.next_cursor.expect("continuation cursor");
    let second = drive
        .list_facet(&"acct".into(), &recent_query(Some(&cursor)))
        .await
        .unwrap();
    assert_eq!(
        ids(&second.items),
        vec!["b", "c"],
        "page two keeps its rows"
    );
    assert_eq!(
        drive.rows_skipped_for_test("drive.list.facet"),
        Some((1, "id".to_owned())),
        "the skip is counted once with its field-level reason"
    );
}

#[tokio::test]
async fn directory_page_skips_scalar_rows_and_counts_every_reason() {
    let _serial = DIAG_LOCK.lock().await;
    let fake = Fake::make(vec![page(
        vec![
            json!("stray"),
            file("k", "keep.txt", json!(null)),
            json!({"name": "no-id.txt"}),
            file("j", "junk.txt", json!(-5)),
        ],
        None,
    )]);
    let drive = drive(&fake);
    let listed = drive
        .list_directory(&"acct".into(), &DriveListQuery::default())
        .await
        .unwrap();
    assert_eq!(ids(&listed.items), vec!["k", "j"]);
    assert_eq!(
        listed
            .items
            .iter()
            .map(|entry| entry.size_bytes)
            .collect::<Vec<_>>(),
        vec![None, None],
        "a null or negative size degrades to unknown instead of dropping the row"
    );
    assert_eq!(
        drive.rows_skipped_for_test("drive.list.children"),
        Some((2, "id+row_object".to_owned()))
    );
}

#[tokio::test]
async fn malformed_envelope_still_fails_the_page() {
    let _serial = DIAG_LOCK.lock().await;
    let scalar_files = drive(&Fake::make(vec![ApiResponse {
        status: 200,
        body: json!({"files": "oops", "next_page_token": null}),
    }]));
    assert_eq!(
        scalar_files
            .list_facet(&"acct".into(), &recent_query(None))
            .await,
        Err(DomainError::DriveInvalidResponse)
    );

    let bad_token = drive(&Fake::make(vec![ApiResponse {
        status: 200,
        body: json!({"files": [{"id": "a", "name": "A.txt"}], "next_page_token": 5}),
    }]));
    assert_eq!(
        bad_token
            .list_facet(&"acct".into(), &recent_query(None))
            .await,
        Err(DomainError::DriveInvalidResponse)
    );
}

#[tokio::test]
async fn provider_diag_ring_replaces_eprintln() {
    let _serial = DIAG_LOCK.lock().await;
    let _ = mypikpak_provider_pikpak::diag::drain();
    let fake = Fake::make(vec![page(vec![json!({"name": "no-id.txt"})], None)]);
    let drive = drive(&fake);
    drive
        .list_directory(&"acct".into(), &Default::default())
        .await
        .unwrap();
    let expected = "op=drive.list.children code=rows_skipped count=1 reason=id";
    let lines: Vec<String> = mypikpak_provider_pikpak::diag::drain()
        .into_iter()
        .filter(|line| line == expected)
        .collect();
    assert_eq!(lines, vec![expected.to_owned()]);
}

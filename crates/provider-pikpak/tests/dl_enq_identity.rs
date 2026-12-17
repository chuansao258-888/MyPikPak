#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! DL-ENQ / TRF-D05: the identity a folder listing carries for a file is the
//! same string PV-19 produces for that file, so a folder enqueue never resolves
//! its children one by one.

mod common;
mod tcommon;

use common::{query_value, timed};
use mypikpak_core::transfers::ports::TransferRemote;
use mypikpak_domain::drive::EntryId;
use serde_json::{Value, json};
use tcommon::{ContentFake, downloader, drv04_file, file_row, folder_body, page_body, resolve};

fn no_content() -> ContentFake {
    ContentFake::make(vec![])
}

/// The listing answer for one row: the identity `list_folder_children` attaches
/// to it, and the byte count of the row itself.
async fn listed(body: Value) -> (Option<String>, Option<u64>) {
    let (dl, _api, _content) = downloader(vec![page_body(vec![body], "")], no_content());
    let page =
        timed(dl.list_folder_children(&tcommon::account(), &EntryId("fld-1".to_owned()), None))
            .await
            .unwrap();
    let item = page.items.first().expect("the row is listed");
    (item.identity.clone(), item.entry.size_bytes)
}

/// The PV-19 detail answer for the same file object.
async fn detail(body: Value) -> String {
    let (dl, _api, _content) = downloader(vec![body], no_content());
    resolve(&dl, "f-1").await.expect("resolvable file").identity
}

/// `(label, mutation, expected identity)` for one identity ingredient shape.
type Shape = (&'static str, &'static dyn Fn(&mut Value), &'static str);

#[tokio::test]
async fn dl_enq_identity_of_entry_matches_identity_of() {
    // DLE-PR-2: the claim is for the shape the service really answers with, a
    // string size. The three identity ingredients are covered, not just one.
    let shapes: [Shape; 3] = [
        ("params.gcid", &|_| {}, "GCID-1:4096"),
        (
            "hash only",
            &|value| {
                value.as_object_mut().unwrap().remove("params");
            },
            "HASH-1:4096",
        ),
        (
            "neither",
            &|value| {
                let object = value.as_object_mut().unwrap();
                object.remove("params");
                object.remove("hash");
            },
            "f-1:4096:2026-11-01T00:00:00Z",
        ),
    ];
    for (label, mutate, expected) in shapes {
        let body = drv04_file(|value| mutate(value));
        let detail = detail(body.clone()).await;
        assert_eq!(detail, expected, "{label}: PV-19 output is unchanged");
        let (listed, _) = listed(body).await;
        assert_eq!(
            listed.as_deref(),
            Some(detail.as_str()),
            "{label}: the listing row carries the same identity string"
        );
    }
    // A folder row never carries one (TRF-D05).
    assert_eq!(listed(folder_body("c9", "海岸与灯塔")).await.0, None);
}

#[tokio::test]
async fn dl_enq_identity_float_size_differs_documented() {
    // DLE-PR-2 divergence vector, recorded rather than fixed: the listing decodes
    // `size` leniently (whole float, padded string), while PV-19 has always used
    // its strict read. `identity_of` keeps its existing output, so a task built
    // from such a listing row differs from the detail value; the worker then
    // adopts the detail value when the task has no progress
    // (`identity_change_at_zero_offset_is_adopted_but_midstream_mismatch_fails`).
    for (label, size) in [
        ("whole float", json!(4096.0)),
        ("padded string", json!(" 4096 ")),
    ] {
        let body = drv04_file(|value| {
            value["size"] = size.clone();
        });
        let detail = detail(body.clone()).await;
        let (listed, listed_size) = listed(body).await;
        assert_eq!(
            detail, "GCID-1:0",
            "{label}: the detail path keeps its historical size read"
        );
        assert_eq!(
            listed.as_deref(),
            Some("GCID-1:4096"),
            "{label}: the listing path reads the size"
        );
        assert_eq!(listed_size, Some(4_096), "{label}");
        assert_ne!(
            listed.as_deref().unwrap(),
            detail.as_str(),
            "{label}: the two identities are the documented difference"
        );
    }
}

#[tokio::test]
async fn dl_enq_folder_listing_uses_page_size_500() {
    // DL-ENQ: one request per 500 children instead of one per 100, on every page.
    let rows = (0..500)
        .map(|index| file_row(&format!("c{index}"), "a.bin"))
        .collect();
    let (dl, api, _content) = downloader(
        vec![
            page_body(rows, "T2"),
            page_body(vec![file_row("z", "z.bin")], ""),
        ],
        no_content(),
    );
    let page =
        timed(dl.list_folder_children(&tcommon::account(), &EntryId("fld-1".to_owned()), None))
            .await
            .unwrap();
    assert_eq!(page.items.len(), 500);
    assert_eq!(page.next_cursor.as_deref(), Some("T2"));
    assert_eq!(query_value(&api.requests()[0], "limit"), Some("500"));
    let page = timed(dl.list_folder_children(
        &tcommon::account(),
        &EntryId("fld-1".to_owned()),
        Some("T2"),
    ))
    .await
    .unwrap();
    assert_eq!(query_value(&api.requests()[1], "limit"), Some("500"));
    assert_eq!(page.items.len(), 1);
    assert_eq!(
        page.items[0].identity.as_deref(),
        Some("z:10:"),
        "a row with no content id falls back to id + size + modified_time"
    );
}

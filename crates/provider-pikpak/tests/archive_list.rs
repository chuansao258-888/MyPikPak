#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! `PikPakArchive` listing on the ARC-B1 + ARC-B3 chain.

mod archive_common;
mod common;

use archive_common::*;
use common::{Fake, query_value, resp, timed};
use mypikpak_core::cloud::ports::ArchiveRemote;
use mypikpak_domain::{cloud::ArchiveEntry, error::DomainError, time::parse_rfc3339_utc_ms};
use mypikpak_provider_pikpak::{PikPakArchive, SecretText};
use serde_json::{Value, json};

fn build(responses: Vec<mypikpak_provider_pikpak::ApiResponse>) -> (Fake, PikPakArchive<Fake>) {
    let fake = Fake::ok(responses);
    (fake.clone(), PikPakArchive::new(fake))
}

fn filters_value(request: &mypikpak_provider_pikpak::ApiRequest) -> Value {
    serde_json::from_str(query_value(request, "filters").unwrap_or_default()).unwrap_or(Value::Null)
}

fn root_reads(fake: &Fake) -> usize {
    fake.requests()
        .iter()
        .filter(|request| parent_id(request) == Some(ROOT_PARAM))
        .count()
}

#[tokio::test]
async fn archive_listing_reads_the_unchanged_root_directly() {
    let (fake, archive) = build(vec![
        meta(),
        page(
            vec![
                folder("d1", "docs"),
                file("f1", "readme.txt", "128", "2026-01-02T03:04:05Z"),
            ],
            "",
        ),
    ]);
    let listing = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap();
    assert_eq!(fake.count(), 2);
    let requests = fake.requests();
    // ARC-B1 / routing: the unparameterized detail read.
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/drive/v1/files");
    assert_eq!(requests[0].segments, vec![ARCHIVE_ID.to_string()]);
    assert!(requests[0].query.is_empty());
    assert!(requests[0].headers.is_empty());
    // ARC-B3: `parent_id` is exactly `params.global_file_root`, with the
    // token as SecretText header and no wildcard lookup before it.
    assert_eq!(parent_id(&requests[1]), Some(ROOT_PARAM));
    assert!(
        requests
            .iter()
            .all(|request| parent_id(request) != Some("*"))
    );
    assert_eq!(query_value(&requests[1], "limit"), Some("500"));
    assert_eq!(query_value(&requests[1], "with_audit"), Some("true"));
    assert_eq!(
        filters_value(&requests[1]),
        json!({"trashed": {"eq": false}, "phase": {"eq": "PHASE_TYPE_COMPLETE"}})
    );
    assert_eq!(requests[1].headers, token_header(TOKEN));
    // Normalized relative paths, directory flags and typed fields.
    assert_eq!(listing.archive_name, "synthetic-archive.zip");
    assert!(!listing.encrypted);
    assert!(!listing.uses_default_destination);
    assert_eq!(
        listing.entries,
        vec![
            ArchiveEntry {
                path: "docs".into(),
                is_directory: true,
                size_bytes: 0,
                modified_at_unix_ms: None,
            },
            ArchiveEntry {
                path: "readme.txt".into(),
                is_directory: false,
                size_bytes: 128,
                modified_at_unix_ms: parse_rfc3339_utc_ms(Some("2026-01-02T03:04:05Z")),
            },
        ]
    );
    assert_eq!(listing.next_cursor, None);
}

#[tokio::test]
async fn archive_listing_nested_path_walks_segments() {
    let (fake, archive) = build(vec![
        meta(),
        page(vec![folder("d1", "docs")], ""),
        page(vec![folder("s1", "sub")], ""),
        page(vec![file("f9", "deep.txt", "64", "")], ""),
    ]);
    let listing =
        timed(archive.list_entries(&"acct".into(), list_request("docs/sub", None, false)))
            .await
            .unwrap();
    let requests = fake.requests();
    // One segment at a time, exact name match: root -> docs -> sub -> page.
    assert_eq!(requests.len(), 4);
    assert_eq!(parent_id(&requests[1]), Some(ROOT_PARAM));
    assert_eq!(parent_id(&requests[2]), Some("d1"));
    assert_eq!(parent_id(&requests[3]), Some("s1"));
    // Paths stay archive-root-relative and normalized.
    assert_eq!(
        listing.entries,
        vec![ArchiveEntry {
            path: "docs/sub/deep.txt".into(),
            is_directory: false,
            size_bytes: 64,
            modified_at_unix_ms: None,
        }]
    );
}

#[tokio::test]
async fn archive_missing_segment_maps() {
    let (fake, archive) = build(vec![meta(), page(vec![folder("d1", "docs")], "")]);
    let error = timed(archive.list_entries(&"acct".into(), list_request("absent", None, false)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::DriveNotFound);
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn archive_skips_unsafe_rows() {
    // PV4-02: an unsafe row is skipped, not page-fatal; the safe rows of
    // the same directory stay browsable. Unsafe = empty, ".", "..", a
    // separator, NUL or a control character.
    for name in [
        "",
        ".",
        "..",
        "a/b.bin",
        r"a\b.bin",
        "a\u{0008}.bin",
        "nul\u{0000}.bin",
    ] {
        let (fake, archive) = build(vec![
            meta(),
            page(
                vec![file("f1", name, "1", ""), file("f2", "good.bin", "2", "")],
                "",
            ),
        ]);
        let listing = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
            .await
            .unwrap();
        assert_eq!(
            listing
                .entries
                .iter()
                .map(|e| e.path.as_str())
                .collect::<Vec<_>>(),
            vec!["good.bin"],
            "unsafe member {name:?} must be skipped"
        );
        assert_eq!(fake.count(), 2);
    }
}

#[tokio::test]
async fn archive_allows_double_dots_inside_a_name() {
    // PV4-02: ".." only as a standalone segment is traversal; `v1..2.zip`
    // is a normal member and stays selectable.
    let (_fake, archive) = build(vec![
        meta(),
        page(vec![file("f1", "v1..2.zip", "9", "")], ""),
    ]);
    let listing = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap();
    assert_eq!(
        listing.entries,
        vec![ArchiveEntry {
            path: "v1..2.zip".into(),
            is_directory: false,
            size_bytes: 9,
            modified_at_unix_ms: None,
        }]
    );
}

#[tokio::test]
async fn archive_listing_a_file_path_is_not_found() {
    // PV4-03: the final segment of `inner_path` must be a folder too.
    let (fake, archive) = build(vec![
        meta(),
        page(vec![file("f1", "readme.txt", "128", "")], ""),
    ]);
    let error =
        timed(archive.list_entries(&"acct".into(), list_request("readme.txt", None, false)))
            .await
            .unwrap_err();
    assert_eq!(error, DomainError::DriveNotFound);
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn archive_second_listing_of_the_same_folder_does_not_walk_again() {
    // PV4-03: the final folder of the walk is cached with its prefixes.
    let (fake, archive) = build(vec![
        meta(),
        page(vec![folder("d1", "docs")], ""),
        page(vec![file("f1", "a.bin", "1", "")], ""),
        meta(),
        page(vec![file("f1", "a.bin", "1", "")], ""),
    ]);
    timed(archive.list_entries(&"acct".into(), list_request("docs", None, false)))
        .await
        .unwrap();
    assert_eq!(fake.count(), 3);
    timed(archive.list_entries(&"acct".into(), list_request("docs", None, false)))
        .await
        .unwrap();
    // Second browse: ARC-B1 refresh plus the entry page only — no re-walk.
    assert_eq!(fake.count(), 5);
    assert_eq!(parent_id(&fake.requests()[4]), Some("d1"));
    assert_eq!(root_reads(&fake), 1);
}

#[tokio::test]
async fn archive_pages_and_rejects_duplicate_token() {
    let (fake, archive) = build(vec![
        meta(),
        page(vec![file("f1", "a.bin", "1", "")], "p+1"),
        page(vec![file("f2", "b.bin", "2", "")], "p+1"),
    ]);
    let first = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap();
    assert_eq!(first.next_cursor.as_deref(), Some("p+1"));
    let error = timed(archive.list_entries(&"acct".into(), list_request("", Some("p+1"), false)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::DriveInvalidResponse);
    let requests = fake.requests();
    // PV-05: the token replays verbatim into `page_token` for the same query.
    assert_eq!(query_value(&requests[2], "page_token"), Some("p+1"));
    assert_eq!(parent_id(&requests[2]), Some(ROOT_PARAM));
    assert_eq!(fake.count(), 3);
}

#[tokio::test]
async fn present_but_malformed_root_or_token_never_falls_back() {
    for params in [
        json!({ "global_file_root": "", "global_file_token": TOKEN }),
        json!({ "global_file_root": null, "global_file_token": TOKEN }),
        json!({ "global_file_root": 7, "global_file_token": TOKEN }),
        json!({ "global_file_root": ROOT_PARAM }),
        json!({ "global_file_root": ROOT_PARAM, "global_file_token": "" }),
    ] {
        let (fake, archive) = build(vec![resp(
            200,
            json!({ "id": ARCHIVE_ID, "hash": "SYNTHETICGCID", "params": params }),
        )]);
        let error = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
            .await
            .unwrap_err();
        assert_eq!(error, DomainError::DriveInvalidResponse, "{params}");
        // Nothing beyond the metadata read is attempted.
        assert_eq!(fake.count(), 1);
    }
}

#[tokio::test]
async fn archive_wrong_password_maps_and_drops_cache() {
    let (fake, archive) = build(vec![
        meta(),
        page(vec![folder("d1", "docs")], ""),
        page(vec![file("f1", "a.bin", "1", "")], ""),
        meta(),
        resp(400, json!({"error": "unzip_password_error"})),
        meta(),
        page(vec![folder("d1", "docs")], ""),
        page(vec![file("f1", "a.bin", "1", "")], ""),
    ]);
    let listing = timed(archive.list_entries(&"acct".into(), list_request("docs", None, true)))
        .await
        .unwrap();
    assert!(listing.encrypted);
    let error = timed(archive.list_entries(&"acct".into(), list_request("docs", None, true)))
        .await
        .unwrap_err();
    // The core port expects the dedicated password outcome, not the generic
    // 4xx mapping (fake reference: `ArchivePasswordIncorrect`).
    assert_eq!(error, DomainError::ArchivePasswordIncorrect);
    let listing = timed(archive.list_entries(&"acct".into(), list_request("docs", None, true)))
        .await
        .unwrap();
    assert_eq!(listing.entries.len(), 1);
    // The password failure dropped the chain: the walk starts at the root again.
    assert_eq!(root_reads(&fake), 2);
    assert_eq!(fake.count(), 8);
}

#[tokio::test]
async fn archive_wrong_password_required_maps() {
    let (_fake, archive) = build(vec![resp(400, json!({"error": "unzip_password_required"}))]);
    let error = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::ArchivePasswordRequired);
}

#[tokio::test]
async fn archive_cache_reuses_chain_and_never_stores_the_password() {
    let (fake, archive) = build(vec![
        meta(),
        page(vec![folder("d1", "docs")], ""),
        meta(),
        page(vec![file("f1", "a.bin", "1", "")], ""),
    ]);
    timed(archive.list_entries(&"acct".into(), list_request("", None, true)))
        .await
        .unwrap();
    assert_eq!(fake.count(), 2);
    timed(archive.list_entries(&"acct".into(), list_request("", None, true)))
        .await
        .unwrap();
    // The second listing re-reads the detail for a fresh token, then sends
    // only its page (PV-05 token scope, API-I18).
    assert_eq!(fake.count(), 4);
    let requests = fake.requests();
    assert_eq!(parent_id(&requests[1]), Some(ROOT_PARAM));
    assert_eq!(parent_id(&requests[3]), Some(ROOT_PARAM));
    assert_eq!(password_query(&requests[2]), None);
    assert_eq!(password_query(&requests[3]), Some(PASSWORD));
    // The password never enters the cache; the SecretText token redacts.
    let debug = format!("{archive:?}");
    assert!(!debug.contains(PASSWORD));
    assert!(!debug.contains(TOKEN));
    assert_eq!(
        format!("{:?}", SecretText::new(TOKEN)),
        "SecretText([REDACTED])"
    );
    // A rotated token is a different chain: walked folders are not reused.
    let (fake2, archive2) = build(vec![
        meta(),
        page(vec![folder("d1", "docs")], ""),
        page(vec![file("f1", "a.bin", "1", "")], ""),
        meta_with_token("gtok-rotated-2"),
        page(vec![folder("d1", "docs")], ""),
        page(vec![file("f1", "a.bin", "1", "")], ""),
    ]);
    for _ in 0..2 {
        timed(archive2.list_entries(&"acct".into(), list_request("docs", None, true)))
            .await
            .unwrap();
    }
    assert_eq!(fake2.count(), 6);
    assert_eq!(root_reads(&fake2), 2);
    assert_eq!(fake2.requests()[4].headers, token_header("gtok-rotated-2"));
}

#[tokio::test]
async fn archive_secrets_never_in_debug_or_errors() {
    let (_fake, archive) = build(vec![resp(401, json!({"error": "unauthenticated"}))]);
    let error = timed(archive.list_entries(&"acct".into(), list_request("", None, true)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::AuthExpired);
    // PV-12: password and `global_file_token` never appear in Debug output
    // or error text; the token travels as a `SecretText` header value.
    let debug = format!("{archive:?}");
    let error_debug = format!("{error:?}");
    assert!(!debug.contains(PASSWORD) && !debug.contains(TOKEN));
    assert!(!error_debug.contains(PASSWORD) && !error_debug.contains(TOKEN));
    let headers = token_header(TOKEN);
    assert!(!format!("{headers:?}").contains(TOKEN));
}

#[tokio::test]
async fn archive_next_page_sends_one_request() {
    // PV4-05: with a cursor the cached chain is reused; only the ARC-B3
    // page read goes out.
    let (fake, archive) = build(vec![
        meta(),
        page(vec![file("f1", "a.bin", "1", "")], "p+1"),
        page(vec![file("f2", "b.bin", "2", "")], "p+2"),
    ]);
    let first = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap();
    assert_eq!(first.next_cursor.as_deref(), Some("p+1"));
    assert_eq!(fake.count(), 2);
    let second = timed(archive.list_entries(&"acct".into(), list_request("", Some("p+1"), false)))
        .await
        .unwrap();
    assert_eq!(fake.count(), 3);
    assert_eq!(query_value(&fake.requests()[2], "page_token"), Some("p+1"));
    assert_eq!(second.entries[0].path, "b.bin");
    assert_eq!(second.next_cursor.as_deref(), Some("p+2"));
    assert_eq!(second.archive_name, "synthetic-archive.zip");
}

#[tokio::test]
async fn expired_archive_token_is_renewed_once() {
    // PV4-10: an expired `global_file_token` on a read drops the chain,
    // re-reads ARC-B1 (new token), and repeats the read exactly once.
    let (fake, archive) = build(vec![
        meta(),
        resp(400, json!({"error": "global_file_token_invalid"})),
        meta_with_token("gtok-renewed-2"),
        page(vec![file("f1", "a.bin", "1", "")], ""),
    ]);
    let listing = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap();
    assert_eq!(listing.entries[0].path, "a.bin");
    assert_eq!(fake.count(), 4);
    let renewed = &fake.requests()[3];
    assert_eq!(parent_id(renewed), Some(ROOT_PARAM));
    assert_eq!(renewed.headers, token_header("gtok-renewed-2"));
}

#[tokio::test]
async fn expired_archive_token_twice_is_invalid_response() {
    let (fake, archive) = build(vec![
        meta(),
        resp(400, json!({"error": "global_file_token_invalid"})),
        meta_with_token("gtok-renewed-2"),
        resp(400, json!({"error": "global_file_token_invalid"})),
    ]);
    let error = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap_err();
    // The second consecutive expiry never masquerades as a password answer.
    assert_eq!(error, DomainError::DriveInvalidResponse);
    assert_eq!(fake.count(), 4);
}

#[tokio::test]
async fn retry_policy_archive_list_token_renew() {
    // BE-R2 parity: TokenExpired is retried exactly once (2 attempts, no
    // sleep) after dropping the chain; a second expiry is terminal after 2
    // attempts, and any other error is not retried.
    let (fake, archive) = build(vec![
        meta(),
        resp(400, json!({"error": "global_file_token_invalid"})),
        meta_with_token("gtok-renewed-2"),
        page(vec![file("f1", "a.bin", "1", "")], ""),
    ]);
    let listing = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap();
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(
        fake.count(),
        4,
        "two attempts: meta+page, then renewed meta+page"
    );

    let (fake, archive) = build(vec![
        meta(),
        resp(400, json!({"error": "global_file_token_invalid"})),
        meta_with_token("gtok-renewed-2"),
        resp(400, json!({"error": "global_file_token_invalid"})),
    ]);
    let error = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::DriveInvalidResponse);
    assert_eq!(fake.count(), 4, "the retry budget is one renewal");

    let (fake, archive) = build(vec![
        meta(),
        resp(400, json!({"error": "invalid_argument"})),
    ]);
    let error = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::InvalidInput);
    assert_eq!(fake.count(), 2, "a non-renewal error stops at once");
}

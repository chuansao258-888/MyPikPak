#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod drive_read_common;

use drive_read_common::{Clock, Fake, file, page};
use mypikpak_core::{drive::DriveRemote, search::SearchIndexSource};
use mypikpak_domain::{
    drive::{DriveListQuery, SortDirection, SortField},
    error::DomainError,
};
use mypikpak_provider_pikpak::wire::{WireError, map_error};
use mypikpak_provider_pikpak::{ApiResponse, PikPakDrive};
use serde_json::json;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

#[tokio::test]
async fn list_requests_medium_thumbnails_and_harvests_links_privately() {
    let mut body = file("thumb-1", "photo.jpg", json!(10));
    body["thumbnail_link"] = json!("https://cdn.invalid/t.jpg?expire=1800000000&sign=secret");
    let fake = Fake::make(vec![page(vec![body], None)]);
    let drive = PikPakDrive::new(fake.clone());
    let output = drive
        .list_directory(&"acct".into(), &Default::default())
        .await
        .unwrap();
    assert_eq!(output.items.len(), 1);
    assert_eq!(
        drive.harvested_thumbnail_for_test("thumb-1"),
        Some(Some("1800000000".into()))
    );
    assert!(
        fake.0.requests.lock().unwrap()[0]
            .query
            .iter()
            .any(|(key, value)| key == "thumbnail_size" && value == "SIZE_MEDIUM")
    );
    let renderer_shape = serde_json::to_value(&mypikpak_provider_pikpak::wire::FileWire {
        id: Some("thumb-1".into()),
        name: None,
        kind: None,
        mime_type: None,
        file_extension: None,
        folder_type: None,
        phase: None,
        size: None,
        hash: None,
        modified_time: None,
        created_time: None,
        thumbnail_link: Some("https://secret.invalid".into()),
        starred: None,
        tags: None,
        parent_id: None,
        trashed: None,
        delete_time: None,
        params: None,
    })
    .unwrap();
    assert!(renderer_shape.get("thumbnail_link").is_none());
}

#[tokio::test]
async fn directory_returns_first_page_before_requesting_500_row_continuation() {
    let fake = Fake::make(vec![
        page(vec![file("2", "z", json!("2"))], Some("a+b/=")),
        page(vec![file("1", "a", json!("1"))], None),
    ]);
    let drive = PikPakDrive::new(fake.clone());
    let mut query = DriveListQuery {
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        ..Default::default()
    };
    let page = tokio::time::timeout(
        Duration::from_secs(1),
        drive.list_directory(&"acct".into(), &query),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(page.items[0].id.0, "2");
    assert_eq!(fake.0.requests.lock().unwrap().len(), 1);
    assert_eq!(page.next_cursor.as_deref(), Some("a+b/="));
    query.cursor = page.next_cursor;
    let page = drive.list_directory(&"acct".into(), &query).await.unwrap();
    assert_eq!(page.items[0].id.0, "1");
    assert_eq!(
        fake.0.requests.lock().unwrap()[1]
            .query
            .iter()
            .find(|(k, _)| k == "page_token")
            .unwrap()
            .1,
        "a+b/="
    );
    query.sort_field = SortField::SizeBytes;
    let requests = fake.0.requests.lock().unwrap();
    assert!(requests.iter().all(|request| {
        request
            .query
            .iter()
            .any(|(k, v)| k == "thumbnail_size" && v == "SIZE_MEDIUM")
    }));
    assert_eq!(
        requests[0]
            .query
            .iter()
            .find(|(k, _)| k == "limit")
            .unwrap()
            .1,
        "100"
    );
    assert_eq!(
        requests[1]
            .query
            .iter()
            .find(|(k, _)| k == "limit")
            .unwrap()
            .1,
        "500"
    );
}

#[tokio::test]
async fn retries_only_retryable_reads_with_injected_delays() {
    let fake = Fake::make(vec![
        ApiResponse {
            status: 503,
            body: json!({"error":"temporary"}),
        },
        page(vec![], None),
    ]);
    let delays = Arc::new(Mutex::new(Vec::new()));
    let drive = PikPakDrive::with_sleeper(fake, Clock(delays.clone()));
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        drive.list_directory(&"acct".into(), &Default::default()),
    )
    .await
    .unwrap();
    assert!(result.is_ok());
    assert_eq!(&*delays.lock().unwrap(), &[100]);
}

#[tokio::test]
async fn retry_policy_read_detailed() {
    // BE-R2 protocol parity (documented exception: Retry-After from the body,
    // ReadDiag timing and the jitter sequence have no run_retry attempt hook).
    // Pins the 3-attempt budget, retryable-only predicate and delays:
    // exponential 100/200 ms for retryable statuses, Retry-After as a floor,
    // and jittered 80/184 ms for transport errors.
    let fake = Fake::make(vec![
        ApiResponse {
            status: 503,
            body: json!({"error": "temporary"}),
        },
        ApiResponse {
            status: 503,
            body: json!({"error": "temporary"}),
        },
        page(vec![], None),
    ]);
    let delays = Arc::new(Mutex::new(Vec::new()));
    let drive = PikPakDrive::with_sleeper(fake.clone(), Clock(delays.clone()));
    drive
        .list_directory(&"acct".into(), &Default::default())
        .await
        .unwrap();
    assert_eq!(fake.0.requests.lock().unwrap().len(), 3);
    assert_eq!(&*delays.lock().unwrap(), &[100, 200]);

    let fake = Fake::make(vec![
        ApiResponse {
            status: 429,
            body: json!({"_mypikpak_retry_after_ms": 750}),
        },
        page(vec![], None),
    ]);
    let delays = Arc::new(Mutex::new(Vec::new()));
    let drive = PikPakDrive::with_sleeper(fake.clone(), Clock(delays.clone()));
    drive
        .list_directory(&"acct".into(), &Default::default())
        .await
        .unwrap();
    assert_eq!(fake.0.requests.lock().unwrap().len(), 2);
    assert_eq!(&*delays.lock().unwrap(), &[750]);

    // A minute is waited for; a longer wait ends the read with the refusal.
    let limited = |wait_ms: u64| ApiResponse {
        status: 429,
        body: json!({"error": "rate_limited", "_mypikpak_retry_after_ms": wait_ms}),
    };
    let fake = Fake::make(vec![limited(60_000), limited(60_001), page(vec![], None)]);
    let delays = Arc::new(Mutex::new(Vec::new()));
    let drive = PikPakDrive::with_sleeper(fake.clone(), Clock(delays.clone()));
    let error = drive
        .list_directory(&"acct".into(), &Default::default())
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::RateLimitedFor(60_001));
    assert_eq!(fake.0.requests.lock().unwrap().len(), 2);
    assert_eq!(&*delays.lock().unwrap(), &[60_000]);

    let fake = Fake::make(vec![ApiResponse {
        status: 404,
        body: json!({"error": "file_not_found"}),
    }]);
    let delays = Arc::new(Mutex::new(Vec::new()));
    let drive = PikPakDrive::with_sleeper(fake.clone(), Clock(delays.clone()));
    let error = drive
        .list_directory(&"acct".into(), &Default::default())
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::DriveNotFound);
    assert_eq!(fake.0.requests.lock().unwrap().len(), 1);
    assert!(delays.lock().unwrap().is_empty());

    let fake = common::Fake::make(vec![
        Err(mypikpak_provider_pikpak::TransportError),
        Err(mypikpak_provider_pikpak::TransportError),
        Err(mypikpak_provider_pikpak::TransportError),
    ]);
    let delays = Arc::new(Mutex::new(Vec::new()));
    let drive = PikPakDrive::with_sleeper(fake.clone(), common::Clock(delays.clone()));
    let error = drive
        .list_directory(&"acct".into(), &Default::default())
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::NetworkFailed);
    assert_eq!(fake.count(), 3);
    assert_eq!(*delays.lock().unwrap(), vec![80, 184]);
}

#[test]
fn retry_after_accepts_delta_seconds_caps_and_ignores_http_dates() {
    use mypikpak_provider_pikpak::http_port::{RETRY_AFTER_MAX_MS, retry_after_ms};
    use std::time::UNIX_EPOCH;

    assert_eq!(retry_after_ms("3", UNIX_EPOCH), Some(3_000));
    assert_eq!(retry_after_ms(" 7 ", UNIX_EPOCH), Some(7_000));
    assert_eq!(retry_after_ms("3600", UNIX_EPOCH), Some(RETRY_AFTER_MAX_MS));
    assert_eq!(
        retry_after_ms("Thu, 01 Jan 1970 00:00:05 GMT", UNIX_EPOCH),
        None
    );
    assert_eq!(retry_after_ms("-1", UNIX_EPOCH), None);
}

#[tokio::test]
async fn rate_limited_read_honours_retry_after_as_a_minimum_delay() {
    let fake = Fake::make(vec![
        ApiResponse {
            status: 429,
            body: json!({"_mypikpak_retry_after_ms": 750}),
        },
        page(vec![], None),
    ]);
    let delays = Arc::new(Mutex::new(Vec::new()));
    let drive = PikPakDrive::with_sleeper(fake, Clock(delays.clone()));
    drive
        .list_directory(&"acct".into(), &Default::default())
        .await
        .unwrap();
    assert_eq!(&*delays.lock().unwrap(), &[750]);
}

#[test]
fn server_sent_retry_hint_never_survives_the_transport() {
    use mypikpak_provider_pikpak::http_port::{RETRY_AFTER_MS_FIELD, set_retry_hint};

    let mut body = json!({"error": "rate_limited", RETRY_AFTER_MS_FIELD: u64::MAX});
    set_retry_hint(&mut body, None);
    assert_eq!(body, json!({"error": "rate_limited"}));

    let mut body = json!({RETRY_AFTER_MS_FIELD: u64::MAX});
    set_retry_hint(&mut body, Some(3_000));
    assert_eq!(body, json!({RETRY_AFTER_MS_FIELD: 3_000}));
}

#[test]
fn maps_all_stable_error_classes_and_redacts_secrets() {
    assert_eq!(
        map_error(&WireError {
            status: 401,
            code: None,
            error_code: None,
            description: None,
            retry_after_ms: None,
        }),
        DomainError::AuthExpired
    );
    assert_eq!(
        map_error(&WireError {
            status: 403,
            code: None,
            error_code: None,
            description: None,
            retry_after_ms: None,
        }),
        DomainError::PermissionDenied
    );
    assert_eq!(
        map_error(&WireError {
            status: 404,
            code: None,
            error_code: None,
            description: None,
            retry_after_ms: None,
        }),
        DomainError::DriveNotFound
    );
    assert_eq!(
        map_error(&WireError {
            status: 509,
            code: None,
            error_code: None,
            description: None,
            retry_after_ms: None,
        }),
        DomainError::NetworkFailed
    );
    assert_eq!(
        map_error(&WireError {
            status: 400,
            code: Some("file_space_not_enough".into()),
            error_code: None,
            description: None,
            retry_after_ms: None,
        }),
        DomainError::DriveSpaceFull
    );
    let secret = format!(
        "{:?}",
        mypikpak_provider_pikpak::transport::SecretText::new("private")
    );
    assert!(!secret.contains("private"));
}

#[tokio::test]
async fn full_sync_and_incremental_use_expected_queries() {
    let fake = Fake::make(vec![page(vec![], None), page(vec![], None)]);
    let drive = PikPakDrive::new(fake.clone());
    let _ = drive.list_all(&"acct".into(), None).await.unwrap();
    let _ = drive
        .list_changes_since(&"acct".into(), "2026-12-24T09:30:00.250+08:00", None)
        .await
        .unwrap();
    let requests = fake.0.requests.lock().unwrap();
    let all = requests[0]
        .query
        .iter()
        .find(|(k, _)| k == "limit")
        .unwrap();
    assert_eq!(all.1, "500");
    assert!(
        requests[1]
            .query
            .iter()
            .any(|(k, v)| k == "filters" && v.contains("modified_time"))
    );
}

#[tokio::test]
async fn cap_returns_server_order_and_next_token_and_cursor_reads_one_page() {
    let first_files = (0..10_001)
        .map(|index| file(&index.to_string(), &format!("{index:05}"), json!(index)))
        .collect();
    let first_fake = Fake::make(vec![page(first_files, Some("cap-token"))]);
    let first_drive =
        PikPakDrive::with_sleeper(first_fake, Clock(Arc::new(Mutex::new(Vec::new()))));
    let result = tokio::time::timeout(
        Duration::from_secs(2),
        first_drive.list_directory(&"acct".into(), &Default::default()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(result.items.len(), 10_001);
    assert_eq!(result.items[0].id.0, "0");
    assert_eq!(result.next_cursor.as_deref(), Some("cap-token"));

    let cursor_fake = Fake::make(vec![page(
        vec![file("z", "z", json!(1)), file("a", "a", json!(2))],
        Some("next"),
    )]);
    let cursor_drive =
        PikPakDrive::with_sleeper(cursor_fake, Clock(Arc::new(Mutex::new(Vec::new()))));
    let query = DriveListQuery {
        cursor: Some("cap-token".into()),
        ..Default::default()
    };
    let page = cursor_drive
        .list_directory(&"acct".into(), &query)
        .await
        .unwrap();
    assert_eq!(page.items[0].id.0, "z");
    assert_eq!(page.next_cursor.as_deref(), Some("next"));
}

#[tokio::test]
async fn get_entry_walks_parent_chain_root_first_and_stops_on_missing_ancestor() {
    let fake = Fake::make(vec![
        ApiResponse {
            status: 200,
            body: json!({"id":"child","name":"child","kind":"drive#file","parent_id":"parent"}),
        },
        ApiResponse {
            status: 200,
            body: json!({"id":"parent","name":"Parent","kind":"drive#folder","parent_id":"root"}),
        },
        ApiResponse {
            status: 404,
            body: json!({"error":"file_not_found"}),
        },
    ]);
    let drive = PikPakDrive::with_sleeper(fake, Clock(Arc::new(Mutex::new(Vec::new()))));
    let detail = drive
        .get_entry(
            &"acct".into(),
            &mypikpak_domain::drive::EntryId("child".into()),
        )
        .await
        .unwrap();
    assert_eq!(detail.location_path.len(), 2);
    assert_eq!(detail.location_path[0].id, None);
    assert_eq!(detail.location_path[0].name, "全部文件");
    assert_eq!(detail.location_path[1].name, "Parent");
}

#[tokio::test]
async fn repeated_server_token_is_returned_for_core_chain_guard() {
    let fake = Fake::make(vec![page(vec![], Some("same")), page(vec![], Some("same"))]);
    let drive = PikPakDrive::with_sleeper(fake, Clock(Arc::new(Mutex::new(Vec::new()))));
    let first = drive
        .list_directory(&"acct".into(), &Default::default())
        .await
        .unwrap();
    let query = DriveListQuery {
        cursor: first.next_cursor,
        ..Default::default()
    };
    let second = drive.list_directory(&"acct".into(), &query).await.unwrap();
    assert_eq!(second.next_cursor.as_deref(), Some("same"));
}

#[tokio::test]
async fn token_scope_mismatch_is_rejected_without_reusing_token() {
    let fake = Fake::make(vec![page(vec![], Some("same")), page(vec![], None)]);
    let drive = PikPakDrive::with_sleeper(fake.clone(), Clock(Arc::new(Mutex::new(Vec::new()))));
    drive
        .list_directory(&"acct".into(), &Default::default())
        .await
        .unwrap();
    let query = DriveListQuery {
        parent_id: Some(mypikpak_domain::drive::EntryId("other".into())),
        cursor: Some("same".into()),
        ..Default::default()
    };
    assert_eq!(
        drive.list_directory(&"acct".into(), &query).await,
        Err(DomainError::DriveInvalidResponse)
    );
    assert_eq!(fake.0.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn every_retryable_status_retries_once_and_writes_do_not_retry() {
    for status in [429, 500, 502, 503, 504, 509] {
        let fake = Fake::make(vec![
            ApiResponse {
                status,
                body: json!({"error":"temporary"}),
            },
            page(vec![], None),
        ]);
        let delays = Arc::new(Mutex::new(Vec::new()));
        let drive = PikPakDrive::with_sleeper(fake, Clock(delays.clone()));
        drive
            .list_directory(&"acct".into(), &Default::default())
            .await
            .unwrap();
        assert_eq!(&*delays.lock().unwrap(), &[100], "status {status}");
    }
    // P-2: a write is sent exactly once; the ambiguous outcome is not retried.
    let fake = Fake::make(vec![ApiResponse {
        status: 500,
        body: json!({"error":"internal"}),
    }]);
    let drive = PikPakDrive::with_sleeper(fake.clone(), Clock(Arc::new(Mutex::new(Vec::new()))));
    assert_eq!(
        drive.create_folder(&"acct".into(), None, "new").await,
        Err(DomainError::MutationUnknown)
    );
    assert_eq!(fake.0.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn token_scope_cache_drops_oldest_after_named_cap() {
    let mut responses = Vec::new();
    for index in 0..4_097 {
        let token = format!("token-{index}");
        responses.push(page(vec![], Some(&token)));
    }
    responses.push(page(vec![], None));
    responses.push(page(vec![], None));
    let fake = Fake::make(responses);
    let drive = PikPakDrive::with_sleeper(fake.clone(), Clock(Arc::new(Mutex::new(Vec::new()))));
    for _ in 0..4_097 {
        drive
            .list_directory(&"acct".into(), &Default::default())
            .await
            .unwrap();
    }
    let query = DriveListQuery {
        parent_id: Some(mypikpak_domain::drive::EntryId("new-parent".into())),
        cursor: Some("token-0".into()),
        ..Default::default()
    };
    tokio::time::timeout(
        Duration::from_secs(1),
        drive.list_directory(&"acct".into(), &query),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(fake.0.requests.lock().unwrap().len(), 4_098);
}

#[tokio::test]
async fn uncovered_directory_uses_100_then_500_and_harvests_thumbnail_links() {
    let mut f1 = file("f1", "a.jpg", json!("10"));
    f1["thumbnail_link"] = json!("https://cdn.example.com/thumb/f1?expire=1700000100&sig=secret");
    let mut f2 = file("f2", "b.jpg", json!("20"));
    f2["thumbnail_link"] = json!("https://cdn.example.com/thumb/f2?expire=1700000200&sig=secret");
    let fake = Fake::make(vec![page(vec![f1], Some("p2")), page(vec![f2], None)]);
    let drive = PikPakDrive::with_sleeper(fake.clone(), Clock(Arc::new(Mutex::new(Vec::new()))));

    let first = drive
        .list_directory(&"acct".into(), &DriveListQuery::default())
        .await
        .unwrap();
    assert_eq!(first.items.len(), 1);
    assert_eq!(fake.0.requests.lock().unwrap().len(), 1);

    let second = drive
        .list_directory(
            &"acct".into(),
            &DriveListQuery {
                cursor: first.next_cursor,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(second.items.len(), 1);
    let requests = fake.0.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[0]
            .query
            .iter()
            .find(|(k, _)| k == "limit")
            .unwrap()
            .1,
        "100"
    );
    assert_eq!(
        requests[1]
            .query
            .iter()
            .find(|(k, _)| k == "limit")
            .unwrap()
            .1,
        "500"
    );
    assert_eq!(
        requests[0]
            .query
            .iter()
            .find(|(k, _)| k == "thumbnail_size")
            .unwrap()
            .1,
        "SIZE_MEDIUM"
    );
    assert_eq!(
        drive.harvested_thumbnail_for_test("f1"),
        Some(Some("1700000100".into()))
    );
    assert_eq!(
        drive.harvested_thumbnail_for_test("f2"),
        Some(Some("1700000200".into()))
    );
}

#[test]
fn image_dimensions_decode_leniently() {
    use mypikpak_provider_pikpak::wire::{decode_entry, decode_file};
    for (params, expected) in [
        (
            json!({"width": 1920, "height": 1080}),
            (Some(1920), Some(1080)),
        ),
        (
            json!({"width": "640", "height": "480"}),
            (Some(640), Some(480)),
        ),
        (json!({}), (None, None)),
        (json!({"width": "garbage", "height": -1}), (None, None)),
    ] {
        let mut input = file("image", "image.jpg", json!(10));
        input["params"] = params;
        let entry = decode_entry(&decode_file(&input).unwrap()).unwrap();
        assert_eq!((entry.width, entry.height), expected);
    }
}

#[tokio::test]
async fn lib_b51_a_trashed_entry_is_missing_even_when_detail_is_readable() {
    let mut body = file("trashed", "n0101.mp4", json!(10));
    body["trashed"] = json!(true);
    let fake = Fake::make(vec![ApiResponse { status: 200, body }]);
    let drive = PikPakDrive::new(fake.clone());
    assert_eq!(
        drive
            .entry_head(
                &"acct".into(),
                &mypikpak_domain::drive::EntryId("trashed".into())
            )
            .await,
        Err(DomainError::DriveNotFound)
    );
    assert_eq!(fake.0.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn lib_b49_live_listing_cannot_certify_emptiness_after_rejecting_a_row() {
    let fake = Fake::make(vec![page(vec![file("", "staged.jpg", json!(10))], None)]);
    let drive = PikPakDrive::new(fake);
    assert_eq!(
        drive
            .list_directory_live(&"acct".into(), &Default::default())
            .await
            .unwrap_err(),
        DomainError::DriveInvalidResponse
    );
}

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod drive_read_common;

use drive_read_common::{Clock, Fake, file, page};
use mypikpak_core::drive::DriveRemote;
use mypikpak_domain::{
    drive::{DriveFacet, DriveFacetQuery, FilterCategory, SortDirection, SortField},
    error::DomainError,
    time::CalendarDate,
};
use mypikpak_provider_pikpak::{ApiRequest, LocalOffset, PikPakDrive};
use serde_json::json;
use std::sync::{Arc, Mutex};

struct FixedClockSec(u64);
impl mypikpak_provider_pikpak::auth::ClockSec for FixedClockSec {
    fn now_secs(&self) -> u64 {
        self.0
    }
}

struct TickClock(std::sync::atomic::AtomicU64);
impl mypikpak_provider_pikpak::auth::ClockSec for TickClock {
    fn now_secs(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}
impl TickClock {
    fn advance_secs(&self, delta: u64) {
        self.0
            .fetch_add(delta, std::sync::atomic::Ordering::Relaxed);
    }
}

fn query_value(request: &ApiRequest, key: &str) -> Option<String> {
    request
        .query
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, value)| value.clone())
}

fn sent_filters(request: &ApiRequest) -> serde_json::Value {
    serde_json::from_str(&query_value(request, "filters").unwrap()).unwrap()
}

fn recent_query(cursor: Option<&str>) -> DriveFacetQuery {
    DriveFacetQuery {
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::All,
        sort_field: SortField::ModifiedAt,
        sort_direction: SortDirection::Desc,
        cursor: cursor.map(str::to_owned),
    }
}

#[tokio::test]
async fn recent_facet_sends_created_time_gt_filter_while_starred_omits_it() {
    struct FixedOffset(i32);
    impl LocalOffset for FixedOffset {
        fn offset_secs(&self, _date: CalendarDate) -> i32 {
            self.0
        }
    }

    // 2026-01-31T00:00:00Z = 1_769_817_600 s; minus 30 days = 2026-01-01T00:00:00Z
    // = 2026-01-01T08:00:00.000+08:00 (fixed +08:00, independent of local_offset).
    let fake = Fake::make(vec![page(vec![], None), page(vec![], None)]);
    let drive = PikPakDrive::with_sleeper_and_clock(
        fake.clone(),
        Clock(Arc::new(Mutex::new(Vec::new()))),
        Arc::new(FixedClockSec(1_769_817_600)),
    )
    .with_local_offset(Arc::new(FixedOffset(-5 * 3_600)));
    drive
        .list_facet(&"acct".into(), &recent_query(None))
        .await
        .unwrap();

    let starred_query = DriveFacetQuery {
        facet: DriveFacet::Starred,
        ..recent_query(None)
    };
    drive
        .list_facet(&"acct".into(), &starred_query)
        .await
        .unwrap();

    let requests = fake.0.requests.lock().unwrap();
    let recent_filters = sent_filters(&requests[0]);
    assert_eq!(
        recent_filters["created_time"]["gt"],
        json!("2026-01-01T08:00:00.000+08:00")
    );
    assert!(recent_filters.get("system_tag").is_none());

    let starred_filters = sent_filters(&requests[1]);
    assert_eq!(starred_filters["system_tag"]["in"], json!("STAR"));
    assert!(starred_filters.get("created_time").is_none());
}

#[tokio::test]
async fn recent_facet_keeps_cutoff_envelope_across_100_then_500_pages() {
    let fake = Fake::make(vec![
        page(vec![file("2", "z", json!("2"))], Some("p2")),
        page(vec![file("1", "a", json!("1"))], None),
    ]);
    let drive = PikPakDrive::with_sleeper_and_clock(
        fake.clone(),
        Clock(Arc::new(Mutex::new(Vec::new()))),
        Arc::new(FixedClockSec(1_769_817_600)),
    );
    let query = DriveFacetQuery {
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        ..recent_query(None)
    };
    let first = drive.list_facet(&"acct".into(), &query).await.unwrap();
    assert_eq!(first.items[0].id.0, "2");
    let cursor = first.next_cursor.expect("enveloped cursor");
    assert!(cursor.starts_with("r1:"));
    let second = drive
        .list_facet(
            &"acct".into(),
            &DriveFacetQuery {
                cursor: Some(cursor),
                ..query
            },
        )
        .await
        .unwrap();
    assert_eq!(second.items[0].id.0, "1");
    assert_eq!(second.next_cursor, None);
    let requests = fake.0.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(query_value(&requests[0], "limit").as_deref(), Some("100"));
    assert_eq!(query_value(&requests[1], "limit").as_deref(), Some("500"));
}

#[tokio::test]
async fn recent_facet_returns_first_page_without_requesting_continuations() {
    let batch = |prefix: &str, count: usize| {
        (0..count)
            .map(|i| file(&format!("{prefix}-{i}"), "f", json!("1")))
            .collect::<Vec<_>>()
    };
    let fake = Fake::make(vec![
        page(batch("a", 5_000), Some("next-1")),
        page(batch("b", 5_000), Some("next-2")),
        page(batch("c", 10), None),
    ]);
    let drive = PikPakDrive::with_sleeper_and_clock(
        fake.clone(),
        Clock(Arc::new(Mutex::new(Vec::new()))),
        Arc::new(FixedClockSec(1_769_817_600)),
    );
    let query = DriveFacetQuery {
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        ..recent_query(None)
    };
    let result = drive.list_facet(&"acct".into(), &query).await.unwrap();
    assert_eq!(result.items.len(), 5_000);
    assert!(
        result
            .next_cursor
            .as_deref()
            .is_some_and(|cursor| cursor.starts_with("r1:"))
    );
    assert_eq!(fake.0.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn recent_facet_continuation_reuses_the_cutoff_from_its_cursor() {
    let batch = |prefix: &str| -> Vec<serde_json::Value> {
        (0..5_000)
            .map(|i| file(&format!("{prefix}-{i}"), "f", json!("1")))
            .collect()
    };
    let fake = Fake::make(vec![
        page(batch("a"), Some("next-1")),
        page(vec![file("b-0", "b", json!("1"))], Some("next-2")),
    ]);
    let clock = Arc::new(TickClock(std::sync::atomic::AtomicU64::new(1_769_817_600)));
    let drive = PikPakDrive::with_sleeper_and_clock(
        fake.clone(),
        Clock(Arc::new(Mutex::new(Vec::new()))),
        clock.clone(),
    );
    // 1_769_817_600 - 30 days = 1_767_225_600 s = 2026-01-01T08:00:00.000+08:00.
    let first = drive
        .list_facet(&"acct".into(), &recent_query(None))
        .await
        .unwrap();
    assert_eq!(
        first.next_cursor.as_deref(),
        Some("r1:1767225600000:next-1")
    );

    clock.advance_secs(600);
    let second = drive
        .list_facet(&"acct".into(), &recent_query(first.next_cursor.as_deref()))
        .await
        .unwrap();
    assert_eq!(second.items.len(), 1);
    assert_eq!(
        second.next_cursor.as_deref(),
        Some("r1:1767225600000:next-2")
    );

    let requests = fake.0.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let cutoff = json!("2026-01-01T08:00:00.000+08:00");
    assert_eq!(query_value(&requests[0], "limit").as_deref(), Some("100"));
    assert_eq!(sent_filters(&requests[0])["created_time"]["gt"], cutoff);
    // The continuation must re-send the filter the page_token was issued under,
    // even though the clock has moved on by ten minutes, and use limit=500.
    assert_eq!(query_value(&requests[1], "limit").as_deref(), Some("500"));
    assert_eq!(sent_filters(&requests[1]), sent_filters(&requests[0]));
    assert_eq!(sent_filters(&requests[1])["created_time"]["gt"], cutoff);
    assert_eq!(
        query_value(&requests[1], "page_token").as_deref(),
        Some("next-1")
    );
}

#[tokio::test]
async fn malformed_recent_cursor_is_invalid_input_without_a_request() {
    for cursor in [
        "",
        "next-2",
        "r1:1767225600000",
        "r1::next-2",
        "r1:soon:next-2",
        "r1:-1:next-2",
        "r1:1767225600000:",
        "r2:1767225600000:next-2",
    ] {
        let fake = Fake::make(vec![page(vec![], None)]);
        let drive = PikPakDrive::with_sleeper_and_clock(
            fake.clone(),
            Clock(Arc::new(Mutex::new(Vec::new()))),
            Arc::new(FixedClockSec(1_769_817_600)),
        );
        let result = drive
            .list_facet(&"acct".into(), &recent_query(Some(cursor)))
            .await;
        assert_eq!(result, Err(DomainError::InvalidInput), "cursor {cursor:?}");
        assert!(
            fake.0.requests.lock().unwrap().is_empty(),
            "cursor {cursor:?} sent a request"
        );
    }
}

#[tokio::test]
async fn starred_facet_keeps_plain_server_tokens_and_no_created_time() {
    let starred = |cursor: Option<&str>| DriveFacetQuery {
        facet: DriveFacet::Starred,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor: cursor.map(str::to_owned),
    };
    let fake = Fake::make(vec![
        page(vec![file("1", "a", json!("1"))], Some("star:1")),
        page(vec![file("2", "b", json!("2"))], None),
    ]);
    let clock = Arc::new(TickClock(std::sync::atomic::AtomicU64::new(1_769_817_600)));
    let drive = PikPakDrive::with_sleeper_and_clock(
        fake.clone(),
        Clock(Arc::new(Mutex::new(Vec::new()))),
        clock.clone(),
    );
    let first = drive
        .list_facet(&"acct".into(), &starred(None))
        .await
        .unwrap();
    assert_eq!(first.next_cursor.as_deref(), Some("star:1"));
    clock.advance_secs(600);
    let second = drive
        .list_facet(&"acct".into(), &starred(first.next_cursor.as_deref()))
        .await
        .unwrap();
    assert_eq!(second.next_cursor, None);

    let requests = fake.0.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        query_value(&requests[1], "page_token").as_deref(),
        Some("star:1")
    );
    for request in requests.iter() {
        let filters = sent_filters(request);
        assert!(filters.get("created_time").is_none());
        assert_eq!(filters["system_tag"]["in"], json!("STAR"));
    }
}

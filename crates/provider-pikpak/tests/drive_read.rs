use mypikpak_core::{drive::DriveRemote, search::SearchIndexSource};
use mypikpak_domain::{
    drive::{DriveListQuery, SortDirection, SortField},
    error::DomainError,
};
use mypikpak_provider_pikpak::wire::{WireError, map_error};
use mypikpak_provider_pikpak::{
    ApiRequest, ApiResponse, ApiTransport, PikPakDrive, Sleeper, TransportError,
};
use serde_json::json;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

struct Fake {
    responses: Mutex<VecDeque<Result<ApiResponse, TransportError>>>,
    requests: Mutex<Vec<ApiRequest>>,
}
#[derive(Clone)]
struct SharedFake(Arc<Fake>);
impl Fake {
    fn make(responses: Vec<ApiResponse>) -> SharedFake {
        SharedFake(Arc::new(Self {
            responses: Mutex::new(responses.into_iter().map(Ok).collect()),
            requests: Mutex::new(Vec::new()),
        }))
    }
}
impl ApiTransport for SharedFake {
    fn send<'a>(
        &'a self,
        request: ApiRequest,
    ) -> mypikpak_provider_pikpak::transport::TransportFuture<'a> {
        self.0.requests.lock().unwrap().push(request);
        let response = self.0.responses.lock().unwrap().pop_front().unwrap();
        Box::pin(async move { response })
    }
}
struct Clock(Arc<Mutex<Vec<u64>>>);
impl Sleeper for Clock {
    fn sleep<'a>(
        &'a self,
        millis: u64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        self.0.lock().unwrap().push(millis);
        Box::pin(async {})
    }
}
fn file(id: &str, name: &str, size: serde_json::Value) -> serde_json::Value {
    json!({"id":id,"name":name,"kind":"drive#file","mime_type":"text/plain","size":size,"modified_time":"2026-01-01T00:00:00Z","tags":[{"type":"STAR"}]})
}
fn page(files: Vec<serde_json::Value>, next: Option<&str>) -> ApiResponse {
    ApiResponse {
        status: 200,
        body: json!({"files":files,"next_page_token":next,"sync_time":"watermark"}),
    }
}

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

#[test]
fn maps_all_stable_error_classes_and_redacts_secrets() {
    assert_eq!(
        map_error(&WireError {
            status: 401,
            code: None,
            description: None
        }),
        DomainError::AuthExpired
    );
    assert_eq!(
        map_error(&WireError {
            status: 403,
            code: None,
            description: None
        }),
        DomainError::PermissionDenied
    );
    assert_eq!(
        map_error(&WireError {
            status: 404,
            code: None,
            description: None
        }),
        DomainError::DriveNotFound
    );
    assert_eq!(
        map_error(&WireError {
            status: 509,
            code: None,
            description: None
        }),
        DomainError::NetworkFailed
    );
    assert_eq!(
        map_error(&WireError {
            status: 400,
            code: Some("file_space_not_enough".into()),
            description: None
        }),
        DomainError::UploadLimitExceeded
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
        .list_changes_since(&"acct".into(), "watermark", None)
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

struct FixedClockSec(u64);
impl mypikpak_provider_pikpak::auth::ClockSec for FixedClockSec {
    fn now_secs(&self) -> u64 {
        self.0
    }
}

#[tokio::test]
async fn recent_facet_sends_created_time_gt_filter_while_starred_omits_it() {
    use mypikpak_domain::{
        drive::{DriveFacet, DriveFacetQuery, FilterCategory},
        time::CalendarDate,
    };
    use mypikpak_provider_pikpak::LocalOffset;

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
    let recent_query = DriveFacetQuery {
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::All,
        sort_field: SortField::ModifiedAt,
        sort_direction: SortDirection::Desc,
        cursor: None,
    };
    drive
        .list_facet(&"acct".into(), &recent_query)
        .await
        .unwrap();

    let starred_query = DriveFacetQuery {
        facet: DriveFacet::Starred,
        ..recent_query
    };
    drive
        .list_facet(&"acct".into(), &starred_query)
        .await
        .unwrap();

    let requests = fake.0.requests.lock().unwrap();
    let recent_filters: serde_json::Value = serde_json::from_str(
        &requests[0]
            .query
            .iter()
            .find(|(k, _)| k == "filters")
            .unwrap()
            .1,
    )
    .unwrap();
    assert_eq!(
        recent_filters["created_time"]["gt"],
        json!("2026-01-01T08:00:00.000+08:00")
    );
    assert!(recent_filters.get("system_tag").is_none());

    let starred_filters: serde_json::Value = serde_json::from_str(
        &requests[1]
            .query
            .iter()
            .find(|(k, _)| k == "filters")
            .unwrap()
            .1,
    )
    .unwrap();
    assert_eq!(starred_filters["system_tag"]["in"], json!("STAR"));
    assert!(starred_filters.get("created_time").is_none());
}

#[tokio::test]
async fn recent_facet_keeps_cutoff_envelope_across_100_then_500_pages() {
    use mypikpak_domain::drive::{DriveFacet, DriveFacetQuery, FilterCategory};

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
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor: None,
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
    assert_eq!(fake.0.requests.lock().unwrap().len(), 2);
    let requests = fake.0.requests.lock().unwrap();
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
async fn recent_facet_returns_first_page_without_requesting_continuations() {
    use mypikpak_domain::drive::{DriveFacet, DriveFacetQuery, FilterCategory};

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
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor: None,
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

struct TickClock(std::sync::atomic::AtomicU64);
impl TickClock {
    fn advance_secs(&self, secs: u64) {
        self.0.fetch_add(secs, std::sync::atomic::Ordering::SeqCst);
    }
}
impl mypikpak_provider_pikpak::auth::ClockSec for TickClock {
    fn now_secs(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

fn query_value(request: &ApiRequest, key: &str) -> Option<String> {
    request
        .query
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
}

fn sent_filters(request: &ApiRequest) -> serde_json::Value {
    serde_json::from_str(&query_value(request, "filters").unwrap()).unwrap()
}

fn recent_query(cursor: Option<&str>) -> mypikpak_domain::drive::DriveFacetQuery {
    use mypikpak_domain::drive::{DriveFacet, DriveFacetQuery, FilterCategory};
    DriveFacetQuery {
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor: cursor.map(str::to_owned),
    }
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
        page(batch("b"), Some("next-2")),
        page(vec![file("c-0", "c", json!("1"))], Some("next-3")),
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
        Some("r1:1767225600000:next-2")
    );

    clock.advance_secs(600);
    let second = drive
        .list_facet(&"acct".into(), &recent_query(first.next_cursor.as_deref()))
        .await
        .unwrap();
    assert_eq!(second.items.len(), 1);
    assert_eq!(
        second.next_cursor.as_deref(),
        Some("r1:1767225600000:next-3")
    );

    let requests = fake.0.requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    let cutoff = json!("2026-01-01T08:00:00.000+08:00");
    assert_eq!(sent_filters(&requests[0])["created_time"]["gt"], cutoff);
    // The continuation must re-send the filter the page_token was issued under,
    // even though the clock has moved on by ten minutes.
    assert_eq!(sent_filters(&requests[2]), sent_filters(&requests[0]));
    assert_eq!(sent_filters(&requests[2])["created_time"]["gt"], cutoff);
    assert_eq!(
        query_value(&requests[2], "page_token").as_deref(),
        Some("next-2")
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
    use mypikpak_domain::drive::{DriveFacet, DriveFacetQuery, FilterCategory};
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

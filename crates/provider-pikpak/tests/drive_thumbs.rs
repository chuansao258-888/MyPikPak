#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use bytes::Bytes;
use mypikpak_core::drive::{DriveRemote, ThumbnailContentRemote};
use mypikpak_core::thumbnails::{StoredThumbnailLink, ThumbnailLinkStore};
use mypikpak_domain::{
    drive::{DriveListQuery, EntryId},
    error::DomainError,
    session::AccountScope,
};
use mypikpak_provider_pikpak::{
    ApiRequest, ApiResponse, ApiTransport, ContentBody, ContentBodyFuture, ContentFuture,
    ContentResponse, ContentTransport, PikPakDrive, SecretText, TokioSleeper, TransportError,
    auth::ClockSec, transport::Sleeper,
};
use serde_json::json;

struct FixedClock(u64);
impl ClockSec for FixedClock {
    fn now_secs(&self) -> u64 {
        self.0
    }
}

#[derive(Default)]
struct RecordingApi {
    responses: Mutex<VecDeque<ApiResponse>>,
    requests: Mutex<Vec<ApiRequest>>,
}

impl RecordingApi {
    fn push(&self, body: serde_json::Value) {
        self.responses
            .lock()
            .unwrap()
            .push_back(ApiResponse { status: 200, body });
    }
    fn requests(&self) -> Vec<ApiRequest> {
        self.requests.lock().unwrap().clone()
    }
}

#[derive(Clone)]
struct ApiHandle(Arc<RecordingApi>);

impl ApiTransport for ApiHandle {
    fn send(
        &self,
        request: ApiRequest,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<ApiResponse, TransportError>> + Send + '_>,
    > {
        Box::pin(async move {
            self.0.requests.lock().unwrap().push(request);
            Ok(self
                .0
                .responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(ApiResponse {
                    status: 200,
                    body: json!({ "files": [] }),
                }))
        })
    }
}

struct VecBody(Option<Bytes>);
impl ContentBody for VecBody {
    fn next(&mut self, _max_bytes: usize) -> ContentBodyFuture<'_> {
        let chunk = self.0.take();
        Box::pin(async move { Ok(chunk) })
    }
}

struct RecordingContent {
    calls: AtomicUsize,
}

impl ContentTransport for RecordingContent {
    fn get_range<'a>(
        &'a self,
        _url: &'a SecretText,
        _start: u64,
        _end_inclusive: u64,
    ) -> ContentFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(ContentResponse {
                status: 200,
                content_length: Some(4),
                content_range: None,
                body: Box::new(VecBody(Some(Bytes::from_static(b"PNG!")))),
            })
        })
    }
}

#[tokio::test]
async fn batch_get_refreshes_missing_and_expired_links_with_zero_drv04_calls() {
    let api = Arc::new(RecordingApi::default());
    let content = Arc::new(RecordingContent {
        calls: AtomicUsize::new(0),
    });
    // First DRV-01 list returns f1 with valid link and f2 with expired link.
    api.push(json!({
        "files": [
            {
                "id": "f1",
                "name": "a.jpg",
                "kind": "drive#file",
                "mime_type": "image/jpeg",
                "size": "10",
                "thumbnail_link": "https://cdn.invalid/f1?expire=2000"
            },
            {
                "id": "f2",
                "name": "b.jpg",
                "kind": "drive#file",
                "mime_type": "image/jpeg",
                "size": "10",
                "thumbnail_link": "https://cdn.invalid/f2?expire=900"
            }
        ],
        "next_page_token": ""
    }));
    // Next DRV-05 files:batchGet returns fresh links for f2 (expired) and f3 (missing).
    api.push(json!({
        "files": [
            {
                "id": "f2",
                "name": "b.jpg",
                "kind": "drive#file",
                "mime_type": "image/jpeg",
                "thumbnail_link": "https://cdn.invalid/f2-fresh?expire=2000"
            },
            {
                "id": "f3",
                "name": "c.jpg",
                "kind": "drive#file",
                "mime_type": "image/jpeg",
                "thumbnail_link": "https://cdn.invalid/f3-fresh?expire=2000"
            }
        ]
    }));

    let drive = PikPakDrive::with_sleeper_and_clock(
        ApiHandle(api.clone()),
        TokioSleeper,
        Arc::new(FixedClock(1_000)),
    )
    .with_content(content.clone());
    let acct = AccountScope::from("acct-1");

    drive
        .list_directory(&acct, &DriveListQuery::default())
        .await
        .unwrap();

    drive
        .refresh_thumbnail_links(
            &acct,
            &[
                EntryId("f1".into()),
                EntryId("f2".into()),
                EntryId("f3".into()),
            ],
        )
        .await
        .unwrap();

    let reqs = api.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[1].path, "/drive/v1/files:batchGet");
    assert!(
        reqs[1].segments.is_empty(),
        "must never call per-file DRV-04"
    );
    let ids: Vec<&str> = reqs[1]
        .query
        .iter()
        .filter(|(k, _)| k == "ids")
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["f2", "f3"],
        "valid harvested f1 must not be re-queried"
    );

    let bytes = drive
        .thumbnail_bytes(&acct, &EntryId("f3".into()))
        .await
        .unwrap();
    assert_eq!(bytes, b"PNG!");
    assert_eq!(content.calls.load(Ordering::SeqCst), 1);
}

/// Content transport that always answers with a fixed status.
struct FixedStatusContent {
    status: u16,
    calls: AtomicUsize,
}

impl ContentTransport for FixedStatusContent {
    fn get_range<'a>(
        &'a self,
        _url: &'a SecretText,
        _start: u64,
        _end_inclusive: u64,
    ) -> ContentFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(ContentResponse {
                status: self.status,
                content_length: Some(4),
                content_range: None,
                body: Box::new(VecBody(Some(Bytes::from_static(b"PNG!")))),
            })
        })
    }
}

#[tokio::test]
async fn a_fresh_link_that_still_reports_expiry_is_unreadable_not_retryable() {
    let api = Arc::new(RecordingApi::default());
    // The CDN never serves this entry: the harvest-time link and the
    // re-resolved link both answer 404 (PV-20 counts it as expiry).
    let content = Arc::new(FixedStatusContent {
        status: 404,
        calls: AtomicUsize::new(0),
    });
    api.push(json!({
        "files": [
            {
                "id": "f1",
                "name": "a.jpg",
                "kind": "drive#file",
                "mime_type": "image/jpeg",
                "size": "10",
                "thumbnail_link": "https://cdn.invalid/f1?expire=2000"
            }
        ],
        "next_page_token": ""
    }));
    api.push(json!({
        "files": [
            {
                "id": "f1",
                "name": "a.jpg",
                "kind": "drive#file",
                "mime_type": "image/jpeg",
                "thumbnail_link": "https://cdn.invalid/f1-fresh?expire=2000"
            }
        ]
    }));

    let drive = PikPakDrive::with_sleeper_and_clock(
        ApiHandle(api.clone()),
        TokioSleeper,
        Arc::new(FixedClock(1_000)),
    )
    .with_content(content.clone());
    let acct = AccountScope::from("acct-1");

    drive
        .list_directory(&acct, &DriveListQuery::default())
        .await
        .unwrap();

    // A second expiry on the freshly re-resolved link is the source itself,
    // not a stale grant: it must not stay classified as retryable expiry.
    let error = drive
        .thumbnail_bytes(&acct, &EntryId("f1".into()))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::SourceUnreadable);
    assert_eq!(content.calls.load(Ordering::SeqCst), 2);
    assert_eq!(api.requests().len(), 2);
}

// --- transient NetworkFailed retry (diag/thumb-fetch) ---------------------

/// Sleeper that returns immediately so the retry backoff does not slow tests.
struct NoWait;
impl Sleeper for NoWait {
    fn sleep<'a>(
        &'a self,
        _millis: u64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        Box::pin(async {})
    }
}

#[derive(Clone)]
struct RecordingWait(Arc<Mutex<Vec<u64>>>);

impl Sleeper for RecordingWait {
    fn sleep<'a>(
        &'a self,
        millis: u64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        self.0.lock().unwrap().push(millis);
        Box::pin(async {})
    }
}

/// Content transport that fails the first `fail_first` `get_range` calls with
/// a transport error (`NetworkFailed`), then serves a 200 body.
struct FlakyContent {
    calls: AtomicUsize,
    fail_first: usize,
}

impl ContentTransport for FlakyContent {
    fn get_range<'a>(
        &'a self,
        _url: &'a SecretText,
        _start: u64,
        _end_inclusive: u64,
    ) -> ContentFuture<'a> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let fail = n < self.fail_first;
        Box::pin(async move {
            if fail {
                Err(TransportError)
            } else {
                Ok(ContentResponse {
                    status: 200,
                    content_length: Some(4),
                    content_range: None,
                    body: Box::new(VecBody(Some(Bytes::from_static(b"PNG!")))),
                })
            }
        })
    }
}

/// Seeds one drive entry with a valid (unexpired) thumbnail link so a fetch
/// uses the cached link and only the content transport is under test.
async fn list_with_valid_link<S: Sleeper>(
    api: &Arc<RecordingApi>,
    drive: &PikPakDrive<ApiHandle, S>,
) {
    api.push(json!({
        "files": [
            {
                "id": "f1",
                "name": "a.jpg",
                "kind": "drive#file",
                "mime_type": "image/jpeg",
                "size": "10",
                "thumbnail_link": "https://cdn.invalid/f1?expire=2000"
            }
        ],
        "next_page_token": ""
    }));
    drive
        .list_directory(&AccountScope::from("acct-1"), &DriveListQuery::default())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_transient_network_failure_is_retried_and_recovers() {
    let api = Arc::new(RecordingApi::default());
    // First fetch hits a load-burst reset, the retry succeeds on the same link.
    let content = Arc::new(FlakyContent {
        calls: AtomicUsize::new(0),
        fail_first: 1,
    });
    let drive = PikPakDrive::with_sleeper_and_clock(
        ApiHandle(api.clone()),
        NoWait,
        Arc::new(FixedClock(1_000)),
    )
    .with_content(content.clone());
    list_with_valid_link(&api, &drive).await;
    let api_before = api.requests().len();

    let bytes = drive
        .thumbnail_bytes(&AccountScope::from("acct-1"), &EntryId("f1".into()))
        .await
        .unwrap();
    assert_eq!(bytes, b"PNG!");
    assert_eq!(content.calls.load(Ordering::SeqCst), 2, "one retry");
    // A transient failure must not trigger an extra batchGet: the signed link
    // survives and is simply re-requested after a short delay.
    assert_eq!(api.requests().len(), api_before, "retry costs no API call");
}

#[tokio::test]
async fn a_persistent_network_failure_retries_a_bounded_number_of_times() {
    let api = Arc::new(RecordingApi::default());
    let content = Arc::new(FlakyContent {
        calls: AtomicUsize::new(0),
        fail_first: usize::MAX,
    });
    let drive = PikPakDrive::with_sleeper_and_clock(
        ApiHandle(api.clone()),
        NoWait,
        Arc::new(FixedClock(1_000)),
    )
    .with_content(content.clone());
    list_with_valid_link(&api, &drive).await;
    let api_before = api.requests().len();

    let error = drive
        .thumbnail_bytes(&AccountScope::from("acct-1"), &EntryId("f1".into()))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::NetworkFailed);
    // initial attempt + THUMB_TRANSIENT_RETRY_MAX (2) retries.
    assert_eq!(content.calls.load(Ordering::SeqCst), 3);
    assert_eq!(api.requests().len(), api_before, "retries cost no API call");
}

#[tokio::test]
async fn retry_policy_drive_thumbs_thumbnail_bytes_sized() {
    // BE-R2 parity: run_retry over the adopted policy makes 3 attempts
    // (initial + 2) with delays [200, 600], retrying NetworkFailed only.
    let api = Arc::new(RecordingApi::default());
    let content = Arc::new(FlakyContent {
        calls: AtomicUsize::new(0),
        fail_first: usize::MAX,
    });
    let delays = Arc::new(Mutex::new(Vec::new()));
    let drive = PikPakDrive::with_sleeper_and_clock(
        ApiHandle(api.clone()),
        RecordingWait(delays.clone()),
        Arc::new(FixedClock(1_000)),
    )
    .with_content(content.clone());
    list_with_valid_link(&api, &drive).await;
    let error = drive
        .thumbnail_bytes(&AccountScope::from("acct-1"), &EntryId("f1".into()))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::NetworkFailed);
    assert_eq!(content.calls.load(Ordering::SeqCst), 3);
    assert_eq!(*delays.lock().unwrap(), vec![200, 600]);

    // A non-NetworkFailed content answer is not retried by the predicate.
    let api = Arc::new(RecordingApi::default());
    let unreadable = Arc::new(FixedStatusContent {
        status: 500,
        calls: AtomicUsize::new(0),
    });
    let delays = Arc::new(Mutex::new(Vec::new()));
    let drive = PikPakDrive::with_sleeper_and_clock(
        ApiHandle(api.clone()),
        RecordingWait(delays.clone()),
        Arc::new(FixedClock(1_000)),
    )
    .with_content(unreadable.clone());
    list_with_valid_link(&api, &drive).await;
    let error = drive
        .thumbnail_bytes(&AccountScope::from("acct-1"), &EntryId("f1".into()))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::SourceUnreadable);
    assert_eq!(unreadable.calls.load(Ordering::SeqCst), 1);
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_empty_thumbnail_link_is_unreadable_not_retried() {
    let api = Arc::new(RecordingApi::default());
    let content = Arc::new(RecordingContent {
        calls: AtomicUsize::new(0),
    });
    // The API returns an empty thumbnail_link for a file with no generated
    // thumbnail; it must not be fetched or retried as a transient failure.
    api.push(json!({
        "files": [
            {
                "id": "f1",
                "name": "a.jpg",
                "kind": "drive#file",
                "mime_type": "image/jpeg",
                "size": "10",
                "thumbnail_link": ""
            }
        ],
        "next_page_token": ""
    }));
    let drive = PikPakDrive::with_sleeper_and_clock(
        ApiHandle(api.clone()),
        NoWait,
        Arc::new(FixedClock(1_000)),
    )
    .with_content(content.clone());
    let acct = AccountScope::from("acct-1");
    drive
        .list_directory(&acct, &DriveListQuery::default())
        .await
        .unwrap();
    let api_before = api.requests().len();
    // THC-S10: a list's empty link is "unknown", so the tile asks DRV-05 once;
    // DRV-05's empty link is the authoritative "no thumbnail".
    api.push(json!({
        "files": [
            {
                "id": "f1",
                "name": "a.jpg",
                "kind": "drive#file",
                "mime_type": "image/jpeg",
                "size": "10",
                "thumbnail_link": ""
            }
        ],
        "next_page_token": ""
    }));

    let error = drive
        .thumbnail_bytes(&acct, &EntryId("f1".into()))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::SourceUnreadable);
    assert_eq!(
        content.calls.load(Ordering::SeqCst),
        0,
        "an unparseable link never reaches the content plane"
    );
    assert_eq!(
        api.requests().len(),
        api_before + 1,
        "one DRV-05 resolve and no retry for a thumbnail-less file"
    );
    // The DRV-05 empty link is now remembered: a second fetch costs nothing.
    let error = drive
        .thumbnail_bytes(&acct, &EntryId("f1".into()))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::SourceUnreadable);
    assert_eq!(api.requests().len(), api_before + 1);
}

/// COL-3g-4: the grid and large renditions live under separate link-cache
/// keys and are fetched with distinct DRV-05 `thumbnail_size` parameters —
/// one batchGet per size, never a per-file DRV-04.
#[derive(Default)]
struct UrlRecordingContent {
    urls: std::sync::Mutex<Vec<String>>,
}

impl ContentTransport for UrlRecordingContent {
    fn get_range<'a>(
        &'a self,
        url: &'a SecretText,
        _start: u64,
        _end_inclusive: u64,
    ) -> ContentFuture<'a> {
        let url = url.expose().to_owned();
        Box::pin(async move {
            self.urls.lock().unwrap().push(url);
            Ok(ContentResponse {
                status: 200,
                content_length: Some(4),
                content_range: None,
                body: Box::new(VecBody(Some(Bytes::from_static(b"PNG!")))),
            })
        })
    }
}

#[tokio::test]
async fn col3g_large_and_grid_sizes_use_separate_cache_keys() {
    use mypikpak_core::thumbnails::ThumbnailSize;

    let api = Arc::new(RecordingApi::default());
    let content = Arc::new(UrlRecordingContent::default());
    let drive = PikPakDrive::with_sleeper_and_clock(
        ApiHandle(api.clone()),
        TokioSleeper,
        Arc::new(FixedClock(1_000)),
    )
    .with_content(content.clone());
    let acct = AccountScope::from("acct-1");
    let entry = EntryId("f1".into());

    api.push(json!({
        "files": [{
            "id": "f1", "name": "a.jpg", "kind": "drive#file", "mime_type": "image/jpeg",
            "thumbnail_link": "https://cdn.invalid/f1-medium?expire=2000"
        }]
    }));
    drive
        .refresh_thumbnail_links_sized(
            &acct,
            std::slice::from_ref(&entry),
            ThumbnailSize::Grid,
            None,
        )
        .await
        .unwrap();

    // The large refresh must not be absorbed by the cached grid link.
    api.push(json!({
        "files": [{
            "id": "f1", "name": "a.jpg", "kind": "drive#file", "mime_type": "image/jpeg",
            "thumbnail_link": "https://cdn.invalid/f1-large?expire=2000"
        }]
    }));
    drive
        .refresh_thumbnail_links_sized(
            &acct,
            std::slice::from_ref(&entry),
            ThumbnailSize::Large,
            None,
        )
        .await
        .unwrap();

    let reqs = api.requests();
    assert_eq!(reqs.len(), 2, "one DRV-05 batchGet per size");
    for req in &reqs {
        assert_eq!(req.path, "/drive/v1/files:batchGet");
        assert!(req.segments.is_empty(), "never a per-file DRV-04");
    }
    assert!(
        reqs[0]
            .query
            .iter()
            .any(|(k, v)| k == "thumbnail_size" && v == "SIZE_MEDIUM")
    );
    assert!(
        reqs[1]
            .query
            .iter()
            .any(|(k, v)| k == "thumbnail_size" && v == "SIZE_LARGE")
    );

    drive
        .thumbnail_bytes_sized(&acct, &entry, ThumbnailSize::Grid)
        .await
        .unwrap();
    drive
        .thumbnail_bytes_sized(&acct, &entry, ThumbnailSize::Large)
        .await
        .unwrap();
    let urls = content.urls.lock().unwrap();
    assert_eq!(urls.len(), 2);
    assert!(urls[0].contains("f1-medium"), "{}", urls[0]);
    assert!(urls[1].contains("f1-large"), "{}", urls[1]);
    assert_eq!(
        api.requests().len(),
        2,
        "sized byte fetches resolve from the per-size link cache without extra batchGets"
    );
}

/// S1 diag: a link store holding pre-seeded rows; writes are no-ops so the
/// harvest write-behind never feeds back into a later load.
struct SeededLinkStore {
    rows: Vec<StoredThumbnailLink>,
}

impl ThumbnailLinkStore for SeededLinkStore {
    fn load(
        &self,
        _account: &str,
        entry_ids: &[String],
        now_secs: u64,
    ) -> Result<Vec<StoredThumbnailLink>, DomainError> {
        Ok(self
            .rows
            .iter()
            .filter(|row| {
                row.expires_at > now_secs && entry_ids.iter().any(|id| id == &row.entry_id)
            })
            .cloned()
            .collect())
    }
    fn write_epoch(&self, _account: &str) -> u64 {
        0
    }
    fn put_many(
        &self,
        _account: &str,
        _links: &[StoredThumbnailLink],
        _epoch: u64,
    ) -> Result<(), DomainError> {
        Ok(())
    }
    fn retire(
        &self,
        _account: &str,
        _entry_id: &str,
        _dead_url: &str,
        _now_secs: u64,
    ) -> Result<(), DomainError> {
        Ok(())
    }
    fn purge(&self, _account: &str, _now_secs: u64) -> Result<(), DomainError> {
        Ok(())
    }
    fn clear_account(&self, _account: &str) -> Result<(), DomainError> {
        Ok(())
    }
}

/// S1 (DRV-05 attribution): one counters-only `batchget` diag line per chunk
/// for BOTH callers — `prepare` (refresh_thumbnail_links) and `per-tile`
/// (the fetch fallback) — splitting the still-missing ids by their PRE-store
/// memory state. A memory miss the store satisfies must not be counted.
#[tokio::test]
async fn s1_batchget_diag_attributes_prepare_and_per_tile_callers() {
    use std::time::Duration;

    let api = Arc::new(RecordingApi::default());
    let content = Arc::new(RecordingContent {
        calls: AtomicUsize::new(0),
    });
    let store = Arc::new(SeededLinkStore {
        rows: vec![StoredThumbnailLink {
            entry_id: "s1-store-hit".into(),
            url: "https://cdn.invalid/s1-store-hit?expire=4600".into(),
            expires_at: 4_600,
        }],
    });
    // DRV-01 harvest seeds memory with two expired links (expire=900 < 1000).
    api.push(json!({
        "files": [
            {
                "id": "s1-expired", "name": "a.jpg", "kind": "drive#file",
                "mime_type": "image/jpeg", "size": "10",
                "thumbnail_link": "https://cdn.invalid/s1-expired?expire=900"
            },
            {
                "id": "s1-tile-expired", "name": "b.jpg", "kind": "drive#file",
                "mime_type": "image/jpeg", "size": "10",
                "thumbnail_link": "https://cdn.invalid/s1-tile-expired?expire=900"
            }
        ],
        "next_page_token": ""
    }));
    // DRV-05 answer for the prepare refresh (the two still-missing ids).
    api.push(json!({
        "files": [
            {
                "id": "s1-absent", "name": "c.jpg", "kind": "drive#file",
                "mime_type": "image/jpeg",
                "thumbnail_link": "https://cdn.invalid/s1-absent-fresh?expire=2000"
            },
            {
                "id": "s1-expired", "name": "a.jpg", "kind": "drive#file",
                "mime_type": "image/jpeg",
                "thumbnail_link": "https://cdn.invalid/s1-expired-fresh?expire=2000"
            }
        ]
    }));
    // DRV-05 answer for the per-tile fallback.
    api.push(json!({
        "files": [
            {
                "id": "s1-tile-expired", "name": "b.jpg", "kind": "drive#file",
                "mime_type": "image/jpeg",
                "thumbnail_link": "https://cdn.invalid/s1-tile-fresh?expire=2000"
            }
        ]
    }));

    let drive = PikPakDrive::with_sleeper_and_clock(
        ApiHandle(api.clone()),
        TokioSleeper,
        Arc::new(FixedClock(1_000)),
    )
    .with_content(content)
    .with_link_store(Some(store as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from("acct-1");
    drive
        .list_directory(&acct, &DriveListQuery::default())
        .await
        .unwrap();

    // prepare: s1-absent (memory absent), s1-expired (memory expired) and
    // s1-store-hit (memory absent, satisfied by the store load → not counted).
    tokio::time::timeout(
        Duration::from_secs(5),
        drive.refresh_thumbnail_links(
            &acct,
            &[
                EntryId("s1-absent".into()),
                EntryId("s1-expired".into()),
                EntryId("s1-store-hit".into()),
            ],
        ),
    )
    .await
    .unwrap()
    .unwrap();

    // per-tile: the expired in-memory link forces the single-id fallback.
    let bytes = tokio::time::timeout(
        Duration::from_secs(5),
        drive.thumbnail_bytes(&acct, &EntryId("s1-tile-expired".into())),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(bytes, b"PNG!");

    let lines: Vec<String> = mypikpak_provider_pikpak::thumb_diag::drain()
        .into_iter()
        .filter(|line| line.starts_with("batchget "))
        .collect();
    let prepare_line = "batchget caller=prepare ids=2 chunk=1/1 store_loaded=1 still_missing=2 memory_absent=1 memory_expired=1";
    let per_tile_line = "batchget caller=per-tile ids=1 chunk=1/1 store_loaded=0 still_missing=1 memory_absent=0 memory_expired=1";
    assert!(
        lines.iter().any(|line| line == prepare_line),
        "prepare diag line missing: {lines:?}"
    );
    assert!(
        lines.iter().any(|line| line == per_tile_line),
        "per-tile diag line missing: {lines:?}"
    );
    for line in &lines {
        assert!(!line.contains("cdn.invalid"), "{line}");
        assert!(!line.contains("http"), "{line}");
        assert!(!line.contains('?'), "{line}");
        assert!(!line.contains("s1-"), "{line}");
        assert!(!line.contains("acct-1"), "{line}");
    }
    let batch_gets = api
        .requests()
        .iter()
        .filter(|request| request.path == "/drive/v1/files:batchGet")
        .count();
    assert_eq!(batch_gets, 2, "one DRV-05 chunk per caller");
}

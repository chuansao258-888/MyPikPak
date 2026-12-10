use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use mypikpak_core::{
    drive::{DriveRemote, ThumbnailContentRemote},
    search::SearchIndexSource,
    thumbnails::{StoredThumbnailLink, ThumbnailCancelToken, ThumbnailLinkStore},
};
use mypikpak_domain::{
    drive::{DriveListQuery, EntryId},
    error::DomainError,
    session::AccountScope,
};
use mypikpak_provider_pikpak::{
    ApiRequest, ApiResponse, ApiTransport, ContentBody, ContentBodyFuture, ContentFuture,
    ContentResponse, ContentTransport, PikPakDrive, SecretText, TokioSleeper, TransportError,
    auth::ClockSec,
};
use serde_json::json;

const NOW: u64 = 1_000;
const ACCT: &str = "acct-1";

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
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    delay: Mutex<Option<Duration>>,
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
            let cur = self.0.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.0.max_in_flight.fetch_max(cur, Ordering::SeqCst);
            // Recorded at request entry (before the simulated delay), so a
            // count proves the server saw it, not that it completed.
            self.0.requests.lock().unwrap().push(request);
            let delay = self.0.delay.lock().unwrap().unwrap_or(Duration::ZERO);
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            self.0.in_flight.fetch_sub(1, Ordering::SeqCst);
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

#[derive(Default)]
struct InMemoryLinkStore {
    rows: Mutex<HashMap<(String, String), StoredThumbnailLink>>,
    puts: AtomicUsize,
    purges: AtomicUsize,
    clears: AtomicUsize,
}

impl InMemoryLinkStore {
    fn seed(&self, account: &str, entry_id: &str, url: &str, expires_at: u64) {
        self.rows.lock().unwrap().insert(
            (account.to_owned(), entry_id.to_owned()),
            StoredThumbnailLink {
                entry_id: entry_id.to_owned(),
                url: url.to_owned(),
                expires_at,
            },
        );
    }
    fn put_count(&self) -> usize {
        self.puts.load(Ordering::SeqCst)
    }
}

impl ThumbnailLinkStore for InMemoryLinkStore {
    fn load(
        &self,
        account: &str,
        entry_ids: &[String],
        now_secs: u64,
    ) -> Result<Vec<StoredThumbnailLink>, DomainError> {
        Ok(entry_ids
            .iter()
            .filter_map(|id| {
                self.rows
                    .lock()
                    .unwrap()
                    .get(&(account.to_owned(), id.clone()))
                    .cloned()
            })
            .filter(|row| row.expires_at > now_secs)
            .collect())
    }
    fn write_epoch(&self, _account: &str) -> u64 {
        0
    }
    fn put_many(
        &self,
        account: &str,
        links: &[StoredThumbnailLink],
        _epoch: u64,
    ) -> Result<(), DomainError> {
        let mut rows = self.rows.lock().unwrap();
        for link in links {
            rows.insert((account.to_owned(), link.entry_id.clone()), link.clone());
        }
        self.puts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn purge(&self, _account: &str, _now_secs: u64) -> Result<(), DomainError> {
        self.purges.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn clear_account(&self, account: &str) -> Result<(), DomainError> {
        self.rows
            .lock()
            .unwrap()
            .retain(|(acct, _), _| acct != account);
        self.clears.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

type Drive = PikPakDrive<ApiHandle, TokioSleeper>;

fn drive(api: &Arc<RecordingApi>) -> Drive {
    PikPakDrive::with_sleeper_and_clock(
        ApiHandle(api.clone()),
        TokioSleeper,
        Arc::new(FixedClock(NOW)),
    )
}

fn image_file(id: &str, link: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": format!("{id}.jpg"),
        "kind": "drive#file",
        "mime_type": "image/jpeg",
        "size": "10",
        "thumbnail_link": link
    })
}

async fn wait_for(what: &str, ready: impl Fn() -> bool) {
    for _ in 0..500 {
        if ready() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

/// THL-A perf: a persisted valid link is loaded instead of a DRV-05 batchGet.
#[tokio::test]
async fn thl_a_persisted_link_skips_batch_get() {
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    store.seed("acct-1", "f2", "https://cdn.invalid/f2?expire=4600", 4_600);
    // The list only carries f1; f2 has never been seen on the network.
    api.push(json!({ "files": [image_file("f1", "https://cdn.invalid/f1?expire=2000")], "next_page_token": "" }));
    let drive = drive(&api)
        .with_content(Arc::new(RecordingContent {
            calls: AtomicUsize::new(0),
        }))
        .with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);
    drive
        .list_directory(&acct, &DriveListQuery::default())
        .await
        .unwrap();
    let api_before = api.requests().len();

    drive
        .refresh_thumbnail_links(&acct, &[EntryId("f1".into()), EntryId("f2".into())])
        .await
        .unwrap();
    assert_eq!(
        api.requests().len(),
        api_before,
        "a persisted valid link must not trigger a batchGet"
    );

    let bytes = drive
        .thumbnail_bytes(&acct, &EntryId("f2".into()))
        .await
        .unwrap();
    assert_eq!(bytes, b"PNG!");
}

/// THL-A: a negative record (empty link) suppresses the batchGet and reads
/// as SourceUnreadable.
#[tokio::test]
async fn thl_a_negative_record_no_batch_get() {
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    store.seed("acct-1", "f1", "", NOW + 300);
    let drive = drive(&api)
        .with_content(Arc::new(RecordingContent {
            calls: AtomicUsize::new(0),
        }))
        .with_link_store(Some(store as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);

    drive
        .refresh_thumbnail_links(&acct, &[EntryId("f1".into())])
        .await
        .unwrap();
    assert_eq!(
        api.requests().len(),
        0,
        "the negative record answers without a batchGet"
    );
    let error = drive
        .thumbnail_bytes(&acct, &EntryId("f1".into()))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::SourceUnreadable);
}

/// THL-A: the store write is write-behind; the list call never awaits it.
#[tokio::test]
async fn thl_a_harvest_does_not_await_store() {
    let api = Arc::new(RecordingApi::default());
    let (put_started_tx, put_started_rx) = std::sync::mpsc::channel::<usize>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let store = Arc::new(BlockingPutStore {
        rows: Mutex::new(Vec::new()),
        put_started: Mutex::new(Some(put_started_tx)),
        release: Mutex::new(Some(release_rx)),
    });
    api.push(json!({ "files": [image_file("f1", "https://cdn.invalid/f1?expire=2000")], "next_page_token": "" }));
    let drive = drive(&api).with_link_store(Some(store as Arc<dyn ThumbnailLinkStore>));

    let page = tokio::time::timeout(
        Duration::from_secs(2),
        drive.list_directory(&AccountScope::from(ACCT), &DriveListQuery::default()),
    )
    .await
    .expect("list_directory must not await the blocked store write")
    .unwrap();
    assert_eq!(page.items.len(), 1);

    let rows = put_started_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the write-behind job must reach the store");
    assert_eq!(rows, 1);
    // Unblock the pending writer so the test does not leak a blocked thread.
    let _ = release_tx.send(());
}

struct BlockingPutStore {
    rows: Mutex<Vec<StoredThumbnailLink>>,
    put_started: Mutex<Option<std::sync::mpsc::Sender<usize>>>,
    release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl ThumbnailLinkStore for BlockingPutStore {
    fn load(
        &self,
        _account: &str,
        _entry_ids: &[String],
        _now_secs: u64,
    ) -> Result<Vec<StoredThumbnailLink>, DomainError> {
        Ok(self.rows.lock().unwrap().clone())
    }
    fn write_epoch(&self, _account: &str) -> u64 {
        0
    }
    fn put_many(
        &self,
        _account: &str,
        links: &[StoredThumbnailLink],
        _epoch: u64,
    ) -> Result<(), DomainError> {
        if let Some(tx) = self.put_started.lock().unwrap().as_ref() {
            let _ = tx.send(links.len());
        }
        if let Some(rx) = self.release.lock().unwrap().as_ref() {
            let _ = rx.recv();
        }
        self.rows.lock().unwrap().extend_from_slice(links);
        Ok(())
    }
    fn purge(&self, _account: &str, _now_secs: u64) -> Result<(), DomainError> {
        Ok(())
    }
    fn clear_account(&self, _account: &str) -> Result<(), DomainError> {
        Ok(())
    }
}

/// THC-B12 (amended 2026-12-10, TL-R1 deleted): every index crawl path
/// persists Image/Video links — negatives included — like the user-facing
/// list sites; non-media rows never persist.
#[tokio::test]
async fn thl_a_crawl_harvest_persists() {
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    let page = json!({
        "files": [
            image_file("img", "https://cdn.invalid/img?expire=2000"),
            json!({"id": "vid", "name": "v.mp4", "kind": "drive#file", "mime_type": "video/mp4", "thumbnail_link": "https://cdn.invalid/vid?expire=2000"}),
            image_file("neg", ""),
            json!({"id": "aud", "name": "a.mp3", "kind": "drive#file", "mime_type": "audio/mpeg", "thumbnail_link": "https://cdn.invalid/aud?expire=2000"}),
            json!({"id": "doc", "name": "a.pdf", "kind": "drive#file", "mime_type": "application/pdf", "thumbnail_link": "https://cdn.invalid/doc?expire=2000"}),
            json!({"id": "fld", "name": "photos", "kind": "drive#folder", "thumbnail_link": "https://cdn.invalid/fld?expire=2000"})
        ],
        "next_page_token": "",
        "sync_time": "1"
    });
    // list_children, list_all, list_changes_since and list_directory_reconcile
    // each consume one response.
    for _ in 0..4 {
        api.push(page.clone());
    }
    let drive = drive(&api).with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);

    drive.list_children(&acct, None, None).await.unwrap();
    drive.list_all(&acct, None).await.unwrap();
    drive.list_changes_since(&acct, "1", None).await.unwrap();
    drive
        .list_directory_reconcile(&acct, &DriveListQuery::default())
        .await
        .unwrap();

    wait_for("the four crawl write-behind batches", || {
        store.put_count() >= 4
    })
    .await;
    let keys: Vec<String> = {
        let mut keys: Vec<String> = store
            .rows
            .lock()
            .unwrap()
            .keys()
            .map(|(_, entry)| entry.clone())
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(
        keys,
        vec!["img", "neg", "vid"],
        "crawl harvests persist only Image/Video rows, negatives included"
    );
    let negative = store
        .rows
        .lock()
        .unwrap()
        .get(&("acct-1".to_owned(), "neg".to_owned()))
        .cloned()
        .unwrap();
    assert_eq!(negative.url, "");
    assert_eq!(negative.expires_at, NOW + 300, "negative TTL 5 min");
    // The first persisting harvest also schedules the interval purge.
    wait_for("the interval purge", || {
        store.purges.load(Ordering::SeqCst) >= 1
    })
    .await;
    assert!(
        drive.harvested_thumbnail_for_test("img").is_some(),
        "crawl rows still land in the memory cache"
    );
    assert_eq!(api.requests().len(), 4, "the four crawl pages still ran");
}

/// TL-PR-4: only Image/Video rows (negatives included) are persisted.
#[tokio::test]
async fn thl_a_only_media_rows_persisted() {
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    api.push(json!({
        "files": [
            image_file("img", "https://cdn.invalid/img?expire=2000"),
            json!({"id": "vid", "name": "v.mp4", "kind": "drive#file", "mime_type": "video/mp4", "thumbnail_link": "https://cdn.invalid/vid?expire=2000"}),
            json!({"id": "aud", "name": "a.mp3", "kind": "drive#file", "mime_type": "audio/mpeg", "thumbnail_link": "https://cdn.invalid/aud?expire=2000"}),
            json!({"id": "doc", "name": "a.pdf", "kind": "drive#file", "mime_type": "application/pdf", "thumbnail_link": "https://cdn.invalid/doc?expire=2000"}),
            json!({"id": "fld", "name": "photos", "kind": "drive#folder", "thumbnail_link": "https://cdn.invalid/fld?expire=2000"}),
            image_file("neg", "")
        ],
        "next_page_token": ""
    }));
    let drive = drive(&api).with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    drive
        .list_directory(&AccountScope::from(ACCT), &DriveListQuery::default())
        .await
        .unwrap();

    wait_for("the write-behind batch", || store.put_count() >= 1).await;
    let keys: Vec<String> = {
        let mut keys: Vec<String> = store
            .rows
            .lock()
            .unwrap()
            .keys()
            .map(|(_, entry)| entry.clone())
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(
        keys,
        vec!["img", "neg", "vid"],
        "only Image/Video rows are persisted, negatives included"
    );
    let negative = store
        .rows
        .lock()
        .unwrap()
        .get(&("acct-1".to_owned(), "neg".to_owned()))
        .cloned()
        .unwrap();
    assert_eq!(negative.url, "");
    assert_eq!(
        negative.expires_at,
        NOW + 300,
        "negative TTL 5 min (TL-R3 amended)"
    );
}

/// THC-B14: the ≤24-id chunks of one refresh run up to 4 at a time.
#[tokio::test]
async fn thl_c_chunks_run_concurrently() {
    let api = Arc::new(RecordingApi {
        delay: Mutex::new(Some(Duration::from_millis(80))),
        ..RecordingApi::default()
    });
    // Five empty batchGet answers; 100 ids split into chunks of 24.
    for _ in 0..5 {
        api.push(json!({ "files": [] }));
    }
    let drive = drive(&api);
    let ids: Vec<EntryId> = (0..100u32).map(|i| EntryId(format!("f-{i}"))).collect();

    tokio::time::timeout(
        Duration::from_secs(5),
        drive.refresh_thumbnail_links(&AccountScope::from(ACCT), &ids),
    )
    .await
    .unwrap()
    .unwrap();

    assert_eq!(api.requests().len(), 5, "100 ids = five batchGets of ≤24");
    assert!(
        api.max_in_flight.load(Ordering::SeqCst) >= 2,
        "chunks ran serially: max in-flight {}",
        api.max_in_flight.load(Ordering::SeqCst)
    );
}

/// THC-B14 (amended 2026-12-10): live logs reset every ≥33-id batchGet at the
/// network level; chunks stay under both the id count and the query budget.
#[tokio::test]
async fn thl_c_chunks_stay_under_id_and_query_budget() {
    let api = Arc::new(RecordingApi::default());
    for _ in 0..4 {
        api.push(json!({ "files": [] }));
    }
    let drive = drive(&api);
    let ids: Vec<EntryId> = (0..60u32).map(|i| EntryId(format!("{i:040}"))).collect();

    drive
        .refresh_thumbnail_links(&AccountScope::from(ACCT), &ids)
        .await
        .unwrap();

    let requests = api.requests();
    assert_eq!(requests.len(), 4, "60 40-char ids = 18+18+18+6");
    for request in &requests {
        let ids: Vec<&String> = request
            .query
            .iter()
            .filter(|(key, _)| key == "ids")
            .map(|(_, value)| value)
            .collect();
        assert!(ids.len() <= 24, "chunk of {} ids", ids.len());
        let bytes: usize = ids.iter().map(|value| 5 + value.len()).sum();
        assert!(bytes <= 850, "chunk query ids bytes {bytes}");
    }
}

/// DIAG-2: one harvest line per site with the media and empty-link counts, and
/// no URL, host or query in it (the TL-R4 SIZE_MEDIUM comparison).
#[tokio::test]
async fn diag2_harvest_counts_empty_media_links() {
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    api.push(json!({
        "files": [
            image_file("diag2-img", "https://cdn.invalid/diag2-img?expire=2000"),
            image_file("diag2-neg", ""),
            json!({"id": "diag2-vid", "name": "v.mp4", "kind": "drive#file", "mime_type": "video/mp4", "size": "10"}),
            json!({"id": "diag2-vid2", "name": "v2.mp4", "kind": "drive#file", "mime_type": "video/mp4", "size": "10", "thumbnail_link": ""}),
            json!({"id": "diag2-aud", "name": "a.mp3", "kind": "drive#file", "mime_type": "audio/mpeg", "size": "10", "thumbnail_link": ""}),
            json!({"id": "diag2-doc", "name": "a.pdf", "kind": "drive#file", "mime_type": "application/pdf", "size": "10", "thumbnail_link": ""}),
            json!({"id": "diag2-fld", "name": "photos", "kind": "drive#folder"}),
        ],
        "next_page_token": ""
    }));
    let drive = drive(&api)
        .with_content(Arc::new(RecordingContent {
            calls: AtomicUsize::new(0),
        }))
        .with_link_store(Some(store as Arc<dyn ThumbnailLinkStore>));

    drive
        .list_directory(&AccountScope::from(ACCT), &DriveListQuery::default())
        .await
        .unwrap();

    let lines: Vec<String> = mypikpak_provider_pikpak::thumb_diag::drain()
        .into_iter()
        .filter(|line| line.starts_with("harvest ") && line.contains("rows=7"))
        .collect();
    assert_eq!(lines.len(), 1, "one line per harvest call: {lines:?}");
    let line = &lines[0];
    assert!(line.contains("persist=true"), "{line}");
    assert!(line.contains("media=4"), "{line}");
    assert!(line.contains("empty_media=3"), "{line}");
    assert!(!line.contains("cdn.invalid"), "{line}");
    assert!(!line.contains('?'), "{line}");
}

/// THC-S7: a cancel landing after page 1 ends the warm without fetching a
/// further page (the in-flight page is abandoned by the select).
#[tokio::test]
async fn thl_warm_cancel_stops_between_pages() {
    let api = Arc::new(RecordingApi {
        delay: Mutex::new(Some(Duration::from_millis(150))),
        ..RecordingApi::default()
    });
    api.push(json!({
        "files": [image_file("p1", "https://cdn.invalid/p1?expire=2000")],
        "next_page_token": "c1"
    }));
    api.push(json!({
        "files": [image_file("p2", "https://cdn.invalid/p2?expire=2000")],
        "next_page_token": "c2"
    }));
    let drive = drive(&api);
    let acct = AccountScope::from(ACCT);
    let cancel = ThumbnailCancelToken::default();

    let warm = {
        let acct = acct.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            drive
                .warm_folder_links(&acct, &EntryId("folder-1".into()), &cancel)
                .await
        })
    };
    // Recording happens at request entry, so two recorded requests prove the
    // loop entered the (delayed) page-2 fetch; the cancel then lands while
    // page 2 is still in flight.
    wait_for("the warm loop to enter page 2", || {
        api.requests().len() >= 2
    })
    .await;
    cancel.cancel();
    let outcome = tokio::time::timeout(Duration::from_secs(5), warm)
        .await
        .expect("the warm loop ends after the cancel")
        .unwrap();
    assert!(outcome.is_ok(), "a cancel is a clean end, not an error");
    // The abandoned in-flight page leaves no later work: page 3 never runs.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        api.requests().len(),
        2,
        "cancel stops the warm between pages (no page 3)"
    );
}

/// THC-S7: a folder warm pages past page 1 and persists the deep pages'
/// links through the existing `list_children` harvest.
#[tokio::test]
async fn thl_warm_folder_persists_deep_pages() {
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    api.push(json!({
        "files": [image_file("p1", "https://cdn.invalid/p1?expire=2000")],
        "next_page_token": "c1"
    }));
    api.push(json!({
        "files": [image_file("p2", "https://cdn.invalid/p2?expire=2000")],
        "next_page_token": "c2"
    }));
    api.push(json!({
        "files": [image_file("p3", "https://cdn.invalid/p3?expire=2000")],
        "next_page_token": ""
    }));
    let drive = drive(&api).with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);

    drive
        .warm_folder_links(
            &acct,
            &EntryId("folder-1".into()),
            &ThumbnailCancelToken::default(),
        )
        .await
        .unwrap();

    let rows = || store.rows.lock().unwrap().len();
    wait_for("the deep-page write-behind batches", || rows() >= 3).await;
    let requests = api.requests();
    assert_eq!(requests.len(), 3, "one list page per loop iteration");
    let sends_token = |request: &ApiRequest, token: &str| {
        request
            .query
            .iter()
            .any(|(key, value)| key == "page_token" && value == token)
    };
    assert!(sends_token(&requests[1], "c1"), "page 2 continues c1");
    assert!(sends_token(&requests[2], "c2"), "page 3 continues c2");
    for id in ["p1", "p2", "p3"] {
        assert!(
            store
                .rows
                .lock()
                .unwrap()
                .contains_key(&(ACCT.to_owned(), id.to_owned())),
            "page link {id} persisted"
        );
    }
}

/// THC-S7: a folder with more pages than the bound stops at MAX_WARM_PAGES.
#[tokio::test]
async fn thl_warm_bound_stops() {
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    for page in 0..30 {
        api.push(json!({
            "files": [image_file(&format!("p{page}"), &format!("https://cdn.invalid/p{page}?expire=2000"))],
            "next_page_token": format!("c{page}")
        }));
    }
    let drive = drive(&api).with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);

    drive
        .warm_folder_links(
            &acct,
            &EntryId("folder-1".into()),
            &ThumbnailCancelToken::default(),
        )
        .await
        .unwrap();

    assert_eq!(api.requests().len(), 20, "bounded at MAX_WARM_PAGES = 20");
    wait_for("the last warm page to persist", || {
        store
            .rows
            .lock()
            .unwrap()
            .contains_key(&(ACCT.to_owned(), "p19".to_owned()))
    })
    .await;
}

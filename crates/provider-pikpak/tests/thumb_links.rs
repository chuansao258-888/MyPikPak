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
    drive::{DriveRemote, LinkProgress, ThumbnailContentRemote},
    search::SearchIndexSource,
    thumbnails::{StoredThumbnailLink, ThumbnailCancelToken, ThumbnailLinkStore, ThumbnailSize},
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

/// `thumb_diag` is one process-wide ring (64 lines) that every harvest writes:
/// every async test in this file holds this lock, so no test's lines can be
/// drained or evicted by another test running in parallel.
static DIAG_RING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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
    /// THC-S14: `load` call count and the ids of the most recent load.
    loads: AtomicUsize,
    last_load_ids: Mutex<Vec<String>>,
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
        self.loads.fetch_add(1, Ordering::SeqCst);
        *self.last_load_ids.lock().unwrap() = entry_ids.to_vec();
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
    fn retire(
        &self,
        account: &str,
        entry_id: &str,
        dead_url: &str,
        now_secs: u64,
    ) -> Result<(), DomainError> {
        let mut rows = self.rows.lock().unwrap();
        if let Some(row) = rows.get_mut(&(account.to_owned(), entry_id.to_owned()))
            && row.url == dead_url
        {
            row.expires_at = now_secs;
        }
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
    let _diag = DIAG_RING.lock().await;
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
    let _diag = DIAG_RING.lock().await;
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
    let _diag = DIAG_RING.lock().await;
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
    fn retire(
        &self,
        _account: &str,
        entry_id: &str,
        dead_url: &str,
        now_secs: u64,
    ) -> Result<(), DomainError> {
        for row in self.rows.lock().unwrap().iter_mut() {
            if row.entry_id == entry_id && row.url == dead_url {
                row.expires_at = now_secs;
            }
        }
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
/// list sites; non-media rows never persist. THC-S8 (D8b): the memory-cache
/// assertion is inverted — background crawls persist only.
#[tokio::test]
async fn thl_a_crawl_harvest_persists() {
    let _diag = DIAG_RING.lock().await;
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
    // THC-S8 (D8b, PR-4 amend): the three background crawl sites persist
    // only — their rows must NOT land in the memory cache.
    assert!(
        drive.harvested_thumbnail_for_test("img").is_none(),
        "background crawl harvests do not write the memory cache"
    );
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
        vec!["img", "vid"],
        "crawl harvests persist only Image/Video rows; a list's empty link is unknown, not a negative (THC-S10)"
    );
    // The first persisting harvest also schedules the interval purge.
    wait_for("the interval purge", || {
        store.purges.load(Ordering::SeqCst) >= 1
    })
    .await;
    assert_eq!(api.requests().len(), 4, "the four crawl pages still ran");
}

/// TL-PR-4: only Image/Video rows are persisted (THC-S10: list empties are not).
#[tokio::test]
async fn thl_a_only_media_rows_persisted() {
    let _diag = DIAG_RING.lock().await;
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
        vec!["img", "vid"],
        "only Image/Video rows are persisted; a list's empty link is unknown, not a negative (THC-S10)"
    );
}

/// THC-B14: the ≤24-id chunks of one refresh run up to 4 at a time.
#[tokio::test]
async fn thl_c_chunks_run_concurrently() {
    let _diag = DIAG_RING.lock().await;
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
    let _diag = DIAG_RING.lock().await;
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
    let _diag = DIAG_RING.lock().await;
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
    // THC-S8 PR-6: the memory decision is attributed on the harvest line.
    assert!(line.contains("memory=true"), "{line}");
    assert!(line.contains("media=4"), "{line}");
    assert!(line.contains("empty_media=3"), "{line}");
    assert!(!line.contains("cdn.invalid"), "{line}");
    assert!(!line.contains('?'), "{line}");
}

/// THC-S7: a cancel landing after page 1 ends the warm without fetching a
/// further page (the in-flight page is abandoned by the select).
#[tokio::test]
async fn thl_warm_cancel_stops_between_pages() {
    let _diag = DIAG_RING.lock().await;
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
    let _diag = DIAG_RING.lock().await;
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
    let _diag = DIAG_RING.lock().await;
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

// --- THC-S8: the FIFO memory cache and store-authoritative resolution ----

/// THC-S8 (PR-4): one user-facing page of 2 100 media rows fills the
/// 2 048-entry memory cache past its cap; the FIFO then keeps the newest
/// rows and drops the oldest.
async fn fill_memory_past_cap(api: &Arc<RecordingApi>, drive: &Drive, acct: &AccountScope) {
    let files: Vec<serde_json::Value> = (0..2_100)
        .map(|i| {
            image_file(
                &format!("m{i}"),
                &format!("https://cdn.invalid/m{i}?expire=2000"),
            )
        })
        .collect();
    api.push(json!({ "files": files, "next_page_token": "" }));
    drive
        .list_directory(acct, &DriveListQuery::default())
        .await
        .unwrap();
    assert!(
        drive.harvested_thumbnail_for_test("m0").is_none(),
        "the fill must push the oldest rows past the cap"
    );
    assert!(
        drive.harvested_thumbnail_for_test("m2099").is_some(),
        "the fill must keep the newest rows in memory"
    );
}

/// THC-S8 (D8b, PR-1): the background list sites (list_children / list_all /
/// list_changes_since) persist rows but never write the memory cache; the
/// open-folder reconcile still does.
#[tokio::test]
async fn thl_s8_background_harvest_skips_memory() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    // 18 rows per page — the diag-count filter that isolates this test's
    // harvest lines from other tests' lines in the shared ring.
    let mut files = vec![json!({"id": "bh-folder", "name": "photos", "kind": "drive#folder"}); 17];
    files.insert(
        0,
        image_file("bh-img", "https://cdn.invalid/bh-img?expire=2000"),
    );
    let page = json!({ "files": files, "next_page_token": "", "sync_time": "1" });
    for _ in 0..4 {
        api.push(page.clone());
    }
    let drive = drive(&api).with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);

    drive.list_children(&acct, None, None).await.unwrap();
    drive.list_all(&acct, None).await.unwrap();
    drive.list_changes_since(&acct, "1", None).await.unwrap();
    assert!(
        drive.harvested_thumbnail_for_test("bh-img").is_none(),
        "background sites leave the memory cache untouched"
    );
    wait_for("the three crawl write-behind batches", || {
        store.put_count() >= 3
    })
    .await;
    assert!(
        store
            .rows
            .lock()
            .unwrap()
            .contains_key(&(ACCT.to_owned(), "bh-img".to_owned())),
        "background sites still persist rows (THC-B12)"
    );

    // PR-1: the open folder's revalidation keeps writing memory.
    drive
        .list_directory_reconcile(&acct, &DriveListQuery::default())
        .await
        .unwrap();
    assert_eq!(
        drive.harvested_thumbnail_for_test("bh-img"),
        Some(Some("2000".to_owned())),
        "reconcile still seeds the memory cache"
    );

    // PR-6: the harvest line attributes the memory decision per site.
    let lines: Vec<String> = mypikpak_provider_pikpak::thumb_diag::drain()
        .into_iter()
        .filter(|line| line.starts_with("harvest persist=true ") && line.contains("rows=18"))
        .collect();
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains("memory=false"))
            .count(),
        3,
        "three persist-only sites: {lines:?}"
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains("memory=true"))
            .count(),
        1,
        "the reconcile site keeps writing memory: {lines:?}"
    );
}

/// THC-S8 (D8a+D8c): a prepare for 24 ids that live only in the store, with
/// memory filled past the cap, issues 0 DRV-05 calls and releases all 24
/// tiles through the THC-B17 progress signal.
#[tokio::test]
async fn thl_s8_store_hits_survive_full_memory() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    let ids: Vec<EntryId> = (0..24).map(|i| EntryId(format!("s{i}"))).collect();
    for i in 0..24 {
        store.seed(
            ACCT,
            &format!("s{i}"),
            &format!("https://cdn.invalid/s{i}?expire=4600"),
            4_600,
        );
    }
    let drive = drive(&api).with_link_store(Some(store as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);
    fill_memory_past_cap(&api, &drive, &acct).await;

    let released = Arc::new(Mutex::new(Vec::<String>::new()));
    let progress: LinkProgress = {
        let released = released.clone();
        Arc::new(move |batch: &[EntryId]| {
            released
                .lock()
                .unwrap()
                .extend(batch.iter().map(|id| id.0.clone()));
        })
    };
    tokio::time::timeout(
        Duration::from_secs(5),
        drive.refresh_thumbnail_links_sized(&acct, &ids, ThumbnailSize::Grid, Some(progress)),
    )
    .await
    .expect("prepare ends")
    .unwrap();

    let batch_gets = api
        .requests()
        .iter()
        .filter(|request| request.path == "/drive/v1/files:batchGet")
        .count();
    assert_eq!(batch_gets, 0, "store hits must never reach DRV-05");
    let mut got = released.lock().unwrap().clone();
    got.sort();
    let mut want: Vec<String> = ids.iter().map(|id| id.0.clone()).collect();
    want.sort();
    assert_eq!(
        got, want,
        "THC-B17 progress reports exactly the store-satisfied ids"
    );
}

/// THC-S8 (D8c): the per-tile path loads a tile from the store-resolved link
/// returned by the refresh, even though the cap-full memory cache never
/// held that id.
#[tokio::test]
async fn thl_s8_per_tile_uses_resolved_link() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    store.seed(
        "acct-1",
        "tile",
        "https://cdn.invalid/tile?expire=4600",
        4_600,
    );
    let content = Arc::new(RecordingContent {
        calls: AtomicUsize::new(0),
    });
    let drive = drive(&api)
        .with_content(content.clone())
        .with_link_store(Some(store as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);
    fill_memory_past_cap(&api, &drive, &acct).await;
    assert!(
        drive.harvested_thumbnail_for_test("tile").is_none(),
        "memory must not hold the tile's link before the fetch"
    );

    let bytes = tokio::time::timeout(
        Duration::from_secs(5),
        drive.thumbnail_bytes(&acct, &EntryId("tile".into())),
    )
    .await
    .expect("the tile resolves")
    .unwrap();
    assert_eq!(bytes, b"PNG!");
    assert_eq!(content.calls.load(Ordering::SeqCst), 1);
    let batch_gets = api
        .requests()
        .iter()
        .filter(|request| request.path == "/drive/v1/files:batchGet")
        .count();
    assert_eq!(
        batch_gets, 0,
        "the store row resolves the tile without a DRV-05 call"
    );
}

/// THC-S8 (PR-2): under cap churn a persisted negative record answers the
/// tile as SourceUnreadable with 0 DRV-05 calls — a negative never re-asks
/// the API.
#[tokio::test]
async fn thl_s8_negative_record_under_churn_no_batch_get() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    store.seed("acct-1", "neg", "", NOW + 300);
    let content = Arc::new(RecordingContent {
        calls: AtomicUsize::new(0),
    });
    let drive = drive(&api)
        .with_content(content.clone())
        .with_link_store(Some(store as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);
    fill_memory_past_cap(&api, &drive, &acct).await;

    // Prepare: the negative row counts as store-satisfied.
    tokio::time::timeout(
        Duration::from_secs(5),
        drive.refresh_thumbnail_links(&acct, &[EntryId("neg".into())]),
    )
    .await
    .expect("prepare ends")
    .unwrap();
    let error = tokio::time::timeout(
        Duration::from_secs(5),
        drive.thumbnail_bytes(&acct, &EntryId("neg".into())),
    )
    .await
    .expect("the tile resolves")
    .unwrap_err();
    assert_eq!(error, DomainError::SourceUnreadable);
    assert_eq!(
        content.calls.load(Ordering::SeqCst),
        0,
        "an empty link never reaches the content plane"
    );
    let batch_gets = api
        .requests()
        .iter()
        .filter(|request| request.path == "/drive/v1/files:batchGet")
        .count();
    assert_eq!(
        batch_gets, 0,
        "a negative record never re-asks DRV-05 (PR-2)"
    );
}

/// Records every written row, so the PR-3 retirement is observable even
/// after the re-resolve's write-behind re-persisted a fresh row for the id.
#[derive(Default)]
struct TracingStore {
    rows: Mutex<HashMap<String, StoredThumbnailLink>>,
    written: Mutex<Vec<StoredThumbnailLink>>,
    puts: AtomicUsize,
    retires: AtomicUsize,
}

impl ThumbnailLinkStore for TracingStore {
    fn load(
        &self,
        _account: &str,
        entry_ids: &[String],
        now_secs: u64,
    ) -> Result<Vec<StoredThumbnailLink>, DomainError> {
        Ok(entry_ids
            .iter()
            .filter_map(|id| self.rows.lock().unwrap().get(id).cloned())
            .filter(|row| row.expires_at > now_secs)
            .collect())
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
        let mut rows = self.rows.lock().unwrap();
        for link in links {
            rows.insert(link.entry_id.clone(), link.clone());
        }
        drop(rows);
        self.written.lock().unwrap().extend_from_slice(links);
        self.puts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn retire(
        &self,
        _account: &str,
        entry_id: &str,
        dead_url: &str,
        now_secs: u64,
    ) -> Result<(), DomainError> {
        let mut rows = self.rows.lock().unwrap();
        if let Some(row) = rows.get_mut(entry_id)
            && row.url == dead_url
        {
            row.expires_at = now_secs;
            self.retires.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    }
    fn purge(&self, _account: &str, _now_secs: u64) -> Result<(), DomainError> {
        Ok(())
    }
    fn clear_account(&self, _account: &str) -> Result<(), DomainError> {
        Ok(())
    }
}

/// Answers 404 (an expiry status, PV-20) on the first fetch and 200 later,
/// recording the requested URL — test-local, never logged (THC-B08).
struct ExpiredFirstContent {
    calls: AtomicUsize,
    urls: Mutex<Vec<String>>,
}

impl ContentTransport for ExpiredFirstContent {
    fn get_range<'a>(
        &'a self,
        url: &'a SecretText,
        _start: u64,
        _end_inclusive: u64,
    ) -> ContentFuture<'a> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        let url = url.expose().to_owned();
        Box::pin(async move {
            self.urls.lock().unwrap().push(url);
            Ok(ContentResponse {
                status: if call == 0 { 404 } else { 200 },
                content_length: Some(4),
                content_range: None,
                body: Box::new(VecBody(Some(Bytes::from_static(b"PNG!")))),
            })
        })
    }
}

/// THC-S8 (PR-3): a fresh store row whose URL the CDN rejects as expired is
/// never replayed — the re-resolve bypasses the store and issues DRV-05, the
/// tile loads from the fresh link, and the stale row is retired through the
/// existing write lane.
#[tokio::test]
async fn thl_s8_expired_link_not_replayed_from_store() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(TracingStore::default());
    store.rows.lock().unwrap().insert(
        "replay".to_owned(),
        StoredThumbnailLink {
            entry_id: "replay".to_owned(),
            url: "https://cdn.invalid/dead-link?expire=4600".to_owned(),
            expires_at: 4_600,
        },
    );
    // The single DRV-05 answer (the re-resolve bypasses the store).
    api.push(json!({
        "files": [image_file("replay", "https://cdn.invalid/fresh-link?expire=2000")]
    }));
    let content = Arc::new(ExpiredFirstContent {
        calls: AtomicUsize::new(0),
        urls: Mutex::new(Vec::new()),
    });
    let drive = drive(&api)
        .with_content(content.clone())
        .with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);

    let bytes = tokio::time::timeout(
        Duration::from_secs(5),
        drive.thumbnail_bytes(&acct, &EntryId("replay".into())),
    )
    .await
    .expect("the re-resolved tile loads")
    .unwrap();
    assert_eq!(bytes, b"PNG!");

    let urls = content.urls.lock().unwrap().clone();
    assert_eq!(
        urls.len(),
        2,
        "one fetch on the dead link, one on the fresh one"
    );
    assert!(
        urls[0].contains("dead-link"),
        "first fetch used the store row"
    );
    assert!(
        urls[1].contains("fresh-link"),
        "the retry re-resolves instead of reusing the dead URL"
    );
    let batch_gets = api
        .requests()
        .iter()
        .filter(|request| request.path == "/drive/v1/files:batchGet")
        .count();
    assert_eq!(
        batch_gets, 1,
        "the second attempt bypasses the store and issues DRV-05"
    );

    // PR-3 / S8b: the stale row is retired conditionally through the port
    // (`retire(account, entry_id, dead_url, now)`), and the re-resolve's own
    // harvest persists a fresh row for the id. Whichever write-behind job lands
    // last, the dead URL never survives: `retire` only matches a row still
    // holding `dead_url`, so a fresh row with a new URL is never clobbered.
    let dead_loads = || {
        store
            .load("acct-1", &["replay".to_owned()], NOW + 5)
            .unwrap()
            .into_iter()
            .any(|row| row.url.contains("dead-link"))
    };
    wait_for("the row retirement write", || !dead_loads()).await;
    // …so a later load never returns the dead row again.
    assert!(
        !dead_loads(),
        "the retired row must never load again (S8b conditional port)"
    );
    // The re-resolve's DRV-05 harvest persists a fresh row for the id, and the
    // conditional retire fires at most once (never clobbering a fresh URL).
    assert!(
        store.puts.load(Ordering::SeqCst) >= 1,
        "the fresh DRV-05 link is persisted"
    );
    assert!(
        store
            .written
            .lock()
            .unwrap()
            .iter()
            .any(|row| row.url.contains("fresh-link")),
        "the fresh DRV-05 row is written"
    );
    assert!(
        store.retires.load(Ordering::SeqCst) <= 1,
        "conditional retire runs at most once"
    );
}

/// THC-S10 (live 2026-12-10): the open folder's list page returned an empty
/// thumbnail_link for images DRV-05 had just resolved. A list's empty link is
/// "unknown": it must not overwrite the good link in memory or the store, and
/// must not create a negative record of its own.
#[tokio::test]
async fn thl_s10_list_empty_link_never_clobbers_or_negates() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    store.seed(
        "acct-1",
        "good",
        "https://cdn.invalid/good?expire=2000",
        2000,
    );
    api.push(json!({
        "files": [image_file("good", ""), image_file("fresh", "")],
        "next_page_token": ""
    }));
    let drive = drive(&api).with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);

    drive
        .list_directory_reconcile(&acct, &DriveListQuery::default())
        .await
        .unwrap();
    // Give any (wrong) write-behind job time to land before asserting.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let rows = store.rows.lock().unwrap();
    assert_eq!(
        rows.get(&(ACCT.to_owned(), "good".to_owned()))
            .map(|row| row.url.as_str()),
        Some("https://cdn.invalid/good?expire=2000"),
        "a list's empty link never overwrites a stored link"
    );
    assert!(
        !rows.contains_key(&(ACCT.to_owned(), "fresh".to_owned())),
        "a list's empty link never becomes a negative record"
    );
    drop(rows);
    assert_eq!(
        drive.harvested_thumbnail_for_test("good"),
        None,
        "a list's empty link never enters memory"
    );
}

// --- THC-S14: direct load link answers (plan thumb-scroll-latency S14) -----

/// THC-S14 (PR-1/PR-2): `known_links` answers from memory first, then ONE
/// persisted store load for the rest, and never asks the network: no batchGet,
/// no DRV-05, no CDN call.
#[tokio::test]
async fn thl_s14_known_links_memory_then_store_never_batchget() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    store.seed(ACCT, "f2", "https://cdn.invalid/f2?expire=4600", 4_600);
    // The user-facing list page puts f1 in memory (THC-S8 D8b).
    api.push(json!({ "files": [image_file("f1", "https://cdn.invalid/f1?expire=2000")], "next_page_token": "" }));
    let drive = drive(&api).with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);
    drive
        .list_directory(&acct, &DriveListQuery::default())
        .await
        .unwrap();
    let api_before = api.requests().len();

    let known = drive
        .known_links(
            &acct,
            &[
                EntryId("f1".into()),
                EntryId("f2".into()),
                EntryId("f3".into()),
            ],
            ThumbnailSize::Grid,
        )
        .await
        .unwrap();
    assert_eq!(
        api.requests().len(),
        api_before,
        "known_links answers without any API call (never DRV-05)"
    );
    let ids: Vec<String> = known.iter().map(|(id, _)| id.0.clone()).collect();
    assert_eq!(ids, vec!["f1".to_owned(), "f2".to_owned()]);
    // f1 answered from memory: the ONE store load carried only the misses.
    assert_eq!(
        store.loads.load(Ordering::SeqCst),
        1,
        "one store load per call"
    );
    assert_eq!(
        *store.last_load_ids.lock().unwrap(),
        vec!["f2".to_owned(), "f3".to_owned()],
        "memory-known ids never reach the store"
    );
    assert_eq!(known[0].1.expose(), "https://cdn.invalid/f1?expire=2000");
}

/// THC-S14 (PR-2): `known_links` skips empty (negative) links and links that
/// are not valid for at least 60 more seconds.
#[tokio::test]
async fn thl_s14_known_links_skips_empty_and_expiring() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let store = Arc::new(InMemoryLinkStore::default());
    // A negative row and a row expiring within the 60 s margin stay out.
    store.seed(ACCT, "neg", "", 4_600);
    store.seed(ACCT, "soon", "https://cdn.invalid/soon?expire=1059", 1_059);
    store.seed(ACCT, "good", "https://cdn.invalid/good?expire=1061", 1_061);
    // A memory link inside the margin (NOW=1000, margin 60 → 1059 is 59 s) is
    // skipped and — with no store row — absent from the answer.
    api.push(json!({ "files": [image_file("mem-soon", "https://cdn.invalid/mem?expire=1059")], "next_page_token": "" }));
    let drive = drive(&api).with_link_store(Some(store as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);
    drive
        .list_directory(&acct, &DriveListQuery::default())
        .await
        .unwrap();

    let known = drive
        .known_links(
            &acct,
            &[
                EntryId("neg".into()),
                EntryId("soon".into()),
                EntryId("good".into()),
                EntryId("mem-soon".into()),
            ],
            ThumbnailSize::Grid,
        )
        .await
        .unwrap();
    let ids: Vec<String> = known.iter().map(|(id, _)| id.0.clone()).collect();
    assert_eq!(
        ids,
        vec!["good".to_owned()],
        "only a link valid >= 60 s answers"
    );
}

/// THL-S14 (PR-2): at remember time a harvested URL without a parseable
/// `expire=` is stamped `now + DEFAULT_LINK_TTL_SECS`, so the memory link
/// carries a computable expiry (the old `None`-means-forever was the bug the
/// adversarial review upheld).
#[tokio::test]
async fn thl_s14_memory_link_without_expire_gets_default_ttl() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    // No parseable expire= on this signed URL (has_expire=0 live class).
    api.push(json!({ "files": [image_file("f1", "https://cdn.invalid/f1?sig=abc")], "next_page_token": "" }));
    let drive = drive(&api);
    let acct = AccountScope::from(ACCT);
    drive
        .list_directory(&acct, &DriveListQuery::default())
        .await
        .unwrap();
    assert_eq!(
        drive.harvested_thumbnail_for_test("f1"),
        Some(Some("2800".to_owned())),
        "remember stamped NOW(1000) + 1800"
    );
    let known = drive
        .known_links(&acct, &[EntryId("f1".into())], ThumbnailSize::Grid)
        .await
        .unwrap();
    assert_eq!(known.len(), 1, "a freshly stamped link is direct-eligible");
}

/// THC-S14 (PR-4, plan test `thc_s14_retry_retires_the_issued_link`):
/// `report_dead_link` invalidates the memory link and runs the S8b CONDITIONAL
/// retire — the row expires only while it still holds exactly that URL, so a
/// row re-signed in the meantime is never clobbered.
#[tokio::test]
async fn thc_s14_retry_retires_the_issued_link() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let clock = TickingClock::new(NOW);
    // THC-S18 (b): the probe decides, so this retire needs a rejecting answer.
    let content = ProbeContent::ok(403);
    let store = Arc::new(InMemoryLinkStore::default());
    store.seed(ACCT, "f2", "https://cdn.invalid/f2?expire=4600", 4_600);
    store.seed(ACCT, "f3", "https://cdn.invalid/f3?sig=v2", 4_600);
    let drive = probe_drive(&api, clock, content.clone())
        .with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);
    // Memory gets f2's link through the store load of a known_links call.
    let known = drive
        .known_links(&acct, &[EntryId("f2".into())], ThumbnailSize::Grid)
        .await
        .unwrap();
    assert_eq!(known.len(), 1);

    let dead = mypikpak_domain::settings::SecretText::new("https://cdn.invalid/f2?expire=4600");
    report_probe(&drive, &acct, &EntryId("f2".into()), &dead).await;
    assert_eq!(
        content.calls(),
        1,
        "THC-S18: the probe runs before the retire"
    );

    assert_eq!(
        drive.harvested_thumbnail_for_test("f2"),
        None,
        "the memory link is invalidated"
    );
    // The retire is a background writer job: wait for it to land.
    wait_for("the conditional retire to land", || {
        store
            .rows
            .lock()
            .unwrap()
            .get(&(ACCT.to_owned(), "f2".to_owned()))
            .is_some_and(|row| row.expires_at <= NOW)
    })
    .await;
    let known = drive
        .known_links(&acct, &[EntryId("f2".into())], ThumbnailSize::Grid)
        .await
        .unwrap();
    assert!(known.is_empty(), "the retired row is not replayed");
    // A row that no longer holds the dead URL survives untouched.
    let known = drive
        .known_links(&acct, &[EntryId("f3".into())], ThumbnailSize::Grid)
        .await
        .unwrap();
    assert_eq!(known.len(), 1, "an unrelated row is never clobbered");
    assert_eq!(
        api.requests().len(),
        0,
        "no network for report or known links"
    );
}

// --- THC-S15: dead-link status probe ---------------------------------------

/// Content transport for the S15 probe: answers a fixed status and records the
/// requested byte window.
struct ProbeContent {
    calls: AtomicUsize,
    status: Mutex<u16>,
    fail: std::sync::atomic::AtomicBool,
    last_window: Mutex<(u64, u64)>,
}

impl ProbeContent {
    fn ok(status: u16) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            status: Mutex::new(status),
            fail: std::sync::atomic::AtomicBool::new(false),
            last_window: Mutex::new((u64::MAX, u64::MAX)),
        })
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl ContentTransport for ProbeContent {
    fn get_range<'a>(
        &'a self,
        _url: &'a SecretText,
        start: u64,
        end_inclusive: u64,
    ) -> ContentFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            *self.last_window.lock().unwrap() = (start, end_inclusive);
            if self.fail.load(Ordering::SeqCst) {
                return Err(TransportError);
            }
            let status = *self.status.lock().unwrap();
            Ok(ContentResponse {
                status,
                content_length: Some(1),
                content_range: None,
                body: Box::new(VecBody(Some(Bytes::from_static(b"0")))),
            })
        })
    }
}

/// A clock the test can advance (the S15 rate window reads it).
struct TickingClock(std::sync::atomic::AtomicU64);

impl TickingClock {
    fn new(now: u64) -> Arc<Self> {
        Arc::new(Self(std::sync::atomic::AtomicU64::new(now)))
    }
    fn advance(&self, secs: u64) {
        self.0.fetch_add(secs, Ordering::SeqCst);
    }
}

impl ClockSec for TickingClock {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn probe_drive(
    api: &Arc<RecordingApi>,
    clock: Arc<TickingClock>,
    content: Arc<ProbeContent>,
) -> Drive {
    PikPakDrive::with_sleeper_and_clock(ApiHandle(api.clone()), TokioSleeper, clock)
        .with_content(content as Arc<dyn ContentTransport>)
}

/// One dead-link report, awaited through the in-flight test hook (PR-8: no
/// detached-spawn race on the global diag ring).
async fn report_probe(
    drive: &Drive,
    acct: &AccountScope,
    entry: &EntryId,
    dead: &mypikpak_domain::settings::SecretText,
) {
    drive.report_dead_link(acct, entry, dead).await.unwrap();
    wait_for("the probe to settle", || {
        !drive.has_dead_link_probe_in_flight_for_test()
    })
    .await;
}

/// THC-S15: a reported-dead direct link gets one detached `bytes=0-0` probe;
/// the diag line carries the status only — never the URL, host or entry id.
#[tokio::test]
async fn thl_s15_dead_link_probe_logs_status_only() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let clock = TickingClock::new(NOW);
    let content = ProbeContent::ok(403);
    let drive = probe_drive(&api, clock.clone(), content.clone());
    let acct = AccountScope::from(ACCT);
    let dead = mypikpak_domain::settings::SecretText::new(
        "https://sg-thumbnail-drive.mypikpak.com/f9?sig=topsecret&expire=4600",
    );
    drive
        .report_dead_link(&acct, &EntryId("f9".into()), &dead)
        .await
        .unwrap();
    wait_for("the S15 probe to settle", || {
        !drive.has_dead_link_probe_in_flight_for_test()
    })
    .await;
    let lines = mypikpak_provider_pikpak::thumb_diag::drain();
    let line = lines
        .iter()
        .find(|line| line.starts_with("direct_dead"))
        .unwrap_or_else(|| panic!("no direct_dead line: {lines:?}"));
    assert_eq!(line, "direct_dead status=403 skipped=0");
    // THC-B08: status only.
    for needle in ["http", "sg-thumbnail-drive", "mypikpak", "f9", "topsecret"] {
        assert!(!line.contains(needle), "the line leaked {needle}: {line}");
    }
    assert_eq!(content.calls(), 1, "exactly one probe");
    assert_eq!(*content.last_window.lock().unwrap(), (0, 0), "bytes=0-0");
    assert!(
        api.requests().is_empty(),
        "the probe never uses the API plane"
    );
}

/// THC-S15: at most 20 probes per minute per account; the skipped excess is
/// counted into the next recorded line as `skipped=N`.
#[tokio::test]
async fn thl_s15_probe_rate_limited() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let clock = TickingClock::new(NOW);
    let content = ProbeContent::ok(200);
    let drive = probe_drive(&api, clock.clone(), content.clone());
    let acct = AccountScope::from(ACCT);
    let dead =
        mypikpak_domain::settings::SecretText::new("https://cdn.invalid/x?sig=s&expire=4600");
    let entry = EntryId("x".into());
    for _ in 0..20 {
        report_probe(&drive, &acct, &entry, &dead).await;
    }
    assert_eq!(content.calls(), 20);
    // 21st and 22nd inside the same window: skipped, no content call, no line.
    for _ in 0..2 {
        report_probe(&drive, &acct, &entry, &dead).await;
    }
    assert_eq!(content.calls(), 20, "the window caps probes at 20/min");
    let lines = mypikpak_provider_pikpak::thumb_diag::drain();
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.starts_with("direct_dead"))
            .count(),
        20,
        "skipped probes log nothing at skip time"
    );
    // Next window: the carried count rides on the next line.
    clock.advance(61);
    report_probe(&drive, &acct, &entry, &dead).await;
    assert_eq!(content.calls(), 21);
    let lines = mypikpak_provider_pikpak::thumb_diag::drain();
    let line = lines
        .iter()
        .find(|line| line.starts_with("direct_dead"))
        .expect("the next-window probe logs");
    // THC-S18 (b): a 2xx answer keeps the link, and the line says so.
    assert_eq!(line, "direct_dead status=200 skipped=2 kept=1");
    // A transport error records status=error, never a URL.
    content.fail.store(true, Ordering::SeqCst);
    clock.advance(61);
    report_probe(&drive, &acct, &entry, &dead).await;
    let lines = mypikpak_provider_pikpak::thumb_diag::drain();
    let line = lines
        .iter()
        .find(|line| line.starts_with("direct_dead"))
        .expect("the error probe logs");
    // THC-S18 (b): an errored probe still retires, so its line is unchanged.
    assert_eq!(line, "direct_dead status=error skipped=0");
}

// --- THC-S18: the probe decides the dead-link report -------------------------

/// THC-S18 (b): a direct link the page reported dead but that still answers 2xx
/// keeps its memory link and its persisted row (live evidence: the reported
/// links probe 200 within 250 ms, so retiring them cost the folder its direct
/// path for the link's lifetime).
#[tokio::test]
async fn thl_s18_live_link_is_not_retired() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let clock = TickingClock::new(NOW);
    let content = ProbeContent::ok(206);
    let store = Arc::new(InMemoryLinkStore::default());
    let live = "https://cdn.invalid/f20?sig=s&expire=4600";
    store.seed(ACCT, "f20", live, 4_600);
    let drive = probe_drive(&api, clock.clone(), content.clone())
        .with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);
    let entry = EntryId("f20".into());
    let known = drive
        .known_links(&acct, std::slice::from_ref(&entry), ThumbnailSize::Grid)
        .await
        .unwrap();
    assert_eq!(known.len(), 1, "the store row seeds the memory link");

    let dead = mypikpak_domain::settings::SecretText::new(live);
    report_probe(&drive, &acct, &entry, &dead).await;

    assert_eq!(
        content.calls(),
        1,
        "the report probes the url before deciding"
    );
    let lines = mypikpak_provider_pikpak::thumb_diag::drain();
    assert!(
        lines
            .iter()
            .any(|line| line == "direct_dead status=206 skipped=0 kept=1"),
        "no kept line: {lines:?}"
    );
    assert!(
        drive.harvested_thumbnail_for_test("f20").is_some(),
        "a live link keeps its memory entry"
    );
    let row = store
        .rows
        .lock()
        .unwrap()
        .get(&(ACCT.to_owned(), "f20".to_owned()))
        .cloned()
        .expect("the row is still there");
    assert!(row.expires_at > NOW, "the row was retired: {row:?}");
    let known = drive
        .known_links(&acct, std::slice::from_ref(&entry), ThumbnailSize::Grid)
        .await
        .unwrap();
    assert_eq!(known.len(), 1, "the tile stays direct");
    assert!(
        api.requests().is_empty(),
        "the probe never uses the API plane"
    );
}

/// THC-S18 (b): the invalidation and the conditional retire run only after the
/// probe says the link is really gone.
#[tokio::test]
async fn thl_s18_dead_link_is_retired() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let clock = TickingClock::new(NOW);
    let content = ProbeContent::ok(403);
    let store = Arc::new(InMemoryLinkStore::default());
    let dead_url = "https://cdn.invalid/f21?sig=s&expire=4600";
    store.seed(ACCT, "f21", dead_url, 4_600);
    let drive = probe_drive(&api, clock.clone(), content.clone())
        .with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);
    let entry = EntryId("f21".into());
    drive
        .known_links(&acct, std::slice::from_ref(&entry), ThumbnailSize::Grid)
        .await
        .unwrap();

    let dead = mypikpak_domain::settings::SecretText::new(dead_url);
    report_probe(&drive, &acct, &entry, &dead).await;

    assert_eq!(content.calls(), 1);
    let lines = mypikpak_provider_pikpak::thumb_diag::drain();
    assert!(
        lines
            .iter()
            .any(|line| line == "direct_dead status=403 skipped=0"),
        "no dead line: {lines:?}"
    );
    assert_eq!(
        drive.harvested_thumbnail_for_test("f21"),
        None,
        "a probe that rejects the link drops the memory entry"
    );
    wait_for("the conditional retire to land", || {
        store
            .rows
            .lock()
            .unwrap()
            .get(&(ACCT.to_owned(), "f21".to_owned()))
            .is_some_and(|row| row.expires_at <= NOW)
    })
    .await;
    let known = drive
        .known_links(&acct, std::slice::from_ref(&entry), ThumbnailSize::Grid)
        .await
        .unwrap();
    assert!(known.is_empty(), "the retired row is not replayed");
}

/// THC-S18 (b): once the account's probe window is spent the report retires as
/// before — no probe, no kept link.
#[tokio::test]
async fn thl_s18_skipped_probe_retires() {
    let _diag = DIAG_RING.lock().await;
    let api = Arc::new(RecordingApi::default());
    let clock = TickingClock::new(NOW);
    // A live answer: only the rate limit can make this report retire.
    let content = ProbeContent::ok(200);
    let store = Arc::new(InMemoryLinkStore::default());
    let url = "https://cdn.invalid/f22?sig=s&expire=4600";
    store.seed(ACCT, "f22", url, 4_600);
    let drive = probe_drive(&api, clock.clone(), content.clone())
        .with_link_store(Some(store.clone() as Arc<dyn ThumbnailLinkStore>));
    let acct = AccountScope::from(ACCT);
    let entry = EntryId("f22".into());
    let dead = mypikpak_domain::settings::SecretText::new(url);
    // THC-S15: the window is 20 probes per account per minute.
    for _ in 0..20 {
        report_probe(&drive, &acct, &entry, &dead).await;
    }
    let known = drive
        .known_links(&acct, std::slice::from_ref(&entry), ThumbnailSize::Grid)
        .await
        .unwrap();
    assert_eq!(known.len(), 1, "the window kept the live link");
    let calls = content.calls();

    // Window spent: the report retires on the spot.
    report_probe(&drive, &acct, &entry, &dead).await;
    assert_eq!(content.calls(), calls, "the excess report probes nothing");
    assert_eq!(drive.harvested_thumbnail_for_test("f22"), None);
    wait_for("the conditional retire to land", || {
        store
            .rows
            .lock()
            .unwrap()
            .get(&(ACCT.to_owned(), "f22".to_owned()))
            .is_some_and(|row| row.expires_at <= NOW)
    })
    .await;
}

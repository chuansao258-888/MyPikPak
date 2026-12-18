#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

#[path = "support/budget.rs"]
mod budget_support;

use budget_support::budget;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{
    capability::CapabilityService,
    drive::{DriveFuture, LinkProgress, ThumbnailContentRemote},
    search::{IndexPatch, IndexedEntry},
    session::SessionService,
    thumbnails::{
        THUMBNAIL_CONCURRENCY, ThumbnailCacheStore, ThumbnailCancelToken,
        ThumbnailOriginalFallback, ThumbnailService, ThumbnailSize, normalize_modified_at,
    },
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
};
use search_common::incremental::{Harness, ProgrammableSource};
use tokio::sync::Notify;

async fn make_session(account: &str) -> (Arc<CapabilityService>, Arc<SessionService>, String) {
    let h = Harness::new(Arc::new(ProgrammableSource::default()));
    let sid = h.login(account).await;
    (h.capability, h.session, sid)
}

#[derive(Default)]
struct CountingRemote {
    calls: AtomicUsize,
    refresh_calls: AtomicUsize,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    started: Notify,
    release: Notify,
    hold: AtomicBool,
    dropped_while_waiting: AtomicUsize,
}

impl ThumbnailContentRemote for CountingRemote {
    fn known_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
        _size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, mypikpak_domain::settings::SecretText)>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
        _dead_url: &'a mypikpak_domain::settings::SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn refresh_thumbnail_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
    ) -> DriveFuture<'a, ()> {
        Box::pin(async move {
            self.refresh_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }

    fn thumbnail_bytes<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let cur = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_in_flight.fetch_max(cur, Ordering::SeqCst);
            self.started.notify_waiters();

            struct DropGuard<'a>(&'a AtomicUsize, &'a AtomicUsize, bool);
            impl Drop for DropGuard<'_> {
                fn drop(&mut self) {
                    self.0.fetch_sub(1, Ordering::SeqCst);
                    if !self.2 {
                        self.1.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
            let mut guard = DropGuard(&self.in_flight, &self.dropped_while_waiting, false);
            if self.hold.load(Ordering::SeqCst) {
                self.release.notified().await;
            }
            guard.2 = true;
            Ok(format!("png-{}", entry_id.0).into_bytes())
        })
    }
}

type CacheMap = HashMap<(String, String, Option<String>, ThumbnailSize), Vec<u8>>;

#[derive(Default)]
struct MemPersistentStore(Mutex<CacheMap>);

impl MemPersistentStore {
    fn seed(&self, account: &str, entry: &str, modified_at: Option<&str>, bytes: &[u8]) {
        self.seed_sized(account, entry, modified_at, ThumbnailSize::Grid, bytes);
    }
    fn seed_sized(
        &self,
        account: &str,
        entry: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
        bytes: &[u8],
    ) {
        self.0.lock().unwrap().insert(
            (
                account.to_owned(),
                entry.to_owned(),
                modified_at.map(str::to_owned),
                size,
            ),
            bytes.to_vec(),
        );
    }
    fn remove(&self, account: &str, entry: &str, modified_at: Option<&str>) {
        self.0.lock().unwrap().remove(&(
            account.to_owned(),
            entry.to_owned(),
            modified_at.map(str::to_owned),
            ThumbnailSize::Grid,
        ));
    }
}

impl ThumbnailCacheStore for MemPersistentStore {
    fn get(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> Option<Vec<u8>> {
        self.0
            .lock()
            .unwrap()
            .get(&(
                account_id.to_owned(),
                entry_id.to_owned(),
                modified_at.map(str::to_owned),
                size,
            ))
            .cloned()
    }
    fn contains(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> bool {
        self.0.lock().unwrap().contains_key(&(
            account_id.to_owned(),
            entry_id.to_owned(),
            modified_at.map(str::to_owned),
            size,
        ))
    }
    fn put(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
        bytes: &[u8],
    ) {
        self.0.lock().unwrap().insert(
            (
                account_id.to_owned(),
                entry_id.to_owned(),
                modified_at.map(str::to_owned),
                size,
            ),
            bytes.to_vec(),
        );
    }
    fn clear_account(&self, account_id: &str) -> Result<u64, DomainError> {
        let mut map = self.0.lock().unwrap();
        let mut freed = 0u64;
        map.retain(|(acct, _, _, _), v| {
            if acct == account_id {
                freed += v.len() as u64;
                false
            } else {
                true
            }
        });
        Ok(freed)
    }
    fn account_bytes(&self, account_id: &str) -> u64 {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|((acct, _, _, _), _)| acct == account_id)
            .map(|(_, v)| v.len() as u64)
            .sum()
    }
}

#[tokio::test]
async fn concurrency_is_capped_at_the_configured_limit() {
    let (cap, session, _sid) = make_session("acct-1").await;
    let remote = Arc::new(CountingRemote::default());
    remote.hold.store(true, Ordering::SeqCst);
    let svc = Arc::new(ThumbnailService::new(
        cap,
        session,
        Some(remote.clone()),
        None,
    ));

    let mut handles = Vec::new();
    for i in 0..(THUMBNAIL_CONCURRENCY + 12) {
        let svc = svc.clone();
        handles.push(tokio::spawn(async move {
            let acct = AccountScope::from("acct-1");
            svc.fetch_thumbnail(&acct, &EntryId(format!("f-{i}")), Some("t1"), None)
                .await
        }));
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        remote.max_in_flight.load(Ordering::SeqCst),
        THUMBNAIL_CONCURRENCY
    );
    remote.hold.store(false, Ordering::SeqCst);
    remote.release.notify_waiters();
    for h in handles {
        assert!(h.await.unwrap().is_ok());
    }
    assert!(remote.max_in_flight.load(Ordering::SeqCst) <= THUMBNAIL_CONCURRENCY);
}

#[tokio::test]
async fn persistent_cache_hits_on_second_session_and_misses_on_modified_time_change() {
    let store = Arc::new(MemPersistentStore::default());
    let remote1 = Arc::new(CountingRemote::default());
    let (cap1, session1, _sid1) = make_session("acct-1").await;
    let svc1 = ThumbnailService::new(cap1, session1, Some(remote1.clone()), Some(store.clone()));
    let acct = AccountScope::from("acct-1");
    let got1 = svc1
        .fetch_thumbnail(
            &acct,
            &EntryId("f-1".into()),
            Some("2026-11-01T00:00:00Z"),
            None,
        )
        .await
        .unwrap();
    assert_eq!(got1, b"png-f-1");
    assert_eq!(remote1.calls.load(Ordering::SeqCst), 1);
    // THC-B09: the disk write is fire-and-forget, so wait for it to land before
    // the restarted service is expected to hit it.
    wait_for_disk_write(
        &store,
        "acct-1",
        "f-1",
        normalize_modified_at(Some("2026-11-01T00:00:00Z")).as_deref(),
    )
    .await;

    let remote2 = Arc::new(CountingRemote::default());
    let (cap2, session2, sid2) = make_session("acct-1").await;
    let svc2 = ThumbnailService::new(cap2, session2, Some(remote2.clone()), Some(store.clone()));
    let got2 = svc2
        .fetch_thumbnail(
            &acct,
            &EntryId("f-1".into()),
            Some("2026-11-01T00:00:00Z"),
            None,
        )
        .await
        .unwrap();
    assert_eq!(got2, b"png-f-1");
    assert_eq!(remote2.calls.load(Ordering::SeqCst), 0);

    let got3 = svc2
        .fetch_thumbnail(
            &acct,
            &EntryId("f-1".into()),
            Some("2026-11-02T00:00:00Z"),
            None,
        )
        .await
        .unwrap();
    assert_eq!(got3, b"png-f-1");
    assert_eq!(remote2.calls.load(Ordering::SeqCst), 1);
    wait_for_disk_write(
        &store,
        "acct-1",
        "f-1",
        normalize_modified_at(Some("2026-11-02T00:00:00Z")).as_deref(),
    )
    .await;

    assert!(svc2.cache_bytes_for_session(&sid2).unwrap() > 0);
    svc2.clear_account_for_session(&sid2).unwrap();
    assert_eq!(svc2.cache_bytes_for_session(&sid2).unwrap(), 0);
}

#[test]
fn normalize_modified_at_folds_spellings_of_the_same_instant() {
    // R59-F C1: "…Z" (local index rows) and "…+08:00" (server rows) of the same
    // instant produce one key; unparseable values keep their raw string.
    let zulu = normalize_modified_at(Some("2026-11-01T00:00:00Z"));
    assert_eq!(
        normalize_modified_at(Some("2026-11-01T08:00:00+08:00")),
        zulu
    );
    assert_ne!(
        normalize_modified_at(Some("2026-10-31T08:00:00+08:00")),
        zulu
    );
    assert_eq!(normalize_modified_at(Some("t1")).as_deref(), Some("t1"));
    assert_eq!(normalize_modified_at(None), None);
    // Idempotent: the normalised form survives a second pass unchanged.
    assert_eq!(normalize_modified_at(zulu.as_deref()), zulu);
}

#[tokio::test]
async fn same_instant_in_zulu_and_offset_spelling_shares_one_key_across_restart() {
    // R59-F C1: memory and persistent-store keys use the normalised modified
    // time, so the same thumbnail is never cached (or missed) twice.
    let store = Arc::new(MemPersistentStore::default());
    let remote1 = Arc::new(CountingRemote::default());
    let (cap1, session1, _sid1) = make_session("acct-1").await;
    let svc1 = ThumbnailService::new(cap1, session1, Some(remote1.clone()), Some(store.clone()));
    let acct = AccountScope::from("acct-1");
    let zulu = "2026-11-01T00:00:00Z";
    let offset = "2026-11-01T08:00:00+08:00";

    svc1.fetch_thumbnail(&acct, &EntryId("f-n".into()), Some(zulu), None)
        .await
        .unwrap();
    assert_eq!(remote1.calls.load(Ordering::SeqCst), 1);
    // THC-B09: wait for the fire-and-forget disk write before restarting.
    wait_for_disk_write(
        &store,
        "acct-1",
        "f-n",
        normalize_modified_at(Some(zulu)).as_deref(),
    )
    .await;
    svc1.fetch_thumbnail(&acct, &EntryId("f-n".into()), Some(offset), None)
        .await
        .unwrap();
    assert_eq!(remote1.calls.load(Ordering::SeqCst), 1);
    svc1.fetch_thumbnail(
        &acct,
        &EntryId("f-n".into()),
        Some("2026-10-31T08:00:00+08:00"),
        None,
    )
    .await
    .unwrap();
    assert_eq!(remote1.calls.load(Ordering::SeqCst), 2);

    // Restart: a fresh service over the same persistent store hits the entry
    // under either spelling with zero remote calls.
    let remote2 = Arc::new(CountingRemote::default());
    let (cap2, session2, _sid2) = make_session("acct-1").await;
    let svc2 = ThumbnailService::new(cap2, session2, Some(remote2.clone()), Some(store.clone()));
    for spelling in [zulu, offset] {
        svc2.fetch_thumbnail(&acct, &EntryId("f-n".into()), Some(spelling), None)
            .await
            .unwrap();
    }
    assert_eq!(remote2.calls.load(Ordering::SeqCst), 0);

    // prepare_batch skips normalised hits instead of re-refreshing links.
    // TL-PR-6: the prepare runs in the background now — wait for it to settle
    // via the test hook (never a bare sleep) before asserting the skip.
    let remote3 = Arc::new(CountingRemote::default());
    let (cap3, session3, sid3) = make_session("acct-1").await;
    let svc3 = ThumbnailService::new(cap3, session3, Some(remote3.clone()), Some(store));
    svc3.prepare_batch(&sid3, &[(EntryId("f-n".into()), Some(offset.to_owned()))])
        .await
        .unwrap();
    svc3.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
    assert_eq!(
        remote3.refresh_calls.load(Ordering::SeqCst),
        0,
        "the normalised disk hit must not trigger a link refresh"
    );
    assert_eq!(remote3.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn cancelled_row_completes_and_caches_in_flight_fetch() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(CountingRemote::default());
    remote.hold.store(true, Ordering::SeqCst);
    let svc = Arc::new(ThumbnailService::new(
        cap,
        session,
        Some(remote.clone()),
        None,
    ));
    let svc_clone = svc.clone();
    let task = tokio::spawn(async move {
        let acct = AccountScope::from("acct-1");
        svc_clone
            .fetch_thumbnail(&acct, &EntryId("f-cancel".into()), Some("t1"), None)
            .await
    });
    remote.started.notified().await;
    svc.cancel_entries(&sid, &[EntryId("f-cancel".into())])
        .unwrap();
    let res = task.await.unwrap();
    assert_eq!(res, Err(DomainError::Cancelled));
    // THC-B09c: a caller that scrolls away mid-download is NOT dropped — the
    // started fetch keeps running (browser-like), so the bytes are not wasted.
    assert_eq!(remote.dropped_while_waiting.load(Ordering::SeqCst), 0);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
    // Let the detached worker finish; it must populate the memory cache.
    remote.hold.store(false, Ordering::SeqCst);
    remote.release.notify_waiters();
    wait_until("the detached worker to finish", || {
        remote.in_flight.load(Ordering::SeqCst) == 0
    })
    .await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    // Returning to the tile is a cache hit, not a second download.
    let acct = AccountScope::from("acct-1");
    let again = svc
        .fetch_thumbnail(&acct, &EntryId("f-cancel".into()), Some("t1"), None)
        .await
        .unwrap();
    assert_eq!(again, b"png-f-cancel");
    assert_eq!(
        remote.calls.load(Ordering::SeqCst),
        1,
        "a scrolled-away row must not be re-downloaded once cached"
    );
}

#[tokio::test]
async fn folder_previews_reads_up_to_3_media_children_from_local_index_only() {
    let source = Arc::new(ProgrammableSource::default());
    let h = Harness::new(source);
    let acct = AccountScope::from("acct-1");
    let sid = h.login(&acct).await;
    let _ = h.wait_until_settled(&sid).await;

    let patches = vec![
        IndexPatch::Upsert(IndexedEntry {
            width: None,
            height: None,
            entry_id: "doc-1".into(),
            parent_id: Some("folder-a".into()),
            display_name: "notes.txt".into(),
            folded_name: "notes.txt".into(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Doc,
            size_bytes: Some(10),
            content_hash: None,
            modified_at_ms: Some(1000),
            created_at_ms: None,
            starred: false,
            shared: None,
            uploaded: None,
        }),
        IndexPatch::Upsert(IndexedEntry {
            width: None,
            height: None,
            entry_id: "img-1".into(),
            parent_id: Some("folder-a".into()),
            display_name: "1.jpg".into(),
            folded_name: "1.jpg".into(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Image,
            size_bytes: Some(100),
            content_hash: None,
            modified_at_ms: Some(2000),
            created_at_ms: None,
            starred: false,
            shared: None,
            uploaded: None,
        }),
        IndexPatch::Upsert(IndexedEntry {
            width: None,
            height: None,
            entry_id: "vid-1".into(),
            parent_id: Some("folder-a".into()),
            display_name: "2.mp4".into(),
            folded_name: "2.mp4".into(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Video,
            size_bytes: Some(200),
            content_hash: None,
            modified_at_ms: Some(3000),
            created_at_ms: None,
            starred: false,
            shared: None,
            uploaded: None,
        }),
        IndexPatch::Upsert(IndexedEntry {
            width: None,
            height: None,
            entry_id: "img-2".into(),
            parent_id: Some("folder-a".into()),
            display_name: "3.png".into(),
            folded_name: "3.png".into(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Image,
            size_bytes: Some(300),
            content_hash: None,
            modified_at_ms: Some(4000),
            created_at_ms: None,
            starred: false,
            shared: None,
            uploaded: None,
        }),
        IndexPatch::Upsert(IndexedEntry {
            width: None,
            height: None,
            entry_id: "img-3".into(),
            parent_id: Some("folder-a".into()),
            display_name: "4.png".into(),
            folded_name: "4.png".into(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Image,
            size_bytes: Some(400),
            content_hash: None,
            modified_at_ms: Some(5000),
            created_at_ms: None,
            starred: false,
            shared: None,
            uploaded: None,
        }),
    ];
    h.service.apply_changes(&acct, patches);

    let previews = h.service.folder_previews(
        &sid,
        &[EntryId("folder-a".into()), EntryId("folder-missing".into())],
    );
    assert_eq!(previews.get("folder-a").map(Vec::len), Some(3));
    assert!(!previews.contains_key("folder-missing"));
}

/// Bounded wait so a test can never hang (PK-008).
async fn wait_until(what: &str, ready: impl Fn() -> bool) {
    for _ in 0..500 {
        if ready() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

/// THC-B09: the disk write left the async path, so a follow-up reader waits for
/// the fire-and-forget write to land before asserting a disk hit.
async fn wait_for_disk_write(
    store: &MemPersistentStore,
    account: &str,
    entry: &str,
    modified_at: Option<&str>,
) {
    wait_until("the fire-and-forget disk write", || {
        store.contains(account, entry, modified_at, ThumbnailSize::Grid)
    })
    .await;
}

#[derive(Default)]
struct FailingRemote;

impl ThumbnailContentRemote for FailingRemote {
    fn known_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
        _size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, mypikpak_domain::settings::SecretText)>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
        _dead_url: &'a mypikpak_domain::settings::SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn thumbnail_bytes<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move { Err(DomainError::NetworkFailed) })
    }
}

/// Holds each call on its own gate so a test can finish exactly one of two
/// concurrent in-flight requests.
#[derive(Default)]
struct GatedRemote {
    calls: AtomicUsize,
    release_first: AtomicBool,
    release_second: AtomicBool,
}

impl ThumbnailContentRemote for GatedRemote {
    fn known_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
        _size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, mypikpak_domain::settings::SecretText)>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
        _dead_url: &'a mypikpak_domain::settings::SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn thumbnail_bytes<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let index = self.calls.fetch_add(1, Ordering::SeqCst);
            let gate = if index == 0 {
                &self.release_first
            } else {
                &self.release_second
            };
            for _ in 0..400 {
                if gate.load(Ordering::SeqCst) {
                    return Ok(b"png-gated".to_vec());
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("gated remote was never released");
        })
    }
}

#[tokio::test]
async fn thc_b10_completed_requests_leave_no_tokens() {
    let acct = AccountScope::from("acct-1");

    // Success: the finished request retires its own registration.
    let (cap, session, _sid) = make_session("acct-1").await;
    let remote = Arc::new(CountingRemote::default());
    let svc = ThumbnailService::new(cap, session, Some(remote), None);
    let got = svc
        .fetch_thumbnail(&acct, &EntryId("f-ok".into()), Some("t1"), None)
        .await
        .unwrap();
    assert_eq!(got, b"png-f-ok");
    assert_eq!(
        svc.active_token_registrations("acct-1", "f-ok"),
        0,
        "THC-B10: a completed request leaves no token behind"
    );

    // Failure: same.
    let (cap, session, _sid) = make_session("acct-1").await;
    let svc = ThumbnailService::new(cap, session, Some(Arc::new(FailingRemote)), None);
    assert_eq!(
        svc.fetch_thumbnail(&acct, &EntryId("f-fail".into()), Some("t1"), None)
            .await,
        Err(DomainError::NetworkFailed)
    );
    assert_eq!(
        svc.active_token_registrations("acct-1", "f-fail"),
        0,
        "THC-B10: a failed request leaves no token behind"
    );

    // Cancel: same.
    let (cap, session, _sid) = make_session("acct-1").await;
    let remote = Arc::new(CountingRemote::default());
    remote.hold.store(true, Ordering::SeqCst);
    let svc = Arc::new(ThumbnailService::new(
        cap,
        session,
        Some(remote.clone()),
        None,
    ));
    let token = ThumbnailCancelToken::default();
    let svc_task = svc.clone();
    let token_task = token.clone();
    let task = tokio::spawn(async move {
        let acct = AccountScope::from("acct-1");
        svc_task
            .fetch_thumbnail(
                &acct,
                &EntryId("f-cancelled".into()),
                Some("t1"),
                Some(&token_task),
            )
            .await
    });
    wait_until("the cancelled fetch to reach the remote", || {
        remote.calls.load(Ordering::SeqCst) == 1
    })
    .await;
    assert_eq!(svc.active_token_registrations("acct-1", "f-cancelled"), 1);
    token.cancel();
    assert_eq!(task.await.unwrap(), Err(DomainError::Cancelled));
    assert_eq!(
        svc.active_token_registrations("acct-1", "f-cancelled"),
        0,
        "THC-B10: a cancelled request leaves no token behind"
    );
    remote.release.notify_waiters();
}

/// THC-B09a probe store: every disk call records the thread it ran on.
#[derive(Default)]
struct ThreadProbeStore {
    entries: Mutex<CacheMap>,
    calls: Mutex<Vec<(&'static str, std::thread::ThreadId)>>,
}

impl ThreadProbeStore {
    fn record(&self, method: &'static str) {
        self.calls
            .lock()
            .unwrap()
            .push((method, std::thread::current().id()));
    }

    fn threads(&self, method: &str) -> Vec<std::thread::ThreadId> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| *name == method)
            .map(|(_, id)| *id)
            .collect()
    }

    /// Non-recording check so a test can wait for the fire-and-forget write.
    fn holds(&self, account: &str, entry: &str, modified_at: Option<&str>) -> bool {
        self.entries.lock().unwrap().contains_key(&(
            account.to_owned(),
            entry.to_owned(),
            modified_at.map(str::to_owned),
            ThumbnailSize::Grid,
        ))
    }

    fn key(
        account: &str,
        entry: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> (String, String, Option<String>, ThumbnailSize) {
        (
            account.to_owned(),
            entry.to_owned(),
            modified_at.map(str::to_owned),
            size,
        )
    }
}

impl ThumbnailCacheStore for ThreadProbeStore {
    fn get(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> Option<Vec<u8>> {
        self.record("get");
        self.entries
            .lock()
            .unwrap()
            .get(&Self::key(account_id, entry_id, modified_at, size))
            .cloned()
    }
    fn contains(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> bool {
        self.record("contains");
        self.entries.lock().unwrap().contains_key(&Self::key(
            account_id,
            entry_id,
            modified_at,
            size,
        ))
    }
    fn put(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
        bytes: &[u8],
    ) {
        self.entries.lock().unwrap().insert(
            Self::key(account_id, entry_id, modified_at, size),
            bytes.to_vec(),
        );
    }
    fn clear_account(&self, account_id: &str) -> Result<u64, DomainError> {
        self.record("clear_account");
        let mut map = self.entries.lock().unwrap();
        let mut freed = 0u64;
        map.retain(|(acct, _, _, _), bytes| {
            if acct == account_id {
                freed += bytes.len() as u64;
                false
            } else {
                true
            }
        });
        Ok(freed)
    }
    fn account_bytes(&self, account_id: &str) -> u64 {
        self.record("account_bytes");
        self.entries
            .lock()
            .unwrap()
            .iter()
            .filter(|((acct, _, _, _), _)| acct == account_id)
            .map(|(_, bytes)| bytes.len() as u64)
            .sum()
    }
}

/// THC-B09a: the remaining disk-cache probes leave the tokio worker thread.
#[tokio::test]
async fn thc_b09a_disk_get_and_prepare_batch_run_on_blocking_thread() {
    let store = Arc::new(ThreadProbeStore::default());
    let remote = Arc::new(CountingRemote::default());
    let (cap, session, _sid) = make_session("acct-1").await;
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), Some(store.clone()));
    let acct = AccountScope::from("acct-1");
    let runtime_thread = std::thread::current().id();
    let modified = "2026-11-01T00:00:00Z";
    let key = normalize_modified_at(Some(modified));

    // Populate the disk cache through the provider.
    svc.fetch_thumbnail(&acct, &EntryId("f-off".into()), Some(modified), None)
        .await
        .unwrap();
    wait_until("the fire-and-forget disk write", || {
        store.holds("acct-1", "f-off", key.as_deref())
    })
    .await;
    assert_eq!(remote.calls.load(Ordering::SeqCst), 1);

    // Restart: an empty memory LRU must be served by the disk read.
    let store2 = store.clone();
    let remote2 = Arc::new(CountingRemote::default());
    let (cap2, session2, sid2) = make_session("acct-1").await;
    let svc2 = ThumbnailService::new(cap2, session2, Some(remote2.clone()), Some(store2));
    let hit = svc2
        .fetch_thumbnail(&acct, &EntryId("f-off".into()), Some(modified), None)
        .await
        .unwrap();
    assert_eq!(hit, b"png-f-off");
    assert_eq!(
        remote2.calls.load(Ordering::SeqCst),
        0,
        "the bytes came from the disk cache"
    );
    assert!(!store.threads("get").is_empty(), "disk.get never ran");

    // prepare_batch answers the memory hit without a disk probe and batches the
    // remaining candidate(s) into one blocking call. TL-PR-6: the prepare is
    // off the request path now, so the settle hook (not a sleep) gates the
    // assertion; the meaning (exactly one disk batch) is unchanged.
    let before_probe = store.threads("contains").len();
    svc2.prepare_batch(
        &sid2,
        &[
            (EntryId("f-off".into()), Some(modified.to_owned())),
            (EntryId("f-new".into()), Some(modified.to_owned())),
        ],
    )
    .await
    .unwrap();
    svc2.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
    assert_eq!(
        store.threads("contains").len() - before_probe,
        1,
        "THC-B09a: only the memory miss reaches the disk batch"
    );

    assert!(
        svc2.cache_bytes_for_session_async(&sid2).await.unwrap() > 0,
        "the account has cached bytes"
    );
    let cleared = svc2.clear_account_for_session_async(&sid2).await.unwrap();
    assert!(cleared > 0, "the disk clear reports the freed bytes");
    assert_eq!(svc2.cache_bytes_for_session_async(&sid2).await.unwrap(), 0);

    // None of the disk calls may run on the runtime thread.
    for method in ["get", "contains", "account_bytes", "clear_account"] {
        let threads = store.threads(method);
        assert!(!threads.is_empty(), "THC-B09a: disk.{method} never ran");
        assert!(
            threads.iter().all(|id| *id != runtime_thread),
            "THC-B09a: disk.{method} ran on the tokio worker thread"
        );
    }
    // The sync entry points stay available for sync callers.
    assert_eq!(svc2.cache_bytes("acct-1"), 0);
}

#[tokio::test]
async fn thc_b10_concurrent_same_entry_requests_keep_other_cancellable() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(GatedRemote::default());
    let svc = Arc::new(ThumbnailService::new(
        cap,
        session,
        Some(remote.clone()),
        None,
    ));
    let acct = AccountScope::from("acct-1");
    let entry = EntryId("f-dup".into());
    let mut tasks = Vec::new();
    for token in [
        ThumbnailCancelToken::default(),
        ThumbnailCancelToken::default(),
    ] {
        let svc_task = svc.clone();
        let account_task = acct.clone();
        let entry_task = entry.clone();
        tasks.push(tokio::spawn(async move {
            svc_task
                .fetch_thumbnail(&account_task, &entry_task, Some("t1"), Some(&token))
                .await
        }));
    }

    wait_until("both fetches to reach the remote", || {
        remote.calls.load(Ordering::SeqCst) == 2
    })
    .await;
    assert_eq!(
        svc.active_token_registrations("acct-1", "f-dup"),
        2,
        "THC-B10: both in-flight requests of one entry are registered"
    );

    // The first to finish retires exactly itself.
    remote.release_first.store(true, Ordering::SeqCst);
    wait_until("the finished request to retire", || {
        svc.active_token_registrations("acct-1", "f-dup") == 1
    })
    .await;
    assert_eq!(
        svc.active_token_registrations("acct-1", "f-dup"),
        1,
        "THC-B10: the first request to finish never removes the other's registration"
    );

    // The survivor is still cancellable, and leaves nothing behind.
    svc.cancel_entries(&sid, &[entry]).unwrap();
    let mut results = Vec::new();
    while let Some(task) = tasks.pop() {
        results.push(task.await.unwrap());
    }
    let succeeded = results.iter().filter(|res| res.is_ok()).count();
    let cancelled = results
        .iter()
        .filter(|res| **res == Err(DomainError::Cancelled))
        .count();
    assert_eq!(
        (succeeded, cancelled),
        (1, 1),
        "THC-B10: one completed, the concurrent one was cancelled: {results:?}"
    );
    assert_eq!(svc.active_token_registrations("acct-1", "f-dup"), 0);
    remote.release_second.store(true, Ordering::SeqCst);
}

#[tokio::test]
async fn perf_l08_cancelled_queued_entry_skips_remote_fetch() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(CountingRemote::default());
    remote.hold.store(true, Ordering::SeqCst);
    let service = Arc::new(ThumbnailService::new(
        cap,
        session,
        Some(remote.clone()),
        None,
    ));
    let mut tasks = Vec::new();
    for i in 0..THUMBNAIL_CONCURRENCY {
        let service = service.clone();
        tasks.push(tokio::spawn(async move {
            service
                .fetch_thumbnail(
                    &AccountScope::from("acct-1"),
                    &EntryId(format!("held-{i}")),
                    None,
                    None,
                )
                .await
        }));
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        while remote.calls.load(Ordering::SeqCst) < THUMBNAIL_CONCURRENCY {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let service2 = service.clone();
    let queued = tokio::spawn(async move {
        service2
            .fetch_thumbnail(
                &AccountScope::from("acct-1"),
                &EntryId("queued".into()),
                None,
                None,
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while service.active_token_registrations("acct-1", "queued") == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    service
        .cancel_entries(&sid, &[EntryId("queued".into())])
        .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), queued)
            .await
            .unwrap()
            .unwrap(),
        Err(DomainError::Cancelled)
    );
    assert_eq!(remote.calls.load(Ordering::SeqCst), THUMBNAIL_CONCURRENCY);
    for task in tasks {
        task.abort();
    }
}

// --- THC-B13 (plan thumb-link B): non-blocking handle issue ----------------

/// Remote with a controllable background link refresh: `hold` parks phase 2
/// (the batch refresh) until the test raises `release`; byte fetches of
/// unresolved ids record a provider self-refresh (one single-id batchGet).
#[derive(Default)]
struct PrepareProbe {
    refresh_calls: AtomicUsize,
    refresh_ids: Mutex<HashSet<String>>,
    resolved: Mutex<HashSet<String>>,
    bytes_calls: AtomicUsize,
    self_refreshes: AtomicUsize,
    hold: AtomicBool,
    release: AtomicBool,
    fail_first: AtomicBool,
}

impl ThumbnailContentRemote for PrepareProbe {
    fn known_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
        _size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, mypikpak_domain::settings::SecretText)>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
        _dead_url: &'a mypikpak_domain::settings::SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn thumbnail_bytes<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.bytes_calls.fetch_add(1, Ordering::SeqCst);
            let already_resolved = self.resolved.lock().unwrap().contains(&entry_id.0);
            if !already_resolved {
                self.self_refreshes.fetch_add(1, Ordering::SeqCst);
                self.resolved.lock().unwrap().insert(entry_id.0.clone());
            }
            Ok(format!("png-{}", entry_id.0).into_bytes())
        })
    }

    fn refresh_thumbnail_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_ids: &'a [EntryId],
    ) -> DriveFuture<'a, ()> {
        Box::pin(async move {
            self.refresh_calls.fetch_add(1, Ordering::SeqCst);
            self.refresh_ids
                .lock()
                .unwrap()
                .extend(entry_ids.iter().map(|id| id.0.clone()));
            if self.fail_first.swap(false, Ordering::SeqCst) {
                return Err(DomainError::NetworkFailed);
            }
            if self.hold.load(Ordering::SeqCst) {
                while !self.release.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            }
            self.resolved
                .lock()
                .unwrap()
                .extend(entry_ids.iter().map(|id| id.0.clone()));
            Ok(())
        })
    }
}

#[tokio::test]
async fn thl_b_prepare_returns_while_refresh_blocked() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(PrepareProbe::default());
    remote.hold.store(true, Ordering::SeqCst);
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), None);
    let items: Vec<(EntryId, Option<String>)> =
        (0..50).map(|i| (EntryId(format!("p-{i}")), None)).collect();

    // THC-B13: prepare awaits no I/O; it completes under the budget while the
    // link refresh blocks in the background.
    let started = std::time::Instant::now();
    let prepared = tokio::time::timeout(
        budget(Duration::from_secs(1)),
        svc.prepare_batch(&sid, &items),
    )
    .await;
    eprintln!(
        "thl_b_prepare_returns_while_refresh_blocked elapsed={:?}",
        started.elapsed()
    );
    prepared
        .expect("prepare_batch must not await the blocked link refresh")
        .unwrap();
    wait_until("the background refresh to start", || {
        remote.refresh_calls.load(Ordering::SeqCst) >= 1
    })
    .await;
    remote.release.store(true, Ordering::SeqCst);
    svc.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
    assert_eq!(
        remote.refresh_ids.lock().unwrap().len(),
        50,
        "the prepare refreshed exactly the batch misses"
    );
}

/// THC-B15: a failed prepare refresh is retried once while the ticket is live,
/// so waiting tiles never fan out into per-tile single-id batchGets.
#[tokio::test]
async fn thl_b_prepare_retries_refresh_once_before_tiles_self_refresh() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(PrepareProbe::default());
    remote.fail_first.store(true, Ordering::SeqCst);
    let svc = Arc::new(ThumbnailService::new(
        cap,
        session,
        Some(remote.clone()),
        None,
    ));
    let items: Vec<(EntryId, Option<String>)> =
        (0..12).map(|i| (EntryId(format!("r-{i}")), None)).collect();
    svc.prepare_batch(&sid, &items).await.unwrap();
    let acct = AccountScope::from("acct-1");
    let mut joins = Vec::new();
    for (id, _) in &items {
        let svc = Arc::clone(&svc);
        let acct = acct.clone();
        let id = id.clone();
        joins.push(tokio::spawn(async move {
            svc.fetch_thumbnail(&acct, &id, None, None).await
        }));
    }
    for join in joins {
        tokio::time::timeout(Duration::from_secs(5), join)
            .await
            .expect("fetch must settle within the prepare wait bound")
            .unwrap()
            .unwrap();
    }
    svc.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
    assert_eq!(
        remote.refresh_calls.load(Ordering::SeqCst),
        2,
        "one shared retry instead of a per-tile refresh storm"
    );
    assert_eq!(
        remote.self_refreshes.load(Ordering::SeqCst),
        0,
        "no tile self-refreshed after the shared retry succeeded"
    );
}

#[tokio::test]
async fn thl_b_disk_hit_not_blocked_by_pending_refresh() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(PrepareProbe::default());
    remote.hold.store(true, Ordering::SeqCst);
    let store = Arc::new(MemPersistentStore::default());
    store.seed("acct-1", "f-cached", Some("t1"), b"disk-bytes");
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), Some(store.clone()));
    let acct = AccountScope::from("acct-1");

    svc.prepare_batch(
        &sid,
        &[
            (EntryId("f-cached".into()), Some("t1".into())),
            (EntryId("f-cold".into()), Some("t1".into())),
        ],
    )
    .await
    .unwrap();
    wait_until("the background refresh to start", || {
        remote.refresh_calls.load(Ordering::SeqCst) >= 1
    })
    .await;

    // THC-B13: the disk-cached tile renders while the cold id's refresh is
    // still in flight.
    let got = tokio::time::timeout(
        Duration::from_secs(2),
        svc.fetch_thumbnail(&acct, &EntryId("f-cached".into()), Some("t1"), None),
    )
    .await
    .expect("a disk hit must not wait for the pending refresh")
    .unwrap();
    assert_eq!(got, b"disk-bytes");
    assert_eq!(remote.bytes_calls.load(Ordering::SeqCst), 0);

    remote.release.store(true, Ordering::SeqCst);
    svc.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
}

#[tokio::test]
async fn thl_b_fetch_waits_for_prepare_no_extra_batch_get() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(PrepareProbe::default());
    remote.hold.store(true, Ordering::SeqCst);
    let svc = Arc::new(ThumbnailService::new(
        cap,
        session,
        Some(remote.clone()),
        None,
    ));
    let items: Vec<(EntryId, Option<String>)> = (0..100)
        .map(|i| (EntryId(format!("w-{i}")), Some("t1".into())))
        .collect();
    svc.prepare_batch(&sid, &items).await.unwrap();
    wait_until("the prepare to reach the batch refresh", || {
        remote.refresh_calls.load(Ordering::SeqCst) >= 1
    })
    .await;

    let mut tasks = Vec::new();
    for i in 0..100 {
        let svc = svc.clone();
        let acct = AccountScope::from("acct-1");
        tasks.push(tokio::spawn(async move {
            svc.fetch_thumbnail(&acct, &EntryId(format!("w-{i}")), Some("t1"), None)
                .await
        }));
    }
    wait_until("the first fetch to register", || {
        svc.active_token_registrations("acct-1", "w-0") == 1
    })
    .await;
    remote.release.store(true, Ordering::SeqCst);

    for task in tasks {
        let result = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("fetches finish after the prepare settles")
            .unwrap();
        assert!(result.is_ok());
    }
    assert_eq!(
        remote.self_refreshes.load(Ordering::SeqCst),
        0,
        "a waited-for prepare costs no extra single-id batchGet"
    );
    assert_eq!(remote.refresh_calls.load(Ordering::SeqCst), 1);
    assert_eq!(remote.bytes_calls.load(Ordering::SeqCst), 100);
}

#[tokio::test(start_paused = true)]
async fn thl_b_prepare_wait_times_out() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(PrepareProbe::default());
    remote.hold.store(true, Ordering::SeqCst);
    let svc = Arc::new(ThumbnailService::new(
        cap,
        session,
        Some(remote.clone()),
        None,
    ));
    let acct = AccountScope::from("acct-1");
    svc.prepare_batch(&sid, &[(EntryId("p-timeout".into()), None)])
        .await
        .unwrap();
    wait_until("the background refresh to start", || {
        remote.refresh_calls.load(Ordering::SeqCst) >= 1
    })
    .await;

    let svc_task = svc.clone();
    let acct_task = acct.clone();
    let task = tokio::spawn(async move {
        svc_task
            .fetch_thumbnail(&acct_task, &EntryId("p-timeout".into()), None, None)
            .await
    });
    wait_until("the fetch to register", || {
        svc.active_token_registrations("acct-1", "p-timeout") == 1
    })
    .await;
    // The refresh stays held: after the 10 s bound the fetch self-refreshes.
    tokio::time::sleep(Duration::from_secs(11)).await;
    let result = tokio::time::timeout(Duration::from_secs(30), task)
        .await
        .expect("the fetch must give up waiting after PREPARE_WAIT_MAX")
        .unwrap();
    assert_eq!(result.unwrap(), b"png-p-timeout");
    assert_eq!(remote.self_refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(remote.bytes_calls.load(Ordering::SeqCst), 1);

    remote.release.store(true, Ordering::SeqCst);
    svc.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
}

#[tokio::test]
async fn thl_b_cancel_while_waiting_for_prepare() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(PrepareProbe::default());
    remote.hold.store(true, Ordering::SeqCst);
    let svc = Arc::new(ThumbnailService::new(
        cap,
        session,
        Some(remote.clone()),
        None,
    ));
    let acct = AccountScope::from("acct-1");
    svc.prepare_batch(&sid, &[(EntryId("p-cancel".into()), Some("t1".into()))])
        .await
        .unwrap();
    wait_until("the background refresh to start", || {
        remote.refresh_calls.load(Ordering::SeqCst) >= 1
    })
    .await;

    let token = ThumbnailCancelToken::default();
    let svc_task = svc.clone();
    let token_task = token.clone();
    let task = tokio::spawn(async move {
        svc_task
            .fetch_thumbnail(
                &acct,
                &EntryId("p-cancel".into()),
                Some("t1"),
                Some(&token_task),
            )
            .await
    });
    wait_until("the fetch to wait on the ticket", || {
        svc.active_token_registrations("acct-1", "p-cancel") == 1
    })
    .await;
    token.cancel();
    let result = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the cancelled fetch returns promptly")
        .unwrap();
    assert_eq!(result, Err(DomainError::Cancelled));
    assert_eq!(
        remote.bytes_calls.load(Ordering::SeqCst),
        0,
        "a fetch cancelled while waiting never reaches the CDN"
    );
    assert_eq!(svc.active_token_registrations("acct-1", "p-cancel"), 0);

    remote.release.store(true, Ordering::SeqCst);
    svc.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
}

#[tokio::test]
async fn thl_b_registered_but_not_refreshed_id_self_refreshes() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(PrepareProbe::default());
    remote.hold.store(true, Ordering::SeqCst);
    let store = Arc::new(MemPersistentStore::default());
    store.seed("acct-1", "r-a", Some("t1"), b"disk-a");
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), Some(store.clone()));
    let acct = AccountScope::from("acct-1");

    svc.prepare_batch(
        &sid,
        &[
            (EntryId("r-a".into()), Some("t1".into())),
            (EntryId("r-b".into()), Some("t1".into())),
        ],
    )
    .await
    .unwrap();
    wait_until("the prepare to publish its misses", || {
        remote.refresh_calls.load(Ordering::SeqCst) >= 1
    })
    .await;
    assert!(
        !remote.refresh_ids.lock().unwrap().contains("r-a"),
        "r-a was a disk hit: it is outside the refresh misses"
    );

    // TL-PR-7: r-a leaves the disk cache after the miss set was published. Its
    // fetch sees the ticket, finds the id outside the misses and goes straight
    // to the provider (self-refresh), without waiting on the held refresh.
    store.remove("acct-1", "r-a", Some("t1"));
    let got = tokio::time::timeout(
        Duration::from_secs(2),
        svc.fetch_thumbnail(&acct, &EntryId("r-a".into()), Some("t1"), None),
    )
    .await
    .expect("an id outside the misses is not blocked by the pending refresh")
    .unwrap();
    assert_eq!(got, b"png-r-a");
    assert_eq!(remote.self_refreshes.load(Ordering::SeqCst), 1);

    remote.release.store(true, Ordering::SeqCst);
    svc.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
}

// --- THC-B17 (plan thumb-scroll S4): per-chunk release, no batch barrier ----

/// Remote that resolves its ids chunk by chunk: chunk 1 lands at once, chunk 2
/// only after the test raises `release_chunk2`, and each chunk reports itself
/// through the port's `progress` sink as soon as its links are harvested.
#[derive(Default)]
struct ChunkedPrepareProbe {
    chunk_size: AtomicUsize,
    progressed: Mutex<Vec<Vec<String>>>,
    release_chunk2: AtomicBool,
    chunk2_resolved: AtomicBool,
    /// Tiles that reached the provider while the last chunk was still in flight.
    fetch_before_chunk_release: AtomicUsize,
}

impl ChunkedPrepareProbe {
    fn chunk_of(&self, total: usize) -> usize {
        let configured = self.chunk_size.load(Ordering::SeqCst);
        if configured == 0 { 100 } else { configured }.min(total.max(1))
    }
}

impl ThumbnailContentRemote for ChunkedPrepareProbe {
    fn known_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
        _size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, mypikpak_domain::settings::SecretText)>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
        _dead_url: &'a mypikpak_domain::settings::SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn thumbnail_bytes<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            if !self.chunk2_resolved.load(Ordering::SeqCst) {
                self.fetch_before_chunk_release
                    .fetch_add(1, Ordering::SeqCst);
            }
            Ok(format!("png-{}", entry_id.0).into_bytes())
        })
    }

    fn refresh_thumbnail_links_sized<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_ids: &'a [EntryId],
        _size: ThumbnailSize,
        progress: Option<LinkProgress>,
    ) -> DriveFuture<'a, ()> {
        let ids: Vec<String> = entry_ids.iter().map(|id| id.0.clone()).collect();
        Box::pin(async move {
            let edge = self.chunk_of(ids.len());
            let (first, second) = ids.split_at(edge.min(ids.len()));
            let report = |chunk: &[String]| {
                self.progressed.lock().unwrap().push(chunk.to_vec());
                if let Some(progress) = &progress {
                    let reported: Vec<EntryId> =
                        chunk.iter().map(|id| EntryId(id.clone())).collect();
                    progress(&reported);
                }
            };
            report(first);
            if !second.is_empty() {
                while !self.release_chunk2.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                self.chunk2_resolved.store(true, Ordering::SeqCst);
                report(second);
            }
            Ok(())
        })
    }
}

/// THC-B17: a tile whose chunk already landed is released before the last chunk
/// of the batch resolves (real time, so the 10 s bound cannot be the reason).
#[tokio::test]
async fn thl_e_tile_released_before_last_chunk() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(ChunkedPrepareProbe::default());
    remote.chunk_size.store(2, Ordering::SeqCst);
    let svc = Arc::new(ThumbnailService::new(
        cap,
        session,
        Some(remote.clone()),
        None,
    ));
    let items: Vec<(EntryId, Option<String>)> = (0..4)
        .map(|i| (EntryId(format!("c-{i}")), Some("t1".into())))
        .collect();
    svc.prepare_batch(&sid, &items).await.unwrap();
    wait_until("chunk 1 to be reported", || {
        !remote.progressed.lock().unwrap().is_empty()
    })
    .await;
    // Chunk 2 is still parked; the whole batch has NOT settled.
    assert!(!remote.chunk2_resolved.load(Ordering::SeqCst));

    let acct = AccountScope::from("acct-1");
    // c-0 is in the landed chunk, c-3 is in the pending chunk.
    let early = tokio::spawn({
        let svc = Arc::clone(&svc);
        let acct = acct.clone();
        async move {
            svc.fetch_thumbnail(&acct, &EntryId("c-0".into()), Some("t1"), None)
                .await
        }
    });
    let late = tokio::spawn({
        let svc = Arc::clone(&svc);
        async move {
            svc.fetch_thumbnail(&acct, &EntryId("c-3".into()), Some("t1"), None)
                .await
        }
    });

    let early_bytes = tokio::time::timeout(Duration::from_secs(3), early)
        .await
        .expect("a resolved chunk must release its tile before the batch settles")
        .unwrap()
        .unwrap();
    assert_eq!(early_bytes, b"png-c-0");
    assert!(
        !remote.chunk2_resolved.load(Ordering::SeqCst),
        "the early tile must have left while the last chunk was still in flight"
    );
    assert_eq!(
        remote.fetch_before_chunk_release.load(Ordering::SeqCst),
        1,
        "only the released chunk-1 tile reached the provider"
    );

    remote.release_chunk2.store(true, Ordering::SeqCst);
    let late_bytes = tokio::time::timeout(Duration::from_secs(3), late)
        .await
        .expect("the pending chunk releases its tile when it lands")
        .unwrap()
        .unwrap();
    assert_eq!(late_bytes, b"png-c-3");
    assert_eq!(remote.progressed.lock().unwrap().len(), 2);
    svc.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
}

/// THC-B13 + THC-B17: a refresh that reports no chunk leaves its ids in the
/// shrinkable set; the tiles still proceed the moment the prepare settles (the
/// sender drops), without waiting for the 10 s bound.
#[tokio::test]
async fn thl_e_unreported_id_released_when_prepare_settles() {
    let (cap, session, sid) = make_session("acct-1").await;
    // PrepareProbe overrides the non-sized port method, so the sized default
    // never invokes `progress`: its ids stay in the miss set until it settles.
    let remote = Arc::new(PrepareProbe::default());
    remote.hold.store(true, Ordering::SeqCst);
    let svc = Arc::new(ThumbnailService::new(
        cap,
        session,
        Some(remote.clone()),
        None,
    ));
    let acct = AccountScope::from("acct-1");
    svc.prepare_batch(&sid, &[(EntryId("u-1".into()), Some("t1".into()))])
        .await
        .unwrap();
    wait_until("the prepare to reach the refresh", || {
        remote.refresh_calls.load(Ordering::SeqCst) >= 1
    })
    .await;

    let task = {
        let svc = Arc::clone(&svc);
        let acct = acct.clone();
        tokio::spawn(async move {
            svc.fetch_thumbnail(&acct, &EntryId("u-1".into()), Some("t1"), None)
                .await
        })
    };
    wait_until("the fetch to register", || {
        svc.active_token_registrations("acct-1", "u-1") == 1
    })
    .await;
    // The refresh is parked and the id was never reported: the tile waits.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        remote.bytes_calls.load(Ordering::SeqCst),
        0,
        "an unreported id must not leave before the prepare settles"
    );

    remote.release.store(true, Ordering::SeqCst);
    let got = tokio::time::timeout(Duration::from_secs(3), task)
        .await
        .expect("the sender drop releases an id the refresh never reported")
        .unwrap();
    assert_eq!(got.unwrap(), b"png-u-1");
    assert_eq!(
        remote.bytes_calls.load(Ordering::SeqCst),
        1,
        "the tile reached the provider once, only after the prepare settled"
    );
    assert!(
        remote.resolved.lock().unwrap().contains("u-1"),
        "the settled refresh resolved the id"
    );
    svc.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
}
/// one phase line; a memory hit emits nothing.
#[tokio::test]
async fn diag2_prepare_and_remote_fetch_emit_phase_lines() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(CountingRemote::default());
    let lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink: Arc<dyn Fn(String) + Send + Sync> = {
        let lines = Arc::clone(&lines);
        Arc::new(move |line: String| lines.lock().unwrap().push(line))
    };
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), None).with_diag(sink);
    let acct = AccountScope::from("acct-1");
    let collected = |prefix: &str| -> Vec<String> {
        lines
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.starts_with(prefix))
            .cloned()
            .collect()
    };

    svc.prepare_batch(
        &sid,
        &[
            (EntryId("diag2-a".into()), None),
            (EntryId("diag2-b".into()), None),
        ],
    )
    .await
    .unwrap();
    svc.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");

    let prepare = collected("thumb prepare ");
    assert_eq!(prepare.len(), 1, "{:?}", lines.lock().unwrap());
    for token in [
        "ids=2",
        "misses=2",
        "probe_ms=",
        "refresh_ms=",
        "refresh=ok",
    ] {
        assert!(prepare[0].contains(token), "{}", prepare[0]);
    }

    svc.fetch_thumbnail(&acct, &EntryId("diag2-a".into()), None, None)
        .await
        .unwrap();
    let fetch = collected("thumb fetch ");
    assert_eq!(fetch.len(), 1, "{:?}", lines.lock().unwrap());
    for token in [
        "wait_prepare_ms=",
        "permit_wait_ms=",
        "remote_ms=",
        "outcome=ok",
    ] {
        assert!(fetch[0].contains(token), "{}", fetch[0]);
    }

    // A memory hit never reaches the remote, so it emits no fetch line.
    svc.fetch_thumbnail(&acct, &EntryId("diag2-a".into()), None, None)
        .await
        .unwrap();
    assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
    assert_eq!(collected("thumb fetch ").len(), 1);
}

/// COL-3g-4: the rendition size is part of every thumbnail cache key; a
/// SIZE_LARGE request never reads or writes the grid entries.
#[derive(Default)]
struct SizedRemote {
    bytes_calls: Mutex<Vec<(&'static str, String)>>,
    refreshes: Mutex<Vec<(&'static str, Vec<String>)>>,
}

impl ThumbnailContentRemote for SizedRemote {
    fn known_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
        _size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, mypikpak_domain::settings::SecretText)>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
        _dead_url: &'a mypikpak_domain::settings::SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn thumbnail_bytes<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        self.thumbnail_bytes_sized(account, entry_id, ThumbnailSize::Grid)
    }

    fn thumbnail_bytes_sized<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_id: &'a EntryId,
        size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<u8>> {
        let tag = match size {
            ThumbnailSize::Grid => "grid",
            ThumbnailSize::Large => "large",
        };
        let entry = entry_id.0.clone();
        Box::pin(async move {
            self.bytes_calls.lock().unwrap().push((tag, entry.clone()));
            Ok(format!("{tag}-{entry}").into_bytes())
        })
    }

    fn refresh_thumbnail_links<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_ids: &'a [EntryId],
    ) -> DriveFuture<'a, ()> {
        self.refresh_thumbnail_links_sized(account, entry_ids, ThumbnailSize::Grid, None)
    }

    fn refresh_thumbnail_links_sized<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_ids: &'a [EntryId],
        size: ThumbnailSize,
        _progress: Option<LinkProgress>,
    ) -> DriveFuture<'a, ()> {
        let tag = match size {
            ThumbnailSize::Grid => "grid",
            ThumbnailSize::Large => "large",
        };
        let ids: Vec<String> = entry_ids.iter().map(|id| id.0.clone()).collect();
        Box::pin(async move {
            self.refreshes.lock().unwrap().push((tag, ids));
            Ok(())
        })
    }
}

#[tokio::test]
async fn col3g_large_and_grid_sizes_use_separate_cache_keys() {
    let store = Arc::new(MemPersistentStore::default());
    let remote = Arc::new(SizedRemote::default());
    let (cap, session, sid) = make_session("acct-1").await;
    let svc = ThumbnailService::new(
        cap,
        session,
        Some(remote.clone() as Arc<dyn ThumbnailContentRemote>),
        Some(store.clone()),
    );
    let acct = AccountScope::from("acct-1");
    let entry = EntryId("s-1".into());

    let grid = svc
        .fetch_thumbnail(&acct, &entry, Some("t1"), None)
        .await
        .unwrap();
    assert_eq!(grid, b"grid-s-1");
    let large = svc
        .fetch_thumbnail_sized(&acct, &entry, Some("t1"), None, ThumbnailSize::Large)
        .await
        .unwrap();
    assert_eq!(
        large, b"large-s-1",
        "a large fetch must not hit the grid memory entry"
    );
    wait_for_disk_write(&store, "acct-1", "s-1", Some("t1")).await;
    wait_until("the large disk write", || {
        ThumbnailCacheStore::contains(&*store, "acct-1", "s-1", Some("t1"), ThumbnailSize::Large)
    })
    .await;
    assert_eq!(
        store
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|((_, id, _, _), _)| id == "s-1")
            .count(),
        2,
        "one disk entry per rendition size"
    );

    // Both renditions are now cache hits for the same service instance.
    let hits_before = remote.bytes_calls.lock().unwrap().len();
    svc.fetch_thumbnail(&acct, &entry, Some("t1"), None)
        .await
        .unwrap();
    svc.fetch_thumbnail_sized(&acct, &entry, Some("t1"), None, ThumbnailSize::Large)
        .await
        .unwrap();
    assert_eq!(remote.bytes_calls.lock().unwrap().len(), hits_before);

    // Background prepares are keyed per size as well: a live grid prepare
    // does not absorb the large prepare for the same id.
    svc.prepare_batch_sized(&sid, &[(EntryId("s-2".into()), None)], ThumbnailSize::Grid)
        .await
        .unwrap();
    svc.prepare_batch_sized(&sid, &[(EntryId("s-2".into()), None)], ThumbnailSize::Large)
        .await
        .unwrap();
    svc.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
    let refreshes = remote.refreshes.lock().unwrap();
    assert!(
        refreshes
            .iter()
            .any(|(tag, ids)| *tag == "grid" && ids.contains(&"s-2".to_owned())),
        "grid prepare refreshed via DRV-05: {refreshes:?}"
    );
    assert!(
        refreshes
            .iter()
            .any(|(tag, ids)| *tag == "large" && ids.contains(&"s-2".to_owned())),
        "large prepare refreshed independently: {refreshes:?}"
    );
}

/// THC-B19: the CDN leg of a fetch that refuses the rendition.
#[derive(Default)]
struct UnreadableRemote {
    calls: AtomicUsize,
}

impl ThumbnailContentRemote for UnreadableRemote {
    fn known_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
        _size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, mypikpak_domain::settings::SecretText)>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
        _dead_url: &'a mypikpak_domain::settings::SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn thumbnail_bytes<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(DomainError::SourceUnreadable)
        })
    }
}

/// THC-B19 fake of the narrow original port. It mirrors the desktop gate (the
/// indexed category and the declared size are checked against the budget) and
/// counts the body reads it actually allowed.
#[derive(Default)]
struct GatedFallback {
    index: Mutex<HashMap<String, (EntryCategory, u64)>>,
    asked: Mutex<Vec<String>>,
    body_reads: AtomicUsize,
}

impl GatedFallback {
    fn with(entries: &[(&str, EntryCategory, u64)]) -> Self {
        Self {
            index: Mutex::new(
                entries
                    .iter()
                    .map(|(id, category, size)| ((*id).to_owned(), (*category, *size)))
                    .collect(),
            ),
            asked: Mutex::new(Vec::new()),
            body_reads: AtomicUsize::new(0),
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    fn body_reads(&self) -> usize {
        self.body_reads.load(Ordering::SeqCst)
    }
}

impl ThumbnailOriginalFallback for GatedFallback {
    fn original_image<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry: &'a EntryId,
        max_bytes: usize,
    ) -> mypikpak_core::drive::DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(entry.0.clone());
            let Some((category, size)) = self.index.lock().unwrap().get(&entry.0).copied() else {
                return Err(DomainError::SourceUnreadable);
            };
            if category != EntryCategory::Image || size > max_bytes as u64 {
                return Err(DomainError::SourceUnreadable);
            }
            self.body_reads.fetch_add(1, Ordering::SeqCst);
            Ok(format!("original-{}", entry.0).into_bytes())
        })
    }
}

/// A fallback whose own read fails (no link, a dead body, an empty answer).
#[derive(Default)]
struct FailingFallback {
    calls: AtomicUsize,
}

impl ThumbnailOriginalFallback for FailingFallback {
    fn original_image<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry: &'a EntryId,
        _max_bytes: usize,
    ) -> mypikpak_core::drive::DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(DomainError::NetworkFailed)
        })
    }
}

const B19_WAIT: Duration = Duration::from_secs(10);

/// THC-B09a: every leg of a fetch is bounded, so a stalled fake can never hang
/// the suite.
async fn b19_settled<T>(what: &str, fut: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(B19_WAIT, fut)
        .await
        .unwrap_or_else(|_| panic!("{what} did not settle in time"))
}

#[tokio::test]
async fn thc_b19_unreadable_small_image_uses_original_and_caches() {
    let (cap, session, _sid) = make_session("acct-1").await;
    let remote = Arc::new(UnreadableRemote::default());
    let fallback = Arc::new(GatedFallback::with(&[(
        "small.jpg",
        EntryCategory::Image,
        200_640,
    )]));
    let store = Arc::new(MemPersistentStore::default());
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), Some(store.clone()))
        .with_original_fallback(Some(fallback.clone()));
    let acct = AccountScope::from("acct-1");
    let entry = EntryId("small.jpg".into());

    let got = b19_settled(
        "the first grid fetch",
        svc.fetch_thumbnail(&acct, &entry, Some("t1"), None),
    )
    .await
    .unwrap();
    assert_eq!(got, b"original-small.jpg");
    assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
    assert_eq!(fallback.body_reads(), 1);

    // The same service answers the next visit from its memory LRU.
    let again = b19_settled(
        "the second grid fetch",
        svc.fetch_thumbnail(&acct, &entry, Some("t1"), None),
    )
    .await
    .unwrap();
    assert_eq!(again, got);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
    assert_eq!(fallback.body_reads(), 1);

    // The fallback bytes were stored under this entry's own key, so a restarted
    // service (empty memory LRU) is a pure cache hit: no remote, no fallback.
    wait_for_disk_write(&store, "acct-1", "small.jpg", Some("t1")).await;
    let (cap2, session2, _sid2) = make_session("acct-1").await;
    let remote2 = Arc::new(UnreadableRemote::default());
    let fallback2 = Arc::new(GatedFallback::with(&[(
        "small.jpg",
        EntryCategory::Image,
        200_640,
    )]));
    let svc2 = ThumbnailService::new(cap2, session2, Some(remote2.clone()), Some(store.clone()))
        .with_original_fallback(Some(fallback2.clone()));
    let restarted = b19_settled(
        "the restarted fetch",
        svc2.fetch_thumbnail(&acct, &entry, Some("t1"), None),
    )
    .await
    .unwrap();
    assert_eq!(restarted, b"original-small.jpg");
    assert_eq!(remote2.calls.load(Ordering::SeqCst), 0);
    assert_eq!(fallback2.body_reads(), 0);
}

#[tokio::test]
async fn thc_b19_never_falls_back_for_video_or_large_image() {
    let (cap, session, _sid) = make_session("acct-1").await;
    let remote = Arc::new(UnreadableRemote::default());
    let fallback = Arc::new(GatedFallback::with(&[
        ("clip.mp4", EntryCategory::Video, 1024),
        ("huge.jpg", EntryCategory::Image, 5 * 1024 * 1024),
    ]));
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), None)
        .with_original_fallback(Some(fallback.clone() as Arc<dyn ThumbnailOriginalFallback>));
    let acct = AccountScope::from("acct-1");

    for id in ["clip.mp4", "huge.jpg"] {
        let outcome = b19_settled(
            "an unreadable rendition",
            svc.fetch_thumbnail(&acct, &EntryId(id.into()), Some("t1"), None),
        )
        .await;
        assert_eq!(
            outcome.unwrap_err(),
            DomainError::SourceUnreadable,
            "{id} keeps the original error"
        );
    }
    // Both ids were offered to the port and refused by its gate: a video never
    // reaches the original read, and a 5 MiB declared size never pulls a body.
    assert_eq!(
        fallback.asked(),
        vec!["clip.mp4".to_owned(), "huge.jpg".to_owned()]
    );
    assert_eq!(fallback.body_reads(), 0);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn thc_b19_fallback_failure_keeps_source_unreadable() {
    let (cap, session, _sid) = make_session("acct-1").await;
    let remote = Arc::new(UnreadableRemote::default());
    let fallback = Arc::new(FailingFallback::default());
    let store = Arc::new(MemPersistentStore::default());
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), Some(store.clone()))
        .with_original_fallback(Some(fallback.clone()));
    let acct = AccountScope::from("acct-1");
    let entry = EntryId("gone.jpg".into());

    let outcome = b19_settled(
        "the failing fallback fetch",
        svc.fetch_thumbnail(&acct, &entry, Some("t1"), None),
    )
    .await;
    assert_eq!(outcome.unwrap_err(), DomainError::SourceUnreadable);
    // One fallback attempt per worker run, nothing cached behind it.
    assert_eq!(fallback.calls.load(Ordering::SeqCst), 1);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
    assert!(!store.contains("acct-1", "gone.jpg", Some("t1"), ThumbnailSize::Grid));

    // A second visit is a new run: one remote leg, one fallback leg, so the
    // failure cannot stack into a retry loop inside a single fetch.
    let again = b19_settled(
        "the repeat failing fallback fetch",
        svc.fetch_thumbnail(&acct, &entry, Some("t1"), None),
    )
    .await;
    assert_eq!(again.unwrap_err(), DomainError::SourceUnreadable);
    assert_eq!(fallback.calls.load(Ordering::SeqCst), 2);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 2);
    assert!(!store.contains("acct-1", "gone.jpg", Some("t1"), ThumbnailSize::Grid));
}

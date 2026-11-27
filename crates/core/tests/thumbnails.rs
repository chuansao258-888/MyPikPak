mod search_common;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{
    capability::CapabilityService,
    drive::{DriveFuture, ThumbnailContentRemote},
    search::{IndexPatch, IndexedEntry},
    session::SessionService,
    thumbnails::{ThumbnailCacheStore, ThumbnailService},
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
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    started: Notify,
    release: Notify,
    hold: AtomicBool,
    dropped_while_waiting: AtomicUsize,
}

impl ThumbnailContentRemote for CountingRemote {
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

type CacheMap = HashMap<(String, String, Option<String>), Vec<u8>>;

#[derive(Default)]
struct MemPersistentStore(Mutex<CacheMap>);

impl ThumbnailCacheStore for MemPersistentStore {
    fn get(&self, account_id: &str, entry_id: &str, modified_at: Option<&str>) -> Option<Vec<u8>> {
        self.0
            .lock()
            .unwrap()
            .get(&(
                account_id.to_owned(),
                entry_id.to_owned(),
                modified_at.map(str::to_owned),
            ))
            .cloned()
    }
    fn contains(&self, account_id: &str, entry_id: &str, modified_at: Option<&str>) -> bool {
        self.0.lock().unwrap().contains_key(&(
            account_id.to_owned(),
            entry_id.to_owned(),
            modified_at.map(str::to_owned),
        ))
    }
    fn put(&self, account_id: &str, entry_id: &str, modified_at: Option<&str>, bytes: &[u8]) {
        self.0.lock().unwrap().insert(
            (
                account_id.to_owned(),
                entry_id.to_owned(),
                modified_at.map(str::to_owned),
            ),
            bytes.to_vec(),
        );
    }
    fn clear_account(&self, account_id: &str) -> Result<u64, DomainError> {
        let mut map = self.0.lock().unwrap();
        let mut freed = 0u64;
        map.retain(|(acct, _, _), v| {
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
            .filter(|((acct, _, _), _)| acct == account_id)
            .map(|(_, v)| v.len() as u64)
            .sum()
    }
}

#[tokio::test]
async fn concurrency_is_capped_at_8() {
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
    for i in 0..20 {
        let svc = svc.clone();
        handles.push(tokio::spawn(async move {
            let acct = AccountScope::from("acct-1");
            svc.fetch_thumbnail(&acct, &EntryId(format!("f-{i}")), Some("t1"), None)
                .await
        }));
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(remote.max_in_flight.load(Ordering::SeqCst), 8);
    remote.hold.store(false, Ordering::SeqCst);
    remote.release.notify_waiters();
    for h in handles {
        assert!(h.await.unwrap().is_ok());
    }
    assert!(remote.max_in_flight.load(Ordering::SeqCst) <= 8);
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

    let remote2 = Arc::new(CountingRemote::default());
    let (cap2, session2, sid2) = make_session("acct-1").await;
    let svc2 = ThumbnailService::new(cap2, session2, Some(remote2.clone()), Some(store));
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

    assert!(svc2.cache_bytes_for_session(&sid2).unwrap() > 0);
    svc2.clear_account_for_session(&sid2).unwrap();
    assert_eq!(svc2.cache_bytes_for_session(&sid2).unwrap(), 0);
}

#[tokio::test]
async fn cancelled_row_aborts_in_flight_fetch() {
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
    assert_eq!(remote.dropped_while_waiting.load(Ordering::SeqCst), 1);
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
            entry_id: "doc-1".into(),
            parent_id: Some("folder-a".into()),
            display_name: "notes.txt".into(),
            folded_name: "notes.txt".into(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Doc,
            size_bytes: Some(10),
            modified_at_ms: Some(1000),
            created_at_ms: None,
            starred: false,
            shared: None,
            uploaded: None,
        }),
        IndexPatch::Upsert(IndexedEntry {
            entry_id: "img-1".into(),
            parent_id: Some("folder-a".into()),
            display_name: "1.jpg".into(),
            folded_name: "1.jpg".into(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Image,
            size_bytes: Some(100),
            modified_at_ms: Some(2000),
            created_at_ms: None,
            starred: false,
            shared: None,
            uploaded: None,
        }),
        IndexPatch::Upsert(IndexedEntry {
            entry_id: "vid-1".into(),
            parent_id: Some("folder-a".into()),
            display_name: "2.mp4".into(),
            folded_name: "2.mp4".into(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Video,
            size_bytes: Some(200),
            modified_at_ms: Some(3000),
            created_at_ms: None,
            starred: false,
            shared: None,
            uploaded: None,
        }),
        IndexPatch::Upsert(IndexedEntry {
            entry_id: "img-2".into(),
            parent_id: Some("folder-a".into()),
            display_name: "3.png".into(),
            folded_name: "3.png".into(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Image,
            size_bytes: Some(300),
            modified_at_ms: Some(4000),
            created_at_ms: None,
            starred: false,
            shared: None,
            uploaded: None,
        }),
        IndexPatch::Upsert(IndexedEntry {
            entry_id: "img-3".into(),
            parent_id: Some("folder-a".into()),
            display_name: "4.png".into(),
            folded_name: "4.png".into(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Image,
            size_bytes: Some(400),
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

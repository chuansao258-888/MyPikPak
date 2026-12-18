#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "transfer_common.rs"]
mod common;

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

use common::{FakeFs, Fixture, MemStore, TestClock, view_of};
use mypikpak_core::transfers::{
    ControlAction, Destination, TransferService,
    ports::{Clock, TransferFuture, TransferRemote, TransferStore},
    state::{
        MAX_BURST_BYTES, MAX_GLOBAL_DOWNLOAD_CONNECTIONS, MAX_SEGMENT_RETRIES,
        SEGMENT_THRESHOLD_BYTES, SEGMENTS_PER_FILE,
    },
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
    session::AccountScope,
    transfers::{
        ChunkFuture, ChunkSource, DownloadSource, DownloadSourceKind, DownloadSourceToken,
        DownloadStream, FolderPage, PrivatePath, TransferState,
    },
};
use tokio::sync::Notify;

struct SegmentedChunkSource {
    pos: u64,
    end: u64,
    chunk_size: u64,
    pause_at: Option<(u64, Arc<Notify>, Arc<Notify>)>,
}

impl ChunkSource for SegmentedChunkSource {
    fn next_chunk<'a>(&'a mut self, max_len: u64) -> ChunkFuture<'a> {
        Box::pin(async move {
            if self.pos >= self.end {
                return Ok(None);
            }
            if self
                .pause_at
                .as_ref()
                .is_some_and(|(threshold, _, _)| self.pos >= *threshold)
            {
                let (_, entered, release) = self.pause_at.take().unwrap();
                entered.notify_one();
                release.notified().await;
            }
            let len = max_len.min(self.chunk_size).min(self.end - self.pos) as usize;
            self.pos += len as u64;
            Ok(Some(vec![0x5a_u8; len]))
        })
    }
}

#[derive(Clone, Copy)]
enum Mode {
    RangeSupported,
    RangeUnsupported,
    FailSegmentOnce,
    FailSegmentAlways,
    SlowPauseOnSeg1,
}

struct SegmentedRemote {
    mode: Mode,
    size: u64,
    open_log: Mutex<Vec<(u64, u64)>>,
    active_opens: AtomicUsize,
    max_active_opens: AtomicUsize,
    failed_once: AtomicBool,
    seg1_entered: Arc<Notify>,
    seg1_release: Arc<Notify>,
    clock: Arc<TestClock>,
}

impl SegmentedRemote {
    fn new(mode: Mode, size: u64, clock: Arc<TestClock>) -> Arc<Self> {
        Arc::new(Self {
            mode,
            size,
            open_log: Mutex::new(Vec::new()),
            active_opens: AtomicUsize::new(0),
            max_active_opens: AtomicUsize::new(0),
            failed_once: AtomicBool::new(false),
            seg1_entered: Arc::new(Notify::new()),
            seg1_release: Arc::new(Notify::new()),
            clock,
        })
    }

    fn opens(&self) -> Vec<(u64, u64)> {
        self.open_log.lock().unwrap().clone()
    }
}

impl TransferRemote for SegmentedRemote {
    fn resolve_source<'a>(
        &'a self,
        _account: &'a AccountScope,
        _id: &'a EntryId,
    ) -> TransferFuture<'a, DownloadSource> {
        let size = self.size;
        let expires = self.clock.now_ms() + 600_000;
        Box::pin(async move {
            Ok(DownloadSource {
                kind: DownloadSourceKind::File,
                name: "big.bin".into(),
                category: EntryCategory::Other,
                token: Some(DownloadSourceToken("tok".into())),
                size_bytes: Some(size),
                identity: "id-big".into(),
                expires_at_ms: expires,
            })
        })
    }

    fn open_stream<'a>(
        &'a self,
        _account: &'a AccountScope,
        _token: &'a DownloadSourceToken,
        offset: u64,
        max_len: u64,
    ) -> TransferFuture<'a, DownloadStream> {
        let cur = self.active_opens.fetch_add(1, Relaxed) + 1;
        self.max_active_opens.fetch_max(cur, Relaxed);
        self.open_log.lock().unwrap().push((offset, max_len));
        let total = self.size;
        let mode = self.mode;
        Box::pin(async move {
            self.active_opens.fetch_sub(1, Relaxed);
            if matches!(mode, Mode::FailSegmentAlways) && offset > 0 {
                return Err(DomainError::NetworkFailed);
            }
            if matches!(mode, Mode::FailSegmentOnce)
                && offset > 0
                && !self.failed_once.swap(true, Relaxed)
            {
                return Err(DomainError::NetworkFailed);
            }
            if matches!(mode, Mode::RangeUnsupported) {
                return Ok(DownloadStream {
                    start: 0,
                    end: total,
                    total,
                    identity: "id-big".into(),
                    chunks: Box::new(SegmentedChunkSource {
                        pos: 0,
                        end: total,
                        chunk_size: 64 * 1024,
                        pause_at: None,
                    }),
                });
            }
            let end = (offset + max_len).min(total);
            let pause_at =
                if matches!(mode, Mode::SlowPauseOnSeg1) && offset > 0 && offset < total / 2 {
                    Some((
                        offset + 64 * 1024,
                        Arc::clone(&self.seg1_entered),
                        Arc::clone(&self.seg1_release),
                    ))
                } else {
                    None
                };
            Ok(DownloadStream {
                start: offset,
                end,
                total,
                identity: "id-big".into(),
                chunks: Box::new(SegmentedChunkSource {
                    pos: offset,
                    end,
                    chunk_size: 64 * 1024,
                    pause_at,
                }),
            })
        })
    }

    fn list_folder_children<'a>(
        &'a self,
        _account: &'a AccountScope,
        _id: &'a EntryId,
        _cursor: Option<&'a str>,
    ) -> TransferFuture<'a, FolderPage> {
        Box::pin(async {
            Ok(FolderPage {
                items: Vec::new(),
                next_cursor: None,
            })
        })
    }
}

async fn setup_service(
    remote: Arc<SegmentedRemote>,
    store: Arc<MemStore>,
    fs: Arc<FakeFs>,
    clock: Arc<TestClock>,
    rate_limit: u64,
) -> (Arc<TransferService>, String) {
    let fixture = Fixture::build(true, true, clock.clone(), rate_limit);
    let sid = fixture.login("synthetic-a").await;
    let service = TransferService::new(
        fixture.capability,
        fixture.session,
        Some(remote),
        Some(store),
        fs,
        clock,
        rate_limit,
    );
    (service, sid)
}

#[tokio::test]
async fn segmented_download_splits_large_file_with_bounded_concurrency_and_clears_segments() {
    let clock = TestClock::auto();
    let remote = SegmentedRemote::new(Mode::RangeSupported, SEGMENT_THRESHOLD_BYTES, clock.clone());
    let store = Arc::new(MemStore::default());
    let fs = Arc::new(FakeFs::default());
    let (service, sid) = setup_service(remote.clone(), store.clone(), fs.clone(), clock, 0).await;

    let outcome = service
        .enqueue_download(
            &sid,
            "req-seg-1",
            vec![EntryId("big".into())],
            Destination {
                label: "下载".into(),
                path: PrivatePath("dest".into()),
                key: "k".into(),
            },
        )
        .await
        .unwrap();
    let id = outcome.accepted_transfer_ids[0].clone();
    loop {
        let snap = service.snapshot(&sid).await.unwrap();
        let view = view_of(&snap, &id);
        if view.state == TransferState::Completed {
            assert_eq!(view.transferred_bytes, SEGMENT_THRESHOLD_BYTES);
            break;
        }
        assert_ne!(view.state, TransferState::Failed);
        tokio::task::yield_now().await;
    }
    let opens = remote.opens();
    assert_eq!(opens.len(), SEGMENTS_PER_FILE);
    assert!(remote.max_active_opens.load(Relaxed) <= MAX_GLOBAL_DOWNLOAD_CONNECTIONS);
    assert!(store.load_segments(&id).unwrap().is_empty());
}

#[tokio::test]
async fn range_unsupported_200_full_body_falls_back_to_single_connection() {
    let clock = TestClock::auto();
    let remote = SegmentedRemote::new(
        Mode::RangeUnsupported,
        SEGMENT_THRESHOLD_BYTES,
        clock.clone(),
    );
    let store = Arc::new(MemStore::default());
    let fs = Arc::new(FakeFs::default());
    let (service, sid) = setup_service(remote.clone(), store.clone(), fs.clone(), clock, 0).await;

    let outcome = service
        .enqueue_download(
            &sid,
            "req-200",
            vec![EntryId("big".into())],
            Destination {
                label: "下载".into(),
                path: PrivatePath("dest".into()),
                key: "k".into(),
            },
        )
        .await
        .unwrap();
    let id = outcome.accepted_transfer_ids[0].clone();
    loop {
        let snap = service.snapshot(&sid).await.unwrap();
        let view = view_of(&snap, &id);
        if view.state == TransferState::Completed {
            assert_eq!(view.transferred_bytes, SEGMENT_THRESHOLD_BYTES);
            break;
        }
        assert_ne!(view.state, TransferState::Failed);
        tokio::task::yield_now().await;
    }
    assert_eq!(remote.opens().len(), 1);
}

#[tokio::test]
async fn failing_segment_retries_and_completes_without_restarting_siblings() {
    let clock = TestClock::auto();
    let remote = SegmentedRemote::new(
        Mode::FailSegmentOnce,
        SEGMENT_THRESHOLD_BYTES,
        clock.clone(),
    );
    let store = Arc::new(MemStore::default());
    let fs = Arc::new(FakeFs::default());
    let (service, sid) = setup_service(remote.clone(), store.clone(), fs.clone(), clock, 0).await;

    let outcome = service
        .enqueue_download(
            &sid,
            "req-retry-seg",
            vec![EntryId("big".into())],
            Destination {
                label: "下载".into(),
                path: PrivatePath("dest".into()),
                key: "k".into(),
            },
        )
        .await
        .unwrap();
    let id = outcome.accepted_transfer_ids[0].clone();
    loop {
        let snap = service.snapshot(&sid).await.unwrap();
        let view = view_of(&snap, &id);
        if view.state == TransferState::Completed {
            assert_eq!(view.transferred_bytes, SEGMENT_THRESHOLD_BYTES);
            break;
        }
        assert_ne!(view.state, TransferState::Failed);
        tokio::task::yield_now().await;
    }
    assert_eq!(remote.opens().len(), SEGMENTS_PER_FILE + 1);
}

#[tokio::test]
async fn pause_and_restart_resumes_each_segment_from_persisted_checkpoint() {
    let clock = TestClock::auto();
    let remote = SegmentedRemote::new(
        Mode::SlowPauseOnSeg1,
        SEGMENT_THRESHOLD_BYTES,
        clock.clone(),
    );
    let store = Arc::new(MemStore::default());
    let fs = Arc::new(FakeFs::default());
    let (service, sid) =
        setup_service(remote.clone(), store.clone(), fs.clone(), clock.clone(), 0).await;

    let outcome = service
        .enqueue_download(
            &sid,
            "req-pause-seg",
            vec![EntryId("big".into())],
            Destination {
                label: "下载".into(),
                path: PrivatePath("dest".into()),
                key: "k".into(),
            },
        )
        .await
        .unwrap();
    let id = outcome.accepted_transfer_ids[0].clone();
    remote.seg1_entered.notified().await;
    service
        .control(&sid, ControlAction::Pause, vec![id.clone()])
        .await
        .unwrap();
    remote.seg1_release.notify_waiters();
    loop {
        let snap = service.snapshot(&sid).await.unwrap();
        if view_of(&snap, &id).state == TransferState::Paused {
            break;
        }
        tokio::task::yield_now().await;
    }
    let saved_segs = store.load_segments(&id).unwrap();
    assert_eq!(saved_segs.len(), SEGMENTS_PER_FILE);
    assert!(saved_segs.iter().any(|s| s.downloaded_bytes > 0));

    // Simulate restart by constructing a new TransferService over the same store & fs
    let remote2 =
        SegmentedRemote::new(Mode::RangeSupported, SEGMENT_THRESHOLD_BYTES, clock.clone());
    let (service2, sid2) =
        setup_service(remote2.clone(), store.clone(), fs.clone(), clock, 0).await;
    let _ = service2.snapshot(&sid2).await.unwrap();
    service2
        .control(&sid2, ControlAction::Resume, vec![id.clone()])
        .await
        .unwrap();
    loop {
        let snap = service2.snapshot(&sid2).await.unwrap();
        let view = view_of(&snap, &id);
        if view.state == TransferState::Completed {
            assert_eq!(view.transferred_bytes, SEGMENT_THRESHOLD_BYTES);
            break;
        }
        assert_ne!(view.state, TransferState::Failed);
        tokio::task::yield_now().await;
    }
    // Resumed segments only requested remaining bytes from their saved checkpoints
    assert!(!remote2.opens().is_empty());
    assert!(remote2.opens().iter().all(|(off, _)| *off > 0));
}

#[tokio::test]
async fn shared_rate_limiter_enforces_rate_across_all_concurrent_segments() {
    let clock = TestClock::manual();
    let start_ms = clock.now_ms();
    let remote = SegmentedRemote::new(Mode::RangeSupported, SEGMENT_THRESHOLD_BYTES, clock.clone());
    let store = Arc::new(MemStore::default());
    let fs = Arc::new(FakeFs::default());
    let rate_bytes_per_sec = 4 * 1024 * 1024_u64;
    let (service, sid) = setup_service(
        remote.clone(),
        store.clone(),
        fs.clone(),
        clock.clone(),
        rate_bytes_per_sec,
    )
    .await;

    let outcome = service
        .enqueue_download(
            &sid,
            "req-rate-seg",
            vec![EntryId("big".into())],
            Destination {
                label: "下载".into(),
                path: PrivatePath("dest".into()),
                key: "k".into(),
            },
        )
        .await
        .unwrap();
    let id = outcome.accepted_transfer_ids[0].clone();
    for _ in 0..2000 {
        let snap = service.snapshot(&sid).await.unwrap();
        if view_of(&snap, &id).state == TransferState::Completed {
            break;
        }
        clock.advance(50);
        tokio::task::yield_now().await;
    }
    let snap = service.snapshot(&sid).await.unwrap();
    assert_eq!(view_of(&snap, &id).state, TransferState::Completed);
    let elapsed_ms = clock.now_ms() - start_ms;
    let initial_burst = rate_bytes_per_sec.min(MAX_BURST_BYTES);
    let expected_min_ms = (SEGMENT_THRESHOLD_BYTES - initial_burst) * 1000 / rate_bytes_per_sec;
    assert!(
        elapsed_ms >= expected_min_ms,
        "elapsed {elapsed_ms} ms must be >= expected {expected_min_ms} ms"
    );
}

/// UPL-PR-3: the download segment retry budget stays at MAX_SEGMENT_RETRIES=3
/// (uploads got their own UPLOAD_PART_MAX_RETRIES); every permanently failing
/// segment gets exactly its initial open plus three retries.
#[tokio::test]
async fn upl_pr3_download_segment_retries_unchanged() {
    assert_eq!(MAX_SEGMENT_RETRIES, 3);
    let clock = TestClock::auto();
    let remote = SegmentedRemote::new(
        Mode::FailSegmentAlways,
        SEGMENT_THRESHOLD_BYTES,
        clock.clone(),
    );
    let store = Arc::new(MemStore::default());
    let fs = Arc::new(FakeFs::default());
    let (service, sid) = setup_service(remote.clone(), store.clone(), fs.clone(), clock, 0).await;
    let outcome = service
        .enqueue_download(
            &sid,
            "req-pr3",
            vec![EntryId("big".into())],
            Destination {
                label: "下载".into(),
                path: PrivatePath("dest".into()),
                key: "k".into(),
            },
        )
        .await
        .unwrap();
    let id = outcome.accepted_transfer_ids[0].clone();
    loop {
        let snap = service.snapshot(&sid).await.unwrap();
        let view = view_of(&snap, &id);
        if view.state == TransferState::Failed {
            assert_eq!(view.error_code.as_deref(), Some("network_failed"));
            break;
        }
        assert_ne!(view.state, TransferState::Completed);
        tokio::task::yield_now().await;
    }
    let opens = remote.opens();
    let failing: Vec<_> = opens.iter().filter(|(offset, _)| *offset > 0).collect();
    assert_eq!(
        failing.len(),
        (SEGMENTS_PER_FILE - 1) * (1 + MAX_SEGMENT_RETRIES as usize),
        "each non-zero segment opens once and retries exactly MAX_SEGMENT_RETRIES times"
    );
}

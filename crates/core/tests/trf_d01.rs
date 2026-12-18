#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-D01 (audit #4): a content-stream open that never resolves must not keep
//! a download in `Pausing`, because the scheduler slot stays held.

#[path = "transfer_common.rs"]
mod common;

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use common::{FakeFs, Fixture, MemStore, TestClock};
use mypikpak_core::transfers::{
    ControlAction, Destination, TransferService, TransferTaskView,
    ports::{Clock, TransferFileSystem, TransferFuture, TransferRemote, TransferStore},
    state::SEGMENT_THRESHOLD_BYTES,
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
    session::AccountScope,
    transfers::{
        ChunkFuture, ChunkSource, DownloadSource, DownloadSourceKind, DownloadSourceToken,
        DownloadStream, FolderPage, PrivatePath, TransferId, TransferState,
    },
};
use tokio::sync::Notify;

const ACCOUNT: &str = "synthetic-a";
const SMALL: u64 = 1_024;
const WAIT: Duration = Duration::from_secs(20);

fn destination() -> Destination {
    Destination {
        label: "下载".into(),
        path: PrivatePath("synthetic-destination".into()),
        key: "grant-synthetic".into(),
    }
}

/// Streams bytes from `position` to `end`.
struct StallChunks {
    position: u64,
    end: u64,
}

impl ChunkSource for StallChunks {
    fn next_chunk<'a>(&'a mut self, max_len: u64) -> ChunkFuture<'a> {
        Box::pin(async move {
            if self.position >= self.end {
                return Ok(None);
            }
            let len = max_len.min(self.end - self.position).min(64 * 1024) as usize;
            self.position += len as u64;
            Ok(Some(vec![0x5a_u8; len]))
        })
    }
}

/// A remote whose `open_stream` can park forever: the server accepts the
/// request and never answers.
struct StallRemote {
    clock: Arc<TestClock>,
    totals: Mutex<HashMap<String, u64>>,
    /// Entries whose every open parks.
    stalled: Mutex<HashSet<String>>,
    /// Entries whose opens above offset 0 park (later segments).
    stalled_later: Mutex<HashSet<String>>,
    park: Arc<Notify>,
    parked: Arc<Notify>,
    parked_count: AtomicUsize,
    opens: AtomicUsize,
}

impl StallRemote {
    fn new(clock: Arc<TestClock>) -> Arc<Self> {
        Arc::new(Self {
            clock,
            totals: Mutex::default(),
            stalled: Mutex::default(),
            stalled_later: Mutex::default(),
            park: Arc::new(Notify::new()),
            parked: Arc::new(Notify::new()),
            parked_count: AtomicUsize::new(0),
            opens: AtomicUsize::new(0),
        })
    }

    fn add(&self, id: &str, total: u64) {
        self.totals.lock().unwrap().insert(id.into(), total);
    }

    fn stall(&self, id: &str) {
        self.stalled.lock().unwrap().insert(id.into());
    }

    fn stall_later(&self, id: &str) {
        self.stalled_later.lock().unwrap().insert(id.into());
    }

    fn opens(&self) -> usize {
        self.opens.load(Relaxed)
    }

    /// Blocks until an open is parked inside the provider call.
    async fn wait_parked(&self) {
        let wait = async {
            while self.parked_count.load(Relaxed) == 0 {
                self.parked.notified().await;
            }
        };
        tokio::time::timeout(WAIT, wait)
            .await
            .expect("no content-stream open ever stalled");
    }
}

impl TransferRemote for StallRemote {
    fn resolve_source<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
    ) -> TransferFuture<'a, DownloadSource> {
        let expires = self.clock.now_ms() + 60_000;
        let totals = self.totals.lock().unwrap().clone();
        let id = id.0.clone();
        Box::pin(async move {
            let total = totals.get(&id).copied().ok_or(DomainError::DriveNotFound)?;
            Ok(DownloadSource {
                kind: DownloadSourceKind::File,
                name: format!("{id}.bin"),
                category: EntryCategory::Other,
                token: Some(DownloadSourceToken(format!("token:{id}"))),
                size_bytes: Some(total),
                identity: format!("identity:{id}"),
                expires_at_ms: expires,
            })
        })
    }

    fn open_stream<'a>(
        &'a self,
        _account: &'a AccountScope,
        token: &'a DownloadSourceToken,
        offset: u64,
        max_len: u64,
    ) -> TransferFuture<'a, DownloadStream> {
        self.opens.fetch_add(1, Relaxed);
        let id = token
            .0
            .strip_prefix("token:")
            .unwrap_or_default()
            .to_string();
        let total = self.totals.lock().unwrap().get(&id).copied();
        let parks = self.stalled.lock().unwrap().contains(&id)
            || (self.stalled_later.lock().unwrap().contains(&id) && offset > 0);
        let park = Arc::clone(&self.park);
        let parked = Arc::clone(&self.parked);
        Box::pin(async move {
            let total = total.ok_or(DomainError::DriveNotFound)?;
            if parks {
                self.parked_count.fetch_add(1, Relaxed);
                parked.notify_one();
                park.notified().await;
            }
            let end = (offset + max_len).min(total);
            Ok(DownloadStream {
                start: offset,
                end,
                total,
                identity: format!("identity:{id}"),
                chunks: Box::new(StallChunks {
                    position: offset,
                    end,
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

struct Env {
    sid: String,
    remote: Arc<StallRemote>,
    store: Arc<MemStore>,
    service: Arc<TransferService>,
}

impl Env {
    async fn new(max_concurrent: usize) -> Self {
        let clock = TestClock::auto();
        let remote = StallRemote::new(Arc::clone(&clock));
        let fixture = Fixture::build(true, true, Arc::clone(&clock), 0);
        let sid = fixture.login(ACCOUNT).await;
        let store = Arc::new(MemStore::default());
        let fs = Arc::new(FakeFs::default());
        let service = TransferService::new(
            fixture.capability,
            fixture.session,
            Some(Arc::clone(&remote) as Arc<dyn TransferRemote>),
            Some(Arc::clone(&store) as Arc<dyn TransferStore>),
            fs as Arc<dyn TransferFileSystem>,
            clock,
            0,
        );
        service.set_max_concurrent(max_concurrent).await.unwrap();
        Self {
            sid,
            remote,
            store,
            service,
        }
    }

    async fn enqueue(&self, request: &str, entry: &str) -> TransferId {
        self.service
            .enqueue_download(
                &self.sid,
                request,
                vec![EntryId(entry.into())],
                destination(),
            )
            .await
            .expect("enqueue")
            .accepted_transfer_ids[0]
            .clone()
    }

    async fn pause(&self, id: &TransferId) {
        self.service
            .control(&self.sid, ControlAction::Pause, vec![id.clone()])
            .await
            .expect("pause accepted");
    }

    async fn view(&self, id: &TransferId) -> Option<TransferTaskView> {
        self.service
            .snapshot(&self.sid)
            .await
            .ok()
            .and_then(|snapshot| {
                snapshot
                    .tasks
                    .into_iter()
                    .find(|task| task.transfer_id == *id)
            })
    }

    /// Waits for the task to reach `want`, failing loudly on a dead end.
    async fn wait_state(&self, id: &TransferId, want: TransferState) -> TransferTaskView {
        let wait = async {
            loop {
                if let Some(view) = self.view(id).await {
                    if view.state == want {
                        return view;
                    }
                    assert_ne!(
                        view.state,
                        TransferState::Failed,
                        "the download failed instead of pausing: {:?}",
                        view.error_code
                    );
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(WAIT, wait)
            .await
            .unwrap_or_else(|_| panic!("the task never reached {want:?}"))
    }
}

#[tokio::test]
async fn trf_d01_pause_during_stalled_stream_open_releases_slot() {
    let env = Env::new(1).await;
    env.remote.add("stalled", SMALL);
    env.remote.add("next", SMALL);
    env.remote.stall("stalled");

    let stalled = env.enqueue("req-stalled", "stalled").await;
    let queued = env.enqueue("req-next", "next").await;
    env.remote.wait_parked().await;

    env.pause(&stalled).await;
    let view = env.wait_state(&stalled, TransferState::Paused).await;
    assert_eq!(view.transferred_bytes, 0, "an open commits nothing");
    assert_eq!(
        env.store.task(&stalled).unwrap().state,
        TransferState::Paused,
        "the row follows the pause"
    );
    // The released slot admits the queued download without a resume.
    env.wait_state(&queued, TransferState::Completed).await;
}

#[tokio::test]
async fn trf_d01_pause_during_stalled_first_segment_probe() {
    let env = Env::new(1).await;
    env.remote.add("big", SEGMENT_THRESHOLD_BYTES);
    env.remote.stall("big");

    let id = env.enqueue("req-probe", "big").await;
    env.remote.wait_parked().await;

    env.pause(&id).await;
    env.wait_state(&id, TransferState::Paused).await;
    assert!(
        env.store.load_segments(&id).unwrap().is_empty(),
        "the segment plan is never persisted behind a stalled probe"
    );
    assert_eq!(env.remote.opens(), 1, "only the probe was attempted");
}

#[tokio::test]
async fn trf_d01_pause_during_stalled_segment_open() {
    let env = Env::new(1).await;
    env.remote.add("big", SEGMENT_THRESHOLD_BYTES);
    env.remote.stall_later("big");

    let id = env.enqueue("req-segment-open", "big").await;
    env.remote.wait_parked().await;

    env.pause(&id).await;
    let view = env.wait_state(&id, TransferState::Paused).await;
    let first_segment = SEGMENT_THRESHOLD_BYTES / 4;
    assert!(
        view.transferred_bytes <= first_segment,
        "a parked segment open must not count bytes: {}",
        view.transferred_bytes
    );
    let stored = env.store.task(&id).unwrap();
    assert_eq!(stored.state, TransferState::Paused);
    assert_eq!(
        stored.transferred_bytes, view.transferred_bytes,
        "committed bytes survive the interrupted open"
    );
    assert!(
        stored.staging.is_some(),
        "the owned staging file is kept for the resume"
    );
}

#![allow(dead_code)]

//! Shared scaffolding for the TRF-U01..U04 upload-recovery tests: a remote
//! whose server side outlives the process, a store-backed create recorder and
//! a hash source that reports progress.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use bytes::Bytes;
use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{DriveRemote, DriveService, GET_OPERATION},
    session::{LOGIN_OPERATION, SessionService},
    transfers::{
        ControlAction, ENQUEUE_OPERATION, TransferService, TransferTaskView,
        UPLOAD_ENQUEUE_OPERATION, UPLOAD_RESULT_OPERATION, UploadAssembly,
        UploadCompletionObserver, UploadCompletionSlot, UploadInput,
        ports::{
            MultipartDonePart, MultipartSessionInfo, ResolvedUpload, SourceGrants,
            TransferFileSystem, TransferFuture, TransferRemote, TransferStore,
            UploadMultipartCheckpoint, UploadPart, UploadPlan, UploadRemote, UploadRemoteRef,
            UploadResult, UploadWrite,
        },
        state::PROGRESS_TICK_MS,
    },
};
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    session::AccountScope,
    transfers::{
        OperationId, PrivatePath, SourceFingerprint, SourceGrantId, TransferId, UploadCandidate,
        UploadCandidateKind, UploadReceipt, UploadTaskRecord,
    },
};
use tokio::sync::oneshot;

#[path = "../upload_parallel_support/mod.rs"]
mod parallel_support;
#[path = "../upload_common/mod.rs"]
mod upload_common;

pub use parallel_support::CheckpointMemStore;
use upload_common::Fixture;
pub use upload_common::TestClock;
#[allow(unused_imports)]
pub use upload_common::wait_state;

/// `upload_common::wait_state` with a large (virtual) budget, for tests under
/// `#[tokio::test(start_paused = true)]` where backoff and re-queue sleeps
/// burn virtual seconds before the awaited state appears.
pub async fn wait_state_long(
    events: &mut tokio::sync::mpsc::Receiver<mypikpak_core::transfers::TransferEvent>,
    task_id: &mypikpak_domain::transfers::TransferId,
    state: mypikpak_domain::transfers::TransferState,
) -> mypikpak_core::transfers::TransferTaskView {
    use mypikpak_core::transfers::{TransferEvent, TransferUpdate};
    tokio::time::timeout(Duration::from_secs(100_000), async {
        loop {
            let result = match events.recv().await.expect("open projection") {
                TransferEvent::Snapshot(snapshot) => snapshot
                    .tasks
                    .into_iter()
                    .find(|task| &task.transfer_id == task_id && task.state == state),
                TransferEvent::Delta {
                    update: TransferUpdate::Task(task),
                    ..
                } if &task.transfer_id == task_id && task.state == state => Some(task),
                _ => None,
            };
            if let Some(result) = result {
                return result;
            }
        }
    })
    .await
    .expect("task did not reach expected state within the virtual budget")
}

/// Jumps the paused test clock forward and lets the actor, workers and the
/// re-queue sleeps run.
pub async fn tick(ms: u64) {
    tokio::time::advance(Duration::from_millis(ms)).await;
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

pub const ACCOUNT: &str = "synthetic-a";
pub const PART_BYTES: usize = 64 * 1024;
pub const PARTS: u64 = 4;
pub const SIZE: u64 = PART_BYTES as u64 * PARTS;
const GCID: &str = "0123456789ABCDEF0123456789ABCDEF01234567";

/// The remote's durable side: it survives a restart, where a new service and a
/// new remote instance keep talking to the same server.
#[derive(Default)]
pub struct Server {
    pub creates: AtomicUsize,
    pub by_ref_reads: AtomicUsize,
    /// A create write is accepted and its entry reaches its final phase.
    pub accepted: AtomicBool,
    pub entries: Mutex<HashSet<String>>,
}

impl Server {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            accepted: AtomicBool::new(true),
            ..Default::default()
        })
    }

    pub fn creates(&self) -> usize {
        self.creates.load(Relaxed)
    }

    pub fn by_ref_reads(&self) -> usize {
        self.by_ref_reads.load(Relaxed)
    }

    pub fn receipt(operation: &str) -> UploadReceipt {
        UploadReceipt {
            remote_entry_id: EntryId(operation.to_owned()),
            final_name: "remote.bin".to_owned(),
        }
    }
}

/// An `UploadRemote` that follows the PikPak session rules (PV-21): one create
/// write per operation, a live session answers the probe without a write, and
/// the created entry stays addressable by id (TRF-U01, TRF-U02).
pub struct RecoveryRemote {
    pub server: Arc<Server>,
    pub plan: UploadPlan,
    pub parallel: bool,
    /// Whether the store already said `create_issued` when the write went out.
    pub intent_at_probe: AtomicBool,
    /// Whether the store already had a remote reference when it went out.
    pub refs_at_probe: AtomicBool,
    pub resumed: AtomicUsize,
    pub aborts: AtomicUsize,
    pub uploaded: Mutex<Vec<u32>>,
    pub offsets: Mutex<Vec<u64>>,
    pub committed: AtomicUsize,
    /// Parts listed here answer `NetworkFailed` (TRF-U04).
    pub drop_part_numbers: Mutex<HashSet<u32>>,
    /// Every part answers `CheckpointRejected` while set (TRF-U04).
    pub reject_parts: AtomicBool,
    /// The session names no reference (TRF-U02 step 5).
    pub report_ref: AtomicBool,
    /// The server task that the create of a resume names instead of the first.
    pub task_of_resume: Mutex<Option<String>>,
    /// `probe_instant` (create write) pops these errors before answering.
    pub probe_errors: Mutex<std::collections::VecDeque<DomainError>>,
    /// Counts create writes that actually went out (probe_instant).
    pub probe_writes: AtomicUsize,
    /// `upload_whole` pops these errors before succeeding (TRF-U05 a/g).
    pub whole_errors: Mutex<std::collections::VecDeque<DomainError>>,
    /// Counts whole-PUT submissions (TRF-U05 a: exactly how many went out).
    pub whole_puts: AtomicUsize,
    /// Virtual-clock timestamp of every whole-PUT submission (retry parity).
    pub whole_attempt_at: Mutex<Vec<tokio::time::Instant>>,
    /// `complete_multipart` pops these errors before succeeding (TRF-U05 f).
    pub complete_errors: Mutex<std::collections::VecDeque<DomainError>>,
    /// The next `complete_multipart` parks until released (observable stop).
    complete_gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    whole_gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    /// Per part number, the remaining attempts that answer `NetworkFailed`
    /// before the part lands (TRF-U05 b).
    pub fail_part_times: Mutex<std::collections::HashMap<u32, u32>>,
    /// Every part send attempt, including the failing ones.
    pub part_attempts: Mutex<Vec<u32>>,
    /// Virtual-clock timestamp of every part send attempt (retry parity).
    pub part_attempt_at: Mutex<Vec<(u32, tokio::time::Instant)>>,
    /// Counts `get_upload_result` reads (TRF-U05 f reconcile budget).
    pub result_reads: AtomicUsize,
    gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    holds: Mutex<HashMap<u32, oneshot::Receiver<()>>>,
    held: Mutex<Vec<oneshot::Sender<()>>>,
    store: Arc<dyn TransferStore>,
    live: Mutex<HashSet<String>>,
    clock: Arc<TestClock>,
}

impl RecoveryRemote {
    pub fn new(
        server: Arc<Server>,
        store: Arc<CheckpointMemStore>,
        clock: Arc<TestClock>,
        plan: UploadPlan,
        parallel: bool,
    ) -> Arc<Self> {
        Arc::new(Self {
            server,
            plan,
            parallel,
            intent_at_probe: AtomicBool::new(false),
            refs_at_probe: AtomicBool::new(false),
            resumed: AtomicUsize::new(0),
            aborts: AtomicUsize::new(0),
            uploaded: Mutex::default(),
            offsets: Mutex::default(),
            committed: AtomicUsize::new(0),
            drop_part_numbers: Mutex::default(),
            reject_parts: AtomicBool::new(false),
            report_ref: AtomicBool::new(true),
            task_of_resume: Mutex::default(),
            probe_errors: Mutex::default(),
            probe_writes: AtomicUsize::new(0),
            whole_errors: Mutex::default(),
            whole_puts: AtomicUsize::new(0),
            whole_attempt_at: Mutex::default(),
            complete_errors: Mutex::default(),
            complete_gate: Mutex::default(),
            whole_gate: Mutex::default(),
            fail_part_times: Mutex::default(),
            part_attempts: Mutex::default(),
            part_attempt_at: Mutex::default(),
            result_reads: AtomicUsize::new(0),
            gate: Mutex::default(),
            holds: Mutex::default(),
            held: Mutex::default(),
            store,
            live: Mutex::default(),
            clock,
        })
    }

    /// The next serial part parks until the test releases it.
    pub fn gate_part(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (enter, entered) = oneshot::channel();
        let (release, wait) = oneshot::channel();
        *self.gate.lock().unwrap() = Some((enter, wait));
        (entered, release)
    }

    /// Parallel parts park until the test releases all of them.
    pub fn hold_parts(&self, parts: &[u32]) {
        let mut holds = self.holds.lock().unwrap();
        let mut held = self.held.lock().unwrap();
        for part in parts {
            let (enter, wait) = oneshot::channel();
            holds.insert(*part, wait);
            held.push(enter);
        }
    }

    pub fn release_parts(&self) {
        self.held.lock().unwrap().clear();
    }

    /// The next `complete_multipart` parks until the test releases it.
    pub fn gate_complete(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (enter, entered) = oneshot::channel();
        let (release, wait) = oneshot::channel();
        *self.complete_gate.lock().unwrap() = Some((enter, wait));
        (entered, release)
    }

    /// The next `upload_whole` parks (after counting its PUT) until released.
    pub fn gate_whole(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (enter, entered) = oneshot::channel();
        let (release, wait) = oneshot::channel();
        *self.whole_gate.lock().unwrap() = Some((enter, wait));
        (entered, release)
    }

    pub fn resumed(&self) -> usize {
        self.resumed.load(Relaxed)
    }

    fn row(&self, operation: &str) -> Option<UploadTaskRecord> {
        self.store
            .load_uploads(ACCOUNT)
            .ok()?
            .into_iter()
            .find(|record| record.operation.0 == operation)
    }

    fn recorded(&self, operation: &str) {
        let row = self.row(operation);
        self.intent_at_probe
            .store(row.as_ref().is_some_and(|row| row.create_issued), Relaxed);
        self.refs_at_probe.store(
            row.as_ref()
                .is_some_and(|row| row.remote_file_id.is_some() || row.receipt.is_some()),
            Relaxed,
        );
    }
}

impl UploadRemote for RecoveryRemote {
    /// LUP-B22: these tests start with an open gate, as after a first file.
    fn bind_pace(&self, pace: std::sync::Arc<mypikpak_core::transfers::UploadPace>) {
        let earlier = mypikpak_domain::transfers::OperationId("earlier".into());
        if pace.admit(&earlier) {
            pace.report(&earlier, mypikpak_core::transfers::UploadAnswer::Stored);
            pace.end(&earlier, true);
        }
    }

    fn find_landed_upload<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, Option<UploadReceipt>> {
        Box::pin(async move {
            let visible = matches!(self.plan, UploadPlan::InstantHit)
                && self
                    .server
                    .entries
                    .lock()
                    .unwrap()
                    .contains(&write.operation.0);
            Ok(visible.then(|| Server::receipt(&write.operation.0)))
        })
    }

    fn probe_instant<'a>(
        &'a self,
        _account: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadPlan> {
        Box::pin(async move {
            let operation = write.operation.0.clone();
            if self.live.lock().unwrap().contains(&operation) {
                // PV-21: a live session answers without any request.
                return Ok(self.plan);
            }
            if let Some(error) = self.probe_errors.lock().unwrap().pop_front() {
                self.probe_writes.fetch_add(1, Relaxed);
                return Err(error);
            }
            self.recorded(&operation);
            self.probe_writes.fetch_add(1, Relaxed);
            self.server.creates.fetch_add(1, Relaxed);
            if self.server.accepted.load(Relaxed) {
                self.server
                    .entries
                    .lock()
                    .unwrap()
                    .insert(operation.clone());
            }
            self.live.lock().unwrap().insert(operation);
            Ok(self.plan)
        })
    }

    fn has_live_session(&self, _account: &AccountScope, operation: &OperationId) -> bool {
        self.live.lock().unwrap().contains(&operation.0)
    }

    fn upload_remote_ref<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, Option<UploadRemoteRef>> {
        Box::pin(async move {
            if !self.report_ref.load(Relaxed) || !self.live.lock().unwrap().contains(&operation.0) {
                return Ok(None);
            }
            let of_resume = self.task_of_resume.lock().unwrap().clone();
            let task_id = of_resume
                .filter(|_| self.resumed() > 0)
                .unwrap_or_else(|| format!("task-{}", operation.0));
            Ok(Some(UploadRemoteRef {
                remote_file_id: Some(operation.0.clone()),
                task_id: Some(task_id),
                receipt: None,
            }))
        })
    }

    fn get_upload_result_by_ref<'a>(
        &'a self,
        _account: &'a AccountScope,
        _operation: &'a OperationId,
        remote: &'a UploadRemoteRef,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async move {
            self.server.by_ref_reads.fetch_add(1, Relaxed);
            let named = remote.remote_file_id.clone().unwrap_or_default();
            Ok(if self.server.entries.lock().unwrap().contains(&named) {
                UploadResult::Confirmed(Server::receipt(&named))
            } else {
                UploadResult::Absent
            })
        })
    }

    fn commit_instant<'a>(
        &'a self,
        _account: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            self.committed.fetch_add(1, Relaxed);
            Ok(Server::receipt(&write.operation.0))
        })
    }

    fn upload_whole<'a>(
        &'a self,
        _account: &'a AccountScope,
        write: &'a UploadWrite<'a>,
        _bytes: Vec<u8>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            self.whole_puts.fetch_add(1, Relaxed);
            self.whole_attempt_at
                .lock()
                .unwrap()
                .push(tokio::time::Instant::now());
            let gate = self.whole_gate.lock().unwrap().take();
            if let Some((enter, wait)) = gate {
                let _ = enter.send(());
                let _ = wait.await;
            }
            if let Some(error) = self.whole_errors.lock().unwrap().pop_front() {
                return Err(error);
            }
            self.committed.fetch_add(1, Relaxed);
            Ok(Server::receipt(&write.operation.0))
        })
    }

    fn upload_part<'a>(
        &'a self,
        _account: &'a AccountScope,
        write: &'a UploadWrite<'a>,
        part: UploadPart<'a>,
    ) -> TransferFuture<'a, (String, u64, Option<UploadReceipt>)> {
        Box::pin(async move {
            self.offsets.lock().unwrap().push(part.offset);
            let gate = self.gate.lock().unwrap().take();
            if let Some((enter, wait)) = gate {
                let _ = enter.send(());
                let _ = wait.await;
            }
            let held = part
                .part_number
                .and_then(|number| self.holds.lock().unwrap().remove(&number));
            if let Some(wait) = held {
                let _ = wait.await;
            }
            if self.reject_parts.load(Relaxed) {
                return Err(DomainError::CheckpointRejected);
            }
            let next = part.offset + part.bytes.len() as u64;
            if !part.last {
                return Ok(("live-checkpoint".to_owned(), next, None));
            }
            self.committed.fetch_add(1, Relaxed);
            Ok((
                "live-checkpoint".to_owned(),
                next,
                Some(Server::receipt(&write.operation.0)),
            ))
        })
    }

    fn get_upload_result<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async move {
            self.result_reads.fetch_add(1, Relaxed);
            Ok(
                if self.server.entries.lock().unwrap().contains(&operation.0) {
                    UploadResult::Confirmed(Server::receipt(&operation.0))
                } else {
                    UploadResult::Unknown
                },
            )
        })
    }

    fn supports_parallel_parts(&self) -> bool {
        self.parallel
    }

    fn resume_multipart<'a>(
        &'a self,
        _account: &'a AccountScope,
        _write: &'a UploadWrite<'a>,
        checkpoint: &'a UploadMultipartCheckpoint,
    ) -> TransferFuture<'a, UploadPlan> {
        Box::pin(async move {
            self.resumed.fetch_add(1, Relaxed);
            Ok(UploadPlan::Parts {
                part_bytes: checkpoint.part_bytes,
            })
        })
    }

    fn init_multipart<'a>(
        &'a self,
        _account: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, MultipartSessionInfo> {
        Box::pin(async move {
            let round = self.server.creates.load(Relaxed);
            Ok(MultipartSessionInfo {
                session: format!("sess-{round}"),
                upload_id: format!("uid-{round}"),
                remote_file_id: write.operation.0.clone(),
            })
        })
    }

    fn put_multipart_part<'a>(
        &'a self,
        _account: &'a AccountScope,
        _write: &'a UploadWrite<'a>,
        _session: &'a str,
        part_number: u32,
        _bytes: Bytes,
    ) -> TransferFuture<'a, MultipartDonePart> {
        Box::pin(async move {
            let wait = self.holds.lock().unwrap().remove(&part_number);
            if let Some(wait) = wait {
                let _ = wait.await;
            }
            self.clock.advance(PROGRESS_TICK_MS);
            self.part_attempts.lock().unwrap().push(part_number);
            self.part_attempt_at
                .lock()
                .unwrap()
                .push((part_number, tokio::time::Instant::now()));
            if self.reject_parts.load(Relaxed) {
                return Err(DomainError::CheckpointRejected);
            }
            if self
                .drop_part_numbers
                .lock()
                .unwrap()
                .contains(&part_number)
            {
                return Err(DomainError::NetworkFailed);
            }
            let mut fails = self.fail_part_times.lock().unwrap();
            if let Some(remaining) = fails.get_mut(&part_number)
                && *remaining > 0
            {
                *remaining -= 1;
                if *remaining == 0 {
                    fails.remove(&part_number);
                }
                return Err(DomainError::NetworkFailed);
            }
            drop(fails);
            self.uploaded.lock().unwrap().push(part_number);
            Ok(MultipartDonePart {
                part_number,
                etag: format!("\"etag-{part_number}\""),
            })
        })
    }

    fn complete_multipart<'a>(
        &'a self,
        _account: &'a AccountScope,
        write: &'a UploadWrite<'a>,
        _session: &'a str,
        _parts: &'a [MultipartDonePart],
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            let gate = self.complete_gate.lock().unwrap().take();
            if let Some((enter, wait)) = gate {
                let _ = enter.send(());
                let _ = wait.await;
            }
            if let Some(error) = self.complete_errors.lock().unwrap().pop_front() {
                return Err(error);
            }
            self.committed.fetch_add(1, Relaxed);
            Ok(Server::receipt(&write.operation.0))
        })
    }

    fn abort_multipart<'a>(
        &'a self,
        _account: &'a AccountScope,
        write: &'a UploadWrite<'a>,
        _session: &'a str,
    ) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            self.aborts.fetch_add(1, Relaxed);
            self.live.lock().unwrap().remove(&write.operation.0);
            Ok(())
        })
    }
}

/// A source that reports hashing progress per chunk and can be parked inside
/// the hashing phase (TRF-U02 step 2, TRF-U03).
pub struct HashSource {
    pub size: u64,
    pub chunk: u64,
    gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    clock: Arc<TestClock>,
}

impl HashSource {
    pub fn new(size: u64, clock: Arc<TestClock>) -> Arc<Self> {
        Arc::new(Self {
            size,
            chunk: (size / 4).max(1),
            gate: Mutex::default(),
            clock,
        })
    }

    /// Parks the hashing phase after the first chunk; the returned pair is
    /// `(entered, release)`. Dropping `release` resumes the loop, which then
    /// observes the worker's cancellation flag.
    pub fn park(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (enter, entered) = oneshot::channel();
        let (release, wait) = oneshot::channel();
        *self.gate.lock().unwrap() = Some((enter, wait));
        (entered, release)
    }
}

fn fingerprint(size: u64) -> SourceFingerprint {
    SourceFingerprint {
        size_bytes: size,
        modified_at_unix_ms: 1,
        identity: Some("id-1".into()),
        content_hash: None,
    }
}

fn candidate(grant: &SourceGrantId, size: u64) -> UploadCandidate {
    UploadCandidate {
        source_grant_id: grant.clone(),
        kind: UploadCandidateKind::File,
        display_name: "same.bin".into(),
        relative_dir: String::new(),
        file_count: 1,
        total_bytes: size,
    }
}

impl SourceGrants for HashSource {
    fn resolve(
        &self,
        _session: &str,
        grant: &SourceGrantId,
    ) -> Result<(UploadCandidate, Vec<ResolvedUpload>, u32), DomainError> {
        Ok((
            candidate(grant, self.size),
            vec![ResolvedUpload {
                path: PrivatePath("same.bin".into()),
                fingerprint: fingerprint(self.size),
                name: "same.bin".into(),
                relative_dir: String::new(),
            }],
            0,
        ))
    }
    fn consume(&self, _session: &str, _grants: &[SourceGrantId]) {}
    fn fingerprint<'a>(&'a self, _path: &'a PrivatePath) -> TransferFuture<'a, SourceFingerprint> {
        let size = self.size;
        Box::pin(async move { Ok(fingerprint(size)) })
    }
    fn hash<'a>(&'a self, _path: &'a PrivatePath) -> TransferFuture<'a, String> {
        Box::pin(async { Ok(GCID.to_owned()) })
    }
    fn hash_with_control<'a>(
        &'a self,
        _path: &'a PrivatePath,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        on_progress: Arc<dyn Fn(u64) + Send + Sync>,
    ) -> TransferFuture<'a, String> {
        let size = self.size;
        let chunk = self.chunk;
        let gate = self.gate.lock().unwrap().take();
        let clock = Arc::clone(&self.clock);
        Box::pin(async move {
            let mut hashed = 0_u64;
            let mut gate = gate;
            while hashed < size {
                if cancel.load(std::sync::atomic::Ordering::Acquire) {
                    return Err(DomainError::Cancelled);
                }
                if let Some((enter, wait)) = gate.take() {
                    let _ = enter.send(());
                    let _ = wait.await;
                }
                hashed += chunk.min(size - hashed);
                clock.advance(PROGRESS_TICK_MS);
                on_progress(hashed);
            }
            Ok(GCID.to_owned())
        })
    }
    fn read<'a>(
        &'a self,
        _path: &'a PrivatePath,
        _offset: u64,
        len: usize,
    ) -> TransferFuture<'a, Vec<u8>> {
        Box::pin(async move { Ok(vec![0x11_u8; len]) })
    }
}

/// One store, source and session that several services (one per "process")
/// share.
pub struct Env {
    fixture: Fixture,
    pub sid: String,
    pub store: Arc<CheckpointMemStore>,
    pub source: Arc<HashSource>,
    pub clock: Arc<TestClock>,
    /// TRF-U06: the assembly's completion slot; tests install an observer here.
    pub completion: Arc<UploadCompletionSlot>,
}

impl Env {
    pub async fn new(size: u64) -> Self {
        let clock = TestClock::auto();
        let fixture = Fixture::build(true, true, Arc::clone(&clock), 0);
        let sid = fixture.login(ACCOUNT).await;
        let store = Arc::new(CheckpointMemStore::default());
        let source = HashSource::new(size, Arc::clone(&clock));
        Self {
            fixture,
            sid,
            store,
            source,
            clock,
            completion: Arc::new(UploadCompletionSlot::new()),
        }
    }

    /// Commits a logout on the shared session service (TRF-U05 f: armed
    /// automatic retries must die with the session epoch).
    pub async fn logout(&self) {
        self.fixture.logout(&self.sid).await;
    }

    /// Logs out one session id on the shared session service.
    pub async fn logout_session(&self, sid: &str) {
        self.fixture.logout(sid).await;
    }

    /// Logs a different account in on the shared session service.
    pub async fn login_account(&self, account: &str) -> String {
        self.fixture.login(account).await
    }

    /// TRF-U06: points the slot at a recording observer.
    pub fn set_observer(&self, observer: Option<Arc<dyn UploadCompletionObserver>>) {
        self.completion.set(observer);
    }

    pub fn session_service(&self) -> Arc<SessionService> {
        self.fixture.session.clone()
    }

    pub fn download_remote(&self) -> Option<Arc<dyn TransferRemote>> {
        Some(self.fixture.remote.clone())
    }

    pub fn fs(&self) -> Arc<dyn TransferFileSystem> {
        Arc::new(self.fixture.fs.clone())
    }

    /// A fresh service over the same store: the restart path.
    pub fn attach(&self, remote: Arc<RecoveryRemote>) -> Arc<TransferService> {
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
                &[
                    (LOGIN_OPERATION, AdapterKind::Fake),
                    (ENQUEUE_OPERATION, AdapterKind::Fake),
                    (UPLOAD_ENQUEUE_OPERATION, AdapterKind::Fake),
                    (UPLOAD_RESULT_OPERATION, AdapterKind::Fake),
                    ("transfer.upload.probe", AdapterKind::Fake),
                    ("transfer.upload.put", AdapterKind::Fake),
                    ("transfer.upload.complete", AdapterKind::Fake),
                ],
            )
            .unwrap(),
        );
        let drive = Arc::new(DriveService::new(
            capability.clone(),
            self.fixture.session.clone(),
            None,
        ));
        TransferService::with_uploads(
            capability,
            self.fixture.session.clone(),
            Some(self.fixture.remote.clone()),
            Some(self.store.clone() as Arc<dyn TransferStore>),
            Arc::new(self.fixture.fs.clone()),
            self.fixture.clock.clone(),
            0,
            Some(UploadAssembly {
                source: Arc::clone(&self.source) as Arc<dyn SourceGrants>,
                remote,
                drive,
                completion: Arc::clone(&self.completion),
                cloud: None,
                trash: None,
            }),
            None,
        )
    }

    /// TRF-U06: a drive service over this env's session with `drive.item.get`
    /// wired, so an admission can resolve a folder target label.
    pub fn label_drive(&self, remote: Option<Arc<dyn DriveRemote>>) -> Arc<DriveService> {
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
                &[(GET_OPERATION, AdapterKind::Fake)],
            )
            .unwrap(),
        );
        Arc::new(DriveService::new(
            capability,
            self.fixture.session.clone(),
            remote,
        ))
    }

    /// TRF-U06: same wiring as `attach` with a caller-built drive service.
    pub fn attach_with_drive(
        &self,
        remote: Arc<RecoveryRemote>,
        drive: Arc<DriveService>,
    ) -> Arc<TransferService> {
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
                &[
                    (LOGIN_OPERATION, AdapterKind::Fake),
                    (ENQUEUE_OPERATION, AdapterKind::Fake),
                    (UPLOAD_ENQUEUE_OPERATION, AdapterKind::Fake),
                    (UPLOAD_RESULT_OPERATION, AdapterKind::Fake),
                    ("transfer.upload.probe", AdapterKind::Fake),
                    ("transfer.upload.put", AdapterKind::Fake),
                    ("transfer.upload.complete", AdapterKind::Fake),
                ],
            )
            .unwrap(),
        );
        TransferService::with_uploads(
            capability,
            self.fixture.session.clone(),
            Some(self.fixture.remote.clone()),
            Some(self.store.clone() as Arc<dyn TransferStore>),
            Arc::new(self.fixture.fs.clone()),
            self.fixture.clock.clone(),
            0,
            Some(UploadAssembly {
                source: Arc::clone(&self.source) as Arc<dyn SourceGrants>,
                remote,
                drive,
                completion: Arc::clone(&self.completion),
                cloud: None,
                trash: None,
            }),
            None,
        )
    }

    pub async fn admit(&self, service: &TransferService, request: &str) -> TransferId {
        service
            .enqueue_upload(
                &self.sid,
                UploadInput {
                    request_id: request.into(),
                    grants: vec![SourceGrantId("g1".into())],
                    target: None,
                },
            )
            .await
            .expect("admission")
            .items[0]
            .upload_id
            .clone()
            .map(|id| TransferId(id.0))
            .expect("accepted upload id")
    }

    pub fn row(&self, task: &TransferId) -> UploadTaskRecord {
        self.store
            .load_uploads(ACCOUNT)
            .unwrap()
            .into_iter()
            .find(|record| record.transfer_id == *task)
            .expect("upload row")
    }

    pub fn done_parts(&self, task: &TransferId) -> Vec<MultipartDonePart> {
        self.store
            .load_upload_multipart_checkpoint(task)
            .unwrap()
            .map_or(Vec::new(), |checkpoint| checkpoint.done_parts)
    }

    /// Waits until the persisted upload bytes reach `want`.
    pub async fn wait_bytes(&self, task: &TransferId, want: u64) -> UploadTaskRecord {
        for _ in 0..1_000 {
            let record = self.row(task);
            if record.bytes >= want {
                return record;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("persisted upload bytes never reached {want}");
    }

    /// Waits until the probe's references are durable.
    pub async fn wait_refs(&self, task: &TransferId) -> UploadTaskRecord {
        for _ in 0..1_000 {
            let record = self.row(task);
            if record.create_issued && record.remote_file_id.is_some() {
                return record;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the create intent and its references never became durable");
    }

    /// Waits until the breakpoint table holds `want` done parts.
    pub async fn wait_done_parts(&self, task: &TransferId, want: usize) -> Vec<MultipartDonePart> {
        for _ in 0..1_000 {
            let parts = self.done_parts(task);
            if parts.len() >= want {
                return parts;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the done-parts table never reached {want} rows");
    }

    pub async fn control(
        &self,
        service: &TransferService,
        action: ControlAction,
        task: &TransferId,
    ) -> u64 {
        service
            .control(&self.sid, action, vec![task.clone()])
            .await
            .expect("control accepted")
            .skipped_count
    }

    pub async fn snapshot(
        &self,
        service: &TransferService,
        task: &TransferId,
    ) -> Option<TransferTaskView> {
        service.snapshot(&self.sid).await.ok().and_then(|snapshot| {
            snapshot
                .tasks
                .into_iter()
                .find(|view| view.transfer_id == *task)
        })
    }

    /// Waits until the projected row shows exactly `want` bytes.
    pub async fn wait_view(
        &self,
        service: &TransferService,
        task: &TransferId,
        want: u64,
    ) -> TransferTaskView {
        for _ in 0..1_000 {
            let view = self
                .snapshot(service, task)
                .await
                .expect("task row in the snapshot");
            if view.transferred_bytes == want {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the projected row never showed {want} bytes");
    }
}

pub fn plan_parts() -> UploadPlan {
    UploadPlan::Parts {
        part_bytes: PART_BYTES,
    }
}

pub fn plan_whole() -> UploadPlan {
    UploadPlan::Whole
}

pub fn plan_instant() -> UploadPlan {
    UploadPlan::InstantHit
}

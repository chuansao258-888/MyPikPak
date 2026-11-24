pub mod ports;
pub mod rate;
pub mod scheduler;
pub mod state;
mod upload;

pub use upload::{UPLOAD_ENQUEUE_OPERATION, UPLOAD_RESULT_OPERATION, UploadAssembly, UploadInput};

use std::{
    collections::{HashMap, HashSet, VecDeque, hash_map::RandomState},
    hash::{BuildHasher, Hasher},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
    session::AccountScope,
    transfers::{
        CommitIntent, DownloadSourceKind, FileIdentity, FinalFile, FolderPage, OperationId,
        PrivatePath, RequestItem, RequestItemOutcome, StagingFile, StagingState, TransferId,
        TransferRequestRecord, TransferState, TransferTask, UploadTaskRecord,
    },
};
use tokio::{
    sync::{Mutex as AsyncMutex, Semaphore, mpsc, oneshot, watch},
    task::{JoinHandle, JoinSet},
};

use crate::{capability::CapabilityService, session::SessionService};
use ports::{
    CandidateState, Clock, CommitOutcome, DeleteOutcome, InsertOutcome, PreparedCommit,
    SegmentCheckpoint, SegmentedWriter, StagingWriter, StorageError, TransferFileSystem,
    TransferRemote, TransferStore,
};
use rate::RateLimiter;
use scheduler::Scheduler;
use state::{
    CHECKPOINT_BYTES, CHECKPOINT_INTERVAL_MS, MAX_ACTIVE_DOWNLOADS, MAX_CANDIDATE_ATTEMPTS,
    MAX_CHUNK_BYTES, MAX_FOLDER_DEPTH, MAX_FOLDER_FILES, MAX_GLOBAL_DOWNLOAD_CONNECTIONS,
    MAX_SEGMENT_RETRIES, PROGRESS_TICK_MS, SEGMENT_THRESHOLD_BYTES, SEGMENTS_PER_FILE,
    SUBSCRIPTION_BUFFER, WRITE_BUFFER_BYTES, candidate_name, item_key, sanitize_segment,
};

pub const ENQUEUE_OPERATION: &str = "transfer.download.enqueue";

/// Resolved destination grant; `path` and `key` never leave the privileged layer.
#[derive(Clone, Debug)]
pub struct Destination {
    pub label: String,
    pub path: PrivatePath,
    pub key: String,
}

#[derive(Clone, Debug)]
pub struct TransferTaskView {
    pub transfer_id: TransferId,
    pub upload: Option<Box<UploadTaskView>>,
    pub source_entry_id: EntryId,
    pub name: String,
    pub category: EntryCategory,
    pub transferred_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bytes_per_sec: Option<u64>,
    pub state: TransferState,
    pub destination_label: String,
    pub completed_at_ms: Option<u64>,
    pub can_delete_local_file: bool,
    pub error_code: Option<String>,
}

#[derive(Clone, Debug)]
pub struct UploadTaskView {
    pub operation_id: OperationId,
    pub target_folder_id: Option<EntryId>,
    pub source_reverify_required: bool,
}

#[derive(Clone, Debug)]
pub struct TransferSnapshot {
    pub session_id: String,
    pub revision: u64,
    pub tasks: Vec<TransferTaskView>,
}

#[derive(Clone, Debug)]
pub enum TransferUpdate {
    Task(TransferTaskView),
    Removed(TransferId),
}

#[derive(Clone, Debug)]
pub enum TransferEvent {
    Snapshot(TransferSnapshot),
    Delta {
        session_id: String,
        revision: u64,
        update: TransferUpdate,
    },
    ResyncRequired {
        session_id: String,
        revision: u64,
    },
}

#[derive(Clone, Debug)]
pub struct PartialFailure {
    pub entry_id: EntryId,
    pub name: String,
    pub code: String,
}

#[derive(Clone, Debug)]
pub struct EnqueueOutcome {
    pub accepted_transfer_ids: Vec<TransferId>,
    pub snapshot: TransferSnapshot,
    pub partial_failures: Vec<PartialFailure>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlAction {
    Pause,
    Resume,
    Retry,
    Cancel,
}

#[derive(Clone, Debug)]
pub struct ControlOutcome {
    pub snapshot: TransferSnapshot,
    pub skipped_count: u64,
}

#[derive(Clone, Debug)]
pub struct FailedFileDelete {
    pub transfer_id: TransferId,
    pub name: String,
    pub code: String,
}

#[derive(Clone, Debug)]
pub struct RemoveOutcome {
    pub snapshot: TransferSnapshot,
    pub missing_local_file_names: Vec<String>,
    pub failed_file_deletes: Vec<FailedFileDelete>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealStatus {
    Revealed,
    MissingOrReplaced,
}

#[derive(Clone, Debug)]
pub struct RevealResult {
    pub status: RevealStatus,
    pub target_name: String,
}

pub fn stable_code(error: DomainError) -> &'static str {
    match error {
        DomainError::UnsupportedCapability => "unsupported_capability",
        DomainError::PermissionDenied => "permission_denied",
        DomainError::InvalidInput => "invalid_input",
        DomainError::SessionChanged => "session_changed",
        DomainError::RequestConflict => "request_conflict",
        DomainError::NetworkFailed => "network_failed",
        DomainError::StorageFailed => "storage_failed",
        DomainError::Cancelled => "cancelled",
        DomainError::DriveNotFound => "drive_not_found",
        DomainError::DriveInvalidResponse => "drive_invalid_response",
        DomainError::DestinationUnavailable => "destination_unavailable",
        DomainError::FileFailed => "file_failed",
        DomainError::RateLimited => "rate_limited",
        DomainError::TransferNotFound => "transfer_not_found",
        DomainError::TransferSourceExpired => "transfer_source_expired",
        DomainError::TransferSourceMismatch => "transfer_source_mismatch",
        DomainError::TransferFolderLimit => "transfer_folder_limit",
        DomainError::SourceChanged => "source_changed",
        DomainError::SourceUnreadable => "source_unreadable",
        DomainError::CheckpointRejected => "checkpoint_rejected",
        DomainError::OutcomeUnknown => "outcome_unknown",
        DomainError::UploadLimitExceeded => "upload_limit_exceeded",
        _ => "ipc_failed",
    }
}

fn storage_error(error: StorageError) -> DomainError {
    match error {
        StorageError::Failed | StorageError::MigrationFailed => DomainError::StorageFailed,
    }
}

async fn store_call<T>(
    store: &Arc<dyn TransferStore>,
    job: impl FnOnce(&dyn TransferStore) -> Result<T, StorageError> + Send + 'static,
) -> Result<T, DomainError>
where
    T: Send + 'static,
{
    let store = Arc::clone(store);
    tokio::task::spawn_blocking(move || job(store.as_ref()))
        .await
        .map_err(|_| DomainError::StorageFailed)?
        .map_err(storage_error)
}

fn random_tag(parts: &[&str]) -> String {
    let mut hasher = RandomState::new().build_hasher();
    for part in parts {
        hasher.write(part.as_bytes());
        hasher.write_u8(0x1f);
    }
    format!("{:016x}", hasher.finish())
}

enum WorkerReport {
    UploadCheckpoint {
        id: TransferId,
        attempt: u64,
        checkpoint: upload::UploadCheckpoint,
        reply: oneshot::Sender<bool>,
    },
    UploadSettled {
        id: TransferId,
        attempt: u64,
        status: upload::WorkerOutcome,
    },
    Progress {
        id: TransferId,
        attempt: u64,
        bytes: u64,
    },
    SegmentsInitialized {
        id: TransferId,
        attempt: u64,
        segments: Vec<SegmentCheckpoint>,
        reply: oneshot::Sender<bool>,
    },
    SegmentCheckpoint {
        id: TransferId,
        attempt: u64,
        segment_index: u32,
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    IdentityAdopted {
        id: TransferId,
        attempt: u64,
        identity: String,
        total: u64,
        reply: oneshot::Sender<bool>,
    },
    Stopped {
        id: TransferId,
        attempt: u64,
        bytes: u64,
    },
    Failed {
        id: TransferId,
        attempt: u64,
        error: DomainError,
    },
    SourceMismatch {
        id: TransferId,
        attempt: u64,
    },
    RangeMismatch {
        id: TransferId,
        attempt: u64,
    },
    BytesComplete {
        id: TransferId,
        attempt: u64,
        bytes: u64,
        identity: Option<FileIdentity>,
        reply: oneshot::Sender<bool>,
    },
    Permit {
        id: TransferId,
        attempt: u64,
        prepared: PreparedCommit,
        reply: oneshot::Sender<bool>,
    },
    NextCandidate {
        id: TransferId,
        attempt: u64,
        reply: oneshot::Sender<String>,
    },
    Committed {
        id: TransferId,
        attempt: u64,
        final_file: FinalFile,
    },
}

enum EngineCommand {
    RegisterUploads {
        expected: String,
        epoch: u64,
        tasks: Vec<UploadTaskRecord>,
        reply: oneshot::Sender<Result<(), DomainError>>,
    },
    ReconcileUpload {
        expected: String,
        id: TransferId,
        outcome: Option<(u64, OperationId, upload::UploadResult)>,
        reply: oneshot::Sender<Result<UploadTaskRecord, DomainError>>,
    },
    Snapshot {
        expected: String,
        reply: oneshot::Sender<Result<TransferSnapshot, DomainError>>,
    },
    Subscribe {
        expected: String,
        reply: oneshot::Sender<Result<mpsc::Receiver<TransferEvent>, DomainError>>,
    },
    Register {
        expected: String,
        epoch: u64,
        tasks: Vec<TransferTask>,
        reply: oneshot::Sender<Result<TransferSnapshot, DomainError>>,
    },
    Control {
        expected: String,
        action: ControlAction,
        ids: Vec<TransferId>,
        reply: oneshot::Sender<Result<ControlOutcome, DomainError>>,
    },
    Remove {
        expected: String,
        ids: Vec<TransferId>,
        delete_local: bool,
        reply: oneshot::Sender<Result<RemoveOutcome, DomainError>>,
    },
    RevealTarget {
        expected: String,
        id: TransferId,
        reply: oneshot::Sender<Result<(FinalFile, String), DomainError>>,
    },
    SessionObserved,
}

struct Runtime {
    task: TransferTask,
    upload: Option<UploadTaskRecord>,
    upload_checkpoint: Option<upload::UploadCheckpoint>,
    attempt: u64,
    disk_name: String,
    candidate_attempt: u32,
    committing: bool,
    cancel_pending: bool,
    restarted_from_scratch: bool,
    stop: Option<mpsc::Sender<()>>,
    last_tick_ms: u64,
    last_checkpoint_ms: u64,
    last_checkpoint_bytes: u64,
    speed: Option<u64>,
    speed_window: (u64, u64),
}

impl Runtime {
    fn has_commit_permit(&self) -> bool {
        self.committing && self.task.staging_state == StagingState::Committing
    }

    fn new(task: TransferTask, now_ms: u64) -> Self {
        let disk_name =
            sanitize_segment(&task.display_name).unwrap_or_else(|| task.transfer_id.0.clone());
        Self {
            task,
            upload: None,
            upload_checkpoint: None,
            attempt: 0,
            disk_name,
            candidate_attempt: 0,
            committing: false,
            cancel_pending: false,
            restarted_from_scratch: false,
            stop: None,
            last_tick_ms: now_ms,
            last_checkpoint_ms: now_ms,
            last_checkpoint_bytes: 0,
            speed: None,
            speed_window: (now_ms, 0),
        }
    }

    fn view(&self) -> TransferTaskView {
        TransferTaskView {
            transfer_id: self.task.transfer_id.clone(),
            upload: self.upload.as_ref().map(|record| {
                Box::new(UploadTaskView {
                    operation_id: record.operation.clone(),
                    target_folder_id: record.target.clone(),
                    source_reverify_required: record.needs_reprobe,
                })
            }),
            source_entry_id: self.task.source_entry_id.clone(),
            name: self.task.display_name.clone(),
            category: self.task.category,
            transferred_bytes: self.task.transferred_bytes,
            total_bytes: self.task.total_bytes,
            speed_bytes_per_sec: if self.task.state == TransferState::Running {
                self.speed
            } else {
                None
            },
            state: self.task.state,
            destination_label: self.task.destination_label.clone(),
            completed_at_ms: self.task.completed_at_ms,
            can_delete_local_file: self.task.state == TransferState::Completed
                && self
                    .task
                    .final_file
                    .as_ref()
                    .is_some_and(|file| file.identity.is_some()),
            error_code: self.task.error_code.clone(),
        }
    }
}

struct Subscriber {
    sender: mpsc::Sender<TransferEvent>,
    resync_pending: bool,
}

struct CurrentSession {
    session_id: String,
    epoch: u64,
}

struct Engine {
    upload: Option<UploadAssembly>,
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    remote: Option<Arc<dyn TransferRemote>>,
    store: Arc<dyn TransferStore>,
    files: Arc<dyn TransferFileSystem>,
    clock: Arc<dyn Clock>,
    rate: Arc<RateLimiter>,
    current: Option<CurrentSession>,
    tasks: HashMap<TransferId, Runtime>,
    revision: u64,
    scheduler: Scheduler,
    subscribers: Vec<Subscriber>,
    attempts: AtomicU64,
    workers: Arc<Mutex<HashMap<u64, JoinHandle<()>>>>,
    reports: mpsc::UnboundedSender<WorkerReport>,
    connections: Arc<Semaphore>,
    queued_count: Arc<AtomicUsize>,
    active_count: Arc<AtomicUsize>,
}

impl Engine {
    fn fence(
        &self,
        expected: &str,
        epoch: Option<u64>,
    ) -> Result<(u64, AccountScope), DomainError> {
        self.session
            .with_committed_account(expected, epoch, |epoch, account| {
                Ok((epoch, account.clone()))
            })
    }

    fn snapshot(&self) -> TransferSnapshot {
        let mut tasks: Vec<TransferTaskView> = self.tasks.values().map(Runtime::view).collect();
        tasks.sort_by(|a, b| a.transfer_id.0.cmp(&b.transfer_id.0));
        TransferSnapshot {
            session_id: self
                .current
                .as_ref()
                .map(|current| current.session_id.clone())
                .unwrap_or_default(),
            revision: self.revision,
            tasks,
        }
    }

    fn emit(&mut self, update: TransferUpdate) {
        if self.session_stale() {
            self.subscribers.clear();
            return;
        }
        let Some(current) = self.current.as_ref() else {
            return;
        };
        self.revision += 1;
        let session_id = current.session_id.clone();
        let revision = self.revision;
        self.subscribers.retain_mut(|subscriber| {
            if subscriber.resync_pending {
                match subscriber.sender.try_send(TransferEvent::ResyncRequired {
                    session_id: session_id.clone(),
                    revision,
                }) {
                    Ok(()) => subscriber.resync_pending = false,
                    Err(mpsc::error::TrySendError::Full(_)) => return true,
                    Err(mpsc::error::TrySendError::Closed(_)) => return false,
                }
            }
            // Keep room for the overflow marker even if this is the last event
            // emitted before the subscriber drains its backlog.
            if subscriber.sender.capacity() == 1 {
                return subscriber
                    .sender
                    .try_send(TransferEvent::ResyncRequired {
                        session_id: session_id.clone(),
                        revision,
                    })
                    .is_ok();
            }
            match subscriber.sender.try_send(TransferEvent::Delta {
                session_id: session_id.clone(),
                revision,
                update: update.clone(),
            }) {
                Ok(()) => true,
                Err(mpsc::error::TrySendError::Full(_)) => {
                    subscriber.resync_pending = true;
                    let _ = subscriber.sender.try_send(TransferEvent::ResyncRequired {
                        session_id: session_id.clone(),
                        revision,
                    });
                    true
                }
                Err(mpsc::error::TrySendError::Closed(_)) => false,
            }
        });
    }

    fn update_counts(&self) {
        self.queued_count
            .store(self.scheduler.queued_count(), Ordering::Relaxed);
        self.active_count
            .store(self.scheduler.active_count(), Ordering::Relaxed);
    }

    fn session_stale(&self) -> bool {
        self.current.as_ref().is_some_and(|current| {
            self.fence(&current.session_id, Some(current.epoch))
                .is_err()
        })
    }

    async fn teardown(&mut self) {
        let workers = std::mem::take(&mut *self.workers.lock().unwrap());
        for handle in workers.values() {
            handle.abort();
        }
        for handle in workers.into_values() {
            let _ = handle.await;
        }
        for runtime in self.tasks.values() {
            if let Some(mut record) = runtime.upload.clone() {
                let _ = self.recover_upload(&mut record).await;
                continue;
            }
            if matches!(
                runtime.task.state,
                TransferState::Queued | TransferState::Running | TransferState::Pausing
            ) {
                let id = runtime.task.transfer_id.clone();
                let bytes = runtime.task.transferred_bytes;
                let _ = store_call(&self.store, move |store| {
                    store.save_task_state(&id, TransferState::Paused, None, Some(bytes))
                })
                .await;
            }
        }
        self.tasks.clear();
        self.subscribers.clear();
        self.scheduler = Scheduler::new(MAX_ACTIVE_DOWNLOADS);
        self.current = None;
        self.revision = 0;
        self.update_counts();
    }

    async fn ensure_session(&mut self, expected: &str) -> Result<(), DomainError> {
        let (epoch, account) = self.fence(expected, None)?;
        if let Some(current) = self.current.as_ref()
            && current.session_id == expected
            && current.epoch == epoch
        {
            return Ok(());
        }
        if self.current.is_some() {
            if self.tasks.values().any(Runtime::has_commit_permit) {
                return Err(DomainError::SessionChanged);
            }
            self.teardown().await;
        }
        let (loaded, uploads) = store_call(&self.store, move |store| {
            Ok((store.load_account(&account)?, store.load_uploads(&account)?))
        })
        .await?;
        let now = self.clock.now_ms();
        let mut recovered = HashMap::new();
        for mut task in loaded {
            self.fence(expected, Some(epoch))?;
            if task.state == TransferState::Removed {
                continue;
            }
            self.recover_task(&mut task).await?;
            if task.state == TransferState::Removed {
                continue;
            }
            recovered.insert(task.transfer_id.clone(), Runtime::new(task, now));
        }
        for mut record in uploads {
            self.fence(expected, Some(epoch))?;
            if record.state != TransferState::Removed {
                self.recover_upload(&mut record).await?;
                recovered.insert(
                    record.transfer_id.clone(),
                    Runtime::from_upload(record, now),
                );
            }
        }
        self.fence(expected, Some(epoch))?;
        self.tasks = recovered;
        self.current = Some(CurrentSession {
            session_id: expected.to_string(),
            epoch,
        });
        self.revision = 0;
        Ok(())
    }

    async fn cleanup_staging(&mut self, task: &mut TransferTask) {
        if let Some(staging) = task.staging.as_ref() {
            let _ = self.files.delete_owned_staging(staging).await;
        }
        let _ = store_call(&self.store, {
            let id = task.transfer_id.clone();
            move |store| store.clear_staging(&id)
        })
        .await;
        task.staging = None;
        task.staging_state = StagingState::Absent;
        task.commit = None;
    }

    async fn complete_from_recovery(
        &mut self,
        task: &mut TransferTask,
        final_file: FinalFile,
    ) -> Result<(), DomainError> {
        store_call(&self.store, {
            let id = task.transfer_id.clone();
            let final_file = final_file.clone();
            move |store| store.mark_completed(&id, &final_file)
        })
        .await?;
        task.state = TransferState::Completed;
        task.final_file = Some(final_file);
        task.completed_at_ms = Some(self.clock.unix_ms());
        task.error_code = None;
        self.cleanup_staging(task).await;
        Ok(())
    }

    async fn paused_fallback(&mut self, task: &mut TransferTask) -> Result<(), DomainError> {
        let mut transferred = task.transferred_bytes;
        let staging_present = match task.staging.as_ref() {
            Some(staging) => self.files.staging_size(&staging.path).await?,
            None => None,
        };
        match staging_present {
            Some(len) => {
                transferred = transferred.min(len);
                if task.staging_state == StagingState::Committing {
                    store_call(&self.store, {
                        let id = task.transfer_id.clone();
                        move |store| store.clear_commit(&id)
                    })
                    .await?;
                    task.staging_state = StagingState::Owned;
                    task.commit = None;
                }
            }
            None => {
                transferred = 0;
                store_call(&self.store, {
                    let id = task.transfer_id.clone();
                    move |store| store.reset_progress(&id)
                })
                .await?;
                task.staging = None;
                task.staging_state = StagingState::None;
                task.commit = None;
            }
        }
        store_call(&self.store, {
            let id = task.transfer_id.clone();
            move |store| {
                store.save_task_state(
                    &id,
                    TransferState::Paused,
                    Some("restarted"),
                    Some(transferred),
                )
            }
        })
        .await?;
        task.state = TransferState::Paused;
        task.transferred_bytes = transferred;
        task.error_code = Some("restarted".into());
        if let Some(staging) = task.staging.as_ref() {
            let _ = self
                .files
                .discard_orphan_prepared(&task.destination_path, &task.transfer_id, &staging.owner)
                .await;
        }
        Ok(())
    }

    /// Resolves a recorded commit intent after a crash: the recorded candidate
    /// is authoritative, then bounded auto-numbering; user files are never deleted.
    async fn recover_commit(&mut self, task: &mut TransferTask) -> Result<(), DomainError> {
        let Some(intent) = task.commit.clone() else {
            return Ok(());
        };
        let destination = task.destination_path.clone();
        let relative_dir = task.relative_dir.clone();
        let state = self
            .files
            .inspect_candidate(&destination, &relative_dir, &intent.candidate)
            .await?;
        let source_len = self.files.staging_size(&intent.source_path).await?;
        if let CandidateState::Present { path, identity } = state
            && identity.is_some()
            && identity == intent.source_identity
            && self.files.staging_size(&path).await? == Some(intent.expected_size)
        {
            return self
                .complete_from_recovery(task, FinalFile { path, identity })
                .await;
        }
        if source_len != Some(intent.expected_size)
            || (intent.source_identity.is_some()
                && self.files.file_identity(&intent.source_path).await? != intent.source_identity)
        {
            return self.paused_fallback(task).await;
        }
        let prepared = PreparedCommit {
            source_path: intent.source_path.clone(),
            source_identity: intent.source_identity.clone(),
            cross_volume: task
                .staging
                .as_ref()
                .is_some_and(|staging| staging.path != intent.source_path),
        };
        let disk_name =
            sanitize_segment(&task.display_name).unwrap_or_else(|| task.transfer_id.0.clone());
        let mut candidates = vec![intent.candidate.clone()];
        for attempt in 1..=MAX_CANDIDATE_ATTEMPTS {
            let name = candidate_name(&disk_name, attempt);
            if name != intent.candidate {
                candidates.push(name);
            }
        }
        for name in candidates {
            if task
                .commit
                .as_ref()
                .is_some_and(|current| current.candidate != name)
            {
                let updated = CommitIntent {
                    candidate: name.clone(),
                    ..intent.clone()
                };
                store_call(&self.store, {
                    let id = task.transfer_id.clone();
                    let updated = updated.clone();
                    move |store| store.record_commit_intent(&id, &updated)
                })
                .await?;
                task.commit = Some(updated);
            }
            match self
                .files
                .finalize_commit(&prepared, &destination, &relative_dir, &name)
                .await?
            {
                CommitOutcome::Committed(final_file) => {
                    return self.complete_from_recovery(task, final_file).await;
                }
                CommitOutcome::NameTaken => {}
            }
        }
        self.paused_fallback(task).await
    }

    async fn recover_task(&mut self, task: &mut TransferTask) -> Result<(), DomainError> {
        if task.removal_intent {
            if task.state == TransferState::Completed {
                let gone = match task.final_file.as_ref() {
                    None => true,
                    Some(file) => {
                        let present = self
                            .files
                            .staging_size(&file.path)
                            .await
                            .unwrap_or(None)
                            .is_some();
                        if !present {
                            true
                        } else if let Some(expected) = file.identity.as_ref() {
                            self.files
                                .file_identity(&file.path)
                                .await
                                .unwrap_or(None)
                                .as_ref()
                                != Some(expected)
                        } else {
                            false
                        }
                    }
                };
                if gone {
                    let _ = store_call(&self.store, {
                        let id = task.transfer_id.clone();
                        move |store| store.mark_removed(&id)
                    })
                    .await;
                    task.state = TransferState::Removed;
                } else {
                    let _ = store_call(&self.store, {
                        let id = task.transfer_id.clone();
                        move |store| store.clear_intent(&id)
                    })
                    .await;
                    task.removal_intent = false;
                }
            } else {
                if let Some(staging) = task.staging.as_ref() {
                    let _ = self.files.delete_owned_staging(staging).await;
                    let _ = self
                        .files
                        .discard_orphan_prepared(
                            &task.destination_path,
                            &task.transfer_id,
                            &staging.owner,
                        )
                        .await;
                }
                let _ = store_call(&self.store, {
                    let id = task.transfer_id.clone();
                    move |store| store.mark_removed(&id)
                })
                .await;
                task.state = TransferState::Removed;
            }
            return Ok(());
        }
        if task.staging_state == StagingState::Committing {
            self.recover_commit(task).await?;
            return Ok(());
        }
        if task.state == TransferState::Completed {
            self.cleanup_staging(task).await;
            return Ok(());
        }
        self.paused_fallback(task).await
    }

    async fn start_task(&mut self, id: &TransferId) {
        let Some(runtime) = self.tasks.get(id) else {
            self.scheduler.release_slot();
            return;
        };
        if runtime.task.state != TransferState::Queued {
            self.scheduler.release_slot();
            return;
        }
        if runtime.upload.is_some() {
            self.start_upload(id).await;
            return;
        }
        if runtime.task.staging_state == StagingState::Committing {
            let mut task = runtime.task.clone();
            if self.recover_commit(&mut task).await.is_err() {
                self.tasks.get_mut(id).unwrap().task = task;
                self.scheduler.release_slot();
                return;
            }
            let paused = {
                let runtime = self.tasks.get_mut(id).unwrap();
                runtime.task = task;
                runtime.task.state == TransferState::Paused
            };
            if paused {
                let queued = store_call(&self.store, {
                    let id = id.clone();
                    move |store| store.save_task_state(&id, TransferState::Queued, None, None)
                })
                .await;
                if let Err(error) = queued {
                    self.fail_runtime(id, error).await;
                    return;
                }
                self.tasks.get_mut(id).unwrap().task.state = TransferState::Queued;
            }
            let runtime = self.tasks.get_mut(id).unwrap();
            if runtime.task.state != TransferState::Queued {
                let view = runtime.view();
                let completed = runtime.task.state == TransferState::Completed;
                if completed {
                    self.emit(TransferUpdate::Task(view));
                }
                self.scheduler.release_slot();
                self.update_counts();
                return;
            }
        }
        let now = self.clock.now_ms();
        let mut task = self.tasks.get(id).unwrap().task.clone();
        if let Err(error) = self.ensure_staging(&mut task).await {
            self.tasks.get_mut(id).unwrap().task = task;
            self.fail_runtime(id, error).await;
            return;
        }
        self.tasks.get_mut(id).unwrap().task = task;
        let persisted = store_call(&self.store, {
            let id = id.clone();
            move |store| store.save_task_state(&id, TransferState::Running, None, None)
        })
        .await;
        if let Err(error) = persisted {
            self.fail_runtime(id, error).await;
            return;
        }
        let segments = match store_call(&self.store, {
            let id = id.clone();
            move |store| store.load_segments(&id)
        })
        .await
        {
            Ok(segments) => segments,
            Err(error) => {
                self.fail_runtime(id, error).await;
                return;
            }
        };
        let attempt = self.attempts.fetch_add(1, Ordering::Relaxed) + 1;
        let (stop_tx, stop_rx) = mpsc::channel(1);
        let context = {
            let runtime = self.tasks.get_mut(id).unwrap();
            runtime.task.state = TransferState::Running;
            runtime.task.error_code = None;
            runtime.attempt = attempt;
            runtime.last_tick_ms = now;
            runtime.last_checkpoint_ms = now;
            runtime.last_checkpoint_bytes = runtime.task.transferred_bytes;
            runtime.speed_window = (now, runtime.task.transferred_bytes);
            runtime.speed = None;
            runtime.stop = Some(stop_tx);
            WorkerContext {
                task: runtime.task.clone(),
                attempt,
                initial_candidate: candidate_name(&runtime.disk_name, runtime.candidate_attempt),
                remote: self.remote.clone(),
                files: Arc::clone(&self.files),
                rate: Arc::clone(&self.rate),
                clock: Arc::clone(&self.clock),
                reports: self.reports.clone(),
                stop: stop_rx,
                connections: Arc::clone(&self.connections),
                segments,
            }
        };
        let view = self.tasks.get(id).unwrap().view();
        self.emit(TransferUpdate::Task(view));
        let handle = tokio::spawn(run_worker(context));
        self.workers.lock().unwrap().insert(attempt, handle);
        self.update_counts();
    }

    async fn ensure_staging(&mut self, task: &mut TransferTask) -> Result<(), DomainError> {
        if let Some(staging) = task.staging.as_ref() {
            let len = self.files.staging_size(&staging.path).await?;
            let identity_ok = match (len, staging.identity.as_ref()) {
                (Some(_), Some(expected)) => {
                    self.files.file_identity(&staging.path).await?.as_ref() == Some(expected)
                }
                (Some(_), None) => true,
                (None, _) => false,
            };
            if identity_ok {
                let len = len.unwrap();
                let segments = store_call(&self.store, {
                    let id = task.transfer_id.clone();
                    move |store| store.load_segments(&id)
                })
                .await?;
                if segments.is_empty() {
                    // Resume continues from the actual staging length: a worker may
                    // have appended past the last checkpoint before it stopped.
                    if task.transferred_bytes != len {
                        task.transferred_bytes = len;
                        store_call(&self.store, {
                            let id = task.transfer_id.clone();
                            let bytes = len;
                            move |store| store.checkpoint_progress(&id, bytes)
                        })
                        .await?;
                    }
                    return Ok(());
                }
                let seg_sum: u64 = segments.iter().map(|seg| seg.downloaded_bytes).sum();
                let size_ok = task.total_bytes.is_none_or(|total| len >= total) || seg_sum == 0;
                if size_ok {
                    if task.transferred_bytes != seg_sum {
                        task.transferred_bytes = seg_sum;
                        store_call(&self.store, {
                            let id = task.transfer_id.clone();
                            let bytes = seg_sum;
                            move |store| store.checkpoint_progress(&id, bytes)
                        })
                        .await?;
                    }
                    return Ok(());
                }
            }
            let _ = self.files.delete_owned_staging(staging).await;
            task.staging = None;
            task.staging_state = StagingState::None;
            task.transferred_bytes = 0;
            store_call(&self.store, {
                let id = task.transfer_id.clone();
                move |store| store.reset_progress(&id)
            })
            .await?;
        }
        let owner = format!("o-{}", random_tag(&[&task.transfer_id.0]));
        let staging = self.files.create_staging(&task.transfer_id, &owner).await?;
        store_call(&self.store, {
            let id = task.transfer_id.clone();
            let staging = staging.clone();
            move |store| store.record_staging(&id, &staging)
        })
        .await?;
        task.staging = Some(staging);
        task.staging_state = StagingState::Owned;
        Ok(())
    }

    async fn fail_runtime(&mut self, id: &TransferId, error: DomainError) {
        let code = stable_code(error);
        let Some(runtime) = self.tasks.get_mut(id) else {
            self.scheduler.release_slot();
            return;
        };
        let attempt = runtime.attempt;
        let worker = self.workers.lock().unwrap().remove(&attempt);
        if let Some(worker) = worker {
            worker.abort();
            let _ = worker.await;
        }
        let persisted = if let Some(mut next) = runtime.upload.clone() {
            next.state = TransferState::Failed;
            next.error = Some(code.into());
            self.save_upload(next).await
        } else {
            let bytes = runtime.task.transferred_bytes;
            store_call(&self.store, {
                let id = id.clone();
                move |store| {
                    store.save_task_state(&id, TransferState::Failed, Some(code), Some(bytes))
                }
            })
            .await
        };
        let runtime = self.tasks.get_mut(id).unwrap();
        let code = if persisted.is_ok() {
            code
        } else {
            "storage_failed"
        };
        runtime.task.state = TransferState::Failed;
        runtime.task.error_code = Some(code.to_string());
        runtime.committing = false;
        runtime.stop = None;
        runtime.speed = None;
        // Late reports from the stopped worker must not overwrite the failure.
        runtime.attempt = 0;
        let view = runtime.view();
        self.emit(TransferUpdate::Task(view));
        self.scheduler.release_slot();
        self.update_counts();
    }

    async fn pump(&mut self) {
        while !self.session_stale() {
            let Some(id) = self.scheduler.take_next() else {
                break;
            };
            self.start_task(&id).await;
        }
        self.update_counts();
    }

    async fn remove_task(&mut self, id: &TransferId) -> Result<(), DomainError> {
        let Some(runtime) = self.tasks.get(id) else {
            return Ok(());
        };
        if runtime.upload.is_some() {
            return self.remove_upload(id).await;
        }
        let staging = runtime.task.staging.clone();
        let destination = runtime.task.destination_path.clone();
        let owner = staging.as_ref().map(|file| file.owner.clone());
        store_call(&self.store, {
            let id = id.clone();
            move |store| store.set_removal_intent(&id)
        })
        .await?;
        if let Some(staging) = staging.as_ref() {
            let _ = self.files.delete_owned_staging(staging).await;
        }
        if let Some(owner) = owner {
            let _ = self
                .files
                .discard_orphan_prepared(&destination, id, &owner)
                .await;
        }
        store_call(&self.store, {
            let id = id.clone();
            move |store| store.mark_removed(&id)
        })
        .await?;
        self.tasks.remove(id);
        self.emit(TransferUpdate::Removed(id.clone()));
        Ok(())
    }

    async fn handle_control(
        &mut self,
        action: ControlAction,
        ids: Vec<TransferId>,
    ) -> Result<ControlOutcome, DomainError> {
        let mut skipped = 0u64;
        let mut to_start = false;
        for id in ids {
            if self
                .tasks
                .get(&id)
                .is_some_and(|runtime| runtime.upload.is_some())
            {
                if matches!(action, ControlAction::Resume | ControlAction::Retry) {
                    self.capability.require_enabled(UPLOAD_ENQUEUE_OPERATION)?;
                }
                if self.control_upload(action, &id).await? {
                    to_start |= matches!(action, ControlAction::Resume | ControlAction::Retry);
                } else {
                    skipped += 1;
                }
                continue;
            }
            let Some(runtime) = self.tasks.get_mut(&id) else {
                skipped += 1;
                continue;
            };
            let state = runtime.task.state;
            match action {
                ControlAction::Pause => {
                    if runtime.committing || state == TransferState::Pausing {
                        skipped += 1;
                        continue;
                    }
                    match state {
                        TransferState::Queued => {
                            store_call(&self.store, {
                                let id = id.clone();
                                move |store| {
                                    store.save_task_state(&id, TransferState::Paused, None, None)
                                }
                            })
                            .await?;
                            runtime.task.state = TransferState::Paused;
                            self.scheduler.remove_queued(&id);
                            let view = runtime.view();
                            self.emit(TransferUpdate::Task(view));
                        }
                        TransferState::Running => {
                            store_call(&self.store, {
                                let id = id.clone();
                                move |store| {
                                    store.save_task_state(&id, TransferState::Pausing, None, None)
                                }
                            })
                            .await?;
                            runtime.task.state = TransferState::Pausing;
                            if let Some(stop) = runtime.stop.as_ref() {
                                let _ = stop.try_send(());
                            }
                            let view = runtime.view();
                            self.emit(TransferUpdate::Task(view));
                        }
                        _ => skipped += 1,
                    }
                }
                ControlAction::Resume | ControlAction::Retry => {
                    self.capability.require_enabled(ENQUEUE_OPERATION)?;
                    let eligible = if action == ControlAction::Resume {
                        state == TransferState::Paused
                    } else {
                        state == TransferState::Failed
                    };
                    if !eligible || runtime.committing {
                        skipped += 1;
                        continue;
                    }
                    store_call(&self.store, {
                        let id = id.clone();
                        move |store| store.save_task_state(&id, TransferState::Queued, None, None)
                    })
                    .await?;
                    runtime.task.state = TransferState::Queued;
                    runtime.task.error_code = None;
                    runtime.cancel_pending = false;
                    runtime.restarted_from_scratch = false;
                    runtime.candidate_attempt = 0;
                    self.scheduler.enqueue(id.clone());
                    let view = runtime.view();
                    self.emit(TransferUpdate::Task(view));
                    to_start = true;
                }
                ControlAction::Cancel => {
                    if runtime.committing {
                        skipped += 1;
                        continue;
                    }
                    match state {
                        TransferState::Queued => {
                            self.remove_task(&id).await?;
                        }
                        TransferState::Running | TransferState::Pausing => {
                            runtime.cancel_pending = true;
                            let stop = runtime.stop.clone();
                            if state == TransferState::Running {
                                store_call(&self.store, {
                                    let id = id.clone();
                                    move |store| {
                                        store.save_task_state(
                                            &id,
                                            TransferState::Pausing,
                                            None,
                                            None,
                                        )
                                    }
                                })
                                .await?;
                                runtime.task.state = TransferState::Pausing;
                                let view = runtime.view();
                                self.emit(TransferUpdate::Task(view));
                            }
                            if let Some(stop) = stop {
                                let _ = stop.try_send(());
                            }
                        }
                        _ => skipped += 1,
                    }
                }
            }
        }
        if to_start {
            self.pump().await;
        }
        self.update_counts();
        Ok(ControlOutcome {
            snapshot: self.snapshot(),
            skipped_count: skipped,
        })
    }

    async fn handle_remove(
        &mut self,
        ids: Vec<TransferId>,
        delete_local: bool,
    ) -> Result<RemoveOutcome, DomainError> {
        for id in &ids {
            if let Some(runtime) = self.tasks.get(id) {
                if runtime.task.state.is_active() || runtime.committing {
                    return Err(DomainError::InvalidInput);
                }
                if delete_local
                    && !(runtime.task.state == TransferState::Completed
                        && runtime
                            .task
                            .final_file
                            .as_ref()
                            .is_some_and(|file| file.identity.is_some()))
                {
                    return Err(DomainError::InvalidInput);
                }
            }
        }
        let mut missing_local_file_names = Vec::new();
        let mut failed_file_deletes = Vec::new();
        for id in ids {
            let Some(runtime) = self.tasks.get(&id) else {
                continue;
            };
            if !runtime.task.state.accepts_remove() {
                continue;
            }
            let task = runtime.task.clone();
            if delete_local && task.state == TransferState::Completed {
                let Some(final_file) = task.final_file.clone() else {
                    continue;
                };
                if let Err(error) = store_call(&self.store, {
                    let id = id.clone();
                    move |store| store.set_removal_intent(&id)
                })
                .await
                {
                    failed_file_deletes.push(FailedFileDelete {
                        transfer_id: id.clone(),
                        name: task.display_name.clone(),
                        code: stable_code(error).to_string(),
                    });
                    continue;
                }
                match self.files.delete_completed(&final_file).await {
                    Ok(DeleteOutcome::Deleted) => {
                        if self.remove_task(&id).await.is_err() {
                            failed_file_deletes.push(FailedFileDelete {
                                transfer_id: id.clone(),
                                name: task.display_name.clone(),
                                code: "storage_failed".to_string(),
                            });
                        }
                    }
                    Ok(DeleteOutcome::Missing) => {
                        missing_local_file_names.push(task.display_name.clone());
                        if self.remove_task(&id).await.is_err() {
                            failed_file_deletes.push(FailedFileDelete {
                                transfer_id: id.clone(),
                                name: task.display_name.clone(),
                                code: "storage_failed".to_string(),
                            });
                        }
                    }
                    Ok(DeleteOutcome::IdentityMismatch) => {
                        let _ = store_call(&self.store, {
                            let id = id.clone();
                            move |store| store.clear_intent(&id)
                        })
                        .await;
                        failed_file_deletes.push(FailedFileDelete {
                            transfer_id: id.clone(),
                            name: task.display_name.clone(),
                            code: "transfer_source_mismatch".to_string(),
                        });
                    }
                    Err(error) => {
                        failed_file_deletes.push(FailedFileDelete {
                            transfer_id: id.clone(),
                            name: task.display_name.clone(),
                            code: stable_code(error).to_string(),
                        });
                    }
                }
            } else if let Err(error) = self.remove_task(&id).await {
                failed_file_deletes.push(FailedFileDelete {
                    transfer_id: id.clone(),
                    name: task.display_name.clone(),
                    code: stable_code(error).to_string(),
                });
            }
        }
        Ok(RemoveOutcome {
            snapshot: self.snapshot(),
            missing_local_file_names,
            failed_file_deletes,
        })
    }

    async fn handle_report(&mut self, report: WorkerReport) {
        let stale = self.session_stale();
        let (id, attempt) = match &report {
            WorkerReport::UploadCheckpoint { id, attempt, .. }
            | WorkerReport::UploadSettled { id, attempt, .. }
            | WorkerReport::Progress { id, attempt, .. }
            | WorkerReport::SegmentsInitialized { id, attempt, .. }
            | WorkerReport::SegmentCheckpoint { id, attempt, .. }
            | WorkerReport::IdentityAdopted { id, attempt, .. }
            | WorkerReport::Stopped { id, attempt, .. }
            | WorkerReport::Failed { id, attempt, .. }
            | WorkerReport::SourceMismatch { id, attempt }
            | WorkerReport::RangeMismatch { id, attempt }
            | WorkerReport::BytesComplete { id, attempt, .. }
            | WorkerReport::Permit { id, attempt, .. }
            | WorkerReport::NextCandidate { id, attempt, .. }
            | WorkerReport::Committed { id, attempt, .. } => (id.clone(), *attempt),
        };
        let Some(runtime) = self.tasks.get_mut(&id) else {
            return;
        };
        if runtime.attempt != attempt || (stale && !runtime.has_commit_permit()) {
            return;
        }
        if matches!(
            report,
            WorkerReport::Stopped { .. }
                | WorkerReport::Failed { .. }
                | WorkerReport::SourceMismatch { .. }
                | WorkerReport::RangeMismatch { .. }
                | WorkerReport::UploadSettled { .. }
                | WorkerReport::Committed { .. }
        ) {
            self.workers.lock().unwrap().remove(&attempt);
        }
        let now = self.clock.now_ms();
        match report {
            WorkerReport::UploadCheckpoint {
                checkpoint, reply, ..
            } => {
                let result = self.checkpoint_upload(&id, checkpoint).await;
                let _ = reply.send(result.is_ok());
                if let Err(error) = result {
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                }
            }
            WorkerReport::UploadSettled { status, .. } => self.settle_upload(&id, status).await,
            WorkerReport::Progress { bytes, .. } => {
                let is_upload = runtime.upload.is_some();
                runtime.task.transferred_bytes = if is_upload {
                    runtime.task.transferred_bytes.max(bytes)
                } else {
                    bytes
                };
                let (window_start, window_bytes) = runtime.speed_window;
                if now.saturating_sub(window_start) >= 1000 {
                    runtime.speed = Some(
                        bytes.saturating_sub(window_bytes).saturating_mul(1000)
                            / now.saturating_sub(window_start).max(1),
                    );
                    runtime.speed_window = (now, bytes);
                }
                if !is_upload
                    && (bytes.saturating_sub(runtime.last_checkpoint_bytes) >= CHECKPOINT_BYTES
                        || now.saturating_sub(runtime.last_checkpoint_ms) >= CHECKPOINT_INTERVAL_MS)
                {
                    let checkpoint = store_call(&self.store, {
                        let id = id.clone();
                        move |store| store.checkpoint_progress(&id, bytes)
                    })
                    .await;
                    if let Err(error) = checkpoint {
                        if let Some(stop) = runtime.stop.as_ref() {
                            let _ = stop.try_send(());
                        }
                        self.fail_runtime(&id, error).await;
                        self.pump().await;
                        return;
                    }
                    runtime.last_checkpoint_bytes = bytes;
                    runtime.last_checkpoint_ms = now;
                }
                if now.saturating_sub(runtime.last_tick_ms) >= PROGRESS_TICK_MS {
                    runtime.last_tick_ms = now;
                    let view = runtime.view();
                    self.emit(TransferUpdate::Task(view));
                }
            }
            WorkerReport::SegmentsInitialized {
                segments, reply, ..
            } => {
                let persisted = store_call(&self.store, {
                    let id = id.clone();
                    move |store| store.save_segments(&id, &segments)
                })
                .await;
                if let Err(error) = persisted {
                    let _ = reply.send(false);
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                    return;
                }
                let _ = reply.send(true);
            }
            WorkerReport::SegmentCheckpoint {
                segment_index,
                downloaded_bytes,
                total_bytes,
                ..
            } => {
                runtime.task.transferred_bytes = total_bytes;
                let (window_start, window_bytes) = runtime.speed_window;
                if now.saturating_sub(window_start) >= 1000 {
                    runtime.speed = Some(
                        total_bytes
                            .saturating_sub(window_bytes)
                            .saturating_mul(1000)
                            / now.saturating_sub(window_start).max(1),
                    );
                    runtime.speed_window = (now, total_bytes);
                }
                let checkpoint = store_call(&self.store, {
                    let id = id.clone();
                    move |store| {
                        store.checkpoint_segment(&id, segment_index, downloaded_bytes, total_bytes)
                    }
                })
                .await;
                if let Err(error) = checkpoint {
                    if let Some(stop) = runtime.stop.as_ref() {
                        let _ = stop.try_send(());
                    }
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                    return;
                }
                runtime.last_checkpoint_bytes = total_bytes;
                runtime.last_checkpoint_ms = now;
                if now.saturating_sub(runtime.last_tick_ms) >= PROGRESS_TICK_MS {
                    runtime.last_tick_ms = now;
                    let view = runtime.view();
                    self.emit(TransferUpdate::Task(view));
                }
            }
            WorkerReport::IdentityAdopted {
                identity,
                total,
                reply,
                ..
            } => {
                let persisted = store_call(&self.store, {
                    let id = id.clone();
                    let identity = identity.clone();
                    move |store| store.set_source_metadata(&id, &identity, total)
                })
                .await;
                if let Err(error) = persisted {
                    let _ = reply.send(false);
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                } else {
                    runtime.task.source_identity = identity;
                    runtime.task.total_bytes = Some(total);
                    let _ = reply.send(true);
                }
            }
            WorkerReport::Stopped { bytes, .. } => {
                runtime.task.transferred_bytes = bytes;
                runtime.stop = None;
                runtime.speed = None;
                if runtime.cancel_pending {
                    if self.remove_task(&id).await.is_err() {
                        self.fail_runtime(&id, DomainError::StorageFailed).await;
                        self.pump().await;
                        return;
                    }
                } else {
                    let persisted = store_call(&self.store, {
                        let id = id.clone();
                        move |store| {
                            store.save_task_state(&id, TransferState::Paused, None, Some(bytes))
                        }
                    })
                    .await;
                    if let Err(error) = persisted {
                        self.fail_runtime(&id, error).await;
                        self.pump().await;
                        return;
                    } else {
                        let runtime = self.tasks.get_mut(&id).unwrap();
                        runtime.task.state = TransferState::Paused;
                        let view = runtime.view();
                        self.emit(TransferUpdate::Task(view));
                    }
                }
                self.scheduler.release_slot();
                self.pump().await;
            }
            WorkerReport::Failed { error, .. } => {
                self.fail_runtime(&id, error).await;
                self.pump().await;
            }
            WorkerReport::SourceMismatch { .. } => {
                let reset = self.reset_breakpoint(&id).await;
                let error = reset.err().unwrap_or(DomainError::TransferSourceMismatch);
                self.fail_runtime(&id, error).await;
                self.pump().await;
            }
            WorkerReport::RangeMismatch { .. } => {
                if runtime.restarted_from_scratch {
                    self.fail_runtime(&id, DomainError::TransferSourceMismatch)
                        .await;
                    self.pump().await;
                    return;
                }
                runtime.restarted_from_scratch = true;
                if let Err(error) = self.reset_breakpoint(&id).await {
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                    return;
                }
                let runtime = self.tasks.get_mut(&id).unwrap();
                runtime.task.state = TransferState::Queued;
                runtime.stop = None;
                let view = runtime.view();
                self.emit(TransferUpdate::Task(view));
                self.scheduler.release_slot();
                self.scheduler.enqueue(id.clone());
                self.pump().await;
            }
            WorkerReport::BytesComplete {
                bytes,
                identity,
                reply,
                ..
            } => {
                runtime.task.transferred_bytes = bytes;
                if let Some(staging) = runtime.task.staging.as_mut() {
                    staging.identity = identity;
                    let staging = staging.clone();
                    let persisted = store_call(&self.store, {
                        let id = id.clone();
                        move |store| store.record_staging(&id, &staging)
                    })
                    .await;
                    if let Err(error) = persisted {
                        let _ = reply.send(false);
                        self.fail_runtime(&id, error).await;
                        self.pump().await;
                        return;
                    }
                }
                let _ = reply.send(true);
            }
            WorkerReport::Permit {
                prepared, reply, ..
            } => {
                let current = self.current.as_ref();
                let permitted = match current {
                    Some(current) => self.fence(&current.session_id, Some(current.epoch)).is_ok(),
                    None => false,
                };
                if !permitted {
                    let _ = reply.send(false);
                    return;
                }
                let runtime = self.tasks.get_mut(&id).unwrap();
                let intent = CommitIntent {
                    candidate: candidate_name(&runtime.disk_name, runtime.candidate_attempt),
                    expected_size: runtime
                        .task
                        .total_bytes
                        .unwrap_or(runtime.task.transferred_bytes),
                    source_path: prepared.source_path.clone(),
                    source_identity: prepared.source_identity.clone(),
                };
                let recorded = store_call(&self.store, {
                    let id = id.clone();
                    let intent = intent.clone();
                    move |store| store.record_commit_intent(&id, &intent)
                })
                .await;
                match recorded {
                    Ok(()) => {
                        let runtime = self.tasks.get_mut(&id).unwrap();
                        runtime.committing = true;
                        runtime.task.commit = Some(intent);
                        runtime.task.staging_state = StagingState::Committing;
                        let _ = reply.send(true);
                    }
                    Err(error) => {
                        let _ = reply.send(false);
                        self.fail_runtime(&id, error).await;
                        self.pump().await;
                    }
                }
            }
            WorkerReport::NextCandidate { reply, .. } => {
                runtime.candidate_attempt += 1;
                if runtime.candidate_attempt > MAX_CANDIDATE_ATTEMPTS {
                    let _ = reply.send(String::new());
                    self.fail_runtime(&id, DomainError::FileFailed).await;
                    self.pump().await;
                    return;
                }
                let name = candidate_name(&runtime.disk_name, runtime.candidate_attempt);
                if let Some(intent) = runtime.task.commit.as_mut() {
                    intent.candidate = name.clone();
                    let intent = intent.clone();
                    let persisted = store_call(&self.store, {
                        let id = id.clone();
                        move |store| store.record_commit_intent(&id, &intent)
                    })
                    .await;
                    if let Err(error) = persisted {
                        let _ = reply.send(String::new());
                        self.fail_runtime(&id, error).await;
                        self.pump().await;
                        return;
                    }
                }
                let _ = reply.send(name);
            }
            WorkerReport::Committed { final_file, .. } => {
                let marked = store_call(&self.store, {
                    let id = id.clone();
                    let final_file = final_file.clone();
                    move |store| store.mark_completed(&id, &final_file)
                })
                .await;
                if let Err(error) = marked {
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                    return;
                }
                let runtime = self.tasks.get_mut(&id).unwrap();
                runtime.task.state = TransferState::Completed;
                runtime.task.final_file = Some(final_file);
                runtime.task.completed_at_ms = Some(self.clock.unix_ms());
                runtime.task.error_code = None;
                runtime.committing = false;
                runtime.stop = None;
                runtime.speed = None;
                let mut task = runtime.task.clone();
                let view = runtime.view();
                self.emit(TransferUpdate::Task(view));
                self.cleanup_staging(&mut task).await;
                self.tasks.get_mut(&id).unwrap().task = task;
                self.scheduler.release_slot();
                self.pump().await;
            }
        }
    }
    async fn reset_breakpoint(&mut self, id: &TransferId) -> Result<(), DomainError> {
        let runtime = self.tasks.get_mut(id).expect("worker report has a task");
        if let Some(staging) = runtime.task.staging.as_ref() {
            self.files.delete_owned_staging(staging).await?;
        }
        store_call(&self.store, {
            let id = id.clone();
            move |store| store.reset_progress(&id)
        })
        .await?;
        runtime.task.transferred_bytes = 0;
        runtime.task.staging = None;
        runtime.task.staging_state = StagingState::None;
        Ok(())
    }
}

struct WorkerContext {
    task: TransferTask,
    attempt: u64,
    initial_candidate: String,
    remote: Option<Arc<dyn TransferRemote>>,
    files: Arc<dyn TransferFileSystem>,
    rate: Arc<RateLimiter>,
    clock: Arc<dyn Clock>,
    reports: mpsc::UnboundedSender<WorkerReport>,
    stop: mpsc::Receiver<()>,
    connections: Arc<Semaphore>,
    segments: Vec<SegmentCheckpoint>,
}

fn partition_segments(total: u64, count: usize) -> Vec<SegmentCheckpoint> {
    let count = count.max(1) as u64;
    let base = total / count;
    let rem = total % count;
    let mut offset = 0_u64;
    let mut out = Vec::new();
    for index in 0..count {
        let len = base + u64::from(index < rem);
        if len == 0 {
            continue;
        }
        out.push(SegmentCheckpoint {
            segment_index: out.len() as u32,
            start_offset: offset,
            end_offset: offset + len,
            downloaded_bytes: 0,
        });
        offset += len;
    }
    out
}

async fn flush_append_buffer(
    writer: &mut Box<dyn StagingWriter>,
    buffer: &mut Vec<u8>,
) -> Result<(), DomainError> {
    if !buffer.is_empty() {
        writer.append(buffer).await?;
        buffer.clear();
    }
    Ok(())
}

async fn resolve_valid_source(
    context: &WorkerContext,
    remote: &Arc<dyn TransferRemote>,
    identity: &mut String,
    total: &mut u64,
    has_progress: bool,
) -> Result<mypikpak_domain::transfers::DownloadSource, WorkerReport> {
    let id = &context.task.transfer_id;
    let attempt = context.attempt;
    let account = &context.task.account_scope;
    let mut refreshed = false;
    loop {
        let source = match remote
            .resolve_source(account, &context.task.source_entry_id)
            .await
        {
            Ok(source) => source,
            Err(DomainError::TransferSourceExpired) if !refreshed => {
                refreshed = true;
                continue;
            }
            Err(error) => {
                return Err(WorkerReport::Failed {
                    id: id.clone(),
                    attempt,
                    error,
                });
            }
        };
        if source.kind != DownloadSourceKind::File {
            return Err(WorkerReport::Failed {
                id: id.clone(),
                attempt,
                error: DomainError::InvalidInput,
            });
        }
        let Some(source_size) = source.size_bytes else {
            return Err(WorkerReport::Failed {
                id: id.clone(),
                attempt,
                error: DomainError::DriveInvalidResponse,
            });
        };
        if source.identity != *identity || source_size != *total {
            if has_progress {
                return Err(WorkerReport::SourceMismatch {
                    id: id.clone(),
                    attempt,
                });
            }
            *identity = source.identity.clone();
            *total = source_size;
            let (reply, persisted) = oneshot::channel();
            let _ = context.reports.send(WorkerReport::IdentityAdopted {
                id: id.clone(),
                attempt,
                identity: identity.clone(),
                total: *total,
                reply,
            });
            if !persisted.await.unwrap_or(false) {
                return Err(WorkerReport::Failed {
                    id: id.clone(),
                    attempt,
                    error: DomainError::StorageFailed,
                });
            }
        }
        if source.expires_at_ms <= context.clock.now_ms() {
            if refreshed {
                return Err(WorkerReport::Failed {
                    id: id.clone(),
                    attempt,
                    error: DomainError::TransferSourceExpired,
                });
            }
            refreshed = true;
            continue;
        }
        if source.token.is_none() {
            return Err(WorkerReport::Failed {
                id: id.clone(),
                attempt,
                error: DomainError::DriveInvalidResponse,
            });
        }
        return Ok(source);
    }
}

async fn stopped_report(
    mut writer: Box<dyn StagingWriter>,
    id: TransferId,
    attempt: u64,
    bytes: u64,
) -> WorkerReport {
    let synced = writer.sync_data().await;
    let closed = writer.close().await;
    match synced.and(closed) {
        Ok(()) => WorkerReport::Stopped { id, attempt, bytes },
        Err(error) => WorkerReport::Failed { id, attempt, error },
    }
}

async fn run_single_stream(
    context: &mut WorkerContext,
    staging: &StagingFile,
    offset: u64,
    total: u64,
    mut stream: mypikpak_domain::transfers::DownloadStream,
) -> Result<(u64, Option<FileIdentity>), Option<WorkerReport>> {
    let id = context.task.transfer_id.clone();
    let attempt = context.attempt;
    let mut writer = match context.files.open_append(&staging.path, offset).await {
        Ok(writer) => writer,
        Err(error) => {
            return Err(Some(WorkerReport::Failed { id, attempt, error }));
        }
    };
    let mut buffer = Vec::with_capacity(WRITE_BUFFER_BYTES.min((total - offset) as usize + 1));
    let mut transferred = offset;
    while transferred < total {
        let want = MAX_CHUNK_BYTES.min(total - transferred);
        let grant = tokio::select! {
            grant = context.rate.acquire(want) => grant,
            _ = context.stop.recv() => {
                if let Err(error) = flush_append_buffer(&mut writer, &mut buffer).await {
                    let _ = writer.close().await;
                    return Err(Some(WorkerReport::Failed { id, attempt, error }));
                }
                let report = stopped_report(writer, id, attempt, transferred).await;
                return Err(Some(report));
            }
        };
        let chunk = tokio::select! {
            chunk = stream.chunks.next_chunk(grant) => chunk,
            _ = context.stop.recv() => {
                if let Err(error) = flush_append_buffer(&mut writer, &mut buffer).await {
                    let _ = writer.close().await;
                    return Err(Some(WorkerReport::Failed { id, attempt, error }));
                }
                let report = stopped_report(writer, id, attempt, transferred).await;
                return Err(Some(report));
            }
        };
        let bytes = match chunk {
            Ok(Some(bytes)) if !bytes.is_empty() && bytes.len() as u64 <= grant => bytes,
            Ok(_) => {
                let _ = flush_append_buffer(&mut writer, &mut buffer).await;
                let _ = writer.close().await;
                return Err(Some(WorkerReport::Failed {
                    id,
                    attempt,
                    error: DomainError::NetworkFailed,
                }));
            }
            Err(error) => {
                let _ = flush_append_buffer(&mut writer, &mut buffer).await;
                let _ = writer.close().await;
                return Err(Some(WorkerReport::Failed { id, attempt, error }));
            }
        };
        buffer.extend_from_slice(&bytes);
        if buffer.len() >= WRITE_BUFFER_BYTES
            && let Err(error) = flush_append_buffer(&mut writer, &mut buffer).await
        {
            let _ = writer.close().await;
            return Err(Some(WorkerReport::Failed { id, attempt, error }));
        }
        transferred += bytes.len() as u64;
        let _ = context.reports.send(WorkerReport::Progress {
            id: id.clone(),
            attempt,
            bytes: transferred,
        });
        if context.stop.try_recv().is_ok() {
            if let Err(error) = flush_append_buffer(&mut writer, &mut buffer).await {
                let _ = writer.close().await;
                return Err(Some(WorkerReport::Failed { id, attempt, error }));
            }
            let report = stopped_report(writer, id, attempt, transferred).await;
            return Err(Some(report));
        }
    }
    if let Err(error) = flush_append_buffer(&mut writer, &mut buffer).await {
        let _ = writer.close().await;
        return Err(Some(WorkerReport::Failed { id, attempt, error }));
    }
    let staging_identity = match writer.sync_data().await {
        Ok(identity) => identity,
        Err(error) => {
            let _ = writer.close().await;
            return Err(Some(WorkerReport::Failed { id, attempt, error }));
        }
    };
    if let Err(error) = writer.close().await {
        return Err(Some(WorkerReport::Failed { id, attempt, error }));
    }
    Ok((transferred, staging_identity))
}

struct SegmentTaskParams {
    id: TransferId,
    attempt: u64,
    account: AccountScope,
    entry_id: EntryId,
    identity: String,
    total: u64,
    token: mypikpak_domain::transfers::DownloadSourceToken,
    remote: Arc<dyn TransferRemote>,
    writer: Arc<dyn SegmentedWriter>,
    rate: Arc<RateLimiter>,
    clock: Arc<dyn Clock>,
    connections: Arc<Semaphore>,
    reports: mpsc::UnboundedSender<WorkerReport>,
    total_transferred: Arc<AtomicU64>,
    stop: watch::Receiver<bool>,
    segment: SegmentCheckpoint,
    preopened: Option<mypikpak_domain::transfers::DownloadStream>,
}

async fn run_segment(mut params: SegmentTaskParams) -> Result<(), DomainError> {
    let seg_len = params.segment.end_offset - params.segment.start_offset;
    let mut downloaded = params.segment.downloaded_bytes;
    let mut retries = 0_u32;
    while downloaded < seg_len {
        if *params.stop.borrow() {
            return Err(DomainError::Cancelled);
        }
        let seg_offset = params.segment.start_offset + downloaded;
        let remaining = seg_len - downloaded;
        let _permit = if params.preopened.is_some() {
            None
        } else {
            let permit = tokio::select! {
                res = Arc::clone(&params.connections).acquire_owned() => res.map_err(|_| DomainError::Cancelled)?,
                _ = params.stop.changed() => return Err(DomainError::Cancelled),
            };
            Some(permit)
        };
        let mut stream = if let Some(stream) = params.preopened.take() {
            stream
        } else {
            match params
                .remote
                .open_stream(&params.account, &params.token, seg_offset, remaining)
                .await
            {
                Ok(stream)
                    if stream.start == seg_offset
                        && stream.end == params.segment.end_offset
                        && stream.total == params.total
                        && stream.identity == params.identity =>
                {
                    stream
                }
                Ok(_) => return Err(DomainError::TransferSourceMismatch),
                Err(DomainError::TransferSourceExpired) if retries < MAX_SEGMENT_RETRIES => {
                    retries += 1;
                    let source = params
                        .remote
                        .resolve_source(&params.account, &params.entry_id)
                        .await?;
                    if source.identity != params.identity || source.size_bytes != Some(params.total)
                    {
                        return Err(DomainError::TransferSourceMismatch);
                    }
                    params.token = source.token.ok_or(DomainError::DriveInvalidResponse)?;
                    continue;
                }
                Err(error)
                    if retries < MAX_SEGMENT_RETRIES
                        && matches!(
                            error,
                            DomainError::NetworkFailed | DomainError::RateLimited
                        ) =>
                {
                    retries += 1;
                    continue;
                }
                Err(error) => return Err(error),
            }
        };

        let mut write_offset = seg_offset;
        let mut buffer = Vec::with_capacity(WRITE_BUFFER_BYTES.min(remaining as usize + 1));
        let mut last_cp_ms = params.clock.now_ms();
        let mut stream_err: Option<DomainError> = None;

        while downloaded < seg_len {
            if *params.stop.borrow() {
                break;
            }
            let want = MAX_CHUNK_BYTES.min(seg_len - downloaded);
            let grant = tokio::select! {
                grant = params.rate.acquire(want) => grant,
                _ = params.stop.changed() => break,
            };
            let chunk = tokio::select! {
                chunk = stream.chunks.next_chunk(grant) => chunk,
                _ = params.stop.changed() => break,
            };
            match chunk {
                Ok(Some(bytes)) if !bytes.is_empty() && bytes.len() as u64 <= grant => {
                    let len = bytes.len() as u64;
                    buffer.extend_from_slice(&bytes);
                    downloaded += len;
                    let total_now = params.total_transferred.fetch_add(len, Ordering::AcqRel) + len;
                    let now = params.clock.now_ms();
                    let should_flush = buffer.len() >= WRITE_BUFFER_BYTES || downloaded == seg_len;
                    if should_flush || now.saturating_sub(last_cp_ms) >= CHECKPOINT_INTERVAL_MS {
                        params.writer.write_at(write_offset, &buffer).await?;
                        write_offset += buffer.len() as u64;
                        buffer.clear();
                        let _ = params.reports.send(WorkerReport::SegmentCheckpoint {
                            id: params.id.clone(),
                            attempt: params.attempt,
                            segment_index: params.segment.segment_index,
                            downloaded_bytes: downloaded,
                            total_bytes: total_now,
                        });
                        last_cp_ms = now;
                    }
                }
                Ok(_) => {
                    stream_err = Some(DomainError::NetworkFailed);
                    break;
                }
                Err(error) => {
                    stream_err = Some(error);
                    break;
                }
            }
        }
        if !buffer.is_empty() {
            params.writer.write_at(write_offset, &buffer).await?;
            buffer.clear();
            let total_now = params.total_transferred.load(Ordering::Acquire);
            let _ = params.reports.send(WorkerReport::SegmentCheckpoint {
                id: params.id.clone(),
                attempt: params.attempt,
                segment_index: params.segment.segment_index,
                downloaded_bytes: downloaded,
                total_bytes: total_now,
            });
        }
        if *params.stop.borrow() {
            return Err(DomainError::Cancelled);
        }
        if let Some(error) = stream_err {
            if retries < MAX_SEGMENT_RETRIES
                && matches!(
                    error,
                    DomainError::NetworkFailed
                        | DomainError::RateLimited
                        | DomainError::TransferSourceExpired
                )
            {
                retries += 1;
                continue;
            }
            return Err(error);
        }
    }
    Ok(())
}

async fn run_worker(mut context: WorkerContext) {
    let id = context.task.transfer_id.clone();
    let attempt = context.attempt;
    let account = context.task.account_scope.clone();
    let mut total = context.task.total_bytes.unwrap_or(0);
    let offset = context.task.transferred_bytes;
    let mut identity = context.task.source_identity.clone();
    let Some(remote) = context.remote.clone() else {
        let _ = context.reports.send(WorkerReport::Failed {
            id,
            attempt,
            error: DomainError::UnsupportedCapability,
        });
        return;
    };
    let Some(staging) = context.task.staging.clone() else {
        let _ = context.reports.send(WorkerReport::Failed {
            id,
            attempt,
            error: DomainError::FileFailed,
        });
        return;
    };
    let source = match resolve_valid_source(
        &context,
        &remote,
        &mut identity,
        &mut total,
        offset > 0 || !context.segments.is_empty(),
    )
    .await
    {
        Ok(source) => source,
        Err(report) => {
            let _ = context.reports.send(report);
            return;
        }
    };
    let token = source.token.clone().unwrap();

    let (transferred, staging_identity) = if total >= SEGMENT_THRESHOLD_BYTES {
        let mut segments = context.segments.clone();
        let mut preopened_seg0 = None;
        let mut fallback_stream = None;

        if segments.is_empty() {
            let planned = partition_segments(total, SEGMENTS_PER_FILE);
            let seg0_end = planned[0].end_offset;
            let _permit = Arc::clone(&context.connections).acquire_owned().await;
            let mut refreshed = false;
            let mut cur_token = token.clone();
            loop {
                match remote.open_stream(&account, &cur_token, 0, seg0_end).await {
                    Ok(stream)
                        if stream.start == 0
                            && stream.end == total
                            && stream.total == total
                            && stream.identity == identity
                            && seg0_end < total =>
                    {
                        fallback_stream = Some(stream);
                        break;
                    }
                    Ok(stream)
                        if stream.start == 0
                            && stream.end == seg0_end
                            && stream.total == total
                            && stream.identity == identity =>
                    {
                        preopened_seg0 = Some(stream);
                        segments = planned;
                        break;
                    }
                    Ok(_) => {
                        let _ = context
                            .reports
                            .send(WorkerReport::RangeMismatch { id, attempt });
                        return;
                    }
                    Err(DomainError::TransferSourceExpired) if !refreshed => {
                        refreshed = true;
                        match resolve_valid_source(
                            &context,
                            &remote,
                            &mut identity,
                            &mut total,
                            false,
                        )
                        .await
                        {
                            Ok(src) => cur_token = src.token.unwrap(),
                            Err(report) => {
                                let _ = context.reports.send(report);
                                return;
                            }
                        }
                    }
                    Err(error) => {
                        let _ = context
                            .reports
                            .send(WorkerReport::Failed { id, attempt, error });
                        return;
                    }
                }
            }
            if fallback_stream.is_none() {
                let (reply, ack) = oneshot::channel();
                let _ = context.reports.send(WorkerReport::SegmentsInitialized {
                    id: id.clone(),
                    attempt,
                    segments: segments.clone(),
                    reply,
                });
                if !ack.await.unwrap_or(false) {
                    return;
                }
            }
        }

        if let Some(stream) = fallback_stream {
            match run_single_stream(&mut context, &staging, 0, total, stream).await {
                Ok(done) => done,
                Err(Some(report)) => {
                    let _ = context.reports.send(report);
                    return;
                }
                Err(None) => return,
            }
        } else {
            let writer = match context.files.open_segmented(&staging.path, total).await {
                Ok(writer) => writer,
                Err(error) => {
                    let _ = context
                        .reports
                        .send(WorkerReport::Failed { id, attempt, error });
                    return;
                }
            };
            let initial_sum: u64 = segments.iter().map(|s| s.downloaded_bytes).sum();
            let total_transferred = Arc::new(AtomicU64::new(initial_sum));
            let (stop_tx, stop_rx) = watch::channel(false);
            let mut join_set = JoinSet::new();
            for seg in segments {
                if seg.downloaded_bytes >= seg.end_offset - seg.start_offset {
                    continue;
                }
                let preopened = if seg.segment_index == 0 {
                    preopened_seg0.take()
                } else {
                    None
                };
                join_set.spawn(run_segment(SegmentTaskParams {
                    id: id.clone(),
                    attempt,
                    account: account.clone(),
                    entry_id: context.task.source_entry_id.clone(),
                    identity: identity.clone(),
                    total,
                    token: token.clone(),
                    remote: Arc::clone(&remote),
                    writer: Arc::clone(&writer),
                    rate: Arc::clone(&context.rate),
                    clock: Arc::clone(&context.clock),
                    connections: Arc::clone(&context.connections),
                    reports: context.reports.clone(),
                    total_transferred: Arc::clone(&total_transferred),
                    stop: stop_rx.clone(),
                    segment: seg,
                    preopened,
                }));
            }
            let mut fatal_error: Option<DomainError> = None;
            let mut stopped = false;
            loop {
                tokio::select! {
                    joined = join_set.join_next() => {
                        match joined {
                            None => break,
                            Some(Ok(Ok(()))) => {}
                            Some(Ok(Err(DomainError::Cancelled))) => {
                                stopped = true;
                            }
                            Some(Ok(Err(error))) => {
                                if fatal_error.is_none() {
                                    fatal_error = Some(error);
                                    let _ = stop_tx.send(true);
                                }
                            }
                            Some(Err(_)) => {
                                if fatal_error.is_none() {
                                    fatal_error = Some(DomainError::NetworkFailed);
                                    let _ = stop_tx.send(true);
                                }
                            }
                        }
                    }
                    _ = context.stop.recv(), if !stopped => {
                        stopped = true;
                        let _ = stop_tx.send(true);
                    }
                }
            }
            if let Some(error) = fatal_error {
                let _ = writer.close().await;
                let report = if error == DomainError::TransferSourceMismatch {
                    WorkerReport::RangeMismatch { id, attempt }
                } else {
                    WorkerReport::Failed { id, attempt, error }
                };
                let _ = context.reports.send(report);
                return;
            }
            if stopped {
                let synced = writer.sync_data().await;
                let closed = writer.close().await;
                let report = match synced.and(closed) {
                    Ok(_) => WorkerReport::Stopped {
                        id,
                        attempt,
                        bytes: total_transferred.load(Ordering::Acquire),
                    },
                    Err(error) => WorkerReport::Failed { id, attempt, error },
                };
                let _ = context.reports.send(report);
                return;
            }
            let final_bytes = total_transferred.load(Ordering::Acquire);
            if final_bytes != total {
                let _ = writer.close().await;
                let _ = context.reports.send(WorkerReport::Failed {
                    id,
                    attempt,
                    error: DomainError::FileFailed,
                });
                return;
            }
            let staging_identity = match writer.sync_data().await {
                Ok(identity) => identity,
                Err(error) => {
                    let _ = writer.close().await;
                    let _ = context
                        .reports
                        .send(WorkerReport::Failed { id, attempt, error });
                    return;
                }
            };
            if let Err(error) = writer.close().await {
                let _ = context
                    .reports
                    .send(WorkerReport::Failed { id, attempt, error });
                return;
            }
            (final_bytes, staging_identity)
        }
    } else {
        let mut refreshed = false;
        let mut cur_token = token;
        let stream = loop {
            match remote
                .open_stream(&account, &cur_token, offset, total - offset)
                .await
            {
                Ok(stream)
                    if stream.start == offset
                        && stream.end == total
                        && stream.total == total
                        && stream.identity == identity =>
                {
                    break stream;
                }
                Ok(_) => {
                    let _ = context
                        .reports
                        .send(WorkerReport::RangeMismatch { id, attempt });
                    return;
                }
                Err(DomainError::TransferSourceExpired) if !refreshed => {
                    refreshed = true;
                    match resolve_valid_source(
                        &context,
                        &remote,
                        &mut identity,
                        &mut total,
                        offset > 0,
                    )
                    .await
                    {
                        Ok(src) => cur_token = src.token.unwrap(),
                        Err(report) => {
                            let _ = context.reports.send(report);
                            return;
                        }
                    }
                }
                Err(error) => {
                    let _ = context
                        .reports
                        .send(WorkerReport::Failed { id, attempt, error });
                    return;
                }
            }
        };
        match run_single_stream(&mut context, &staging, offset, total, stream).await {
            Ok(done) => done,
            Err(Some(report)) => {
                let _ = context.reports.send(report);
                return;
            }
            Err(None) => return,
        }
    };
    let (proceed_tx, proceed_rx) = oneshot::channel();
    let _ = context.reports.send(WorkerReport::BytesComplete {
        id: id.clone(),
        attempt,
        bytes: transferred,
        identity: staging_identity.clone(),
        reply: proceed_tx,
    });
    if !proceed_rx.await.unwrap_or(false) {
        return;
    }
    let staging = StagingFile {
        identity: staging_identity,
        ..staging
    };
    let destination = context.task.destination_path.clone();
    let relative_dir = context.task.relative_dir.clone();
    if let Err(error) = context
        .files
        .create_directory(&destination, &relative_dir)
        .await
    {
        let _ = context
            .reports
            .send(WorkerReport::Failed { id, attempt, error });
        return;
    }
    let prepared = match context
        .files
        .prepare_commit(&staging, &destination, &relative_dir, &staging.owner)
        .await
    {
        Ok(prepared) => prepared,
        Err(error) => {
            let _ = context
                .reports
                .send(WorkerReport::Failed { id, attempt, error });
            return;
        }
    };
    let (permit_tx, permit_rx) = oneshot::channel();
    let _ = context.reports.send(WorkerReport::Permit {
        id: id.clone(),
        attempt,
        prepared: prepared.clone(),
        reply: permit_tx,
    });
    if !permit_rx.await.unwrap_or(false) {
        if prepared.cross_volume {
            let _ = context.files.discard_prepared(&prepared).await;
        }
        return;
    }
    let mut candidate = context.initial_candidate.clone();
    loop {
        match context
            .files
            .finalize_commit(&prepared, &destination, &relative_dir, &candidate)
            .await
        {
            Ok(CommitOutcome::Committed(final_file)) => {
                let _ = context.reports.send(WorkerReport::Committed {
                    id,
                    attempt,
                    final_file,
                });
                return;
            }
            Ok(CommitOutcome::NameTaken) => {
                let (next_tx, next_rx) = oneshot::channel();
                let _ = context.reports.send(WorkerReport::NextCandidate {
                    id: id.clone(),
                    attempt,
                    reply: next_tx,
                });
                candidate = next_rx.await.unwrap_or_default();
                if candidate.is_empty() {
                    return;
                }
            }
            Err(error) => {
                let _ = context
                    .reports
                    .send(WorkerReport::Failed { id, attempt, error });
                return;
            }
        }
    }
}

pub struct TransferService {
    upload: Option<UploadAssembly>,
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    remote: Option<Arc<dyn TransferRemote>>,
    store: Option<Arc<dyn TransferStore>>,
    files: Arc<dyn TransferFileSystem>,
    clock: Arc<dyn Clock>,
    rate: Arc<RateLimiter>,
    commands: mpsc::UnboundedSender<EngineCommand>,
    admission: AsyncMutex<()>,
    engine: JoinHandle<()>,
    observer: JoinHandle<()>,
    workers: Arc<Mutex<HashMap<u64, JoinHandle<()>>>>,
    queued_count: Arc<AtomicUsize>,
    active_count: Arc<AtomicUsize>,
}

impl Drop for TransferService {
    fn drop(&mut self) {
        self.engine.abort();
        self.observer.abort();
        for handle in self.workers.lock().unwrap().values() {
            handle.abort();
        }
    }
}

impl TransferService {
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        remote: Option<Arc<dyn TransferRemote>>,
        store: Option<Arc<dyn TransferStore>>,
        files: Arc<dyn TransferFileSystem>,
        clock: Arc<dyn Clock>,
        rate_bytes_per_sec: u64,
    ) -> Arc<Self> {
        Self::with_uploads(
            capability,
            session,
            remote,
            store,
            files,
            clock,
            rate_bytes_per_sec,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_uploads(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        remote: Option<Arc<dyn TransferRemote>>,
        store: Option<Arc<dyn TransferStore>>,
        files: Arc<dyn TransferFileSystem>,
        clock: Arc<dyn Clock>,
        rate_bytes_per_sec: u64,
        upload: Option<UploadAssembly>,
    ) -> Arc<Self> {
        let rate = Arc::new(RateLimiter::new(Arc::clone(&clock), rate_bytes_per_sec));
        let (command_tx, mut command_rx) = mpsc::unbounded_channel();
        let (report_tx, mut report_rx) = mpsc::unbounded_channel();
        let workers: Arc<Mutex<HashMap<u64, JoinHandle<()>>>> = Arc::default();
        let queued_count = Arc::new(AtomicUsize::new(0));
        let active_count = Arc::new(AtomicUsize::new(0));
        let mut engine = Engine {
            upload: upload.clone(),
            capability: capability.clone(),
            session: Arc::clone(&session),
            remote: remote.clone(),
            store: store.clone().unwrap_or_else(|| Arc::new(NullStore)),
            files: Arc::clone(&files),
            clock: Arc::clone(&clock),
            rate: Arc::clone(&rate),
            current: None,
            tasks: HashMap::new(),
            revision: 0,
            scheduler: Scheduler::new(MAX_ACTIVE_DOWNLOADS),
            subscribers: Vec::new(),
            attempts: AtomicU64::new(0),
            workers: Arc::clone(&workers),
            reports: report_tx,
            connections: Arc::new(Semaphore::new(MAX_GLOBAL_DOWNLOAD_CONNECTIONS)),
            queued_count: Arc::clone(&queued_count),
            active_count: Arc::clone(&active_count),
        };
        let mut session_events = session.observe_commits();
        let observer_tx = command_tx.clone();
        let observer = tokio::spawn(async move {
            while session_events.recv().await.is_some() {
                if observer_tx.send(EngineCommand::SessionObserved).is_err() {
                    break;
                }
            }
        });
        let engine_handle = tokio::spawn(async move {
            loop {
                let settling_old_commit = if engine.session_stale() {
                    engine.subscribers.clear();
                    if engine.tasks.values().any(Runtime::has_commit_permit) {
                        true
                    } else {
                        engine.teardown().await;
                        false
                    }
                } else {
                    false
                };
                tokio::select! {
                    command = command_rx.recv(), if !settling_old_commit => {
                        let Some(command) = command else { break };
                        match command {
                            EngineCommand::Snapshot { expected, reply } => {
                                let result = engine.ensure_session(&expected).await
                                    .map(|_| engine.snapshot());
                                let _ = reply.send(result);
                            }
                            EngineCommand::Subscribe { expected, reply } => {
                                let result = engine.ensure_session(&expected).await.map(|_| {
                                    let (tx, rx) = mpsc::channel(SUBSCRIPTION_BUFFER);
                                    let _ = tx.try_send(TransferEvent::Snapshot(engine.snapshot()));
                                    engine.subscribers.push(Subscriber { sender: tx, resync_pending: false });
                                    rx
                                });
                                let _ = reply.send(result);
                            }
                            EngineCommand::Register { expected, epoch, tasks, reply } => {
                                let result = engine.register(&expected, epoch, tasks).await;
                                let _ = reply.send(result);
                            }
                            EngineCommand::RegisterUploads { expected, epoch, tasks, reply } => {
                                let _ = reply.send(engine.register_uploads(&expected, epoch, tasks).await);
                            }
                            EngineCommand::ReconcileUpload { expected, id, outcome, reply } => {
                                let _ = reply.send(engine.reconcile_upload(&expected, id, outcome).await);
                            }
                            EngineCommand::Control { expected, action, ids, reply } => {
                                let result = match engine.ensure_session(&expected).await {
                                    Ok(()) => engine.handle_control(action, ids).await,
                                    Err(error) => Err(error),
                                };
                                let _ = reply.send(result);
                            }
                            EngineCommand::Remove { expected, ids, delete_local, reply } => {
                                let result = match engine.ensure_session(&expected).await {
                                    Ok(()) => engine.handle_remove(ids, delete_local).await,
                                    Err(error) => Err(error),
                                };
                                let _ = reply.send(result);
                            }
                            EngineCommand::RevealTarget { expected, id, reply } => {
                                let result = engine.ensure_session(&expected).await.and_then(|_| {
                                    engine.tasks.get(&id)
                                        .filter(|runtime| runtime.task.state == TransferState::Completed)
                                        .and_then(|runtime| runtime.task.final_file.clone()
                                            .map(|file| (file, runtime.task.display_name.clone())))
                                        .ok_or(DomainError::TransferNotFound)
                                });
                                let _ = reply.send(result);
                            }
                            EngineCommand::SessionObserved => {}
                        }
                    }
                    report = report_rx.recv() => {
                        if let Some(report) = report {
                            engine.handle_report(report).await;
                        }
                    }
                }
            }
            let mut workers = engine.workers.lock().unwrap();
            for handle in workers.values() {
                handle.abort();
            }
            workers.clear();
        });
        Arc::new(Self {
            upload,
            capability,
            session,
            remote,
            store,
            files,
            clock,
            rate,
            commands: command_tx,
            admission: AsyncMutex::new(()),
            engine: engine_handle,
            observer,
            workers,
            queued_count,
            active_count,
        })
    }

    fn store(&self) -> Result<Arc<dyn TransferStore>, DomainError> {
        self.store.clone().ok_or(DomainError::StorageFailed)
    }

    fn remote(&self) -> Result<Arc<dyn TransferRemote>, DomainError> {
        self.capability.require_enabled(ENQUEUE_OPERATION)?;
        self.remote
            .clone()
            .ok_or(DomainError::UnsupportedCapability)
    }

    async fn request<T>(
        &self,
        make: impl FnOnce(oneshot::Sender<Result<T, DomainError>>) -> EngineCommand,
    ) -> Result<T, DomainError> {
        let (tx, rx) = oneshot::channel();
        self.commands
            .send(make(tx))
            .map_err(|_| DomainError::StorageFailed)?;
        rx.await.map_err(|_| DomainError::StorageFailed)?
    }

    pub fn set_download_rate(&self, rate_bytes_per_sec: u64) {
        self.rate.set_rate(rate_bytes_per_sec);
    }

    pub fn queue_counts(&self) -> (usize, usize) {
        (
            self.queued_count.load(Ordering::Relaxed),
            self.active_count.load(Ordering::Relaxed),
        )
    }

    pub async fn snapshot(&self, expected: &str) -> Result<TransferSnapshot, DomainError> {
        self.store()?;
        if expected.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let expected = expected.to_string();
        self.request(|reply| EngineCommand::Snapshot { expected, reply })
            .await
    }

    pub async fn subscribe(
        &self,
        expected: &str,
    ) -> Result<mpsc::Receiver<TransferEvent>, DomainError> {
        self.store()?;
        if expected.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let expected = expected.to_string();
        self.request(|reply| EngineCommand::Subscribe { expected, reply })
            .await
    }

    pub async fn control(
        &self,
        expected: &str,
        action: ControlAction,
        ids: Vec<TransferId>,
    ) -> Result<ControlOutcome, DomainError> {
        self.store()?;
        if expected.trim().is_empty() || ids.is_empty() || ids.iter().any(|id| !valid_key(&id.0)) {
            return Err(DomainError::InvalidInput);
        }
        if matches!(action, ControlAction::Resume | ControlAction::Retry)
            && ids.iter().any(|id| !id.0.starts_with("u-"))
        {
            self.remote()?;
        }
        if matches!(action, ControlAction::Resume | ControlAction::Retry)
            && ids.iter().any(|id| id.0.starts_with("u-"))
        {
            self.require_upload(expected, UPLOAD_ENQUEUE_OPERATION)?;
        }
        let expected = expected.to_string();
        self.request(|reply| EngineCommand::Control {
            expected,
            action,
            ids,
            reply,
        })
        .await
    }

    pub async fn remove(
        &self,
        expected: &str,
        ids: Vec<TransferId>,
        delete_local_files: bool,
    ) -> Result<RemoveOutcome, DomainError> {
        self.store()?;
        if expected.trim().is_empty() || ids.is_empty() || ids.iter().any(|id| !valid_key(&id.0)) {
            return Err(DomainError::InvalidInput);
        }
        let expected = expected.to_string();
        self.request(|reply| EngineCommand::Remove {
            expected,
            ids,
            delete_local: delete_local_files,
            reply,
        })
        .await
    }

    pub async fn reveal(
        &self,
        expected: &str,
        id: &TransferId,
    ) -> Result<RevealResult, DomainError> {
        self.store()?;
        if expected.trim().is_empty() || !valid_key(&id.0) {
            return Err(DomainError::InvalidInput);
        }
        let expected = expected.to_string();
        let id = id.clone();
        let (final_file, name) = self
            .request(|reply| EngineCommand::RevealTarget {
                expected,
                id,
                reply,
            })
            .await?;
        let status = match self.files.reveal(&final_file).await? {
            ports::RevealOutcome::Revealed => RevealStatus::Revealed,
            ports::RevealOutcome::MissingOrReplaced => RevealStatus::MissingOrReplaced,
        };
        Ok(RevealResult {
            status,
            target_name: name,
        })
    }

    pub async fn enqueue_download(
        &self,
        expected: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        destination: Destination,
    ) -> Result<EnqueueOutcome, DomainError> {
        if expected.trim().is_empty()
            || !valid_key(request_id)
            || entry_ids.is_empty()
            || entry_ids.iter().any(|id| !valid_key(&id.0))
            || destination.label.trim().is_empty()
            || destination.key.trim().is_empty()
            || destination.path.0.is_empty()
        {
            return Err(DomainError::InvalidInput);
        }
        let store = self.store()?;
        let mut seen = HashSet::new();
        let entry_ids: Vec<EntryId> = entry_ids
            .into_iter()
            .filter(|id| seen.insert(id.0.clone()))
            .collect();
        let mut digest_ids: Vec<&str> = entry_ids.iter().map(|id| id.0.as_str()).collect();
        digest_ids.sort_unstable();
        let digest = digest_ids
            .iter()
            .copied()
            .chain([destination.key.as_str()])
            .fold(0xcbf29ce484222325u64, |digest, part| {
                (part.len() as u64)
                    .to_le_bytes()
                    .into_iter()
                    .chain(part.bytes())
                    .fold(digest, |hash, byte| {
                        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
                    })
            });
        let digest = format!("{digest:016x}");

        let _admission = self.admission.lock().await;
        let (epoch, account) =
            self.session
                .with_committed_account(expected, None, |epoch, account| {
                    Ok((epoch, account.clone()))
                })?;
        let existing = store_call(&store, {
            let account = account.clone();
            let request_id = request_id.to_string();
            move |store| store.find_request(&account, &request_id)
        })
        .await?;
        if let Some(record) = existing {
            if record.request_digest != digest {
                return Err(DomainError::RequestConflict);
            }
            let accepted_transfer_ids = record
                .items
                .iter()
                .filter_map(|item| item.transfer_id.clone())
                .collect();
            let partial_failures = record
                .items
                .iter()
                .filter(|item| item.outcome == RequestItemOutcome::Rejected)
                .map(|item| PartialFailure {
                    entry_id: item.source_entry_id.clone(),
                    name: item.item_key.split_once('\u{1f}').map_or_else(
                        || item.source_entry_id.0.clone(),
                        |(_, name)| name.to_owned(),
                    ),
                    code: item
                        .error_code
                        .clone()
                        .unwrap_or_else(|| "ipc_failed".into()),
                })
                .collect();
            let snapshot = self.snapshot(expected).await?;
            return Ok(EnqueueOutcome {
                accepted_transfer_ids,
                snapshot,
                partial_failures,
            });
        }

        let remote = self.remote()?;
        let now = self.clock.unix_ms();
        let mut tasks = Vec::new();
        let mut items = Vec::new();
        let mut partial_failures = Vec::new();
        let mut accepted_items = HashSet::new();
        for entry_id in &entry_ids {
            self.session
                .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
            let mut folder_tasks = Vec::new();
            let outcome = self
                .expand_entry(
                    &remote,
                    &account,
                    entry_id,
                    &destination,
                    request_id,
                    now,
                    &mut folder_tasks,
                )
                .await;
            let mut folder_items = HashSet::new();
            folder_tasks.retain(|task| {
                let key = item_key(&task.source_entry_id.0, &task.relative_dir);
                !accepted_items.contains(&key) && folder_items.insert(key)
            });
            let outcome = if tasks.len() + folder_tasks.len() > MAX_FOLDER_FILES {
                Err(("transfer_folder_limit", entry_id.0.clone()))
            } else {
                outcome
            };
            match outcome {
                Ok(()) => {
                    accepted_items.extend(folder_items);
                    for task in folder_tasks {
                        items.push(RequestItem {
                            item_key: item_key(&task.source_entry_id.0, &task.relative_dir),
                            source_entry_id: task.source_entry_id.clone(),
                            outcome: RequestItemOutcome::Accepted,
                            transfer_id: Some(task.transfer_id.clone()),
                            error_code: None,
                        });
                        tasks.push(task);
                    }
                }
                Err((code, name)) => {
                    items.push(RequestItem {
                        item_key: format!("rejected:{}\u{1f}{name}", entry_id.0),
                        source_entry_id: entry_id.clone(),
                        outcome: RequestItemOutcome::Rejected,
                        transfer_id: None,
                        error_code: Some(code.to_string()),
                    });
                    partial_failures.push(PartialFailure {
                        entry_id: entry_id.clone(),
                        name,
                        code: code.to_string(),
                    });
                }
            }
        }
        let record = TransferRequestRecord {
            account_scope: account.clone(),
            request_id: request_id.to_string(),
            request_digest: digest,
            created_at_ms: now,
            items,
        };
        let accepted_transfer_ids: Vec<TransferId> =
            tasks.iter().map(|task| task.transfer_id.clone()).collect();
        self.snapshot(expected).await?;
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        let inserted = store_call(&store, {
            let record = record.clone();
            let tasks = tasks.clone();
            move |store| store.insert_request_and_tasks(&record, &tasks)
        })
        .await?;
        match inserted {
            InsertOutcome::Inserted => {}
            InsertOutcome::Conflict => return Err(DomainError::RequestConflict),
            InsertOutcome::Replayed(replayed) => {
                let accepted_transfer_ids = replayed
                    .items
                    .iter()
                    .filter_map(|item| item.transfer_id.clone())
                    .collect();
                let partial_failures = replayed
                    .items
                    .iter()
                    .filter(|item| item.outcome == RequestItemOutcome::Rejected)
                    .map(|item| PartialFailure {
                        entry_id: item.source_entry_id.clone(),
                        name: item.item_key.split_once('\u{1f}').map_or_else(
                            || item.source_entry_id.0.clone(),
                            |(_, name)| name.to_owned(),
                        ),
                        code: item
                            .error_code
                            .clone()
                            .unwrap_or_else(|| "ipc_failed".into()),
                    })
                    .collect();
                let snapshot = self.snapshot(expected).await?;
                return Ok(EnqueueOutcome {
                    accepted_transfer_ids,
                    snapshot,
                    partial_failures,
                });
            }
        }
        let snapshot = self
            .request(|reply| EngineCommand::Register {
                expected: expected.to_string(),
                epoch,
                tasks,
                reply,
            })
            .await?;
        Ok(EnqueueOutcome {
            accepted_transfer_ids,
            snapshot,
            partial_failures,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn expand_entry(
        &self,
        remote: &Arc<dyn TransferRemote>,
        account: &AccountScope,
        entry_id: &EntryId,
        destination: &Destination,
        request_id: &str,
        now: u64,
        tasks: &mut Vec<TransferTask>,
    ) -> Result<(), (&'static str, String)> {
        let source = remote
            .resolve_source(account, entry_id)
            .await
            .map_err(|error| (stable_code(error), entry_id.0.clone()))?;
        match source.kind {
            DownloadSourceKind::File => {
                let task = self.task_from_source(
                    account,
                    entry_id,
                    &source.name,
                    source.category,
                    &source.identity,
                    source.size_bytes,
                    "",
                    destination,
                    request_id,
                    now,
                )?;
                tasks.push(task);
                Ok(())
            }
            DownloadSourceKind::Folder => {
                let folder_name =
                    sanitize_segment(&source.name).ok_or(("invalid_input", source.name.clone()))?;
                let mut queue: VecDeque<(EntryId, String, usize)> =
                    VecDeque::from([(entry_id.clone(), folder_name, 1)]);
                let mut file_count = 0usize;
                let mut page_count = 0;
                let base_len = tasks.len();
                while let Some((folder_id, dir, depth)) = queue.pop_front() {
                    if depth > MAX_FOLDER_DEPTH {
                        tasks.truncate(base_len);
                        return Err(("transfer_folder_limit", source.name.clone()));
                    }
                    let mut cursor: Option<String> = None;
                    let mut seen_cursors = HashSet::new();
                    loop {
                        page_count += 1;
                        if page_count > MAX_FOLDER_FILES {
                            tasks.truncate(base_len);
                            return Err(("transfer_folder_limit", source.name.clone()));
                        }
                        let page: FolderPage = remote
                            .list_folder_children(account, &folder_id, cursor.as_deref())
                            .await
                            .map_err(|error| {
                                tasks.truncate(base_len);
                                (stable_code(error), source.name.clone())
                            })?;
                        for child in page.items {
                            match child.kind {
                                mypikpak_domain::drive::EntryKind::Folder => {
                                    let segment =
                                        sanitize_segment(&child.name).ok_or_else(|| {
                                            tasks.truncate(base_len);
                                            ("invalid_input", source.name.clone())
                                        })?;
                                    queue.push_back((
                                        child.id,
                                        format!("{dir}/{segment}"),
                                        depth + 1,
                                    ));
                                }
                                mypikpak_domain::drive::EntryKind::File => {
                                    file_count += 1;
                                    if file_count > MAX_FOLDER_FILES {
                                        tasks.truncate(base_len);
                                        return Err(("transfer_folder_limit", source.name.clone()));
                                    }
                                    let child_source = remote
                                        .resolve_source(account, &child.id)
                                        .await
                                        .map_err(|error| {
                                            tasks.truncate(base_len);
                                            (stable_code(error), source.name.clone())
                                        })?;
                                    let task = self
                                        .task_from_source(
                                            account,
                                            &child.id,
                                            &child.name,
                                            child.category,
                                            &child_source.identity,
                                            child_source.size_bytes,
                                            &dir,
                                            destination,
                                            request_id,
                                            now,
                                        )
                                        .inspect_err(|_| tasks.truncate(base_len))?;
                                    tasks.push(task);
                                }
                            }
                        }
                        match page.next_cursor {
                            None => break,
                            Some(next) => {
                                if !seen_cursors.insert(next.clone()) {
                                    tasks.truncate(base_len);
                                    return Err(("drive_invalid_response", source.name.clone()));
                                }
                                cursor = Some(next);
                            }
                        }
                    }
                }
                Ok(())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn task_from_source(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        name: &str,
        category: EntryCategory,
        identity: &str,
        size_bytes: Option<u64>,
        relative_dir: &str,
        destination: &Destination,
        request_id: &str,
        now: u64,
    ) -> Result<TransferTask, (&'static str, String)> {
        if sanitize_segment(name).is_none() {
            return Err(("invalid_input", name.to_string()));
        }
        let Some(total) = size_bytes else {
            return Err(("drive_invalid_response", name.to_string()));
        };
        let key = item_key(&entry_id.0, relative_dir);
        Ok(TransferTask {
            transfer_id: TransferId(format!("t-{}", random_tag(&[account, request_id, &key]))),
            account_scope: account.clone(),
            request_id: request_id.to_string(),
            source_entry_id: entry_id.clone(),
            source_identity: identity.to_string(),
            display_name: name.to_string(),
            category,
            relative_dir: relative_dir.to_string(),
            total_bytes: Some(total),
            transferred_bytes: 0,
            state: TransferState::Queued,
            staging_state: StagingState::None,
            staging: None,
            destination_path: destination.path.clone(),
            destination_label: destination.label.clone(),
            commit: None,
            final_file: None,
            removal_intent: false,
            error_code: None,
            created_at_ms: now,
            updated_at_ms: now,
            completed_at_ms: None,
        })
    }
}

fn valid_key(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

impl Engine {
    async fn register(
        &mut self,
        expected: &str,
        epoch: u64,
        tasks: Vec<TransferTask>,
    ) -> Result<TransferSnapshot, DomainError> {
        self.ensure_session(expected).await?;
        let current = self.current.as_ref().ok_or(DomainError::SessionChanged)?;
        if current.epoch != epoch {
            return Err(DomainError::SessionChanged);
        }
        let now = self.clock.now_ms();
        for task in tasks {
            let id = task.transfer_id.clone();
            self.scheduler.enqueue(id.clone());
            let runtime = Runtime::new(task, now);
            let view = runtime.view();
            self.tasks.insert(id, runtime);
            self.emit(TransferUpdate::Task(view));
        }
        let snapshot = self.snapshot();
        self.pump().await;
        Ok(snapshot)
    }
}

/// Placeholder used only when storage failed to open; every method fails so
/// transfer commands report `storage_failed` while login/browse stay usable.
struct NullStore;

impl TransferStore for NullStore {
    fn find_request(
        &self,
        _account: &str,
        _request_id: &str,
    ) -> Result<Option<TransferRequestRecord>, StorageError> {
        Err(StorageError::Failed)
    }
    fn insert_request_and_tasks(
        &self,
        _request: &TransferRequestRecord,
        _tasks: &[TransferTask],
    ) -> Result<InsertOutcome, StorageError> {
        Err(StorageError::Failed)
    }
    fn load_account(&self, _account: &str) -> Result<Vec<TransferTask>, StorageError> {
        Err(StorageError::Failed)
    }
    fn save_task_state(
        &self,
        _id: &TransferId,
        _state: TransferState,
        _error_code: Option<&str>,
        _transferred_bytes: Option<u64>,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn checkpoint_progress(
        &self,
        _id: &TransferId,
        _transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn record_staging(&self, _id: &TransferId, _staging: &StagingFile) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn record_commit_intent(
        &self,
        _id: &TransferId,
        _intent: &CommitIntent,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn mark_completed(
        &self,
        _id: &TransferId,
        _final_file: &FinalFile,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn clear_staging(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn clear_commit(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn reset_progress(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn set_source_metadata(
        &self,
        _id: &TransferId,
        _identity: &str,
        _bytes: u64,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn mark_removed(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn set_removal_intent(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn clear_intent(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
}

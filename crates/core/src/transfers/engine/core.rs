use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize},
    },
};

use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    session::AccountScope,
    settings::TerminalEvent,
    transfers::{
        FileIdentity, FinalFile, OperationId, TransferId, TransferState, TransferTask,
        UploadFolderJobRecord, UploadTaskRecord,
    },
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
};

use crate::{
    capability::CapabilityService,
    session::SessionService,
    transfers::{
        ports::UploadFolderFailure,
        ports::{
            Clock, DiagSink, PreparedCommit, SegmentCheckpoint, TransferFileSystem, TransferRemote,
            TransferStore,
        },
        rate::RateLimiter,
        runtime::{CurrentSession, Runtime, Subscriber},
        scheduler::Scheduler,
        store_call::store_call,
        upload::{
            UploadAssembly, UploadCheckpoint, UploadRemoteRef, UploadResult, WorkerOutcome,
            folder_jobs::{FolderJobRuntime, FolderScanKey, runs::FolderRun},
            pace::UploadPace,
        },
        views::{
            ControlAction, ControlOutcome, FolderControlAction, RemoveOutcome, TransferEvent,
            TransferSnapshot, TransferUpdate, UploadFoldersView, UploadPaceView,
        },
    },
};

pub(in crate::transfers) enum WorkerReport {
    UploadCheckpoint {
        id: TransferId,
        attempt: u64,
        checkpoint: UploadCheckpoint,
        reply: oneshot::Sender<bool>,
    },
    /// TRF-U01: the create write is about to be sent; persist the intent first.
    UploadCreateIntent {
        id: TransferId,
        attempt: u64,
        reply: oneshot::Sender<bool>,
    },
    /// TRF-U01: the remote references a probe produced, persisted after it.
    UploadRemoteRefs {
        id: TransferId,
        attempt: u64,
        remote: Box<UploadRemoteRef>,
        reply: oneshot::Sender<bool>,
    },
    /// TRF-U03: hashing bytes; view projection only, `None` ends the phase.
    HashProgress {
        id: TransferId,
        attempt: u64,
        bytes: Option<u64>,
    },
    UploadMultipartSession {
        id: TransferId,
        attempt: u64,
        upload_id: String,
        remote_file_id: String,
        part_bytes: usize,
        reply: oneshot::Sender<bool>,
    },
    UploadMultipartPartDone {
        id: TransferId,
        attempt: u64,
        part_number: u32,
        etag: String,
        total_transferred_bytes: u64,
    },
    UploadMultipartClear {
        id: TransferId,
        attempt: u64,
        reply: oneshot::Sender<bool>,
    },
    /// The server already had the file: this run sent none of it.
    UploadAlreadyThere {
        id: TransferId,
        attempt: u64,
    },
    UploadSettled {
        id: TransferId,
        attempt: u64,
        status: WorkerOutcome,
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

pub(in crate::transfers) type TerminalObservation = (
    Vec<mypikpak_domain::settings::TerminalEvent>,
    mpsc::UnboundedReceiver<mypikpak_domain::settings::TerminalEvent>,
);

/// One page of the failed files of a folder job, and the cursor of the next.
type FolderFailuresPage = (Vec<UploadFolderFailure>, Option<String>);

pub(in crate::transfers) enum EngineCommand {
    RegisterUploads {
        expected: String,
        epoch: u64,
        tasks: Vec<UploadTaskRecord>,
        reply: oneshot::Sender<Result<(), DomainError>>,
    },
    ReconcileUpload {
        expected: String,
        id: TransferId,
        outcome: Option<(u64, OperationId, UploadResult)>,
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
    SetMaxConcurrent {
        kind: Option<crate::transfers::scheduler::TransferKind>,
        max: usize,
        reply: oneshot::Sender<Result<(), DomainError>>,
    },
    ObserveTerminal {
        reply: oneshot::Sender<Result<TerminalObservation, DomainError>>,
    },
    /// TRF-U05 (f): delayed automatic upload re-queue (UPL-PR-4). Dropped
    /// unless the task is still `Failed` with this very attempt.
    UploadAutoRetry {
        id: TransferId,
        attempt: u64,
        epoch: u64,
    },
    /// TRF-U05 (f): one delayed automatic reconcile of an ambiguous upload.
    UploadAutoReconcile {
        id: TransferId,
        attempt: u64,
        epoch: u64,
    },
    /// TRF-U06: the remote answer to a reconcile scheduled by the engine
    /// (auto, or before a user Retry of an ambiguous row). `user_retry` rows
    /// that stay unconfirmed are re-queued; automatic answers only settle the
    /// row.
    UploadRetryReconciled {
        id: TransferId,
        attempt: u64,
        operation: OperationId,
        user_retry: bool,
        outcome: UploadResult,
    },
    SessionObserved,
    /// LUP L1: register the jobs of a large drop. `Option<String>` is the
    /// grant whose platform count is still running (`None` = totals known).
    RegisterUploadFolders {
        expected: String,
        epoch: u64,
        jobs: Vec<(UploadFolderJobRecord, Option<String>)>,
        reply: oneshot::Sender<Result<(), DomainError>>,
    },
    /// LUP-B10: count progress/result of a grant (dialog) or a job (restart).
    UploadFolderScanProgress {
        key: FolderScanKey,
        files: u64,
        bytes: u64,
        done: bool,
        error: Option<String>,
    },
    /// LUP-B15: a job file waiting for its retry stays `queued`; this timer
    /// puts it back into the scheduler.
    UploadFolderRetry {
        id: TransferId,
        epoch: u64,
    },
    /// LUP-B17: the list at the end of a job that fell into the 10 s of another.
    UploadFolderListDue {
        account: AccountScope,
        target: Option<EntryId>,
        epoch: u64,
    },
    /// LUP-B16: pause/resume/cancel/retry_failed/remove act on jobs.
    ControlUploadFolders {
        expected: String,
        action: FolderControlAction,
        job_ids: Vec<String>,
        reply: oneshot::Sender<Result<UploadFoldersView, DomainError>>,
    },
    UploadFoldersSnapshot {
        expected: String,
        reply: oneshot::Sender<Result<UploadFoldersView, DomainError>>,
    },
    UploadFolderFailures {
        expected: String,
        job_id: String,
        cursor: Option<String>,
        reply: oneshot::Sender<Result<FolderFailuresPage, DomainError>>,
    },
    UploadFolderFiles {
        expected: String,
        job_id: String,
        reply: oneshot::Sender<
            Result<
                Option<crate::transfers::upload::folder_jobs::files::FolderFilesEngineSnapshot>,
                DomainError,
            >,
        >,
    },
    /// LUP-B33: the 500 ms coalescing timer of the folders events.
    FlushUploadFolders {
        epoch: u64,
    },
    /// A job file failed at its start: feed and check outside of `pump`.
    JobFileFailed,
    /// CLI-R16: folder jobs of an earlier run load paused, or go on.
    HoldRestoredFolders {
        hold: bool,
    },
    UploadFolderTargetReady {
        job_id: String,
        epoch: u64,
        result: Result<mypikpak_domain::drive::EntryId, DomainError>,
    },
    FolderRunEnded {
        run: FolderRun,
        result: Option<crate::transfers::upload::folder_jobs::runs::FolderRunResult>,
    },
}

pub(in crate::transfers) struct Engine {
    pub(in crate::transfers) upload: Option<UploadAssembly>,
    pub(in crate::transfers) capability: Arc<CapabilityService>,
    pub(in crate::transfers) session: Arc<SessionService>,
    pub(in crate::transfers) remote: Option<Arc<dyn TransferRemote>>,
    pub(in crate::transfers) store: Arc<dyn TransferStore>,
    pub(in crate::transfers) files: Arc<dyn TransferFileSystem>,
    pub(in crate::transfers) clock: Arc<dyn Clock>,
    pub(in crate::transfers) rate: Arc<RateLimiter>,
    pub(in crate::transfers) current: Option<CurrentSession>,
    pub(in crate::transfers) tasks: HashMap<TransferId, Runtime>,
    pub(in crate::transfers) revision: u64,
    pub(in crate::transfers) scheduler: Scheduler,
    pub(in crate::transfers) subscribers: Vec<Subscriber>,
    pub(in crate::transfers) terminal_revision: u64,
    pub(in crate::transfers) terminal_subscribers: Vec<mpsc::UnboundedSender<TerminalEvent>>,
    pub(in crate::transfers) last_notified_terminal: HashMap<TransferId, TransferState>,
    pub(in crate::transfers) attempts: AtomicU64,
    pub(in crate::transfers) workers: Arc<Mutex<HashMap<u64, JoinHandle<()>>>>,
    pub(in crate::transfers) reports: mpsc::UnboundedSender<WorkerReport>,
    pub(in crate::transfers) connections: Arc<tokio::sync::Semaphore>,
    pub(in crate::transfers) upload_connections: Arc<tokio::sync::Semaphore>,
    pub(in crate::transfers) upload_byte_budget: Arc<tokio::sync::Semaphore>,
    pub(in crate::transfers) queued_count: Arc<AtomicUsize>,
    pub(in crate::transfers) active_count: Arc<AtomicUsize>,
    pub(in crate::transfers) busy: Arc<AtomicBool>,
    pub(in crate::transfers) local_count: Arc<AtomicUsize>,
    pub(in crate::transfers) power: crate::transfers::power::PowerSignal,
    /// TRF-U05 (f): a handle to the engine's own command channel, so a
    /// spawned delay can re-enter the actor without any shared mutable state.
    pub(in crate::transfers) commands: mpsc::UnboundedSender<EngineCommand>,
    /// TRF-D06: where a supervised worker panic is recorded; owned by the shell.
    pub(in crate::transfers) diag: Option<DiagSink>,
    /// BE-R4: task registry for the engine actor, observer, workers and timers.
    pub(in crate::transfers) spawns: crate::shared::tasks::TaskRegistry,
    /// LUP L1: job runtimes by job id, and the job each open task belongs to.
    pub(in crate::transfers) folder_jobs: HashMap<String, FolderJobRuntime>,
    pub(in crate::transfers) job_of_task: HashMap<TransferId, String>,
    /// LUP-B20: asked before an upload leaves the queue; the provider holds
    /// the same gate.
    pub(in crate::transfers) pace: Arc<UploadPace>,
    /// LUP-B32: the last state of the gate the page was told.
    pub(in crate::transfers) pace_sent: UploadPaceView,
    /// LUP-B33: jobs changed since the last folders flush.
    pub(in crate::transfers) folders_dirty: HashSet<String>,
    pub(in crate::transfers) folders_removed: Vec<String>,
    pub(in crate::transfers) folders_flush_pending: bool,
    /// Wire §9: (now_ms, bytes sent since sending started) samples of the last 5 minutes.
    pub(in crate::transfers) folders_speed_samples: VecDeque<(u64, u64)>,
    pub(in crate::transfers) folders_sent_bytes: u64,
    /// One portion preparation and one end check in flight at a time.
    pub(in crate::transfers) feeding_job: Option<FolderRun>,
    pub(in crate::transfers) checking_job: Option<FolderRun>,
    /// Grant id -> job id while the platform count of a drop is still running.
    pub(in crate::transfers) scan_pending: HashMap<String, String>,
    /// LUP-B36: one revision counter for the folders stream; never set back, so the page cannot drop a newer event.
    pub(in crate::transfers) folders_revision: u64,
    /// LUP-B17/F9: one list throttle per (account, target folder), all jobs.
    pub(in crate::transfers) last_list_notify_ms: HashMap<(AccountScope, Option<EntryId>), u64>,
    /// LUP F13: the last count progress per grant until its job registers.
    pub(in crate::transfers) scan_last: HashMap<String, (u64, u64, bool)>,
    /// LUP F15: admission requests whose one drop end event went out.
    pub(in crate::transfers) drop_notified: HashSet<String>,
    pub(in crate::transfers) drop_wait_notified: HashSet<String>,
    /// Drops of which a job with failed files was removed before the drop ended.
    pub(in crate::transfers) removed_drop_failures: HashSet<String>,
    /// CLI-R16: `true` in an app that was never shown.
    pub(in crate::transfers) hold_restored: bool,
}

impl Engine {
    pub(in crate::transfers) fn fence(
        &self,
        expected: &str,
        epoch: Option<u64>,
    ) -> Result<(u64, AccountScope), DomainError> {
        self.session
            .with_committed_account(expected, epoch, |epoch, account| {
                Ok((epoch, account.clone()))
            })
    }

    pub(in crate::transfers) fn session_stale(&self) -> bool {
        self.current.as_ref().is_some_and(|current| {
            self.fence(&current.session_id, Some(current.epoch))
                .is_err()
        })
    }

    pub(in crate::transfers) async fn teardown(&mut self) {
        let workers = std::mem::take(&mut *crate::shared::sync::lock(&self.workers));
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
        self.last_notified_terminal.clear();
        self.folder_jobs.clear();
        self.job_of_task.clear();
        self.folders_dirty.clear();
        self.folders_removed.clear();
        self.folders_flush_pending = false;
        self.folders_revision = 0;
        self.folders_speed_samples.clear();
        self.folders_sent_bytes = 0;
        self.feeding_job = None;
        self.checking_job = None;
        self.scan_pending.clear();
        self.last_list_notify_ms.clear();
        self.scan_last.clear();
        self.drop_notified.clear();
        self.drop_wait_notified.clear();
        self.removed_drop_failures.clear();
        self.pace.reset();
        self.pace_sent = UploadPaceView::default();
        self.scheduler.clear();
        self.current = None;
        self.revision = 0;
        self.update_counts();
    }

    pub(in crate::transfers) async fn ensure_session(
        &mut self,
        expected: &str,
    ) -> Result<(), DomainError> {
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
        let (loaded, uploads, folder_jobs, job_counts) = store_call(&self.store, {
            let account = account.clone();
            move |store| {
                let loaded = store.load_account(&account)?;
                let uploads = store.load_uploads(&account)?;
                let jobs = store.load_upload_folder_jobs(&account)?;
                let counts = if jobs.is_empty() {
                    Default::default()
                } else {
                    store.load_upload_folder_failure_counts(&account)?
                };
                Ok((loaded, uploads, jobs, counts))
            }
        })
        .await?;
        let job_tasks = if folder_jobs.is_empty() {
            Vec::new()
        } else {
            let store = self.store.clone();
            self.session
                .with_committed_write(expected, Some(epoch), move |account| {
                    store
                        .reset_upload_folder_tasks(account)
                        .map_err(crate::transfers::state::storage_error)
                })
                .await?
        };
        // TRF-D02: staging files an earlier session could not delete are retried
        // by their recorded identity before the task table is rebuilt.
        self.retry_staging_cleanups().await;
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
        self.last_notified_terminal = self
            .tasks
            .iter()
            .filter_map(|(id, runtime)| {
                matches!(
                    runtime.task.state,
                    TransferState::Completed | TransferState::Failed
                )
                .then_some((id.clone(), runtime.task.state))
            })
            .collect();
        self.current = Some(CurrentSession {
            session_id: expected.to_string(),
            epoch,
        });
        self.revision = 0;
        // LUP-B13: a running job goes on by itself from the cursor and the
        // open tasks; a paused one stays paused.
        if let Err(error) = self
            .restore_folder_jobs(expected, epoch, folder_jobs, job_counts, job_tasks)
            .await
        {
            // F24: `current` is only committed when the jobs are restored.
            self.teardown().await;
            return Err(error);
        }
        // LC-35: the same retry for removed unfinished uploads. Only a complete
        // session starts it: a failed start is repeated, and a second run would
        // work on the markers of the first one.
        self.retry_upload_remote_cleanups(expected, epoch, &account)
            .await;
        Ok(())
    }

    pub(in crate::transfers) async fn register(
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
